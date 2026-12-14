# ppo-main: port notes

The main module's services (`launcher/src/main`), apart from what the app itself has (the window,
the app's life) and what `ppo-platform` has. Work in progress: see "What is left".

## What is ported

| TypeScript | Rust | Tests ported / total | Golden cases and other checks |
| --- | --- | --- | --- |
| `main/verify_iso.ts` | `verify_iso.rs` | 11 / 11 (2 of them only run with a real disc image, as in the original) | `verify_iso.json`: 68 headers described, 7 MD5s, 10 game data judged, 18 files each checked 7 ways (no DolphinTool, 4 answers of it, 2 failures) with their progress reports, 2 missing files, 33 cache files each read for 2 images in 2 ways (the answer and the cache file as it is left) |
| `main/check_iso.ts` | `check_iso.rs` | no test file | 1 test: two callers share one check, the progress events, the cache file's place, the four log lines |
| (Node's `fs.Stats`) | `node_stat.rs` | - | `mtimeMs` and `mtime` of 10 files compared with the launcher's Node (skipped where Electron is not installed) |
| `main/traceroute.ts` | `traceroute.rs` (`node_net.rs` for `net.isIP`, `js_regex.rs`) | 9 / 9 (`tests/traceroute.rs`; the stand-in program is the launcher's Electron run as Node, as the original's is Node) | `network.json`: 446 lines of output through the three programs' hop readers (each OS's real lines, lines with other white space and digits, 400 made from the pieces of such lines), the three programs' arguments, the programs per OS, `net.isIP` of 23 texts |
| `main/network_report.ts` | `network_report.rs` | 4 / 4 (in the file) | `network.json`: 321 report texts (every NAT type by every finding, 60 checks cut short, the failure texts) |
| `main/netplay_networks.ts` | `netplay_networks.rs` (`node_os.rs` for `os.networkInterfaces()`) | 1 / 1 (in the file) | this PC's addresses compared with the launcher's Node: names, order, address, family, internal, and an IPv4 address's netmask and CIDR |
| `main/network_diagnostics.ts` | `network_diagnostics.rs` | 3 / 3 (in the file) | 3 tests with stand-ins on 127.0.0.1 for the two STUN servers, the router's search answer, description, SOAP answer and NAT-PMP answer, the gateway's programs and the traceroute: a normal NAT with everything present (also the answer as JSON and what `found` holds), nothing reachable, a symmetric NAT with a NAT above the router |
| `main/logs_archive.ts` (with yazl 3.3.1's zip records) | `logs_archive.rs` | 6 / 6 (`tests/logs_archive.rs`) | `logs_archive.json`: 305 Dolphin.ini texts without the analytics ID; 24 seeded folder trees (logs, configs, EmissaryRecomp runs and dumps, macOS crash reports, with file and folder times) through `folderFiles`, `dolphinUserFiles`, `emissaryFiles` and `macCrashReports` (573 files listed, in order); 6 zips made with the clock stopped (texts, files cut to their end, an empty file, a missing file, a folder, names with a backslash and outside ASCII, times before 1980 and after 2038): byte for byte the same when each entry is compressed to the bytes zlib gave the script, and with this crate's own compressor the same entries, fields and data; the zip on disk the same as in memory, no `.partial` left; 6 refused names with yazl's messages. A time's local fields compared with the launcher's Node |
| `stun` 2.1.0 (package) | `net/stun.rs` | - | `network.json`: the binding request's bytes; 328 messages through `decode` and `getXorAddress` (175 the package rejects): IPv4 and IPv6 addresses, other attributes, wrong lengths, cut short, single bytes replaced |
| `@xmcl/nat-api` 0.4.3 (package) | `net/nat_api.rs`, `net/xml.rs`, `net/http1.rs` | - | `network.json`, with the package's sockets replaced and a router on 127.0.0.1: the search datagram and where it goes; 82 routers (answers to the search, descriptions, SOAP answers) with the outcome (found, the package's error text, or never answered) and the bytes of the GET and POST requests; the NAT-PMP request, its socket's options and port, and 98 answers to it |
| `network-default-gateway` 2.0.2 (package) | `net/default_gateway.rs` | - | `network.json`: 97 runs of the package's Windows, Linux and macOS classes with given program outputs: every program it starts with its arguments and input, and the gateway or that it failed |

## What is left

The watchers (`gpu_driver_events`, `drawing_info`, `hang_watch`), the updater
(`update_signature`, `app_updater`), and `setup` with the endpoints.

## Needs from others

- `ppo-common`: Node's file times (`node_stat.rs` here is marked `TODO(port)`); `net.isIP`
  (`node_net.rs`); `os.networkInterfaces()` (`node_os.rs`); JavaScript's regular expression classes
  (`js_regex.rs`). They are private copies until the common crate has them.
- From `ppo-dolphin-base` this crate uses `js::to_iso_string`, `js::json_stringify_value_pretty` and
  `node_path`, which belong in `ppo-common` too.
- The Dolphin manager: an implementation of `check_iso::GameDataDolphin` (`bundledDolphinReady()`,
  `dolphinToolPath()`).

## What the app must feed

- `IsoChecker::new(user_data, events)`: the userData folder and the page's event sender.
- Network diagnostics need nothing from the app: `NetworkEnv::default()` is the real network.
  `get_network_diagnostics` should be spawned as a task by whoever races it against a timeout (the
  bug report), so that it runs on as the original's promise does.

## Differences from the original

- ISO cache: a cached entry whose `valid` is none of the validity names is checked again (the
  original returns the stored value as it is). `serde_json` refuses a number such as `1e999` and
  very deep nesting where `JSON.parse` does not: such a cache file counts as damaged.
- UPnP search: the package also binds a socket to each IPv6 address of the PC. Node sends nothing
  from those (the search's address is an IPv4 one), so they are not made here.
- UPnP description: an `https` location is refused before the description is fetched (the package
  fetches it with TLS and Node then refuses the SOAP call unless the control URL is `http`). The
  outcome is the same unless the control URL is an absolute `http` one.
- UPnP description: a device named by host name is connected to one address after another (Node
  tries the next address after 250 ms). Routers give an IP address.
- NAT-PMP: a gateway that is a name and not an address is not looked up (Node would): no gateway
  is one. It counts as absent.
- `os.networkInterfaces()`: an IPv6 address's netmask and CIDR are not read (nothing uses them).
- A logs zip's compressed bytes are a raw deflate stream (level 6) from `flate2`, not the bytes of
  the zlib in Electron's Node. Every reader gets the same data; the records around the data are
  yazl's, byte for byte.
- A logs zip that would need the ZIP64 format (an entry or the whole past 4 GiB, 65535 entries) is
  an error here; yazl writes ZIP64. Each file is cut to 50 MiB before it is compressed.
- Programs are found as Rust's `Command` finds them. Node (libuv) on Windows looks in the current
  folder before `PATH`.
- A traceroute's output is read as UTF-8 a chunk at a time, as Node's readline does, but a
  character split across two chunks is read whole here.

## Looks wrong in the original

- `tracert` and the default gateway's `powershell` are started without `windowsHide`: each opens a
  console window for as long as it runs (up to 9 s for the traceroute) when the launcher runs
  without a console. The port keeps this.
- `@xmcl/nat-api`: a router whose answer to the search has no `location`, or one that is not an
  `http(s)` address, makes `externalIp()` never settle (the error is thrown inside a promise's
  `then` whose result nobody holds). `getPortMappingPresence` then never returns, and with it
  Help > Network Diagnostics never answers. The port keeps this; the 12 s limit of a bug report
  still applies.
- `@xmcl/nat-api` prints the device's address with `console.log` on every check (kept as a line
  on standard output).
- `@xmcl/nat-api` reads the SOAP answer only under the prefix `s:`; a router that names its
  envelope `SOAP-ENV:` counts as having no UPnP.
- `@xmcl/nat-api`'s NAT-PMP client listens to one datagram only, and a datagram shorter than 12
  bytes throws inside Node's event handler (an uncaught exception in the main process). The port
  counts such an answer as none.
- `fast-xml-parser` turns a control URL such as `0123` into the number 123, and `0`, `0.0` and
  `false` count as no URL at all. The port does the same.
- `fs.utimes` of the launcher's Node on Windows cannot set a time past 2106 (it wraps at 2^32
  seconds); only the golden script met this.
- `getCgnatPresence`: a traceroute that was stopped after seeing two or more hops says "present",
  although it did not reach the address.
