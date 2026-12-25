# Runs one of the two tests of the real app on a GitHub computer: "installer" or "app". The folder
# holds setup/, unzipped/, start-compare/ and seed.exe. "installer" also needs updates/ beside it.
param([Parameter(Mandatory)] [string] $Build, [Parameter(Mandatory)] [ValidateSet('installer', 'app')] [string] $Part)
$ErrorActionPreference = 'Stop'

if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    choco install ffmpeg -y --no-progress | Out-Null
}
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

$config = Get-Content apps/desktop/src-tauri/tauri.conf.json | ConvertFrom-Json
$installing = Start-Process $setup /S -PassThru
if (-not $installing.WaitForExit(120000)) { throw 'The installer did not end' }
if ($installing.ExitCode) { throw 'It could not be installed' }
node scripts/smoke-app.mjs "$env:LOCALAPPDATA\$($config.productName)\streamingapp.exe" screenshots $Build/seed.exe $Build/start-compare/start-compare.exe
exit $LASTEXITCODE
