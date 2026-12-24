# Saves what the screen shows, prints a small copy, and returns some of its colours.
param([Parameter(Mandatory)][string]$Path)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
$graphics = [System.Drawing.Graphics]::FromImage($image)
$graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$image.Save($Path)
$small = New-Object System.Drawing.Bitmap $image, 640, ([int](640 * $bounds.Height / $bounds.Width))
$stream = New-Object System.IO.MemoryStream
$small.Save($stream, [System.Drawing.Imaging.ImageFormat]::Jpeg)
$name = [System.IO.Path]::GetFileNameWithoutExtension($Path)
Write-Output "SCREEN $name $([Convert]::ToBase64String($stream.ToArray()))"
# A grid of 20 by 20 points, row by row.
$colours = foreach ($y in 0..19) {
    foreach ($x in 0..19) {
        $c = $image.GetPixel([int](($x + 0.5) * $bounds.Width / 20), [int](($y + 0.5) * $bounds.Height / 20))
        '{0:x2}{1:x2}{2:x2}' -f $c.R, $c.G, $c.B
    }
}
Write-Output "COLOURS $($colours -join ' ')"
