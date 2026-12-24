# Opens a clip in the built proof app, takes screenshots, and checks that it closes promptly.
param([Parameter(Mandatory)][string]$App, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null

function Save-Screen([string]$name) {
    $bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $image.Save((Join-Path $Out "$name.png"))
    $graphics.Dispose(); $image.Dispose()
}

$media = Join-Path $env:RUNNER_TEMP 'media'
New-Item -ItemType Directory -Force $media | Out-Null
ffmpeg -loglevel error -y -f lavfi -i 'testsrc2=duration=40:size=1280x720:rate=30' `
    -f lavfi -i 'sine=duration=40' "$media\clip.mkv"
if ($LASTEXITCODE) { throw 'ffmpeg failed' }
$server = Start-Process python -ArgumentList '-m', 'http.server', '8123', '--bind', '127.0.0.1', '--directory', $media -PassThru
$process = $null
try {
    Start-Sleep 2
    $process = Start-Process $App -ArgumentList 'http://127.0.0.1:8123/clip.mkv' -PassThru
    Start-Sleep 12
    Save-Screen 'playing'
    if ($process.HasExited) { throw "The app exited with code $($process.ExitCode)" }
    $process.Refresh()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    if (-not $process.CloseMainWindow()) { throw 'The app has no window' }
    if (-not $process.WaitForExit(5000)) { throw 'The app did not close' }
    Write-Host "Closed in $($timer.ElapsedMilliseconds) ms"
    if ($timer.ElapsedMilliseconds -gt 2000) { throw 'Closing took over 2 seconds' }
} finally {
    if ($process -and -not $process.HasExited) { $process.Kill() }
    $server.Kill()
}
