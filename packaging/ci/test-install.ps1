# Runs packaging/install.ps1 against an archive served on localhost: a damaged download, an install,
# an update, the uninstall, and the workflows' service it starts at login, really started here.
#
# usage: packaging/ci/test-install.ps1 <dir with kindric-x86_64-pc-windows-msvc.zip and SHA256SUMS>
param([Parameter(Mandatory)][string]$Dist)

$ErrorActionPreference = 'Stop'
$Dist = (Resolve-Path $Dist).Path
$Installer = Join-Path $PSScriptRoot '..\install.ps1'
$Port = 8765
$script:Failures = 0

function Check([bool]$Ok, [string]$What) {
    if ($Ok) { Write-Host "ok   $What" } else { Write-Host "FAIL $What"; $script:Failures++ }
}

function Get-RawUserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    try { return $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Close() }
}

function Set-RawUserPath($Value) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        if ($null -eq $Value) { $key.DeleteValue('Path', $false) } else { $key.SetValue('Path', $Value, [Microsoft.Win32.RegistryValueKind]::ExpandString) }
    } finally { $key.Close() }
}

$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

function Get-RunValue {
    return (Get-ItemProperty -Path $RunKey -Name 'kindric-flows' -ErrorAction SilentlyContinue).'kindric-flows'
}

# kindric-flows.exe of the test folder, and the kindric flow-service it runs. Always an array: a
# function unrolls the one it returns, and Windows PowerShell 5.1 gives a CIM object no Count.
function Get-Flows {
    return ,@(Get-Process -Name 'kindric-flows' -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq (Join-Path $bin 'kindric-flows.exe') })
}

function Get-FlowService {
    return ,@(Get-CimInstance Win32_Process -Filter "Name = 'kindric.exe'" | Where-Object { $_.ExecutablePath -ieq (Join-Path $bin 'kindric.exe') -and $_.CommandLine -match 'flow-service' })
}

# What runs of the service, and the end of its log, when a check of it fails.
function Show-Flows {
    Get-CimInstance Win32_Process -Filter "Name = 'kindric-flows.exe' OR Name = 'kindric.exe'" | ForEach-Object { Write-Host "  $($_.ProcessId) parent $($_.ParentProcessId): $($_.CommandLine)" }
    $log = Join-Path $env:APPDATA 'kindric\flows\service.log'
    if (Test-Path $log) { Get-Content $log -Tail 15 | ForEach-Object { Write-Host "  log: $_" } }
}

# What a process started a moment ago shows, within 15 seconds.
function Wait-Until([scriptblock]$Condition) {
    foreach ($try in 1..75) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

$runnerPath = Get-RawUserPath
$server = Start-Process python -ArgumentList '-m', 'http.server', $Port, '--bind', '127.0.0.1', '--directory', $Dist -PassThru -WindowStyle Hidden
try {
    $ready = $false
    foreach ($try in 1..50) {
        try { Invoke-WebRequest -UseBasicParsing "http://127.0.0.1:$Port/SHA256SUMS" | Out-Null; $ready = $true; break } catch { Start-Sleep -Milliseconds 100 }
    }
    if (-not $ready) { throw "the test server did not start" }

    $bin = Join-Path ([IO.Path]::GetTempPath()) ("kindric-bin-" + [Guid]::NewGuid())
    $env:KINDRIC_INSTALL_DIR = $bin
    $env:KINDRIC_DOWNLOAD_URL = "http://127.0.0.1:$Port"
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'kindric.lnk'

    # A damaged download is refused, and nothing is installed.
    $sums = Join-Path $Dist 'SHA256SUMS'
    $good = Get-Content $sums
    $good | ForEach-Object { ('0' * 64) + $_.Substring(64) } | Set-Content $sums
    $failed = $false
    try { & $Installer } catch { $failed = $true; $message = "$_" }
    $good | Set-Content $sums
    Check $failed 'a damaged download fails'
    Check ($message -match 'does not match its SHA256SUMS') 'and says why'
    Check (-not (Test-Path (Join-Path $bin 'kindric.exe'))) 'and installs nothing'

    # A user PATH of a single entry, written with a variable, as a fresh Windows has it.
    $one = '%USERPROFILE%\kindric-test-one'
    Set-RawUserPath $one
    & $Installer
    Check ((Get-RawUserPath) -eq "$one;$bin") 'a PATH of one entry gets the folder after it, its variable kept'
    foreach ($name in 'kindric.exe', 'kindric-accounts.exe', 'kindric-desktop.exe', 'kindric-flows.exe') {
        Check (Test-Path (Join-Path $bin $name)) "$name is installed"
    }
    Check ((& (Join-Path $bin 'kindric.exe') --version) -match '^kindric ') 'kindric runs'
    Check ((& (Join-Path $bin 'kindric-accounts.exe') --version) -match '^kindric-accounts ') 'kindric-accounts runs'
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User') -split ';'
    Check ($userPath -contains $bin) 'its folder is on the user PATH'
    Check (Test-Path $shortcut) 'the Start menu entry is made'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    Check ($link.TargetPath -eq (Join-Path $bin 'kindric-desktop.exe')) 'it starts kindric-desktop'
    Check ((Get-RunValue) -eq ('"' + (Join-Path $bin 'kindric-flows.exe') + '"')) 'the workflows service starts at login'
    Check (Wait-Until { (Get-Flows).Count -eq 1 -and (Get-FlowService).Count -eq 1 }) 'it is started: kindric-flows runs kindric flow-service'
    if ($script:Failures) { Show-Flows }
    $log = Join-Path $env:APPDATA 'kindric\flows\service.log'
    Check (Test-Path $log) 'the service writes into its log'
    Check ((Get-FlowService)[0].ParentProcessId -eq (Get-Flows)[0].Id) 'kindric flow-service is the child of kindric-flows'
    $firstService = (Get-FlowService)[0].ProcessId

    # Run as the README runs it, through iex: it updates, and leaves the session as it was.
    $left = & {
        $ErrorActionPreference = 'Continue'
        Invoke-Expression (Get-Content -Raw $Installer)
        $ErrorActionPreference
        [bool](Get-Command Install-Kindric -ErrorAction SilentlyContinue)
    }
    Check ($left[-2] -eq 'Continue') 'through iex, it leaves the preferences of the session alone'
    Check (-not $left[-1]) 'and defines no function in it'
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User') -split ';'
    Check (@($userPath | Where-Object { $_ -eq $bin }).Count -eq 1) 'a second run updates without adding the folder twice'
    Check (Wait-Until { (Get-Flows).Count -eq 1 -and (Get-FlowService).Count -eq 1 -and (Get-FlowService)[0].ProcessId -ne $firstService }) 'the update starts the service again, once'
    if ($script:Failures) { Show-Flows }

    & $Installer -Uninstall
    Check (-not (Test-Path (Join-Path $bin 'kindric.exe'))) 'uninstall removes the programs'
    Check (-not (Get-ChildItem $bin -Filter '*.old-*' -ErrorAction SilentlyContinue)) 'and the old ones moved aside'
    Check (-not (Test-Path $shortcut)) 'and the Start menu entry'
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User') -split ';'
    Check (-not ($userPath -contains $bin)) 'and the PATH entry'
    Check ($null -eq (Get-RunValue)) 'and the start at login'
    Check (Wait-Until { (Get-Flows).Count -eq 0 -and (Get-FlowService).Count -eq 0 }) 'the service is stopped, with what kindric-flows ran'

    # A start at login of the same name, not made by the installer, is left as it is.
    $foreign = '"C:\elsewhere\kindric-flows.exe"'
    Set-ItemProperty -Path $RunKey -Name 'kindric-flows' -Value $foreign
    $output = & $Installer 6>&1 | Out-String
    Check ((Get-RunValue) -eq $foreign) 'a start at login not made by the installer is kept'
    Check ($output -match 'was not made by this script') 'and the installer says so'
    Check ((Get-Flows).Count -eq 0) 'and the service is not started'
    & $Installer -Uninstall
    Check ((Get-RunValue) -eq $foreign) 'uninstall leaves it too'
    Remove-ItemProperty -Path $RunKey -Name 'kindric-flows'

    # An archive of kindric 1.0, without kindric-flows.exe, installed over the one of today.
    $target = 'kindric-x86_64-pc-windows-msvc'
    $older = Join-Path $Dist 'older'
    New-Item -ItemType Directory -Force $older | Out-Null
    Expand-Archive -Path (Join-Path $Dist "$target.zip") -DestinationPath $older -Force
    Remove-Item (Join-Path $older "$target\kindric-flows.exe")
    Compress-Archive -Path (Join-Path $older $target) -DestinationPath (Join-Path $older "$target.zip") -Force
    $hash = (Get-FileHash -Algorithm SHA256 (Join-Path $older "$target.zip")).Hash.ToLower()
    Set-Content (Join-Path $older 'SHA256SUMS') "$hash  $target.zip"
    & $Installer
    Check ($null -ne (Get-RunValue)) 'the version of today starts the service at login'
    $env:KINDRIC_DOWNLOAD_URL = "http://127.0.0.1:$Port/older"
    & $Installer
    Check (Test-Path (Join-Path $bin 'kindric.exe')) 'an archive without kindric-flows.exe is installed'
    Check (-not (Test-Path (Join-Path $bin 'kindric-flows.exe'))) 'the kindric-flows.exe of before is gone'
    Check ($null -eq (Get-RunValue)) 'and its start at login too'
    Check (Wait-Until { (Get-Flows).Count -eq 0 -and (Get-FlowService).Count -eq 0 }) 'and its service is stopped'
    & $Installer -Uninstall
} finally {
    Get-Flows | Stop-Process -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path $RunKey -Name 'kindric-flows' -ErrorAction SilentlyContinue
    Set-RawUserPath $runnerPath
    Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force (Join-Path $Dist 'older') -ErrorAction SilentlyContinue
}

if ($script:Failures -gt 0) {
    Write-Host "$($script:Failures) check(s) failed"
    exit 1
}
Write-Host 'all checks passed'
