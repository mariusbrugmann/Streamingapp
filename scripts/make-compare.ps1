# Puts the comparison program and its clip into start-compare/.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

cargo build --release -p start-compare
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    choco install ffmpeg -y --no-progress | Out-Null
}
$folder = (New-Item -ItemType Directory -Force start-compare).FullName
Copy-Item target/release/start-compare.exe $folder
# One plain colour, filled up to the 8 Mbps of a usual film. The sound is silence.
ffmpeg -loglevel error -y -f lavfi -i 'color=c=0xff00ff:size=1920x1080:rate=24:duration=40' `
    -f lavfi -i 'anullsrc=duration=40' -c:v libx264 -preset veryfast -pix_fmt yuv420p -g 48 `
    -b:v 8M -minrate 8M -maxrate 8M -bufsize 8M -x264-params nal-hrd=cbr:force-cfr=1 `
    -c:a aac -shortest -movflags +faststart "$folder/clip.mp4"
Get-ChildItem $folder | Format-Table Name, Length
