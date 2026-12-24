# Downloads libmpv for Windows into vendor/mpv and creates the import library Rust links to.
# Without -Url it takes the newest build and prints the values to pin.
param([string]$Url, [string]$Sha256)
$ErrorActionPreference = 'Stop'

$target = Join-Path $PSScriptRoot '..\vendor\mpv'
New-Item -ItemType Directory -Force $target | Out-Null
$target = (Resolve-Path $target).Path

if (-not $Url) {
    $release = gh api repos/zhongfly/mpv-winbuild/releases/latest | ConvertFrom-Json
    $asset = $release.assets |
        Where-Object { $_.name -match '^mpv-dev-x86_64-\d' } | Select-Object -First 1
    if (-not $asset) { throw "No x86_64 mpv-dev archive in $($release.tag_name)" }
    $Url = $asset.browser_download_url
}

$archive = Join-Path $target 'mpv-dev.7z'
Invoke-WebRequest $Url -OutFile $archive
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
Write-Host "mpv build: $Url"
Write-Host "sha256:    $actual"
if ($Sha256 -and $actual -ne $Sha256.ToLower()) { throw "Expected SHA-256 $Sha256" }
Set-Content (Join-Path $target 'mpv-build.txt') "$Url`nsha256 $actual"

7z x $archive "-o$target" -y | Out-Null
if ($LASTEXITCODE) { throw 'Could not extract the archive' }
$dll = Join-Path $target 'libmpv-2.dll'
if (-not (Test-Path $dll)) { throw 'The archive has no libmpv-2.dll' }

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$tools = & $vswhere -latest -products * -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' |
    Select-Object -Last 1
if (-not $tools) { throw 'Visual C++ build tools are required' }
$bin = Split-Path $tools
$names = & "$bin\dumpbin.exe" /nologo /exports $dll |
    ForEach-Object { if ($_ -match '^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]{8}\s+(mpv_\w+)') { $Matches[1] } }
if (-not $names) { throw 'No mpv functions found in the DLL' }
$def = Join-Path $target 'mpv.def'
Set-Content $def (@('LIBRARY libmpv-2.dll', 'EXPORTS') + $names)
& "$bin\lib.exe" /nologo "/def:$def" "/out:$(Join-Path $target 'mpv.lib')" /machine:x64
if ($LASTEXITCODE) { throw 'Could not create mpv.lib' }
