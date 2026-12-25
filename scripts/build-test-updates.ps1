# Builds two installers that trust a key made here and ask 127.0.0.1 for updates, for
# smoke-installer.mjs. Nothing of this goes to anyone. They replace the real one in target/.
param([Parameter(Mandatory)] [string] $Out)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Resolve-Path (Join-Path $PSScriptRoot '..')
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$env:LIB = "$root\vendor\mpv;$env:LIB"
$keys = (New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'keys')).FullName
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = 'test'
foreach ($name in 'test', 'other') {
    npx tauri signer generate --ci -p test -w "$keys\$name.key" | Out-Null
}

$config = @{
    bundle  = @{ createUpdaterArtifacts = $true }
    plugins = @{ updater = @{
            pubkey                             = (Get-Content -Raw "$keys\test.key.pub").Trim()
            endpoints                          = @('http://127.0.0.1:7124/latest.json')
            dangerousInsecureTransportProtocol = $true
        }
    }
}
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -Raw "$keys\test.key"
Push-Location "$root\apps\desktop\src-tauri"
foreach ($build in @('0.1.0', 'old'), @('0.1.1', 'new')) {
    $config.version = $build[0]
    $file = Join-Path $env:RUNNER_TEMP "$($build[1]).json"
    $config | ConvertTo-Json -Depth 5 | Set-Content $file
    npx tauri build --config tauri.installer.json --config $file
    $made = Get-Item "$root\target\release\bundle\nsis\*_$($build[0])_x64-setup.exe"
    Copy-Item $made (Join-Path $Out "$($build[1]).exe")
    Copy-Item "$made.sig" (Join-Path $Out "$($build[1]).exe.sig")
}
Pop-Location
Remove-Item env:TAURI_SIGNING_PRIVATE_KEY

Copy-Item (Join-Path $Out 'new.exe') "$keys\new.exe"
npx tauri signer sign -f "$keys\other.key" -p test --app-version 0.1.1 "$keys\new.exe" | Out-Null
Copy-Item "$keys\new.exe.sig" (Join-Path $Out 'other.sig')
