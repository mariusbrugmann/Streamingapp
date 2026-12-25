# Presses the real mouse button at each "x y" it reads, for tests of what only the screen shows.
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Native -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
'@
[Native.Mouse]::SetProcessDPIAware() | Out-Null
[Console]::Out.WriteLine('ready')
while ($line = [Console]::In.ReadLine()) {
    $x, $y = $line.Split(' ')
    [Native.Mouse]::SetCursorPos([int]$x, [int]$y) | Out-Null
    Start-Sleep -Milliseconds 30
    [Native.Mouse]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 30
    [Native.Mouse]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    [Console]::Out.WriteLine([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())
}
