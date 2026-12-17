# Opens kindric-desktop on the screen of this Windows machine, as nobody did by hand: waits for its
# page to be ready (written in trace.log), then takes a screenshot, whether it came or not.
#
# usage: packaging/ci/open-app.ps1 <dir with the programs> <dir for the screenshot and the app's output>
param([string]$Bin, [string]$Out)
$ErrorActionPreference = 'Stop'

$Bin = (Resolve-Path $Bin).Path
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
# The data folder of kindric on Windows: the roaming AppData, as `dirs::data_dir` gives it.
$trace = Join-Path $env:APPDATA 'kindric\trace.log'
Remove-Item $trace -ErrorAction SilentlyContinue

Write-Host 'processes with a window before the app:'
Get-Process | Where-Object { $_.MainWindowHandle -ne 0 } | Sort-Object ProcessName | ForEach-Object { Write-Host "  $($_.ProcessName): $($_.MainWindowTitle)" }

$env:KINDRIC_TRACE = '1'
$env:PATH = "$Bin;$env:PATH"

# Opens the app and waits for its page, 3 minutes at most: some runners take more than one to open
# their first WebView2. `$name` names what it prints.
function Open-App([string]$name) {
    Remove-Item $trace -ErrorAction SilentlyContinue
    $script:app = Start-Process -FilePath (Join-Path $Bin 'kindric-desktop.exe') -PassThru `
        -RedirectStandardOutput (Join-Path $Out "$name.out") -RedirectStandardError (Join-Path $Out "$name.err")
    for ($i = 0; $i -lt 360; $i++) {
        if ((Test-Path $trace) -and (Select-String -Path $trace -Pattern 'page ready' -Quiet)) { return $true }
        if ($script:app.HasExited) { return $false }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

$ready = Open-App 'app'
# The page draws a moment after it says it is ready. Meanwhile, the processes with a window: a
# program kindric starts must not open a console of its own.
$windows = @{}
for ($i = 0; $i -lt 20; $i++) {
    Get-Process | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { $windows[$_.ProcessName] = $_.MainWindowTitle }
    Start-Sleep -Milliseconds 300
}
Write-Host 'processes with a window while the app ran:'
$windows.GetEnumerator() | Sort-Object Key | ForEach-Object { Write-Host "  $($_.Key): $($_.Value)" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$bitmap.Save((Join-Path $Out 'windows.png'), [System.Drawing.Imaging.ImageFormat]::Png)
$graphics.Dispose()
$bitmap.Dispose()
if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }

Copy-Item $trace (Join-Path $Out 'trace.log') -ErrorAction SilentlyContinue

if ($ready) {
    Write-Host 'the page is ready:'
    Select-String -Path $trace -Pattern 'launcher version|open window|page ready' | ForEach-Object { Write-Host $_.Line }
    # A runner opens its first WebView2 slowly: the second opening is what a user waits for.
    if (Open-App 'again') {
        Write-Host 'opened again:'
        Select-String -Path $trace -Pattern 'launcher version|open window|page ready' | ForEach-Object { Write-Host $_.Line }
        Copy-Item $trace (Join-Path $Out 'again.log') -ErrorAction SilentlyContinue
    }
    if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
} else {
    Get-Content (Join-Path $Out 'app.err') -ErrorAction SilentlyContinue | Write-Host
    Write-Host 'trace.log:'
    Get-Content $trace -TotalCount 60 -ErrorAction SilentlyContinue | Write-Host
    throw "no `"page ready`" in $trace after 180 s"
}
