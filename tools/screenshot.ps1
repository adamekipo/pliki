# Zrzut okna aplikacji bez ruszania myszy i klawiatury.
# Historia i ulubione trafiaja do katalogu tymczasowego, nie do danych uzytkownika.
param(
    [Parameter(Mandatory)][string]$Output,
    [string]$Folder = '',
    [string]$Exe = '',
    [int[]]$Click = @(),       # identyfikatory przyciskow do wcisniecia
    [int[]]$Keys = @(),        # kody klawiszy dla listy, np. 40,113 (strzalka, F2)
    [int]$Hover = 0,           # identyfikator przycisku pod kursorem
    [int]$Width = 0,
    [int]$Height = 0,
    [switch]$Recent
)
$ErrorActionPreference = 'Stop'
if (-not $Exe) { $Exe = Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\explorer-rust.exe' }
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Shot {
  public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
}
'@
[void][Shot]::SetProcessDPIAware()
$data = Join-Path ([IO.Path]::GetTempPath()) ('pliki-zrzut-' + [guid]::NewGuid())
[void](New-Item -ItemType Directory $data)
$info = New-Object Diagnostics.ProcessStartInfo $Exe
$info.UseShellExecute = $false
if ($Folder) { $info.Arguments = '"' + $Folder + '"' }
$info.EnvironmentVariables['LOCALAPPDATA'] = $data
$app = [Diagnostics.Process]::Start($info)
try {
    [void]$app.WaitForInputIdle(5000)
    $end = (Get-Date).AddSeconds(8)
    do { Start-Sleep -Milliseconds 100; $app.Refresh() } until ($app.MainWindowHandle -ne 0 -or $app.HasExited -or (Get-Date) -gt $end)
    $h = $app.MainWindowHandle
    if ($h -eq 0) { throw 'Okno sie nie pojawilo.' }
    if ($Width) { [void][Shot]::SetWindowPos($h, 0, 0, 0, $Width, $Height, 0x16) }
    Start-Sleep -Milliseconds 1500
    foreach ($id in $Click) {
        [void][Shot]::PostMessage([Shot]::GetDlgItem($h, $id), 0xF5, 0, 0)
        Start-Sleep -Milliseconds 700
    }
    if ($Recent) {
        # Druga pozycja glowna drzewa to Ostatnie. WM_APP+3 otwiera zaznaczenie.
        $tree = [Shot]::GetDlgItem($h, 111)
        $first = [Shot]::SendMessage($tree, 0x110A, 0, 0)
        $item = [Shot]::SendMessage($tree, 0x110A, 1, $first)
        [void][Shot]::SendMessage($tree, 0x110B, 9, $item)
        [void][Shot]::PostMessage($h, 0x8003, 0, 0)
        Start-Sleep -Milliseconds 1200
    }
    foreach ($key in $Keys) {
        [void][Shot]::PostMessage([Shot]::GetDlgItem($h, 112), 0x100, $key, 0)
        Start-Sleep -Milliseconds 200
    }
    if ($Hover) {
        [void][Shot]::PostMessage([Shot]::GetDlgItem($h, $Hover), 0x200, 0, 0x50005)
        Start-Sleep -Milliseconds 25
    }
    $r = New-Object Shot+R
    [void][Shot]::GetWindowRect($h, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ($r.Rr - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    [void][Shot]::PrintWindow($h, $dc, 2)
    $g.ReleaseHdc($dc)
    $bmp.Save($Output)
    $g.Dispose(); $bmp.Dispose()
    [void][Shot]::PostMessage($h, 0x10, 0, 0)
    if (-not $app.WaitForExit(4000)) { throw 'Aplikacja nie zamknela sie po WM_CLOSE.' }
    "$Output, kod wyjscia $($app.ExitCode)"
} finally {
    if (-not $app.HasExited) { $app.Kill() }
    Remove-Item -LiteralPath $data -Recurse -Force
}
