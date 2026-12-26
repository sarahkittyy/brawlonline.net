# Isolated Windows Dolphin integration test. Only the child started here is stopped.
param([Parameter(Mandatory)][string]$Exe, [string]$Args = "", [int]$Seconds = 60, [string]$ShotDir = "", [int]$ShotEvery = 0, [string]$StopFile = "", [switch]$Rematch)
$code = @'
using System; using System.Runtime.InteropServices;
public static class HD {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct SI { public int cb; public string r; public string desk; public string title; public int x,y,w,h,cx,cy,fill,flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr CreateDesktop(string n, IntPtr d, IntPtr m, uint f, uint a, IntPtr s);
  [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetThreadDesktop(IntPtr h);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumDesktopWindows(IntPtr d, EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder buf, int n);
  public static int Shot(IntPtr desk, int pid, string path) {
    IntPtr best = IntPtr.Zero; int area = 0;
    EnumDesktopWindows(desk, (h, l) => { int p; GetWindowThreadProcessId(h, out p); RECT r; GetWindowRect(h, out r);
      int a = (r.R - r.L) * (r.B - r.T); if (p == pid && IsWindowVisible(h)) {
        var t = new System.Text.StringBuilder(400); GetWindowText(h,t,400);
        if(t.ToString()=="Warning" || t.ToString()=="Error") {area=a; best=h; return false;}
      }
      if (p == pid && IsWindowVisible(h) && a > area) { area = a; best = h; } return true; }, IntPtr.Zero);
    if (best == IntPtr.Zero) return 0;
    RECT rr; GetWindowRect(best, out rr);
    using (var bmp = new System.Drawing.Bitmap(Math.Max(1, rr.R - rr.L), Math.Max(1, rr.B - rr.T))) {
      using (var g = System.Drawing.Graphics.FromImage(bmp)) { IntPtr dc = g.GetHdc(); PrintWindow(best, dc, 2); g.ReleaseHdc(dc); }
      bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png);
    }
    return area;
  }
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] public static extern uint WaitForSingleObject(IntPtr h, uint millis);
  [DllImport("kernel32.dll")] public static extern bool TerminateProcess(IntPtr h, uint code);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inh, uint flags, IntPtr env, string dir, ref SI si, out PI pi);
}
'@
Add-Type -ReferencedAssemblies System.Drawing $code
# Local lab: every test run is muted (owner rule).
if ($Exe -match "Dolphin" -and $Args -notmatch "DSP.Muted") { $Args = "-C Dolphin.DSP.Muted=True -C Dolphin.DSP.Volume=0 " + $Args }
$name = "wiitest" + [guid]::NewGuid().ToString("N").Substring(0, 8)
$desk = [HD]::CreateDesktop($name, [IntPtr]::Zero, [IntPtr]::Zero, 0, 0x10000000, [IntPtr]::Zero)
if ($desk -eq [IntPtr]::Zero) { "RESULT: FAIL no desktop"; exit 1 }
$si = New-Object HD+SI; $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si); $si.desk = $name
$pi = New-Object HD+PI
$ok = [HD]::CreateProcess($Exe, "`"$Exe`" $Args", [IntPtr]::Zero, [IntPtr]::Zero, $false, 0x00004000 <# BELOW_NORMAL #>, [IntPtr]::Zero, (Split-Path $Exe), [ref]$si, [ref]$pi)
if (-not $ok) { "RESULT: FAIL start"; [HD]::CloseDesktop($desk) | Out-Null; exit 1 }
"started pid $($pi.pid) on hidden desktop $name"
[HD]::CloseHandle($pi.ht) | Out-Null
try {
    if ($Args -notmatch '-u (?:"([^"]+)"|(\S+))') { throw "Missing isolated profile" }
    $profileDir = if ($Matches[1]) { $Matches[1] } else { $Matches[2] }
    $logFile = Join-Path $profileDir 'Logs/dolphin.log'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    if (($env:BO_HAND_TEST -eq '1' -or $env:BO_INVITE_TEST -eq '1' -or $env:BO_TRAINING_TEST -eq '1') -and $ShotEvery -gt 0) { $ShotEvery = 1 }
    if ($env:BO_SHOT1 -eq '1' -and $ShotEvery -gt 0) { $ShotEvery = 1 }
    $next = $ShotEvery
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        if ([HD]::WaitForSingleObject($pi.hp, 1000) -eq 0) { break }
        if ($StopFile -and (Test-Path -LiteralPath $StopFile)) { break }
        if ($ShotEvery -gt 0 -and $ShotDir -and $clock.Elapsed.TotalSeconds -ge $next) {
            $target = Join-Path $ShotDir ("shot-{0:D3}s.png" -f $next)
            [HD]::Shot($desk, $pi.pid, $target) | Out-Null
            $next += $ShotEvery
        }
        if (Test-Path -LiteralPath $logFile) {
            $record = Get-Content -LiteralPath $logFile -Raw -ErrorAction SilentlyContinue
            if ($env:BO_TRAINING_TEST -eq '1' -and $ShotDir -and
                $record -match 'BO-Wii\] training state=[0-9a-f]*[13579bdf][0-9a-f]{4} screen=') {
                $flag = Join-Path $ShotDir 'training-banner'
                if (-not (Test-Path -LiteralPath $flag)) {
                    New-Item -Path $flag -ItemType File | Out-Null
                }
            }
            if ($Rematch -and $env:BO_HAND_TEST -eq '1' -and $ShotDir -and
                $record.Contains('[BO-Wii] rematch game=2')) {
                $flag = Join-Path $ShotDir 'rematch-grid'
                if (-not (Test-Path -LiteralPath $flag)) {
                    New-Item -Path $flag -ItemType File | Out-Null
                }
            }
            $finish = $record
            if ($Rematch) {
                $finish = $record -replace '(?s)^.*?BO-Wii\] game set frame=', ''
            }
            $nativeGrid = $env:BO_TRAINING_TEST -eq '1' -or $env:BO_INVITE_TEST -eq '1'
            $returned = if ($nativeGrid) {
                $finish -match '(?s)BO-Wii\] game set frame=.*BO-Wii\] postgame grid stable'
            } else {
                $finish -match '(?s)BO-Wii\] game set frame=.*BO-Wii\] screen=2 '
            }
            if ($returned -or
                $record -match 'Unhandled Exception|BO-Wii\] [^\r\n]*(mismatch|play timeout|session lost|simulation aborted|desktop start failed|profile or socket unavailable|missing loopback fixture|bind failed|startup seat=\d+ udp=0)') { break }
        }
    }
} finally {
    # Use the original child handle even if the process has already exited.
    if ([HD]::WaitForSingleObject($pi.hp, 0) -eq 258) {
        [HD]::TerminateProcess($pi.hp, 0) | Out-Null
        [HD]::WaitForSingleObject($pi.hp, 10000) | Out-Null
    }
    [HD]::CloseHandle($pi.hp) | Out-Null
    [HD]::CloseDesktop($desk) | Out-Null
}
