# Runs one of the tests of the real app on a GitHub computer: "installer", "app" or "real-torrent".
# The folder holds setup/, unzipped/ and seed.exe. "installer" also needs updates/ beside it, and
# "real-torrent" a magnet link in the variable MAGNET.
param([Parameter(Mandatory)] [string] $Build, [Parameter(Mandatory)] [ValidateSet('installer', 'app', 'real-torrent')] [string] $Part)
$ErrorActionPreference = 'Stop'

# Its download can hang, and Chocolatey itself waits 45 minutes for it.
for ($try = 1; $Part -ne 'real-torrent' -and -not (Get-Command ffmpeg -ErrorAction SilentlyContinue); $try++) {
    if ($try -gt 3) { throw 'ffmpeg could not be installed' }
    Write-Output "Installing ffmpeg, attempt $try, $(Get-Date -Format T)"
    $installing = Start-Process choco 'install ffmpeg -y --no-progress --force --limit-output' -NoNewWindow -PassThru
    if (-not $installing.WaitForExit(180000)) { taskkill /F /T /PID $installing.Id }
}
Write-Output "Starting the test, $(Get-Date -Format T)"
# Run as an administrator, as here, the web view ignores the variable the tests set.
foreach ($root in 'HKLM:', 'HKCU:') {
    $key = "$root\Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    New-Item -Force $key | Out-Null
    Set-ItemProperty $key -Name streamingapp.exe -Value '--remote-debugging-port=9222'
}
$setup = (Get-Item $Build/setup/*-setup.exe).FullName

if ($Part -eq 'installer') {
    node scripts/smoke-installer.mjs $setup $Build/unzipped/streamingapp.exe screenshots updates
    exit $LASTEXITCODE
}

if ($Part -eq 'real-torrent') {
    node scripts/real-torrent.mjs $Build/unzipped/streamingapp.exe screenshots
    exit $LASTEXITCODE
}

# Built here, because it is no part of the app, which then needs no new build when it changes.
rustup toolchain install 1.97 --profile minimal
rustup default 1.97
./scripts/make-compare.ps1

$config = Get-Content apps/desktop/src-tauri/tauri.conf.json | ConvertFrom-Json
$installing = Start-Process $setup /S -PassThru
if (-not $installing.WaitForExit(120000)) { throw 'The installer did not end' }
if ($installing.ExitCode) { throw 'It could not be installed' }
node scripts/smoke-app.mjs "$env:LOCALAPPDATA\$($config.productName)\streamingapp.exe" screenshots $Build/seed.exe start-compare/start-compare.exe
exit $LASTEXITCODE
