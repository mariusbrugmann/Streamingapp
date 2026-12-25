# Runs both tests of the real app on a GitHub computer, with an installer, what is in unzipped/ and
# updates/, the seeder and start-compare/. The second one runs even when the first fails.
param([Parameter(Mandatory)] [string] $Setup)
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

node scripts/smoke-installer.mjs $Setup unzipped/streamingapp.exe screenshots updates
$failed = $LASTEXITCODE

$config = Get-Content apps/desktop/src-tauri/tauri.conf.json | ConvertFrom-Json
Get-Process streamingapp -ErrorAction SilentlyContinue | Stop-Process -Force
foreach ($folder in $env:APPDATA, $env:LOCALAPPDATA) {
    Remove-Item -Recurse -Force "$folder\$($config.identifier)" -ErrorAction SilentlyContinue
}
if ((Start-Process $Setup /S -Wait -PassThru).ExitCode) { throw 'It could not be installed' }
node scripts/smoke-app.mjs "$env:LOCALAPPDATA\$($config.productName)\streamingapp.exe" screenshots target/release/examples/seed.exe start-compare/start-compare.exe
if ($failed -or $LASTEXITCODE) { exit 1 }
