# Switches apps to light or dark, and tells every window, as the settings of Windows do.
param([Parameter(Mandatory)][ValidateSet('light', 'dark')][string]$Mode)
$ErrorActionPreference = 'Stop'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
if (-not (Test-Path $key)) { New-Item $key -Force | Out-Null }
Set-ItemProperty $key AppsUseLightTheme ([int]($Mode -eq 'light')) -Type DWord
Add-Type -Namespace Native -Name Messages -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wide, string text,
    uint flags, uint timeout, out IntPtr result);
'@
$result = [IntPtr]::Zero
# To all windows (0xffff): WM_SETTINGCHANGE (0x1A), giving up on those that hang (2).
[Native.Messages]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 2000, [ref]$result) | Out-Null
