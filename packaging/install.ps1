# Installs kindric on Windows: kindric-desktop, kindric and kindric-accounts, from a release of
# github.com/LouisStani/kindric.
#
#   irm https://raw.githubusercontent.com/LouisStani/kindric/main/packaging/install.ps1 | iex
#
# With options:
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/LouisStani/kindric/main/packaging/install.ps1))) -Version 1.0.0
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/LouisStani/kindric/main/packaging/install.ps1))) -Uninstall
#
# The script is read from the repository, served as text: a release serves its files as bytes, which
# irm may not hand to iex as text. It installs the latest release, or the one given.
#
# It also starts the service that runs the workflows at each login, by kindric-flows.exe, which runs
# `kindric flow-service` with no window.
#
# KINDRIC_INSTALL_DIR changes where the programs go (default %LOCALAPPDATA%\Programs\kindric).
# KINDRIC_DOWNLOAD_URL replaces the folder of the release, and KINDRIC_NO_SERVICE_START=1 writes the start
# at login without starting the service (both used by the tests).
param(
    [string]$Version = "",
    [switch]$Uninstall
)

# A scope of its own: run through iex, the script would otherwise leave its preferences, variables and
# functions in the user's session.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    $Repo = 'LouisStani/kindric'
    $Target = 'x86_64-pc-windows-msvc'
    $Programs = @('kindric.exe', 'kindric-accounts.exe', 'kindric-desktop.exe', 'kindric-flows.exe')
    $WebView2 = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'

    $BinDir = if ($env:KINDRIC_INSTALL_DIR) { $env:KINDRIC_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\kindric' }
    $Shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'kindric.lnk'
    # The start at login of the workflows' service, and where the service writes.
    $RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $RunName = 'kindric-flows'
    $FlowsLog = Join-Path $env:APPDATA 'kindric\flows\service.log'

    # throw, not exit: run through iex, exit would close the user's PowerShell window.
    function Fail([string]$Message) {
        throw "kindric install: $Message"
    }

    function Test-SameDir([string]$A, [string]$B) {
        return [Environment]::ExpandEnvironmentVariables($A).TrimEnd('\') -ieq $B.TrimEnd('\')
    }

    # The user PATH as stored: entries such as %USERPROFILE%\bin stay as they are.
    function Get-UserPath {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
        if (-not $key) { return @() }
        try {
            $value = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        } finally {
            $key.Close()
        }
        if (-not $value) { return @() }
        return @($value -split ';' | Where-Object { $_ -ne '' })
    }

    function Set-UserPath([string[]]$Entries) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
        try {
            $key.SetValue('Path', ($Entries -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
        } finally {
            $key.Close()
        }
        # Writing the registry tells no one: setting a variable through .NET tells Explorer that the
        # environment changed, so that programs started from now on see the new PATH.
        [Environment]::SetEnvironmentVariable('KINDRIC_INSTALL_REFRESH', '1', 'User')
        [Environment]::SetEnvironmentVariable('KINDRIC_INSTALL_REFRESH', $null, 'User')
    }

    function Test-OurShortcut {
        if (-not (Test-Path $Shortcut)) { return $false }
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
        if (-not $link.TargetPath) { return $false }
        return Test-SameDir (Split-Path $link.TargetPath) $BinDir
    }

    function Get-RunCommand {
        return (Get-ItemProperty -Path $RunKey -Name $RunName -ErrorAction SilentlyContinue).$RunName
    }

    function Test-OurRun {
        $command = Get-RunCommand
        if (-not $command) { return $false }
        return Test-SameDir (Split-Path $command.Trim('"')) $BinDir
    }

    # kindric-flows.exe from this folder, and the service it started: ending the first ends the second
    # and what it runs, but the files are freed a moment later.
    function Stop-Flows {
        $launchers = @(Get-Process -Name 'kindric-flows' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SameDir (Split-Path $_.Path) $BinDir) })
        if ($launchers.Count -eq 0) { return }
        $kindric = Join-Path $BinDir 'kindric.exe'
        $services = @(Get-CimInstance Win32_Process -Filter "Name = 'kindric.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -ieq $kindric -and $_.CommandLine -match 'flow-service' })
        $launchers | Stop-Process -Force -ErrorAction SilentlyContinue
        $launchers | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        # A service that has already ended makes Wait-Process fail even silenced: nothing to wait for.
        foreach ($service in $services) {
            try { Wait-Process -Id $service.ProcessId -Timeout 10 -ErrorAction Stop } catch { }
        }
    }

    function Start-Flows {
        if ((Get-RunCommand) -and -not (Test-OurRun)) {
            Write-Host "warning: the start at login named $RunName was not made by this script: left as it is, the workflows' service is not started"
            return $false
        }
        $flows = Join-Path $BinDir 'kindric-flows.exe'
        # Back to a version without the service: its start at login would run nothing.
        if (-not (Test-Path $flows)) {
            if (Test-OurRun) { Remove-ItemProperty -Path $RunKey -Name $RunName }
            return $false
        }
        New-Item -Path $RunKey -Force -ErrorAction SilentlyContinue | Out-Null
        Set-ItemProperty -Path $RunKey -Name $RunName -Value ('"' + $flows + '"')
        if ($env:KINDRIC_NO_SERVICE_START) { return $false }
        Start-Process -FilePath $flows -WorkingDirectory $env:USERPROFILE
        return $true
    }

    # A running program cannot be replaced on Windows, but it can be renamed: the old file is moved aside
    # and removed at the next install, once nothing runs it.
    function Remove-OldPrograms {
        if (Test-Path $BinDir) {
            Get-ChildItem $BinDir -Filter '*.old-*' | Remove-Item -Force -ErrorAction SilentlyContinue
        }
    }

    function Install-Programs([string]$From) {
        New-Item -ItemType Directory -Force $BinDir | Out-Null
        # Started again on the new programs once they are in place.
        Stop-Flows
        Remove-OldPrograms
        $moved = @()
        try {
            foreach ($name in $Programs) {
                $file = Join-Path $BinDir $name
                if (Test-Path $file) {
                    $old = "$file.old-" + [Guid]::NewGuid().ToString('N').Substring(0, 8)
                    Move-Item $file $old
                    $moved += , @($file, $old)
                }
            }
            foreach ($name in $Programs) {
                # kindric 1.0 has no workflows' service: its archive comes without this program.
                if ($name -eq 'kindric-flows.exe' -and -not (Test-Path (Join-Path $From $name))) { continue }
                Copy-Item -Force (Join-Path $From $name) (Join-Path $BinDir $name)
            }
        } catch {
            $why = $_.Exception.Message
            foreach ($pair in $moved) {
                Remove-Item -Force $pair[0] -ErrorAction SilentlyContinue
                Move-Item $pair[1] $pair[0] -ErrorAction SilentlyContinue
            }
            Fail "could not replace the programs in ${BinDir}, the old ones are back: $why"
        }
        Remove-OldPrograms
    }

    function Install-Kindric {
        if ($env:KINDRIC_DOWNLOAD_URL) {
            $base = $env:KINDRIC_DOWNLOAD_URL
        } elseif ($Version) {
            $base = "https://github.com/$Repo/releases/download/v$($Version.TrimStart('v'))"
        } else {
            $base = "https://github.com/$Repo/releases/latest/download"
        }
        # Windows PowerShell 5.1 may still offer only TLS 1.0, which GitHub refuses.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

        $archive = "kindric-$Target.zip"
        $work = Join-Path ([IO.Path]::GetTempPath()) ("kindric-" + [Guid]::NewGuid())
        New-Item -ItemType Directory -Force $work | Out-Null
        try {
            Write-Host "Downloading kindric for $Target..."
            try {
                Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $work 'SHA256SUMS')
                Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile (Join-Path $work $archive)
            } catch {
                Fail "could not download from ${base}: $($_.Exception.Message)"
            }
            $line = Get-Content (Join-Path $work 'SHA256SUMS') | Where-Object { $_ -match " \*?$([regex]::Escape($archive))$" } | Select-Object -First 1
            if (-not $line) { Fail "$archive is not listed in the SHA256SUMS of the release" }
            $expected = ($line -split ' ')[0].ToLower()
            $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $work $archive)).Hash.ToLower()
            if ($actual -ne $expected) { Fail "$archive does not match its SHA256SUMS: the download is damaged, try again" }

            Expand-Archive -Path (Join-Path $work $archive) -DestinationPath $work -Force
            Install-Programs (Join-Path $work "kindric-$Target")
        } finally {
            Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
        }

        $userPath = @(Get-UserPath)
        if (-not ($userPath | Where-Object { Test-SameDir $_ $BinDir })) {
            Set-UserPath ($userPath + $BinDir)
        }
        if (-not (($env:Path -split ';') | Where-Object { $_ -and (Test-SameDir $_ $BinDir) })) {
            $env:Path = "$env:Path;$BinDir"
        }

        if ((Test-Path $Shortcut) -and -not (Test-OurShortcut)) {
            Write-Host "warning: $Shortcut was not made by this script: left as it is, kindric gets no Start menu entry"
        } else {
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
            $link.TargetPath = Join-Path $BinDir 'kindric-desktop.exe'
            $link.WorkingDirectory = $env:USERPROFILE
            $link.Description = 'Your Claude Code sessions, every account, one window'
            $link.Save()
        }

        $flowsStarted = Start-Flows

        $installed = & (Join-Path $BinDir 'kindric.exe') --version
        Write-Host "$installed installed in $BinDir."
        Write-Host "Open kindric from the Start menu, or run kindric-desktop in a new terminal."
        if ($flowsStarted) {
            Write-Host "The service that runs your workflows is started, and starts at each login (its log: $FlowsLog)."
        }

        $hasWebView = $false
        foreach ($key in @("HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$WebView2", "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$WebView2", "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$WebView2")) {
            $pv = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
            if ($pv -and $pv -ne '0.0.0.0') { $hasWebView = $true }
        }
        if (-not $hasWebView) {
            Write-Host ""
            Write-Host "The desktop app needs Microsoft Edge WebView2, which was not found."
            Write-Host "Install the Evergreen runtime from https://developer.microsoft.com/microsoft-edge/webview2/"
        }
        if (-not (Get-Command claude -ErrorAction SilentlyContinue)) {
            Write-Host ""
            Write-Host "Claude Code is not installed: kindric shows its sessions, so install it too."
            Write-Host "See https://docs.anthropic.com/en/docs/claude-code"
        }
        foreach ($name in $Programs) {
            $found = Get-Command $name -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($found -and -not (Test-SameDir (Split-Path $found.Source) $BinDir)) {
                Write-Host ""
                Write-Host "warning: $($found.Source) comes before $BinDir in your PATH and will run instead."
                Write-Host "Remove the old one (cargo uninstall $($name -replace '\.exe$', ''), if it came from cargo)."
            }
        }
        Write-Host ""
        Write-Host "Open a new terminal for the PATH to apply. On first launch, kindric lists what is left to set up."
        Write-Host "Run this script again to update. A kindric already running keeps the old programs until it restarts."
    }

    function Uninstall-Kindric {
        $removed = @()
        # The service first, so that nothing runs the programs any more.
        Stop-Flows
        if (Test-OurRun) {
            Remove-ItemProperty -Path $RunKey -Name $RunName
            $removed += 'workflows service'
        }
        foreach ($name in $Programs) {
            $file = Join-Path $BinDir $name
            if (Test-Path $file) {
                try {
                    Remove-Item -Force $file
                } catch {
                    Fail "could not remove ${file}: close kindric and the Claude Code sessions that use it, then run this again"
                }
                $removed += $name
            }
        }
        Remove-OldPrograms
        if (Test-OurShortcut) {
            Remove-Item -Force $Shortcut
            $removed += 'Start menu entry'
        }
        $userPath = @(Get-UserPath)
        if ($userPath | Where-Object { Test-SameDir $_ $BinDir }) {
            Set-UserPath @($userPath | Where-Object { -not (Test-SameDir $_ $BinDir) })
            $removed += 'PATH entry'
        }
        if ((Test-Path $BinDir) -and -not (Get-ChildItem $BinDir -Force)) {
            Remove-Item -Force $BinDir
        }
        if ($removed.Count -eq 0) {
            Write-Host "Nothing installed by this script was found in $BinDir."
        } else {
            Write-Host "Removed: $($removed -join ', ')."
        }
        Write-Host "Your accounts, sessions, messages and settings stay, in kindric's and kindric-accounts' data folders"
        Write-Host "(see the installation guide to remove them too). Claude Code is not touched."
    }

    if ($Uninstall -or $env:KINDRIC_UNINSTALL) { Uninstall-Kindric } else { Install-Kindric }
}
