# Builds two installers that trust a key made here and ask 127.0.0.1 for updates, for
# smoke-installer.mjs. Nothing of this goes to anyone. They replace the real one in target/.
param([Parameter(Mandatory)] [string] $Out)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Resolve-Path (Join-Path $PSScriptRoot '..')
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$env:LIB = "$root\vendor\mpv;$env:LIB"
$keys = (New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'keys')).FullName
foreach ($name in 'test', 'other') {
    npx tauri signer generate --ci -p test -w "$keys\$name.key" | Out-Null
}

$config = @{
    plugins = @{ updater = @{
            pubkey                             = (Get-Content -Raw "$keys\test.key.pub").Trim()
            endpoints                          = @('http://127.0.0.1:7124/latest.json')
            dangerousInsecureTransportProtocol = $true
        }
    }
}
Push-Location "$root\apps\desktop\src-tauri"
foreach ($build in @('0.1.0', 'old'), @('0.1.1', 'new')) {
    $config.version = $build[0]
    $file = Join-Path $env:RUNNER_TEMP "$($build[1]).json"
    $config | ConvertTo-Json -Depth 5 | Set-Content $file
    npx tauri build --config tauri.installer.json --config $file
    Copy-Item "$root\target\release\bundle\nsis\*_$($build[0])_x64-setup.exe" "$Out\$($build[1]).exe"
}
Pop-Location

# As sign-release.sh does it.
foreach ($name in 'other', 'test') {
    npx tauri signer sign -f "$keys\$name.key" -p test --app-version 0.1.1 "$Out\new.exe" | Out-Null
    Move-Item "$Out\new.exe.sig" "$Out\$name.sig"
}
