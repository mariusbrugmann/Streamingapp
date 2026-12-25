# Writes notices.json, which the installer puts next to the app.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$version = '0.9.3'
$hash = '9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02'
$name = "cargo-about-$version-x86_64-pc-windows-msvc"
$folder = (New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'about')).FullName
$file = Join-Path $folder 'about.tar.gz'
Invoke-WebRequest "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$name.tar.gz" -OutFile $file
if ((Get-FileHash $file).Hash -ne $hash) { throw 'This is not the cargo-about that was checked' }
# The one of Windows. Git's reads the drive letter as the name of a computer.
& "$env:SystemRoot\System32\tar.exe" -xf $file -C $folder
$env:PATH = "$folder\$name;$env:PATH"
node (Join-Path $PSScriptRoot 'notices.mjs') (Join-Path $PSScriptRoot '..\notices.json')
