<# : Brawl Online network check. The lines up to the closing mark run in cmd, the rest in PowerShell.
@echo off
setlocal
title Brawl Online network check
rem Support tool for "laggy with 3+ players" reports where a player's own packets
rem queue for seconds once more of them flow (bugs #522, #817, #845). It lists the
rem network adapter in use, network software and filter drivers, the router, and
rem tests upload at rising packet rates. Writes "Brawl network check.txt" on the
rem Desktop. Double-click it; it takes about 2 minutes.
set "BO_SELF=%~f0"
powershell -NoProfile -ExecutionPolicy Bypass -Command "iex ((Get-Content -LiteralPath $env:BO_SELF) -join [char]10)"
echo.
pause
exit /b
#>

$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$script:lines = New-Object System.Collections.Generic.List[string]
function Out-Line([string]$s = '') { $script:lines.Add($s); Write-Host $s }
function Out-Head([string]$s) { Out-Line ''; Out-Line "== $s"; }

Write-Host ''
Write-Host ' Brawl Online network check'
Write-Host ' --------------------------'
Write-Host ' Close games, videos, downloads and streams first if you can.'
Write-Host ' This takes about 2 minutes. Please wait and do not close this window...'
Write-Host ''

Out-Line "Brawl Online network check, $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')"
try {
  $os = Get-CimInstance Win32_OperatingSystem
  $cs = Get-CimInstance Win32_ComputerSystem
  $bb = Get-CimInstance Win32_BaseBoard
  Out-Line "Windows: $($os.Caption) $($os.Version)"
  Out-Line "PC: $($cs.Manufacturer) $($cs.Model); board: $($bb.Manufacturer) $($bb.Product)"
} catch { Out-Line "Windows: (could not read: $($_.Exception.Message))" }

# ---------------------------------------------------------------- adapter in use
Out-Head 'Network adapter in use'
$route = $null; $adapter = $null; $gw = $null; $ifIndex = $null
try {
  $route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction Stop |
    Sort-Object { $_.RouteMetric + (Get-NetIPInterface -InterfaceIndex $_.InterfaceIndex -AddressFamily IPv4).InterfaceMetric } |
    Select-Object -First 1
  $ifIndex = $route.InterfaceIndex
  $gw = $route.NextHop
  $adapter = Get-NetAdapter -InterfaceIndex $ifIndex -ErrorAction Stop
  Out-Line "Adapter: $($adapter.Name) = $($adapter.InterfaceDescription)"
  Out-Line "Type: $($adapter.MediaType) / $($adapter.PhysicalMediaType); link speed $($adapter.LinkSpeed); driver $($adapter.DriverProvider) $($adapter.DriverVersion) ($($adapter.DriverDate))"
  Out-Line "Router (default gateway): $gw"
  $others = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Where-Object { $_.InterfaceIndex -ne $ifIndex }
  foreach ($o in $others) {
    $oa = Get-NetAdapter -InterfaceIndex $o.InterfaceIndex -ErrorAction SilentlyContinue
    Out-Line "Also a default route: $($o.InterfaceAlias) ($($oa.InterfaceDescription)) via $($o.NextHop), metric $($o.RouteMetric)"
  }
} catch { Out-Line "Could not find the adapter in use: $($_.Exception.Message)" }

$isWifi = $adapter -and ($adapter.PhysicalMediaType -match '802\.11|Wireless' -or $adapter.InterfaceDescription -match 'Wi-?Fi|Wireless|WLAN|802\.11')
if ($isWifi) {
  Out-Head 'Wi-Fi'
  $keep = 'Description|Radio type|Band|Channel|Receive rate|Transmit rate|Signal|Authentication|Connection mode|Profile'
  $drop = 'SSID|BSSID|Physical address|Name\s*:'
  (netsh wlan show interfaces) | ForEach-Object { $_.Trim() } |
    Where-Object { $_ -match "^($keep)" -and $_ -notmatch "^($drop)" } | ForEach-Object { Out-Line $_ }
}

if ($adapter) {
  Out-Head 'Adapter settings'
  try {
    Get-NetAdapterAdvancedProperty -Name $adapter.Name -ErrorAction Stop |
      Sort-Object DisplayName | ForEach-Object { Out-Line ("{0} = {1}" -f $_.DisplayName, $_.DisplayValue) }
  } catch { Out-Line "(could not read: $($_.Exception.Message))" }
  try {
    $pm = Get-NetAdapterPowerManagement -Name $adapter.Name -ErrorAction Stop
    Out-Line "Power: AllowComputerToTurnOffDevice=$($pm.AllowComputerToTurnOffDevice) SelectiveSuspend=$($pm.SelectiveSuspend) DeviceSleepOnDisconnect=$($pm.DeviceSleepOnDisconnect)"
  } catch {}

  Out-Head 'Drivers and filters on this adapter (everything a packet passes through)'
  try {
    Get-NetAdapterBinding -Name $adapter.Name -ErrorAction Stop | Where-Object Enabled |
      ForEach-Object { Out-Line ("{0}  [{1}]" -f $_.DisplayName, $_.ComponentID) }
  } catch { Out-Line "(could not read: $($_.Exception.Message))" }
}

# ---------------------------------------------------------------- software
Out-Head 'Network software found (traffic shapers, boosters, VPNs, security suites)'
$watch = 'cFos|GameFirst|Killer|Rivet|SmartByte|ExitLag|NoPing|WTFast|Haste|Mudfish|LagoFast|GearUP|Outfox|NetLimiter|NetBalancer|GlassWire|Speedify|Network ?Boost|Smart ?Priority|LAN ?Manager|XFast|Gigabyte ?Speed|Connectivity Performance Suite|Armoury|MSI Center|Dragon Center|Omen Gaming Hub|Lenovo Vantage|Dell Optimizer|Alienware Command|Razer Cortex|Kaspersky|Bitdefender|Norton|Avast|\bAVG\b|McAfee|\bESET\b|Malwarebytes|Comodo|ZoneAlarm|Sophos|Webroot|Trend Micro|Avira|Panda|Npcap|WinPcap|NordVPN|ExpressVPN|Surfshark|ProtonVPN|Mullvad|WireGuard|OpenVPN|TAP-Windows|ZeroTier|Hamachi|Radmin|Tailscale|Cloudflare WARP|warp-svc|Private Internet Access|pia-service|CyberGhost|Windscribe|Hotspot Shield|PeerBlock|Simplewall|TinyWall|Portmaster'
$found = New-Object 'System.Collections.Generic.SortedSet[string]'
$regPaths = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
foreach ($p in $regPaths) {
  Get-ItemProperty $p -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match $watch } |
    ForEach-Object { [void]$found.Add("installed: $($_.DisplayName) $($_.DisplayVersion)") }
}
Get-CimInstance Win32_Service -ErrorAction SilentlyContinue | Where-Object { "$($_.Name) $($_.DisplayName)" -match $watch } |
  ForEach-Object { [void]$found.Add("service: $($_.DisplayName) [$($_.Name)] $($_.State)") }
Get-CimInstance Win32_SystemDriver -ErrorAction SilentlyContinue | Where-Object { "$($_.Name) $($_.DisplayName)" -match $watch } |
  ForEach-Object { [void]$found.Add("driver: $($_.DisplayName) [$($_.Name)] $($_.State)") }
Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -match $watch } |
  ForEach-Object { [void]$found.Add("running: $($_.ProcessName)") }
if ($found.Count -eq 0) { Out-Line '(none of the watched names)' } else { foreach ($f in $found) { Out-Line $f } }

Out-Head 'Programs that often upload in the background (running now)'
$hogs = 'obs|Streamlabs|XSplit|Discord|Zoom|Teams|Skype|OneDrive|Dropbox|GoogleDrive|googledrivesync|iCloud|Backblaze|bztransmit|Carbonite|qbittorrent|uTorrent|BitTorrent|Deluge|Transmission|Steam|EpicGamesLauncher|Battle\.net|EADesktop|Origin|GalaxyClient|NVIDIA Share|Parsec|Moonlight|Sunshine|Plex|Jellyfin|Syncthing'
$running = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -match "^($hogs)" } | Select-Object -ExpandProperty ProcessName -Unique
if ($running) { Out-Line ($running -join ', ') } else { Out-Line '(none)' }

Out-Head 'Windows network settings'
try {
  $nti = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile' -ErrorAction Stop).NetworkThrottlingIndex
  Out-Line "NetworkThrottlingIndex: $nti"
} catch {}
try { $q = Get-NetQosPolicy -ErrorAction Stop; if ($q) { $q | ForEach-Object { Out-Line "QoS policy: $($_.Name) app=$($_.AppPathName) dscp=$($_.DSCPAction) throttle=$($_.ThrottleRateActionBitsPerSecond)" } } else { Out-Line 'QoS policies: none' } } catch {}
try { Out-Line ("Power plan: " + ((powercfg /getactivescheme) -replace '^.*\(|\).*$','')) } catch {}

# ---------------------------------------------------------------- router
Out-Head 'Router'
if ($gw) {
  $arp = Get-NetNeighbor -IPAddress $gw -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($arp -and $arp.LinkLayerAddress) { Out-Line ("Router hardware maker id (first half of its MAC): " + (($arp.LinkLayerAddress -split '-')[0..2] -join '-')) }
  $hops = @()
  try { $hops = tracert -d -h 4 -w 600 1.1.1.1 2>$null | Select-String -Pattern '^\s*\d+\s' | ForEach-Object { if ($_ -match '(\d{1,3}(\.\d{1,3}){3})\s*$') { $matches[1] } else { '*' } } } catch {}
  $priv = $hops | Where-Object { $_ -match '^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)' }
  Out-Line ("First hops: " + (($hops | ForEach-Object { if ($_ -match '^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)') { $_ } elseif ($_ -eq '*') { '*' } else { 'public' } }) -join ' > '))
  if (@($priv).Count -ge 2) { Out-Line 'More than one private hop: a router behind another router (double NAT), or a mesh / extender.' }
  $keepLbl = 'Model|Manufacturer|Software Version|Firmware|Hardware Version|Time Since|Up ?time|Broadband Connection|Connection Source|Connection Type|Line State|Sync Rate|Downstream|Upstream|Flood|Excessive|Port Scan|Invalid TCP|Stealth|Reflexive|Passthrough|Allocation Mode|Firewall|Packet Filter|SIP ALG|Sessions'
  $dropLbl = 'Serial|MAC|Address|SSID|Key|Password|Access Code|Phone|Account'
  $pages = '/cgi-bin/sysinfo.ha', '/cgi-bin/broadbandstatistics.ha', '/cgi-bin/fwadvanced.ha', '/cgi-bin/ippass.ha'
  $any = $false
  foreach ($pg in $pages) {
    try {
      $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 4 -Uri ("http://{0}{1}" -f $gw, $pg) -ErrorAction Stop
      $t = $r.Content -replace '(?is)<script.*?</script>|<style.*?</style>', ''
      $t = $t -replace '(?i)</t[hd]>', ' : ' -replace '(?i)<tr[^>]*>|<br\s*/?>|</p>|</div>', "`n" -replace '<[^>]+>', ''
      $t = [System.Net.WebUtility]::HtmlDecode($t)
      $got = $t -split "`n" | ForEach-Object { ($_ -replace '\s+', ' ' -replace '(\s*:\s*)+$', '').Trim() } |
        Where-Object { $_ -match $keepLbl -and $_ -notmatch $dropLbl -and $_.Length -lt 160 -and $_ -match ':' } | Select-Object -Unique -First 25
      if ($got) { $any = $true; Out-Line "[$pg]"; $got | ForEach-Object { Out-Line "  $_" } }
    } catch {}
  }
  if (-not $any) {
    try {
      $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 4 -Uri "http://$gw/" -ErrorAction Stop
      if ($r.Content -match '(?is)<title>(.*?)</title>') { Out-Line ("Router page title: " + $matches[1].Trim()) }
    } catch { Out-Line 'Router page: no answer' }
  }
}

# ---------------------------------------------------------------- upload test
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Threading;

public class BoProbe {
    public string Name, Kind; // kind: dns, stun, icmp
    public IPAddress Addr; public int Port, IntervalMs;
    public int Sent;
    public List<double> Rtts = new List<double>();
    volatile bool stopSending, stopAll;
    Socket sock; Thread tSend, tRecv;
    readonly Dictionary<int, long> pending = new Dictionary<int, long>();
    readonly Stopwatch sw = Stopwatch.StartNew();
    int seq;

    public static Socket NewUdp() {
        var s = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
        s.Bind(new IPEndPoint(IPAddress.Any, 0));
        try { s.IOControl(-1744830452, new byte[] { 0, 0, 0, 0 }, null); } catch { } // SIO_UDP_CONNRESET off
        return s;
    }
    public void Start() {
        if (Kind != "icmp") {
            sock = NewUdp(); sock.ReceiveTimeout = 200;
            tRecv = new Thread(RecvLoop); tRecv.IsBackground = true; tRecv.Start();
        }
        tSend = new Thread(SendLoop); tSend.IsBackground = true; tSend.Start();
    }
    public void StopSending() { stopSending = true; }
    public void StopAll() { stopAll = true; stopSending = true; Thread.Sleep(250); if (sock != null) sock.Close(); }
    double Ms(long t0) { return (sw.ElapsedTicks - t0) * 1000.0 / Stopwatch.Frequency; }
    void Got(int key) {
        lock (pending) {
            long t0; if (stopAll || !pending.TryGetValue(key, out t0)) return;
            pending.Remove(key); Rtts.Add(Ms(t0));
        }
    }
    void SendLoop() {
        long next = sw.ElapsedMilliseconds;
        while (!stopSending) {
            int id = ++seq; long t0 = sw.ElapsedTicks;
            try {
                if (Kind == "icmp") {
                    var p = new Ping();
                    lock (pending) { pending[id] = t0; }
                    int key = id;
                    p.SendPingAsync(Addr, 5000).ContinueWith(task => {
                        if (!task.IsFaulted && task.Result.Status == IPStatus.Success) Got(key);
                        p.Dispose();
                    });
                } else {
                    byte[] pkt = Kind == "dns" ? Dns(id) : Stun(id);
                    int key = Kind == "dns" ? (id & 0xFFFF) : id;
                    lock (pending) { pending[key] = t0; }
                    sock.SendTo(pkt, new IPEndPoint(Addr, Port));
                }
                Sent++;
            } catch { Sent++; }
            next += IntervalMs;
            long wait = next - sw.ElapsedMilliseconds;
            if (wait > 0) Thread.Sleep((int)wait);
        }
    }
    void RecvLoop() {
        var buf = new byte[2048]; EndPoint from = new IPEndPoint(IPAddress.Any, 0);
        while (!stopAll) {
            int n;
            try { n = sock.ReceiveFrom(buf, ref from); } catch { continue; }
            if (Kind == "dns" && n >= 2) Got((buf[0] << 8) | buf[1]);
            else if (Kind == "stun" && n >= 20) Got((buf[8] << 24) | (buf[9] << 16) | (buf[10] << 8) | buf[11]);
        }
    }
    static byte[] Dns(int id) {
        var q = new List<byte> { (byte)(id >> 8), (byte)id, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0 };
        foreach (var part in "www.google.com".Split('.')) { q.Add((byte)part.Length); foreach (char c in part) q.Add((byte)c); }
        q.AddRange(new byte[] { 0, 0, 1, 0, 1 });
        return q.ToArray();
    }
    static byte[] Stun(int id) {
        var b = new byte[20];
        b[1] = 1; b[4] = 0x21; b[5] = 0x12; b[6] = 0xA4; b[7] = 0x42;
        b[8] = (byte)(id >> 24); b[9] = (byte)(id >> 16); b[10] = (byte)(id >> 8); b[11] = (byte)id;
        for (int i = 12; i < 20; i++) b[i] = (byte)(0x5A ^ i);
        return b;
    }
}

public static class BoLoad {
    [DllImport("winmm.dll")] public static extern uint timeBeginPeriod(uint p);
    [DllImport("winmm.dll")] public static extern uint timeEndPeriod(uint p);
    // Sends `rate` datagrams/s of `size` bytes for `ms`, round-robin over the ports (one "peer" each).
    // Returns sent, failed sends, slowest send call in microseconds.
    public static long[] Run(IPAddress dst, int[] ports, int rate, int ms, int size) {
        long sent = 0, failed = 0, maxUs = 0;
        if (rate <= 0) { Thread.Sleep(ms); return new long[] { 0, 0, 0 }; }
        var s = BoProbe.NewUdp();
        var pkt = new byte[size]; new Random(1).NextBytes(pkt);
        var eps = new IPEndPoint[ports.Length];
        for (int i = 0; i < ports.Length; i++) eps[i] = new IPEndPoint(dst, ports[i]);
        var sw = Stopwatch.StartNew(); long f = Stopwatch.Frequency;
        long total = (long)rate * ms / 1000;
        for (long i = 0; i < total; i++) {
            long due = i * f / rate;
            while (true) {
                long left = due - sw.ElapsedTicks;
                if (left <= 0) break;
                if (left > f / 500) Thread.Sleep(1); else Thread.SpinWait(200);
            }
            long t0 = sw.ElapsedTicks;
            try { s.SendTo(pkt, eps[i % eps.Length]); sent++; } catch { failed++; }
            long us = (sw.ElapsedTicks - t0) * 1000000 / f; if (us > maxUs) maxUs = us;
        }
        s.Close();
        return new long[] { sent, failed, maxUs };
    }
}
'@

function Get-Stats($probe) {
  $r = @($probe.Rtts | Sort-Object)
  $lost = [Math]::Max(0, $probe.Sent - $r.Count)
  $loss = if ($probe.Sent) { [int](100 * $lost / $probe.Sent) } else { 100 }
  if ($r.Count -eq 0) { return [pscustomobject]@{ Med = $null; P95 = $null; Max = $null; Loss = $loss; Text = "no answer ($($probe.Sent) sent)" } }
  $med = $r[[int](($r.Count - 1) / 2)]; $p95 = $r[[int](($r.Count - 1) * 0.95)]; $max = $r[-1]
  [pscustomobject]@{ Med = $med; P95 = $p95; Max = $max; Loss = $loss; Text = ('{0,6:N0} {1,6:N0} {2,6:N0} {3,4}%' -f $med, $p95, $max, $loss) }
}

function Resolve-V4([string]$name) {
  try { [System.Net.Dns]::GetHostAddresses($name) | Where-Object { $_.AddressFamily -eq 'InterNetwork' } | Select-Object -First 1 } catch { $null }
}

Out-Head 'Upload test'
$loadDst = Resolve-V4 'mm.brawlonline.net'
$stunAddr = Resolve-V4 'stun.cloudflare.com'
$icmpNet = [System.Net.IPAddress]::Parse('1.1.1.1')
$gwAddr = $null; if ($gw -and $gw -ne '0.0.0.0') { $gwAddr = [System.Net.IPAddress]::Parse($gw) }
$nic = $null
if ($ifIndex) {
  $nic = [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
    Where-Object { try { $_.GetIPProperties().GetIPv4Properties().Index -eq $ifIndex } catch { $false } } | Select-Object -First 1
}
if (-not $loadDst) {
  Out-Line 'Could not look up mm.brawlonline.net, so the upload test did not run.'
} else {
  Out-Line 'Game-sized UDP packets (160 bytes) to 3 ports of the Brawl Online server at rising rates, 12 s each.'
  Out-Line 'Meanwhile: UDP to the router (its DNS) and to the internet (Cloudflare STUN), and pings to both.'
  Out-Line 'Times in ms: median, 95th percentile, worst, then lost. "Adapter" = what the whole PC sent and received.'
  Out-Line ''
  Out-Line ('{0,-9} {1,-26} {2,-26} {3,-26} {4,-26} {5}' -f 'load/s', 'UDP router', 'UDP internet', 'ping router', 'ping internet', 'adapter')
  [void][BoLoad]::timeBeginPeriod(1)
  $rates = 0, 60, 120, 180, 240, 360, 500
  $results = @()
  foreach ($rate in $rates) {
    Write-Host ("  testing {0} packets/s..." -f $rate)
    $probes = @()
    if ($gwAddr) {
      $probes += New-Object BoProbe -Property @{ Name = 'udpgw'; Kind = 'dns'; Addr = $gwAddr; Port = 53; IntervalMs = 100 }
    }
    if ($stunAddr) { $probes += New-Object BoProbe -Property @{ Name = 'udpnet'; Kind = 'stun'; Addr = $stunAddr; Port = 3478; IntervalMs = 100 } }
    if ($gwAddr) { $probes += New-Object BoProbe -Property @{ Name = 'icmpgw'; Kind = 'icmp'; Addr = $gwAddr; IntervalMs = 200 } }
    $probes += New-Object BoProbe -Property @{ Name = 'icmpnet'; Kind = 'icmp'; Addr = $icmpNet; IntervalMs = 200 }
    $s0 = if ($nic) { $nic.GetIPStatistics() } else { $null }
    $t0 = [DateTime]::UtcNow
    foreach ($p in $probes) { $p.Start() }
    $load = [BoLoad]::Run($loadDst, [int[]](43190, 43191, 43192), $rate, 12000, 160)
    foreach ($p in $probes) { $p.StopSending() }
    $s1 = if ($nic) { $nic.GetIPStatistics() } else { $null }
    $secs = ([DateTime]::UtcNow - $t0).TotalSeconds
    Start-Sleep -Milliseconds 3000   # late answers still count
    foreach ($p in $probes) { $p.StopAll() }
    $st = @{}; foreach ($p in $probes) { $st[$p.Name] = Get-Stats $p }
    $ad = ''
    if ($s0 -and $s1) {
      $ad = ('up {0:N0} pkt/s {1:N0} kB/s, down {2:N0} pkt/s' -f
        (($s1.UnicastPacketsSent - $s0.UnicastPacketsSent) / $secs), (($s1.BytesSent - $s0.BytesSent) / 1024 / $secs),
        (($s1.UnicastPacketsReceived - $s0.UnicastPacketsReceived) / $secs))
    }
    if ($load[1] -gt 0 -or $load[2] -gt 20000) { $ad += (' ; send calls failed {0}, slowest {1:N0} ms' -f $load[1], ($load[2] / 1000)) }
    $txt = { param($k) if ($st.ContainsKey($k)) { $st[$k].Text } else { '(not run)' } }
    Out-Line ('{0,-9} {1,-26} {2,-26} {3,-26} {4,-26} {5}' -f $rate, (& $txt 'udpgw'), (& $txt 'udpnet'), (& $txt 'icmpgw'), (& $txt 'icmpnet'), $ad)
    $results += [pscustomobject]@{ Rate = $rate; S = $st }
    $n = $st['udpnet']
    if ($rate -gt 0 -and $n -and (($n.Med -ne $null -and $n.Med -gt 1000) -or $n.Loss -gt 50)) {
      Out-Line 'Stopped here: the line was already choking.'
      break
    }
  }
  [void][BoLoad]::timeEndPeriod(1)

  # ------------------------------------------------------------ verdict
  Out-Head 'Result'
  $base = $results[0].S
  # The router's DNS is a router-only UDP time only if it answers from its own cache (a few ms).
  $gwLocal = $base['udpgw'] -and $base['udpgw'].Med -ne $null -and $base['udpgw'].Med -lt 5
  function Rise($s, $k) {
    if (-not $s.ContainsKey($k) -or -not $base.ContainsKey($k)) { return $null }
    if ($s[$k].Med -eq $null) { return 99999 }
    if ($base[$k].Med -eq $null) { return $null }
    return $s[$k].Med - $base[$k].Med
  }
  $bad = $null
  foreach ($r in $results | Select-Object -Skip 1) {
    $ru = Rise $r.S 'udpnet'
    if (($ru -ne $null -and $ru -gt 150) -or ($r.S['udpnet'] -and $r.S['udpnet'].Loss -gt 15)) { $bad = $r; break }
  }
  if ($base['udpnet'] -and $base['udpnet'].Med -eq $null) {
    Out-Line 'The internet UDP check got no answers at all, even with no load: UDP to the internet is blocked or filtered here.'
  } elseif (-not $bad) {
    Out-Line ("No choking up to {0} packets/s: the upload kept up." -f $results[-1].Rate)
  } else {
    $waited = if ($bad.S['udpnet'].Med -eq $null) { 'got no answers' } else { 'waited {0:N0} ms' -f $bad.S['udpnet'].Med }
    Out-Line ("CHOKES at about {0} packets/s: game-type packets to the internet {1} (median {2:N0} ms with no load), {3}% lost." -f
      $bad.Rate, $waited, $base['udpnet'].Med, $bad.S['udpnet'].Loss)
    $gwKeys = @('icmpgw'); if ($gwLocal) { $gwKeys += 'udpgw' }
    $gwRise = @($gwKeys | ForEach-Object { Rise $bad.S $_ }) | Where-Object { $_ -ne $null } | Measure-Object -Maximum
    $pingRise = Rise $bad.S 'icmpnet'
    $pingsFast = $pingRise -ne $null -and $pingRise -lt 60 -and $bad.S['icmpnet'].Loss -lt 10
    if ($gwRise.Count -gt 0 -and $gwRise.Maximum -gt 100) {
      Out-Line 'The router answered slowly too, so the wait is BEFORE the router: this PC (Wi-Fi, the network adapter or its driver, or network software).'
    } elseif ($pingsFast) {
      Out-Line 'Pings to the internet stayed fast while game-type packets waited: something on the way gives pings priority. Most often that is traffic-shaping software on this PC (cFosSpeed, GameFirst, Killer, SmartByte), otherwise the router''s own QoS.'
    } elseif ($gwRise.Count -gt 0) {
      Out-Line 'The router kept answering fast, so the wait is AFTER this PC: in the router''s internet side or the line itself.'
    }
  }
  if ($base['udpgw'] -and $base['udpgw'].Med -eq $null) { Out-Line 'The router does not answer DNS, so only its pings show the PC-to-router part.' }
  elseif ($base['udpgw'] -and -not $gwLocal) { Out-Line 'The router passes DNS on to the internet, so "UDP router" is not a router-only time here; its pings are.' }
}

# ---------------------------------------------------------------- save
$desk = [Environment]::GetFolderPath('Desktop')
if (-not $desk -or -not (Test-Path $desk)) { $desk = $env:TEMP }
$out = Join-Path $desk 'Brawl network check.txt'
$script:lines | Set-Content -LiteralPath $out -Encoding UTF8
Write-Host ''
Write-Host ' ================================================================'
Write-Host ' Done. The results are saved on your Desktop:'
Write-Host "   $out"
Write-Host ' Please send that file to Brawl Online (Discord or a bug report).'
Write-Host ' ================================================================'
