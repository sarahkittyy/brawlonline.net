# Windows and real input for the parity checks a page script cannot do (keys the browser takes,
# the right-click menu, where a window is). One command per line on stdin, one JSON line out each:
#   windows <pid>            top-level windows of the process and its children (visible ones)
#   place <pid> <x> <y>      move the process's main window (its size is kept)
#   focus <pid>              bring its main window to the front
#   keys <pid> <combo>       press a key combination in it, e.g. ctrl+shift+r, f5, alt, ctrl+=
#   click <pid> <x> <y> [right]   click at a point of its client area
#   wheel <pid> <x> <y> <notches> [ctrl]
#   drag <pid> <x> <y> <pid2> <x2> <y2>   press at a point of the first's window, move to the second's, let go
#   closedialogs <pid>      close the system dialogs (file pickers) the process has open
#   quit
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, int data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  public static List<IntPtr> All() { var l = new List<IntPtr>(); EnumWindows((h, p) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Text(IntPtr h) { var s = new StringBuilder(256); GetWindowText(h, s, 256); return s.ToString(); }
  public static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
}
'@
$vk = @{ ctrl=0x11; shift=0x10; alt=0x12; f1=0x70; f3=0x72; f5=0x74; f6=0x75; f7=0x76; f10=0x79; f11=0x7A; f12=0x7B; esc=0x1B; left=0x25; up=0x26; right=0x27; down=0x28; '='=0xBB; '-'=0xBD; '0'=0x30; tab=0x09; enter=0x0D; back=0x08; home=0x24; apps=0x5D; browserback=0xA6; browserforward=0xA7 }
function Tree([int]$root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add($root)
  do { $n = $ids.Count; foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId)) { [void]$ids.Add([int]$p.ProcessId) } } } while ($ids.Count -ne $n)
  $ids
}
function Wins([int]$root) {
  $ids = Tree $root
  foreach ($h in [W]::All()) {
    $wp = 0; [void][W]::GetWindowThreadProcessId($h, [ref]$wp)
    if ($ids.Contains([int]$wp) -and [W]::IsWindowVisible($h)) {
      $r = New-Object W+RECT; [void][W]::GetWindowRect($h, [ref]$r)
      $c = New-Object W+RECT; [void][W]::GetClientRect($h, [ref]$c)
      [pscustomobject]@{ hwnd=[int64]$h; pid=[int]$wp; class=[W]::Class($h); title=[W]::Text($h); rect=@($r.L, $r.T, ($r.R-$r.L), ($r.B-$r.T)); client=@($c.R, $c.B)
        minimized=[W]::IsIconic($h); maximized=[W]::IsZoomed($h); menu=([W]::GetMenu($h) -ne [IntPtr]::Zero); owner=[int64][W]::GetWindow($h, 4); style=('{0:X8}' -f [W]::GetWindowLong($h, -16)); exstyle=('{0:X8}' -f [W]::GetWindowLong($h, -20)); dpi=[W]::GetDpiForWindow($h) }
    }
  }
}
function Main([int]$root) { Wins $root | Where-Object { $_.owner -eq 0 -and $_.title -ne '' -and $_.class -notmatch 'IME|MSCTFIME|Default IME' } | Sort-Object { -($_.rect[2] * $_.rect[3]) } | Select-Object -First 1 }
function Focus([int]$root) {
  $m = Main $root; if (-not $m) { return $false }
  $h = [IntPtr]$m.hwnd
  for ($i = 0; $i -lt 5 -and [W]::GetForegroundWindow() -ne $h; $i++) {
    # Windows lets a process take the foreground after it has sent input: a tap of Alt.
    [W]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [W]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
    [void][W]::SetForegroundWindow($h); Start-Sleep -Milliseconds 120
  }
  [W]::GetForegroundWindow() -eq $h
}
while ($true) {
  $line = [Console]::In.ReadLine(); if ($null -eq $line) { break }
  $a = $line.Trim() -split '\s+'; $out = $null
  switch ($a[0]) {
    'quit' { exit 0 }
    'windows' { $out = @(Wins ([int]$a[1])) }
    'place' { $m = Main ([int]$a[1]); if ($m) { [void][W]::SetWindowPos([IntPtr]$m.hwnd, [IntPtr]::Zero, [int]$a[2], [int]$a[3], 0, 0, 0x0015) }; $out = Main ([int]$a[1]) }
    'focus' { $out = Focus ([int]$a[1]) }
    'drag' {
      $ok = Focus ([int]$a[1]); $from = Main ([int]$a[1]); $to = Main ([int]$a[4])
      $p = New-Object W+POINT; $p.X = [int]$a[2]; $p.Y = [int]$a[3]; [void][W]::ClientToScreen([IntPtr]$from.hwnd, [ref]$p)
      $q = New-Object W+POINT; $q.X = [int]$a[5]; $q.Y = [int]$a[6]; [void][W]::ClientToScreen([IntPtr]$to.hwnd, [ref]$q)
      [void][W]::SetCursorPos($p.X, $p.Y); Start-Sleep -Milliseconds 150
      [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
      # A few small moves first: a drag starts after the pointer has left the spot it was pressed at.
      for ($i = 1; $i -le 8; $i++) { [W]::mouse_event(1, 3, 2, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 }
      Start-Sleep -Milliseconds 300
      for ($i = 1; $i -le 20; $i++) {
        [void][W]::SetCursorPos([int]($p.X + ($q.X - $p.X) * $i / 20), [int]($p.Y + ($q.Y - $p.Y) * $i / 20))
        [W]::mouse_event(1, 1, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60
      }
      Start-Sleep -Milliseconds 300; [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
      $out = $ok
    }
    'closedialogs' { $out = @(Wins ([int]$a[1]) | Where-Object { $_.class -eq '#32770' } | ForEach-Object { [void][W]::PostMessage([IntPtr]$_.hwnd, 0x10, [IntPtr]::Zero, [IntPtr]::Zero); $_.hwnd }) }
    'keys' {
      $ok = Focus ([int]$a[1]); $parts = $a[2].ToLower() -split '\+(?=.)'
      $codes = foreach ($p in $parts) { if ($vk.ContainsKey($p)) { $vk[$p] } else { [int][char]$p.ToUpper() } }
      foreach ($c in $codes) { [W]::keybd_event([byte]$c, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
      [array]::Reverse($codes); foreach ($c in @($codes)) { [W]::keybd_event([byte]$c, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
      $out = $ok
    }
    { $_ -in 'click', 'wheel' } {
      $ok = Focus ([int]$a[1]); $m = Main ([int]$a[1]); $p = New-Object W+POINT; $p.X = [int]$a[2]; $p.Y = [int]$a[3]
      [void][W]::ClientToScreen([IntPtr]$m.hwnd, [ref]$p); [void][W]::SetCursorPos($p.X, $p.Y); Start-Sleep -Milliseconds 80
      if ($a[0] -eq 'click') {
        if ($a[4] -eq 'right') { [W]::mouse_event(8, 0, 0, 0, [UIntPtr]::Zero); [W]::mouse_event(0x10, 0, 0, 0, [UIntPtr]::Zero) }
        elseif ($a[4] -eq 'back') { [W]::mouse_event(0x80, 0, 0, 1, [UIntPtr]::Zero); [W]::mouse_event(0x100, 0, 0, 1, [UIntPtr]::Zero) }
        else { [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
      } else {
        if ($a[5] -eq 'ctrl') { [W]::keybd_event(0x11, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 }
        $n = [int]$a[4]; for ($i = 0; $i -lt [Math]::Abs($n); $i++) { [W]::mouse_event(0x800, 0, 0, 120 * [Math]::Sign($n), [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
        if ($a[5] -eq 'ctrl') { Start-Sleep -Milliseconds 40; [W]::keybd_event(0x11, 0, 2, [UIntPtr]::Zero) }
      }
      $out = $ok
    }
  }
  [Console]::Out.WriteLine((ConvertTo-Json -InputObject $out -Compress -Depth 4)); [Console]::Out.Flush()
}
