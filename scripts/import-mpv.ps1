# Creates the import library Rust links to, from the libmpv-2.dll in vendor/mpv.
# That file is the artifact "libmpv-..." of the workflow "mpv", or made by third-party/mpv/build.sh.
$ErrorActionPreference = 'Stop'

$target = Join-Path $PSScriptRoot '..\vendor\mpv'
$dll = Join-Path $target 'libmpv-2.dll'
if (-not (Test-Path $dll)) { throw "Put libmpv-2.dll into $target first" }
Get-Content (Join-Path $target 'build-details.md') -ErrorAction SilentlyContinue | Write-Host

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
