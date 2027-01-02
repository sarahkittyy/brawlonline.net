# Online backend design

_Status 2026-10-06: complete design. Line references were checked by three read-only sweeps: the launcher, Dolphin plus the Rust extensions, and Brawlback. Some section 1 refs come from an earlier survey of Slippi's repositories._

Path prefixes: `L` = `refs/slippi-launcher`, `R` = `refs/slippi-rust-extensions`, `I` = `refs/slippi-Ishiiruka/Source/Core/Core`, `C` = `refs/slippi-ssbm-c`, `ASM` = `refs/slippi-ssbm-asm`, `OM` = `refs/openmelee`, `LAD` = `refs/ashebennet-ladder`.

New clones made for this doc (source only): `refs/openmelee` (panchaea/openmelee @ `bbbbff5`, 2022-11-27) and `refs/ashebennet-ladder` (AsheBennet/ladder @ `240500a`, 2026-09-20). openskill.js was cloned into the session scratchpad only, not into `refs/`.

---

## 0. Summary of recommendations

| Decision | Recommendation |
|---|---|
| Matchmaking server | **New Rust service** (tokio + `rusty_enet` or the `enet` C bindings) that speaks Slippi's `create-ticket` / `get-ticket-resp` ENet+JSON protocol byte for byte. Use openmelee **as a protocol reference only** (GPL-2.0, so we could take code, but it is a 2022 alpha with blocking bugs; see 2.3). |
| Accounts, codes, rating, reports, website API | **One Rust (axum + sqlx) HTTP service** backed by **PostgreSQL 16**, exposing a small GraphQL-shaped JSON API that mirrors the operations the Slippi launcher and Rust extensions call. One codebase and one language with the matchmaking server, and the matchmaking server shares the crate for types and play-key checks. |
| Auth | Self-hosted: Argon2id password hashes, opaque random session tokens for the launcher, and a separate long-lived **play key** for Dolphin, exactly as Slippi does. Email is optional at the friends-only stage (see 3). |
| Rating | **Elo, no rank tiers** (user decision 2026-10-08, see 4.3): standard Elo on Slippi's 0-2500-ish range, start 1400, high K for the first sets. Replaces the earlier recommendation, OpenSkill (Weng-Lin) with a scaled ordinal and Slippi's tier table. |
| Replays | Object storage on the box's disk (MinIO or plain files behind signed URLs). The client gzips and PUTs, like Slippi. |
| Website | Server-rendered pages (askama/minijinja templates) from the same axum service: sign-up, login, profile (code, rank), leaderboard. No SPA. |
| Relay | **Yes, add a minimal UDP relay** (TURN-like, ENet-agnostic) as a fallback only. Slippi has none and CGNAT users simply cannot play; with a tiny friends group, one CGNAT friend blocks the whole project. |
| Hosting | One OVH Debian box: systemd units (no Kubernetes), Postgres from Debian packages, Caddy for TLS, restic backups off-box, Prometheus node exporter + a `/metrics` endpoint per service. docker-compose for local development and the harness only. |

**Top risks** (details in section 8):
1. **Session start model (5.1).** Brawlback Gen 2 rolls back the *whole machine* from `scBoot`, using Dolphin's netplay lobby. Slippi's UX starts the online session *mid-game* at the CSS. **Recommendation:** an Orca-style host→guest keyframe at connect (with our own delta transfer) for release, and a synchronized reboot as the Phase-1 interim. Do not use Slippi's gameplay-only approach, which Brawlback Gen 1 never got working.
2. **NAT.** There is no relay in Slippi. CGNAT and symmetric-NAT users fail silently. Mitigation: hole-punch exactly like Slippi, plus a relay fallback.
3. **Trust in client reports.** Ranked results come only from clients. Slippi cross-checks both reports and keeps replays. We must do the same from day one of ranked, and reject results with banned states (section 6).

---

## 1. Inventory of Slippi's network interactions

Verdict column: **R** = replicate for parity, **A** = adapt, **D** = drop.

### 1.1 Auth and account creation (Firebase)

| Interaction | Where | Verdict |
|---|---|---|
| Email/password login `signInWithEmailAndPassword` | `L/src/renderer/services/auth/multi_account.service.ts:26` | **R** (own auth API) |
| Sign-up via callable `createUserNew({email,password,displayName})`, then login | `multi_account.service.ts:104-117` | **R** |
| Email verification, password reset, display-name update | `L/src/renderer/services/auth/auth.service.ts:107-182` | **R** for reset and rename; verification optional (3.3) |
| Up to 5 signed-in accounts (multi-account) | `multi_account.service.ts:1-19,47` | **R** (launcher-side only, cheap) |
| Firebase ID token as `Authorization: Bearer` on every GraphQL call | `L/src/renderer/services/slippi/slippi.service.ts:68-82` | **R** (our session token instead) |
| Rules acceptance `userAcceptRules`, `currentRulesVersion = 1` | `L/src/common/constants.ts:10` | **R** |

### 1.2 `user.json` lifecycle

- Written by the launcher (`L/src/dolphin/playkey.ts:5-9`, `L/src/dolphin/setup.ts:69-87`): `{uid, playKey, connectCode, displayName, latestVersion}`. Rewritten on every Play if it differs (`setup.ts:75-87`).
- Paths: Ishiiruka `%APPDATA%\Slippi Launcher\netplay\User\Slippi\user.json`, macOS `~/Library/Application Support/com.project-slippi.dolphin/Slippi/user.json` (`L/src/dolphin/install/ishiiruka_installation.ts:35-55,245-262`; mainline `mainline_installation.ts:35-56,255-258`).
- Dolphin's Rust `user` crate polls for the file every 500 ms (`R/user/src/watcher.rs:67,71`). It fetches chat messages and rank from `GET users-rest-dot-slippi.uc.r.appspot.com/user/{uid}?additionalFields=chatMessages,rank` (`R/user/src/lib.rs:23,373-421`), and **deletes user.json on logout** (`R/user/src/lib.rs:274-287`).
- **Correction from the launcher sweep:** the *launcher* never deletes `user.json`. `deletePlayKeyFile` (`L/src/dolphin/playkey.ts:11-17`) has no callers. The file is rewritten on Play only when its content differs, using a lodash `isEqual` check (`L/src/dolphin/setup.ts:75-92`). Deletion happens only from Dolphin's in-game logout (Rust, above) or on a reinstall.
- Legacy in-game login opens `https://slippi.gg/online/enable?path=<user.json path>` (`R/user/src/lib.rs:212-228`).
- Side files: `direct-codes.json` and `teams-codes.json` (recent codes, `R/user/src/lib.rs:100-110`). They are local only.

Verdict: **R**, with an identical schema so the Rust crate needs only new URLs. openmelee added `matchmakingHost` / `userDiscoveryUrl` fields to `user.json` (`OM/src/models.rs:289-305`). We should **not** do that: hosts belong in the build/config, not in a per-user file.

### 1.3 Connect-code assignment

- Prefix: 2-4 letters, `/^[a-zA-Z]+$/`, defaults to the first 4 letters of the display name (`L/src/renderer/lib/validate/validate.ts:26-44`, `L/src/renderer/components/activate_online_form/activate_online_form.tsx:41-45,94-104`). The server appends `#NNN` via GraphQL `userInitNetplay(codeStart)` (`L/src/renderer/services/slippi/graphql_endpoints.ts:181-194`).
- In-game maximum is 8 characters including `#` (`CONNECT_CODE_LENGTH 8`, `I/HW/EXI_DeviceSlippi.h:24`). Display name: 1-15 characters (`validate.ts:46-61`, `MAX_NAME_LENGTH 15`).
- Changing a code later is a one-time paid action on Slippi. **D** for the paid part; we allow one admin-approved change.
- **Our rule:** uppercase the prefix, then pick the lowest free numeric suffix from a random start in 1..999. Fall back to 4 digits only if 999 are taken. The total must stay at 8 characters or fewer, so a 4-letter prefix with a 4-digit suffix is not allowed. Codes are unique and immutable, and a deleted account's code is reserved for 90 days.

### 1.4 Matchmaking ticket protocol (ENet + JSON)

Client: `I/Slippi/SlippiMatchmaking.cpp`. Server: closed (`mm.slippi.gg`, dev `mm2.slippi.gg`, UDP **43113**, `SlippiMatchmaking.h:98-100`).

1. The game sends EXI 0xB4 FIND_OPPONENT: mode (1 byte) + Shift-JIS connect code (18 bytes) (`I/HW/EXI_DeviceSlippi.cpp:1916`).
2. Fixed-rules modes (ranked, unranked, party) require the ISO MD5 check first: "Cannot queue for this mode with a modded ISO known to desync" (`SlippiMatchmaking.cpp:284-307`).
3. The client binds a local UDP port `41000 + rand()%10000`, or the user's forced port, and **reuses that port for P2P**. Talking to the mm server opens the NAT mapping, and that is the hole punch (`:313-331`, comment `:321-324`; `SlippiNetplay.cpp:101-115`).
4. `create-ticket` (`:426-436`): `{type:"create-ticket", user:{uid, playKey, connectCode, displayName}, search:{mode, connectCode:[Shift-JIS bytes]}, appVersion, ipAddressLan:"a.b.c.d:port"}`. The reply `create-ticket-resp` may carry `error`, which is shown in-game.
5. `get-ticket-resp` (`:473-660`): `{matchId, isHost, players:[{uid, displayName, connectCode, port(1-4), isLocalPlayer, ipAddress, ipAddressLan, chatMessages[16], rank{...}, isBot}], stages:[ids], items, latestVersion}`.
   - If both players share an external IP, the LAN address is used (`:590-609`).
   - `isHost` is the decider.
   - The default stage list applies if `stages` is missing (`:625-641`).
   - `matchId` containing `mode.ranked` marks ranked (`:651`).
   - openmelee builds `matchId` as `mode.<mode>-<rfc3339>` (`OM/src/matchmaking.rs:281-284`).
6. The client disconnects from mm and ENet-connects to every peer from both sides at once. In 1v1, a failure **requeues** (back to step 3). In teams it shows "Could not connect to players: …" (`handleConnecting` `:810-909`).
7. There is no relay. User options are "Force Netplay Port" and "Force LAN IP".

**Ours: a UPnP mapping of the port (2026-10-12).** A router that gives every destination its own source port (endpoint-dependent mapping, "symmetric NAT") breaks step 3: mm sees a port that the router keeps open only for mm, so the peers' packets are dropped, and its own packets reach the peer from another port, which a router that filters on the sender's port drops too. Such a player connects only to peers whose router lets in any port of an address it sent to. Seen in prod: a player's local ports 50590, 46463, 47714 reached mm as 42831, 62131, 42910; every Direct, room and Unranked attempt against port-preserving peers timed out on both sides, and one Unranked opponent worked. So before contacting mm, `Matchmaking::StartMatchmaking` asks the router to forward UDP `port` to this machine's `port` (`Common::UPnP::MapUdpPort`: miniupnpc's `UPNP_GetValidIGD`, then `AddPortMapping` with a 2 h lease, or a permanent one on error 725). A mapping made before the first packet also makes most routers keep the port for what the machine sends from it (miniupnpd adds a `MASQUERADE --to-ports` rule), so mm sees the port the peers can reach, and nothing changes on the server. The discovery (about 2 s) starts at boot (`GameBridge::Reset`); a search waits for it at most 2.5 s. The previous search's mapping is removed at the next one and at exit. `[Online] UPnP = False` turns it off; it is skipped for mm on 127.0.0.1 (the harness). Other Games rooms' sessions (`Rollback/MachineSession.cpp`) made no mapping until 2026-10-28; since 2026-10-27 they log where mm saw their probe against their socket's port ("room: the server sees this player at ... (UDP port N[, UPnP-mapped][; the router changed the port])"). Since 2026-10-28 (bug report #183) a room's session maps its socket's port the same way, at the start of its net thread before the probe or any connect leaves the socket (`MapRoomPort`: same 2.5 s wait, same `[Online] UPnP` switch and skip for mm on 127.0.0.1), and removes it when the session's network stops (`StopNetwork`; `UnmapUdpPort(port)` leaves a later search's mapping alone). #183: TEST#709 and AIR#23 played five Unranked games together (prod mm, 2026-10-28 23:12-23:43 UTC), and 90 minutes later TEST#709 joined AIR's vBrawl room and neither side heard the other ("no link to player 1 (AIR#23) ... 30 attempts from here (latest: no answer), 0 hellos"), as in #175's two rooms; OHM#217, who had just played four P+ room games with AIR, stalled in the same room. The same pairs connect through Unranked's connect and not through the room's, and the mapping (and the low-port punch below) is what the room's lacked. AIR's own log was not available, so which of the two their router needs is not known. Harness: `test_mods_room.py::test_room_sessions_map_their_port_with_upnp`. Bug report #174 (2026-10-27): a player whose router gave every destination its own port (UPnP at `:2189/ctl/IPConn`, pfSense's miniupnpd, whose outbound NAT changes ports despite a mapping: their Unranked matches reached mm from 43971, 14630, 20622, 20834 and 17526, none of them in 41000-50999) reached none of five players in four rooms; a mapping would not have helped, a static-port outbound NAT rule on their router or a relay would.

**A router that loses its mappings gets no more (2026-12-31, bug report #1215).** TAU#436's router (UPnP at `:5431/control/WANIPConnection`) takes a mapping with a 2 h lease and has none when it is removed 44 s or more later (an error number UPnP does not have, 33 of 33 in their logs, "UnknownError"; the ones removed within 18 s were still there). Of their 26 logged sessions, 7 of the 10 that began 61-86 s after the mapping went silent both ways 14-24 s in, while the server's connection stayed up; none of the 8 that began earlier (0-53 s) and none of the 8 that began later did in their first minutes. Not proven, as nobody saw the router's tables: it drops the port's rule and the young connection with it, and the two sides' next packets no longer meet on one port. That router keeps the port without a mapping (network.txt: "NAT type: normal"), so a mapping only does harm there.
- `Common::UPnP` counts the removals that find no mapping (error 714, or a number UPnP does not have, within the lease); two in a row and `MapUdpPort` maps nothing on that router, over NAT-PMP neither. A removal that works after 2 minutes or more starts the count again. Of 1,200 bug reports' logs, two players' routers did this twice in a row.
- `[Online] UPnPLosingRouter` keeps the router's control URL for the next start. If the server then sees another port than ours, the router needs a mapping after all, and gets them again.
- Logs: `UPnP: the router lost 2 mappings in a row ...`, then `UPnP: UDP port N is not mapped: this router loses its mappings`. Harness: `test_online.py::test_router_that_loses_mappings_gets_no_more`.

**NAT-PMP when the router does not answer UPnP (2026-11-06, bug report #239).** BOW#155 (Linux, CachyOS) reached two players behind one internet address in a P+ room and never the third: their router changed the port of every destination (local 46898, 47006, 41999 reached mm as 36389, 43087, 32626), "UPnP: no router with UPnP found", and QUIL#236's router let in only the port it sent to ("Heard: nothing ... our connect unanswered" on both sides, three rooms), while BOCT#337, at the same internet address as QUIL#236, connected. network.txt said "UPnP: no answer, NAT-PMP: the router answers". A router can have only NAT-PMP on (miniupnpd's `enable_upnp=no`, Apple's routers, some ISP gateways), and a firewall on the machine (ufw, firewalld) drops UPnP's answers, which come back to a multicast search and are not matched as replies. So `Common::UPnP` also asks the default gateway over NAT-PMP (RFC 6886, `Common/NatPmp.cpp`: the gateway from `/proc/net/route`, `GetBestRoute`, or the route sysctl on macOS; UDP to its port 5351, retries 250/500/1000 ms). The probe starts with UPnP's discovery at boot and is used as soon as the router answers it: UPnP's discovery takes 8 s when nothing answers (miniupnpc asks for four device types, 2 s each), and a search does not wait for it then. `MapUdpPort` uses UPnP if it found the router (and it took the mapping), else NAT-PMP: same port asked, 2 h lease, removed like a UPnP one. miniupnpd adds the same rules for both, the outbound `MASQUERADE --to-ports` included. A router refusing NAT-PMP (an ICMP port unreachable) ends the probe at once. Logs: `NAT-PMP: router at <gw>, internet address <ip>` (or why not), `NAT-PMP: mapped UDP port N (7200 s)` (or the router's other port), `NAT-PMP: removed the mapping ...`; Matchmaking's and the room session's "UPnP-mapped" also stand for a NAT-PMP mapping. Checked in WSL network namespaces: a host behind a `MASQUERADE --random-fully` router running miniupnpd 2.3.11 with NAT-PMP only, a peer behind a port-preserving router that drops unsolicited packets, a rendezvous server between them. Without the mapping neither heard the other (mm-side port 51866 for local 40401); with it mm saw the local port and both connected, and no mapping was left on the router afterwards. A router that changes ports even for a mapped one (#174's pfSense) is not helped, as with UPnP.
- The log says what happened: `UPnP: router at … for <lan>, internet address <ip>` (or "no router with UPnP found", or that the internet address is private, i.e. another NAT above the router, where the mapping cannot help), `UPnP: mapped UDP port …` or why the router refused, and on every match `[Matchmaking] The server sees us at <ip:port> (port <local>[, UPnP-mapped][; the router changed the port])`. "The router changed the port" with "UPnP-mapped" means a router that changes ports even for a mapped one: only the relay (2.7) helps there.
- Checked with network namespaces in WSL (a symmetric `MASQUERADE --random-fully` router with miniupnpd, against a port-preserving router that only lets in replies): without the mapping neither side hears the other; with it, mm sees the local port and both sides connect. A router that changes ports despite the mapping still fails, and telling the peers the mapped port instead of the observed one only half works there (conntrack entries collide), so the server does not do that. Harness: `test_online.py::test_direct_match_maps_the_port_with_upnp` (a fake IGD, `ppharness/fake_igd.py`, on the LAN address; mm on the LAN address: the mapping is made before mm sees the port, retried with a permanent lease, and removed at exit); `test_direct_match` checks that mm on 127.0.0.1 gets no mapping.

**Ours: a network the player chooses, such as a VPN (2026-10-22).** A player behind a NAT that no hole punch gets through (CGNAT) asked to play a friend over ZeroTier. Slippi's rule (step 5) never helps there: the two have different external IPs, and the LAN address each sends is the adapter toward mm, not the VPN's. The launcher's Settings > Game > "Network for online games" is Automatic (default) or one of the PC's IPv4 addresses (`os.networkInterfaces()`, adapter name and address; loopback and 169.254.x left out; a chosen adapter that is down stays listed as "(not connected)"). The launcher keeps it as `a.b.c.d/prefix` and writes `[Online] ForceLanIP = True`, `LanIP = a.b.c.d/prefix`; Automatic clears them again only when `LanIP` has a prefix, so a hand-set Force LAN IP stays. `Config::GetChosenNetwork` reads it: the address is sent as `ipAddressLan` (port as before), and the prefix gives the network (prefix 8-30; Tailscale's /32 in 100.64.0.0/10 counts as that /10). In Direct and rooms (`Mode::Direct`, `Mode::Teams`), a player whose `ipAddressLan` is on that network is connected to at that address, before the same-external-IP rule. Both players have to choose the network: someone who did not sends their usual LAN address, which is not on it, so both sides keep to the internet addresses, and each side's choice is the same. Unranked and Ranked keep Slippi's rule, because strangers' VPNs can number their networks alike. Brawl Mods rooms do the same (`MachineSession.cpp` `SendProbe` sends the chosen address as `lan`, `SetRoom` uses a member's `lan` on the network). Nothing changes on the server, and a peer that sees an address it cannot reach fails the connect as before (no fallback to the internet address). The home LAN chosen (the adapter toward the internet, 2026-10-24, bug report #133: ZAFF#210 chose their Ethernet, `10.0.0.80/24`, and joined no REX room: never a "peer connected" from either host. A host whose own home LAN is 10.0.0.x too, as many routers number it, is dialled at that address on the joiner's LAN; mm does not log room members' LAN addresses, so the hosts' are not known) is as Automatic: `Config::GetChosenNetwork(internet_address)` gives no network when the chosen address is this PC's on the adapter toward the internet (`GetLocalAddress` toward mm in `Matchmaking.cpp`; `LanHost` toward a public address in `SetRoom`), so players are reached by Slippi's rule. A VPN that is the default route (a Tailscale exit node) counts as the home LAN too. The host choosing its home LAN broke a join the same way with the joiner on Automatic: the host dialled the joiner's LAN address, the joiner's connection reached the host but is not the one kept (both keep the lower slot's, the host's), so neither had a link. A Brawl Mods room's log now says where each member is reached and why (`room: player N (code) is reached at host:port (internet | LAN: ...)`), and a member with no link after 10 s and 30 s gets a line with this side's attempts, how far the latest got and the hellos that came on the connection not kept (`LogNoLink`). Not handled: one player on the VPN who shares an external IP with a player who is not (same home): the other is given the VPN address and cannot reach it.

**Ours: the chosen network's adapter carries the game (2026-12-27, bug report #1096).** Until now "Network for online games" only changed the LAN address told to the others; where packets go was left to the system's routes. UZEM#711 plays from Russia with a VPN app that adds an adapter (172.19.0.1) and routes everything into it: with Dolphin excluded from the VPN the app still carried the game's packets, sent them on from a port of its own, and hid the router from the game's UPnP search (the launcher's, which asks on every adapter, found it). SEX#39's NAT changes ports too, and none of the pair's 34 matches connected. Choosing their Ethernet did nothing.
- Now, when the chosen adapter is another one than the system uses toward mm (`Online/ChosenAdapter.h`), the search, the game's link to mm (rooms, chat), the P2P connect, the match, the manual port's check, IPv6 and Other Games rooms' sessions all send from it (`Common/NetworkAdapter.h`: `IP_UNICAST_IF` on Windows, `SO_BINDTODEVICE` on Linux, `IP_BOUND_IF` on macOS; the sockets stay bound to any address), and UPnP and NAT-PMP ask the router behind it. In every mode. The adapter is then the home LAN: players are reached as with Automatic, not on its network (bug report #133). The launcher, and the game's web requests, go as the system routes them, so a VPN the player needs for those can stay on.
- A friends' network (ZeroTier, Tailscale, Hamachi) is chosen in the same place and does not lead to mm, though some of those adapters have a default route that leads nowhere. So the adapter counts only once mm took an ENet connect through it: asked at boot, off the searches' path, for up to 3 s; after a no, again in the background once a minute at most; after a search or the link lost mm, again. Without that answer, or with the adapter not connected, everything is as before, friends on the chosen network included.
- Opponents see the address of the adapter chosen, so a player who picks their Ethernet with a VPN on shows their home address; it is their choice. Automatic never leaves the system's routes.
- Not handled: a VPN app that blocks everything outside its tunnel (a kill switch): mm does not answer through the adapter, and the game goes through the VPN as before.
- Checked with the game's own search and connect (`Matchmaking`) in network namespaces: a VPN adapter as the default route and a port-changing NAT at its exit, a home router with miniupnpd, a friend behind a router that changes ports and lets in only what it sent to. Automatic never connects ("Heard: nothing", as in the report); with Ethernet chosen, UPnP maps the port, mm sees the home address and they connect; an adapter with a dead default route is not used; two players on one friends' network connect over it. On Windows, with this PC's own adapters: a socket set to Ethernet no longer reaches a server the system routes elsewhere, and mm answers through Ethernet but not through Tailscale's or Hyper-V's. Not run with a real VPN app. dolphin.log: "Network for online games: ...".

**Ours: a connect token for NATs that change the address (2026-10-22, bug report #109).** Slippi accepts a peer's connect only from the IP the server saw it at (any port: "their internet will switch the port"). Some carriers' NATs give each destination its own public address as well as its own port: a player's five searches reached mm from five addresses in 170.83.118.0/24. Against a peer whose router lets in any sender (the peer's connect to the address mm saw is dropped, but ours gets through), our connect was answered, so our side went on into the session, while the peer's game dropped it as "a connection from an unknown address" and searched again 8 s later (mm's log: IWAS#337 and YOSH#397 back in the queue 8 s after the match), and ours gave up after 20 s ("never heard from P2"). Now every P2P connect carries ENet's connect data (Slippi sends 0): `ConnectToken`, an FNV-1a hash of the match id and the sender's port and address as the server saw them, which both sides have from `get-ticket-resp`. A connect from an address that matches no player is taken as the player whose token it carries, logged as `P<n> <code> connects from <addr>, not the <addr> the server saw ...`. Both players need this build: an older one sends 0 and is dropped as before. The session after it uses the address the connect came from (`connected`), as for a changed port. Not handled: a pair whose NATs both filter on the sender (the player's other attempts: neither side heard anything); only a relay helps there.

**Ours: punching the low ports (2026-10-23, bug reports #115, #122, #123).** Some carriers' NAT keeps a player's own port toward mm but gives every other destination a port from the bottom of the range: KZH#419 (166.114.170.169) reached mm from 45491, 44999, 49442, ... and every peer heard them from 1024. Peers whose router lets in any port of an address they sent to connected (their connect from 1024 got in); Hero and RED, whose routers let in only the ports they sent to, never heard anything, and kz never heard them (their connect went to the port mm saw), so every room game with both failed with `room pair could not connect`. Now, while a peer at its internet address has not connected, the connect sends a 1-byte datagram from the P2P port to ports 1024-1031 of its address once a second (`PunchLowPorts`); that opens our router for their 1024, and their connect's next resend gets in, taken as theirs by address as Slippi does. ENet drops anything shorter than its header, so an older build on the other side ignores the datagrams and needs no update. Not to LAN or chosen-network addresses. Other Games rooms' sessions do the same since 2026-10-28 (bug report #183), with each connect attempt to a member at its internet address (`Common::ENet::PunchLowPorts`, shared by both), and log a link that came from another port than the room gave ("peer N connected (host:port, heard from port P)"). A NAT that picks a random port per destination is still unreachable for such a peer (only a relay helps).

**Ours: opening our router before the connect (2026-11-22, bug report #325).** Each side waits a round trip to mm (the disconnect) between the get-ticket-resp and its first packet to the peer, so the side with the shorter round trip starts first, by a few ms to tens of ms. Some routers, when a peer's packet comes in before they have sent anything to that peer, keep that pair of ports shut for the whole connect: TEST#709 and OHM#217 (both Japan, port kept, ~190 ms to mm) failed 20 of 23 room games with "Heard: nothing", 5 sent and 0 received, while each connects to others; in TEST's log every try whose first connect left within 1.922 s of mm's `room matched` connected and every one at 1.933 s or later failed. Now, as soon as the match is known and before the disconnect, the connect sends a 1-byte datagram with IP TTL 2 from the P2P port to every peer (`Common::ENet::OpenOurRouter`, Dolphin's TraversalClient starts its TTL at 2 too): it opens our router toward the peer and dies at the next hop, so by the time either side's real connect leaves, both routers have sent toward each other. A double NAT or carrier NAT beyond hop 1 is not opened by it (as before). Not to this machine. Other Games rooms' sessions do it too since 2026-12-04, with the order changed so the newcomer's connect goes first (bug report #473, `docs/design/brawl-mods.md` "Who sends first").

**Ours: a DS-Lite player lets the peer's packets in first (2026-12-17, bug report #800).** A DS-Lite line's router has no IPv4 internet address of its own; its IPv4 goes through a tunnel to the ISP's carrier NAT (the AFTR), which the TTL-2 opener does not get past. DRYX#699's AFTR gives each destination its own port (the launcher's check: symmetric), so their packets reach a peer from a port it never saw, which its router drops, and once theirs have gone out, the peer's to the port mm saw are dropped too: every Direct and room try with an AT&T player in the US and a Tajik carrier-NAT player failed ("Heard: nothing", 0 received) at about 100 ms to mm. With a video upload filling their line (241-252 ms to mm, their packets queued before the AFTR) both peers connected; at 192 ms only the nearer one did. A peer's packet that reaches the AFTR before any of theirs is let in, and their answers leave from that port. Now a player whose port changed, with no UPnP mapping, and whose router answered UPnP without an internet address (`Common::UPnP::RouterHasNoIPv4Address`, `m_carrier_changed_port`) holds its connect and low-port punches toward a peer's internet address until that peer is heard or connects, or `PEER_FIRST_MS` (1 s) passes, then connects as before. The peers need no update. Other carrier NATs (a router with a private internet address, or no UPnP) keep the old order: one that drops a peer's early packet would then wait the second for nothing. Other Games rooms (`MachineSession.cpp`) are unchanged. dolphin.log says "our connect to ... waits up to 1000 ms for theirs to reach us" and then "Heard" or "Nothing yet from" the peer.

**Ours: a failed connect is tried again in the other order (2026-12-23, bug report #990).** The TTL-2 opener does not reach a carrier NAT past the home router. If a peer's packet gets to a Linux-type one before ours to that peer has left, ours get a new port, the peer's router drops it, and neither side hears anything. Each side starts when mm's answer reaches it, so the side nearer to mm is early on every try: VELV#391 (home router, 121 ms from mm) and RAV#65 (carrier NAT, Greece) failed 10 of 10 room games while a third player with an open port connected to both. Prod's room pairs, 2026-12-21 to 23: 0.3% of the connects fail with no failure right before, 43% after one, 89% after four or more. Each game now counts its failed connects in a row per player (`s_failed_connects`, until it is closed), and `ConnectOrder.h` picks the one of the two that holds its connect and low-port punches as the DS-Lite player above does: after one failure the player whose port was kept (the lower connect code if both or neither were), after two the other, from the third on by the match id. A first try is as before. Both players need the update; if only one waits or neither does, the try is as before or up to 1 s later. Other Games rooms (`MachineSession.cpp`) are unchanged. dolphin.log says "N failed connect(s) in a row with ...".

**Ours: opening our router for a peer's whole block of ports (2026-12-27, bug report #1095).** Many carrier NATs give each player a block of ports and send to every destination from another port of it. The port mm saw is then not the one the peer hears, and a peer whose router lets in only the ports it sent to never hears the player: JURG#716's queue matches of 2026-12-27 failed 25 of 28 times and their room try with a friend too ("Heard: nothing"), and mm saw all 28 ports in 35840-36863. Over four days about 190 players stayed within such a span (156 of them in one aligned block of 1024), and their queue matches with players whose port is kept failed 11-13% of the time, against 2.4% between two of the latter. Now, when a peer's port was changed on the way (mm's differs from its LAN address's) and it has not connected 700 ms into the connect, the connect sends a 1-byte datagram from the P2P port to each port of the aligned 1024 around the one mm saw (`PortBlock.h`), 128 at a time. Their IP TTL is 3: they open our router, and a modem that is a router too, and never reach the peer. The peer's next connect resend gets in, whichever port of the block it leaves from, so only the player with the ordinary router needs the update. After a failed connect with that player they leave at once, before the peer's first packet, for the routers of bug report #325, which shut a port pair when a packet comes in first. Between network namespaces with such a carrier NAT: 0 of 3 without, 3 of 3 with, also behind two home routers; with a #325 router 0 of 3 on the first try and 3 of 3 on the retry. It does not help when both players' NATs change ports per destination, when the block is wider or not aligned, or behind a carrier NAT of our own past hop 2; those still need a relay. Not in Other Games rooms (`MachineSession.cpp`) yet. dolphin.log says "'s NAT changes its port: opened our router for ports".

**Ours: a port the player forwards by hand, "Manual Port Forward" (2026-12-25).** One player with an open port is enough: a friend on a campus network, a VPN or a carrier's NAT sends to it from any port and is let in. UPnP and NAT-PMP do this by themselves where the router answers them; the setting (Settings > App Settings > Advanced; `[Online] ForceNetplayPort`, `NetplayPort`) is for the routers that don't.
- **It can only add.** The port is used only after a check shows it open, before each search and each Other Games room; else the search goes as with the setting off (a random port, UPnP). In use by another program: the same, with "Manual port set but in use" on the screen (Slippi's setting, ours until then, could not search at all: "Failed to create mm client"). A 2v2 party's pair room keeps a random port, as the search beside it has the forwarded one.
- **The check** (`common::port_check`, `mm/src/port_check.rs`, the core's `Online/PortCheck.cpp`, the launcher's `port_check.rs`): the game listens on the port, sends nothing from it, and asks mm from another socket (`BOPC`, version, port, token, zeros to 128 bytes, to mm's ENet address; taken out before ENet reads it). mm answers that socket and sends the token to the port, only ever at the address that asked, 30 requests per address in 10 s. The token arriving is the proof. mm sends it from a port of its own, not 43113: a router that keeps ports lets 43113 in for a while after any search from the forwarded port, forward or none (seen in network namespaces). A router that lets in any port of an address it sent to can still pass without a forward, soon after a search; such a router lets peers in the same way. Open takes a round trip, closed 0.9 s, no answer (an older mm) 2 s.
- **Routers that change the port of what we send even with a forward** (pfSense and OPNsense by default; "a router that changes ports despite the mapping" above): the ticket's `openPort` (`mods-endpoint`'s in Other Games rooms) has mm give the others the forwarded port instead of the one it sees; the player's own entry keeps what mm sees (`mods-endpoint-resp`'s `port`). Their game then sends no opener and holds its connect up to 1 s, as with DS-Lite above: a packet of ours to a peer before its own came leaves an entry that shuts that peer's out of the forwarded port, or has its router give it another port. In network namespaces (Python stand-ins for the two games, a router with `MASQUERADE --random-fully` and a DNAT rule): the friend aimed at a port that is not forwarded never connects (0 of 12); at the forwarded one always (12 of 12), whether their router keeps ports or changes them, with or without a carrier's NAT. Not run with two real games behind such a router.
- The launcher's icon is its own check, one at a time, when Settings opens, the setting changes or the game closes (never while a game is open: it has the port). The game's answer is the one it plays by: Windows' firewall has rules per program.

**Ours: IPv6 beside IPv4 (2026-11-11: many players are behind carrier NAT or odd setups, so each connection tries both and uses IPv4 when it works).** About 47% of the launcher's API requests come over IPv6 (prod nginx log, 2026-11-11: 1.42M of the last 3M requests, 1108 IPv6 /64s beside 1802 IPv4 addresses), and IPv6 has no NAT: the address and port mm sees are the ones a peer can reach, so the port-changing and carrier NATs above (#109, #115, #174, #223, #239, #248, #259, #275, #276) do not stand between two players who both have IPv6, only their stateful firewalls, which a connect from both sides at once opens. Slippi has no IPv6 (its ENet is IPv4 only, and so was ours). IPv4 is left exactly as it was: every player still needs IPv4 and talks to mm over it, every P2P connect still tries IPv4 as before, and IPv4 is used whenever it connects; IPv6 is only added beside it.
- **ENet** (`Externals/enet/ipv6`): upstream's platform file (`enet/win32.c`, `enet/unix.c`) is compiled with its socket and address functions renamed to `enet_v4_*`; `enet_ipv6.c` defines the real names, which call upstream's for any socket that is not one of ours, and do IPv6 for sockets made by `enet_socket_create_ipv6` / `enet_host_create_ipv6` (`IPV6_V6ONLY`). An IPv6 address is a handle in `ENetAddress::host` (240.x.y.z, reserved space no internet host sends from; at most 65535 addresses, a full table only refuses new senders), so ENet's protocol code and ours compare and store addresses as before. `Common::ENet::HostText`/`EndpointText` print them. `ENET_BRAWL_IPV6` is defined only with the bundled ENet (a system ENet builds without IPv6). Unit test: `ENetIpv6Test` (also run on Linux in WSL from a scratch build of the same files).
- **mm** (`common::probe6`, `MM_LISTEN6`): an IPv6-only UDP socket of its own beside `MM_LISTEN`. A game sends `BOP6`, version, a token, zero padding to 48 bytes; mm notes the token's address (`Input::Ipv6Probe`, kept 15 min, at most 50000 tokens, 30 probes per /64 per 10 s, only global unicast addresses: 2000::/3 without 6to4, Teredo and documentation; ::1 only for a listener on ::1) and answers with the address it saw (23 bytes, smaller than any request). The token is a `create-ticket`'s new `ipv6Token` (32 random hex characters, sent to mm only) or a Brawl Mods member's endpoint token. `get-ticket-resp` players get `ipAddress6` (`[ip]:port`, looked up again at the match if the probe came after the ticket; room and pair-room tickets at their ticket), and `mods-state` members `endpoint6`. Without a probe, nothing: no key at all in the JSON, so older games see exactly what they saw.
- **The game's search** (`Online/Ipv6.h`, `Matchmaking::StartIpv6`): with `[Online] IPv6` on (the default), the gameplay (or the harness's record) backend, a server name for IPv6 (`Config::GetMatchmakingHost6`: `MatchmakingHost6`, else ::1 with the dev server, `mm6.brawlonline.net` for ours, so `mm.brawlonline.net` stays IPv4 only, nothing for a server given as an IPv4 address), its AAAA record (looked up in the background from boot, as UPnP's discovery; a search waits at most 250 ms), and a global IPv6 address toward it (a UDP "connect"), the search binds that address and its port and sends the probe three times before mm's ENet connect, again with the ticket and every 20 s while it waits. The connect (`HandleConnecting`) then runs a second ENet host on that address and port and connects to every player with an `ipAddress6` at the same time as over IPv4, with the IPv4 loop unchanged except that it does not block 500 ms in `enet_host_service` (both sockets are waited on instead). A player is taken over IPv4 whenever IPv4 connects; over IPv6 only once IPv4 has had `IPV4_FIRST_MS` (2 s: 99% of prod's IPv4 connects in bug reports took under 552 ms, the longest 4.1 s). `Match::connected` then holds the IPv6 address, `remotes6`/`local_ip6` the IPv6 side for the session, and `P2PLink` releases both hosts together. A failed connect logs an IPv6 line beside IPv4's.
- **The gameplay session** (`Rollback/UdpSocket6.h`): an IPv6 socket beside the IPv4 `sf::UdpSocket` (an `sf::Socket`, so the session's selector waits on both; its addresses are the handles as `sf::IpAddress`). A player with both has `ip6`/`port6` (only exactly that address counts) and is sent to on one path at a time: every 250 ms each side sends a 2-byte `K` note over both paths saying which of the other's it hears (within 1 s); IPv4 counts as working both ways when something came over it within 1 s and the last note says ours arrive. IPv4 going quiet moves that player's packets to IPv6 if IPv6 works so; IPv4 working again for 3 s (doubled for every two switches, at most 60 s) moves them back. So a carrier NAT that stops passing a pair's IPv4 mid-match costs about a second (1.4 s in the harness) instead of the match, and a pair that started on IPv6 moves to IPv4 if it comes up. Players without IPv6 get no notes and nothing changes for them (and old builds never get IPv6 addresses).
- **Other Games rooms** (`MachineSession.cpp`): a second ENet host on the IPv6 address and the session's port (`StartIpv6Host`), the IPv6 probe with the endpoint token beside every `mods-endpoint`, and a connect attempt to a member's `endpoint6` beside each IPv4 one. Both sides must keep the same connection, so the lower slot decides: an IPv6 connection's hello waits (`cand6`), the lower slot keeps it once its IPv4 connection had no hello within `IPV4_FIRST` (2 s) of that connection's hello (not of its first attempt: a joiner turns up seconds after its slot, once its game booted) and tells the other side (`keep6`, a control message older builds never get), and a link over IPv6 stays for the session (a later IPv4 hello idles like an unkept connection). With IPv4 kept, the lower slot drops its IPv6 connection.
- **Logs**: `[Matchmaking] IPv6: probing the server at [..]:43113 from [..]:port`, `IPv6: the server sees us at ..`, `P2 .. : IPv6 [..]:p (tried beside IPv4)`, `IPv6: connected to .. after N ms`, `Connected to P2 .. at [..]:p (IPv6: IPv4 did not connect)`, `IPv6: no connection to .. either`; why IPv6 was not used (`IPv6: not used (no IPv6 route to the server)`, `.. not one the internet can reach`, `no address for the server's IPv6 listener`), and `P2 .. has IPv6 but this PC has none` when only the other player has it; the session's `gprb: IPv6 on [..]:p beside IPv4`, `IPv4 to P2 .. went quiet; its packets go over IPv6`, `.. works both ways again`; the room's `IPv6: on [..]:p beside IPv4`, `room: player N (..) is also tried over IPv6 at ..`, `peer N connected over IPv6 (..; IPv4 .. did not connect)`.
- **Tests** (`harness/tests/test_online_ipv6.py`, IPv4 on 127.0.0.1 and IPv6 on ::1, `OnlineBackend(ipv6=True)` puts `MM_LISTEN6` on [::1]): IPv4 connects and is used though both have IPv6; IPv4 blocked (`PPR_TEST_P2P_BLOCK`, `*` for everyone) connects over IPv6; both blocked (`PPR_TEST_P2P_BLOCK6` too) fails as before; mm without IPv6, and a game with IPv6 off, are IPv4 alone; an Other Games room keeps IPv4, and joins over IPv6 with IPv4 blocked; a whole Direct match over IPv6; IPv4 cut mid-match (`PPR_GPRB_TEST_DROP_IPV4_FILE`, `PPR_GPRB_TEST_DROP_IPV4_AFTER_MS`) moves both to IPv6 in 1.4 s and back after it returns. `PPHARNESS_MM_IPV6=1` turns the listener on for every backend (tests that block IPv4 on purpose then connect over IPv6). mm: `engine` and `server` unit tests for the probe, `ipAddress6`, rooms and `endpoint6`.
- **Not handled**: a pair where only one has IPv6 (the relay, 2.7, is still the only help there); a firewall that drops IPv6 both ways even for a connect from both sides; the whole-machine netplay fallback backend (IPv4 only); spectating (through mm). Prod needs `MM_LISTEN6` and the `mm6` AAAA record (`server/deploy/PROD.md`).

**Ours: a spare port when a router stops passing what comes in (2027-01-01, bug reports #1215 and #1244).** TAU#436's matches went silent 10-24 s in, against many opponents, while the server answered and the next match was fine. #1215 blamed the router dropping our UPnP mapping, and the game stopped making mappings on such a router; on 0.2.83, with none made, two more matches ended the same way. Their speed reports show what it is: in 12 of 16 such matches the opponent ran about 10 frames further and its wait ended with TAU's leave, so TAU's packets still went out and only what came to TAU was lost. Over all players (2026-12-18 to 2027-01-01), 1,019 matches ended in 7 s of silence with a report from both sides, and 316 of them have that one-way shape (the rest mostly stop on both sides within 2 frames); some of those are a sender whose own line died, which this does not help. So in the gameplay session (`UpdateSpare` in `GameplaySession.cpp`) a player who has heard nothing from another for 1 s opens another UDP port and asks for that player's packets there: an `N` datagram (4 bytes: the port, and whether the packets come there), every 100 ms from the old port, which still gets through, and from the new one, which opens the router. The other sends to both ports until the `N` says its packets arrive, then only to the new one, and this player sends from it too. Asked only from the player's known address, and only the port can change. Nothing on the new port for 3 s (a router that changes ports, a line that is dead both ways): given up, both as before, and GekkoNet's 7.2 s ends the match as ever. Both players need a build with it: an older one and a Wii ignore `N` (the PS3 port was not checked). Why TAU's router does this is not known, and the fix has not been seen on it. Logs: `nothing from P1 for 1003 ms: asking it to send to our port N`, `P1's packets come on our port N, M ms after it was opened`; the other side `P2 does not hear us on its port X: our packets go to its port N too`, `P2 hears us on its port N`. Status: `peers[].spare_port`, `moved_port`. Test: `test_online_ipv6.py::test_match_goes_on_over_a_spare_port` (`PPR_GPRB_TEST_DROP_IN4_FILE`). **Corrected 2027-01-02 (bug report #1302, 0.2.85).** Two mistakes together ended pair rooms, 2v2 and room games. A player's first datagram confirms its address but set no time, so it counted as silent since ever (log: `nothing from P2 for 801567458 ms`) and sessions of more than a 1v1 began with a spare port on both sides (in a 1v1 the joiner knows the host's address from the start, so only the host did). And the `N` that says "your packets come here" went only to the port the other had asked for, which behind a NAT that changes ports never gets anything: the other gave our spare port up after 3 s and took nothing more from it, while we sent from nowhere else. Now the first datagram counts, that `N` goes to both ports until the asked-for one is proven, and a port given up is taken back when such an `N` comes late. Test: `test_a_spare_port_that_gets_nothing_does_no_harm` (`PPR_GPRB_TEST_SPARE_DEAD`).

Findings from the Dolphin sweep (Ishiiruka @ `60f7b63`; mainline line numbers are close):
- **No region, ping or latency field exists anywhere in the mm protocol.** The only message types are `create-ticket`, `create-ticket-resp` and `get-ticket-resp` (`SlippiMatchmaking.cpp:26-28`). The only ping in the code is the P2P ack round-trip (`SlippiNetplay.cpp:428-433`). Slippi must infer region server-side, presumably from the source IP; there are three leaderboards (NA, EU, Other; Upcomer). We do the same with an offline GeoIP DB (2.3).
- **The client waits indefinitely for a match.** `get-ticket-resp` is polled in 2000 ms windows with no overall cap (`:480-493`). Only an mm disconnect ends the wait ("Lost connection to the mm server"). The server owns ticket expiry, so our 10-minute ticket TTL must send `get-ticket-resp {error}` rather than silently drop.
- **Other client timeouts:**
  - mm connect: 20 × 500 ms ≈ 10 s (`:358-373`);
  - `create-ticket-resp`: 5000 ms (`:440-446`);
  - ISO-hash wait: about 5.5 s (`:289-300`).
- **The P2P connect window is 8 s total** (`SlippiNetplay.cpp:778-779, 922-937`). After it, 1v1 requeues with a **new ticket** (back to INITIALIZING, `SlippiMatchmaking.cpp:891-898`). The mm server should therefore avoid re-pairing the same two players immediately after a failed connect. Built: anyone else goes first, and after three failed connects in a row Unranked and Ranked keep the two apart for 30 min. A failure counts for those 30 min however long the two searched in between (2026-12-29, bug report #1148: it counted for 60 s, less than the 100 s two players 642 points apart wait for the Ranked rating band, so they were paired again without end).
- **`search.connectCode` is a JSON array of byte values, not a string** (`std::vector<u8>`, `:422-424`). `players[].chatMessages` must have exactly 16 entries or the client uses defaults (`:548-560`). `items` is a u32 bitfield (`:645`).
- **Brawlback Gen 1's client** (`refs/brawlback-dolphin` `Source/Core/Core/Brawlback/Netplay/Matchmaking.cpp:493-511`):
  - sends only `uid` and `playKey` in `user`;
  - adds `search.game {id:"RSBE01", revision, type, name}`;
  - ignores `matchId`, `chatMessages`, `rank` and `items`;
  - pointed at `lylat.gg:43113` for both dev and prod (`Matchmaking.h:88-90`).

Verdict: **R**, byte-compatible JSON, so the ported client code stays unchanged apart from the hostname.

### 1.5 Direct connect

The same flow with `mode=2` and `search.connectCode`. The server pairs two tickets that name each other's codes. Teams (mode 3) uses a shared host code for 4 players, and `%3` codes for 3 players. Autocomplete comes from local history (0xBE, `I/HW/EXI_DeviceSlippi.cpp:2012-2105`). **R**.

### 1.6 Ranked queue, rating fetch, rank display

- Rank fetch: `ratingOrdinal`, `ratingUpdateCount`, global/regional placement (`R/user/src/lib.rs:375`; `L/src/renderer/services/slippi/slippi.service.ts:44-45`; `L/.../graphql_endpoints.ts:18`).
- Post-set result: `getRankedMatchPersonalResult(matchId, fbUid, playKey)` → `{ordinal, ratingChange, placements, updateCount}` (`R/user/src/rank_fetcher/network.rs:14-63,116-181`).
- In-game rank UI: `C/Scenes/CSS/RankInfo/RankInfo.{h,c}`. The response struct is `{visibility, status, rank, ratingOrdinal, ratingUpdateCount, ratingChange, rankChange}` (`C/ExiSlippi.h:159-167`). There are 20 rank values from `RANK_UNRANKED` ("PENDING") to `RANK_GRANDMASTER` (`RankInfo.h:24-76`), and **`PLACEMENT_THRESHOLD = 5`** sets (`RankInfo.h:93`).
- Match lifecycle reporting `reportOnlineMatchStatus`: `connecting`, `game_setup_N`, `game_start_N`, `normal_completion`, `abnormal_completion`, `abandoned`, `poor_performance` (`I/HW/EXI_DeviceSlippi.h:124-143`, `R/game-reporter/src/queue.rs:111-139`). Server statuses are ASSIGNED, COMPLETE, ABANDONED, ORPHANED, TERMINATED and ERROR (`R/user/src/rank_fetcher/network.rs:85-93`).
- Paywall and "Ranked Day" (`L/src/renderer/pages/home/overview/ranked_day_status/ranked_day_status.tsx`): **D**.

Verdict: **R** for everything except subscriptions.

### 1.7 Match reporting and replay upload

- `reportOnlineGame` (`R/game-reporter/src/types.rs:40-104`, `queue.rs:294-326`) with fields: `fbUid`, `mode`, `players[{fbUid, slotType, damageDone, stocksRemaining, characterId, colorId, startingStocks, startingPercent}]`, `isoHash`, `matchId`, `playKey`, `gameDurationFrames`, `gameIndex`, `tiebreakIndex`, `winnerIdx`, `gameEndMethod`, `lrasInitiator`, `stageId`. It retries 5 times with backoff.
- The response carries a signed `uploadUrl`. The client gzips the replay and PUTs it (`queue.rs:339-384`).
- Verdict: **R**, plus our additions in section 6: a `bannedStateFlags` field, the gecko/codeset hash and the disc revision.

### 1.8 Anti-abuse

- ISO hash: the launcher's SHA-1 table (`L/src/main/verify_iso.ts:14-138`) and Dolphin's MD5 (`R/game-reporter/src/iso_md5_hasher.rs:52-66,151-187`). **A**: for us, this becomes an RSBE01 Rev 1/Rev 2 MD5 plus a hash of the P+ codeset/SD build plus the netplay-codes GCT hash.
- Client version: `appVersion` in the ticket and `latestVersion` in the reply. The in-game "Update" item locks the menu when an update is required (`ASM/Online/Menus/.../HandleOnlineLockedOptions.asm:27-79`). **R**. The server must also *refuse* tickets below a minimum version; the client-side lock alone is not enough.
- Ranked poor-performance termination (`I/HW/EXI_DeviceSlippi.cpp:1326-1415`) and abandonment tracking. **R** (later phase).

### 1.9 Spectating and broadcast relay

- Dolphin spectator ENet server on UDP 51441 (`slippi-wiki/SPECTATOR_PROTOCOL.md`).
- Launcher broadcast through Slippi's WebSocket relay (`L/src/broadcast/broadcast_manager.ts:141-205,480-525`, `spectate_manager.ts:118-266`).
- Spectate Remote Control on localhost:49809.
- Verdict: **D for the first release**, **R later**. It is not needed for "friends play". WebSocket at `SLIPPI_WS_SERVER`, with subprotocols `broadcast-protocol` and `spectate-protocol`. Headers are `api-version: 2` and `authorization: Bearer <token>`, plus `target: <viewer uid>` for broadcasts (`L/src/broadcast/broadcast_manager.ts:141-169`).
  - Broadcaster sends `get-broadcasts`, `start-broadcast{name, broadcastId}`, `send-event{broadcastId, event{type, cursor, nextCursor, payload b64}}` and `stop-broadcast` (`:188-205, 407-412, 496-500`). Server replies `get-broadcasts-resp` and `start-broadcast-resp{broadcastId, recoveryGameCursor}` (`:279-349`).
  - Viewer sends `list-broadcasts`, `watch-broadcast{broadcastId, startCursor}` and `close-broadcast`. Server replies `list-broadcasts-resp{broadcasts[{id, name, broadcaster{name, uid}}]}` and `events{broadcastId, cursor, events[]}` (`L/src/broadcast/spectate_manager.ts:46-209, 264-269`).
  - Close code 1006 means reconnect with a fresh token.

### 1.10 Launcher update checks

- Launcher self-update via electron-updater from GitHub releases. **R**, pointed at our releases.
- Dolphin builds via backend `getLatestDolphin(purpose, includeBeta)` → per-OS URLs, compared with `dolphin --version` (`L/src/dolphin/install/fetch_latest_version.ts:56-104`). **R**, served by our API from a static table the release script updates.
- P+ Dolphin's own GitHub updater (`DolphinQt/MainWindow.cpp:1443,1479`): disable it in our fork; the launcher owns updates.
- News feed (Bluesky, GitHub releases, Medium): **D** for now.

- **Telemetry:** none. There is no Sentry or analytics; logs stay local.
- **NAT diagnostic:** STUN toward two machines (`stun.l.google.com:19302` and `stun.cloudflare.com:3478`, sent to their IPv4 addresses; until 2026-10-27 it was `stun1/stun2.l.google.com:19302`, one address, so every router read "normal": bug reports #169, #174; the same address twice now reads "unknown"), UPnP/NAT-PMP on the LAN, and a traceroute to the user's own public IP for CGNAT (`L/src/main/network_diagnostics.ts:8-111`), the traceroute alongside UPnP/NAT-PMP. A bug report's network.txt waits 12 s and writes whatever the check had found by then, each missing line "did not finish within 12 s" (bug report #221, 2026-11-02: the whole check used to be dropped when the traceroute ran long, as in 15 of reports #176-#221, so a report never said whether the player's NAT was symmetric). **R**, pointed at our own STUN. The mm server can answer a STUN-like probe.
- Other launcher fetches (news via rss2json/GitHub/Bluesky, meleemajors.gg, ip-api.com opt-in, smash-map.com): **D**.
- The launcher uploads no replays. Dolphin's game-reporter does (1.7). The launcher only *downloads* `slippi://` replays from GCS (`L/src/main/main.ts:232-259`).

---

## 2. Component architecture

```
                 HTTPS (Caddy, TLS)                           UDP
 Launcher ───▶ api  (axum: auth, codes, users-rest, ratings,  mm (ENet :43113) ◀── Dolphin
 Website  ───▶       reports, signed upload URLs, admin)       relay (UDP :43200-43299, fallback)
 Dolphin  ───▶       │                                         │
                     ▼                                         ▼
               PostgreSQL 16  ◀──────── shared crate `core` (types, play-key check, rules)
               /srv/replays (files, or MinIO behind signed URLs)
```

### 2.1 Stack

- **Rust** for every service. The mm server must handle ENet/UDP with tight timers, and the Dolphin side already links Rust (`slippi-rust-extensions`), so client and server can share type definitions. openmelee proves the ENet + axum + sqlx combination. The alternative is TypeScript/Fastify like the ladder MVP. It is fine for HTTP, but it would give us two languages and weaker ENet bindings.
- **PostgreSQL 16** from Debian packages. Avoid SQLite (openmelee uses it) because the rating and report transactions need row locks.
- **Caddy** for automatic TLS. **systemd** units with `DynamicUser=` and `ProtectSystem=strict`. **restic** nightly to an off-box target (OVH Object Storage or the user's second VPS). Postgres backups via `pg_dump` plus WAL archiving once it matters.
- **Monitoring:** `prometheus-node-exporter` and a `/metrics` endpoint on each service. Grafana is optional; a cheap external uptime check (read-only) is enough at first.

### 2.2 Data model (Postgres, first cut)

```
users(uid uuid pk, email citext unique null, email_verified bool, pw_hash text,
      display_name text, connect_code text unique null, play_key_hash bytea,
      rules_version int, created_at, banned_until timestamptz null, role text)
sessions(token_hash bytea pk, uid fk, created_at, last_seen, user_agent)
mm_matches(match_id text pk, mode smallint, created_at, players uuid[], is_host uuid,
           stages smallint[], ruleset_version int, region text, status text)   -- ASSIGNED..ERROR
game_reports(match_id fk, game_index int, tiebreak_index int, reporter uuid,
             payload jsonb, iso_hash text, build_hash text, banned_flags int, created_at,
             primary key(match_id, game_index, tiebreak_index, reporter))
games(match_id, game_index, tiebreak_index, winner_idx, end_method, stage_id,
      agreed bool, replay_key text null, flagged text null)
ratings(uid, season_id, mu float8, sigma float8, update_count int, updated_at,
        primary key(uid, season_id))
rating_events(id bigserial, uid, season_id, match_id, mu_before, sigma_before,
              mu_after, sigma_after, ordinal_change, created_at)
seasons(id, starts_at, ends_at)
audit_log(id, actor, action, target, detail jsonb, at)
```

### 2.3 Matchmaking server: evaluation of openmelee

`OM` = panchaea/openmelee, GPL-2.0 (`OM/LICENSE`), so its license is compatible. It has 2,248 lines total and its last commit was 2022-11-27, so it is unmaintained. **Quality is not enough to fork:**

- `host.service(1000).map(|event| handle_enet_event(event, pool.clone()))` calls an `async fn` and drops the returned future without awaiting it (`OM/src/matchmaking.rs:133-136` vs `:150`). After the last commit ("validate play_key", which made the handler async), **no ticket is ever processed**.
- Direct pairing uses itertools `group_by` on an unsorted iterator (`:196-214`). That only groups *adjacent* peers, so two players searching for each other are usually not matched.
- Unranked pairs the queue in join order every loop (`:216-235`). Matched peers are never removed or disconnected, so they are re-matched every second. It has no ping, region or rating awareness, and no timeouts.
- Ranked and teams are not implemented (`:178-181`). Stages are hard-coded Melee IDs (`OM/src/game.rs`).
- Panics on malformed input (`.unwrap()` on UTF-8/JSON, `:154-155`), so one bad packet kills the server.
- **Reusable:** the serde model of the ticket messages and its tests (`OM/src/matchmaking.rs:16-109, 315-...`), including Shift-JIS decoding with NFKC normalization of `search.connectCode` (`:37-46`); connect-code and display-name validators (`OM/src/models.rs:307-390`); Argon2 hashing (`:249-256`).

**Recommendation:** write a new mm server and copy the openmelee message structs and validators, with attribution under GPL-2.0-or-later.

Design of the new server:
- A single-threaded ENet event loop owning all queue state in memory. Postgres is only for play-key checks (cached), match records and rating lookups, via a tokio channel to an async worker.
- On `create-ticket`: validate the play key, minimum `appVersion`, build hash, mode and code format. Reply `create-ticket-resp` with `error` on any failure (the string is shown in-game, maximum 120 characters).
- Queues per (mode, region bucket). Direct: a `HashMap<(me, target), peer>`; match when `(target, me)` exists. Unranked: FIFO with a widening rating band. Ranked: rating band ±150 ordinal widening by 50 every 10 s (every 15 s until 2026-11-05). Region: the ENet peer IP geolocated with an offline DB (DB-IP Lite, CC-BY); later also a measured RTT to each region's relay.
- On match: write `mm_matches`, send `get-ticket-resp` to each peer with `isLocalPlayer` set per recipient, `ipAddress` = the observed external `ip:port`, `ipAddressLan`, `isHost` (lowest uid hash, so it is deterministic), the `stages` list from the ruleset, and **a relay allocation** (new optional field `relay: {addr, token}`; old clients ignore it). Then `disconnect_later` both peers.
- Timeouts: ticket TTL 10 minutes; ENet peer timeout 10 s; a direct-connect ticket stays until cancelled (the CSS Z button sends `CLEANUP_CONNECTION`, which disconnects).
- Scaling: one process handles thousands of tickets. A second region is a second mm instance; the shared Postgres is reached over WireGuard.

### 2.4 Auth/accounts, connect codes, rating, reports: API surface

JSON over HTTPS. Names mirror Slippi's GraphQL operations so the launcher fork maps one to one. The launcher's complete operation list (`L/src/renderer/services/slippi/graphql_endpoints.ts:46-211`) is:
- `getUser` (validate / user data incl. `private{playKey}`, `rankedNetplayProfile`, `rulesAccepted`, `activeSubscription`)
- `getLatestDolphin(purpose, includeBeta)`
- `GetChatMessageConfigData`
- `userRename`
- `userAcceptRules(num)`
- `userInitNetplay(codeStart)`
- `userSetChatMessages`

Option: serve a tiny GraphQL endpoint with exactly these operations (async-graphql) so the launcher's Apollo code is untouched.

| Endpoint | Mirrors | Auth |
|---|---|---|
| `POST /v1/auth/signup {email, password, displayName}` | `createUserNew` | open to everyone, email verification (no invite codes since 2026-10-08) |
| `POST /v1/auth/login` → `{sessionToken}` | `signInWithEmailAndPassword` | — |
| `POST /v1/auth/logout`, `POST /v1/auth/password-reset/{request,confirm}` | Firebase | session |
| `GET /v1/me` → `{uid, displayName, connectCode, playKey, rulesVersion, ...}` | `getUser` incl. `private.playKey` | session |
| `POST /v1/me/netplay {codeStart}` | `userInitNetplay` | session |
| `POST /v1/me/rename`, `POST /v1/me/accept-rules` | `userRename`, `userAcceptRules` | session |
| `GET /user/{uid}?additionalFields=chatMessages,rank` (built; `rank` has the Elo rating, rated sets, leaderboard `position` and `rankedPlayers`, and the set record `wins` and `losses`) | users-rest | public (as Slippi) |
| `GET /v1/dolphin/latest?purpose=&beta=` | `getLatestDolphin` | — |
| `POST /v1/ranked/report-game` (built; Ranked, Unranked and Direct games, Ranked rated per set, Unranked per game on a hidden matchmaking rating; no `uploadUrl` yet) | `reportOnlineGame` | play key |
| `POST /v1/ranked/report-leave {kind: left \| opponent_left \| match_quality, beforeStageSelect?}` (built; a `left` before the stage select with no game played is not rated; `match_quality` voids the set unless it was on one player's own end, server/README.md "Whose end it was") | `reportOnlineMatchStatus` (`abandoned`) | play key |
| (none: the server decides the set from the game reports) | 0xC2 path | |
| `GET /v1/ranked/result?matchId=&uid=` (built) | `getRankedMatchPersonalResult` | public |
| `GET /v1/ranked/leaderboard?limit=&after=&from=&q=` (built; keyset pages, no regions or seasons; `from` (2026-12-31) starts the page at that position instead, for the launcher's list, which loads only the pages the player stops at; `q` keeps the players whose name or code contains it, with their positions on the whole board) | slippi.gg | public, per-IP limit |
| `GET /v1/me/friends/leaderboard` (built 2026-11-14; the caller's and their friends' leaderboard rows, the same entries and positions as the whole board, best first, as one page: `next` null, `total` the rows; friends still placing are not on it) | (none: ours) | session, the history's limit |
| `GET /v1/me/matches?mode=all\|ranked\|unranked\|rooms\|twos&limit=&before=&opponent=&matches=` (built; `matches` (2026-12-23) up to 50 comma-separated match ids: only these and the other games of their room sets, with the other filters and the pages; 400 `invalid_matches` for more; `opponent` (2026-11-14) up to 4 comma-separated uids: only the matches every one of them played in too, with the mode and the pages; 400 `invalid_opponent` otherwise) | slippi.gg profile | session |
| `GET /v1/me/opponents?q=` (built 2026-11-14) | Match history's player filter: up to 8 players the caller played with whose name or code contains `q` (any case), the most recent first, `{players: [{uid, displayName, connectCode, country?, main?}]}`; banned and deleted accounts left out; the history's rate limit | — | session |
| `POST /v1/rulesets`, `GET /v1/rulesets/<code>[/preview]`, `GET /v1/me/rulesets[/recent]`, `PUT /v1/me/rulesets/<code>/hidden`, `/v1/me/ruleset-drafts[/<id>]`, `GET`/`PUT /v1/me/ruleset` (built 2026-10-11: room rulesets, `docs/rulesets-protocol.md`) | (none: ours) | public lookup (per-IP limit); the rest session |

Play key: 32 random bytes in base64url. Store only its SHA-256. Rotate it on password change and on admin action.

### 2.5 Replay storage

Content-addressed files under `/srv/replays/<yyyy>/<mm>/<sha256>.slp.gz` on the box's second disk. `uploadUrl` is an HMAC-signed, 10-minute PUT URL to the api service, which streams the body to disk with a size cap (10 MB). Keep everything for ranked; prune unranked after 90 days. Under session start B, a replay is the start keyframe plus the confirmed input log, which re-simulates exactly in the same build. The storage path does not care about the format, and the 10 MB cap fits an input log plus a delta keyframe. A full 26-30 MB keyframe would need the cap raised, or the replay could reference the boot instead.

### 2.6 Website

Server-rendered pages: `/signup`, `/login`, `/reset`, `/user/{code}` (code, display name, rank as **text only**, with no badge art), `/leaderboard`, `/admin`. The layout copies slippi.gg's information layout; no new flows.

### 2.7 Relay

Recommended. It is a stateless UDP forwarder: both peers send `RELAY_HELLO{token}` to `relay:43200`, then the relay forwards datagrams between the two bound source addresses, so ENet runs unchanged on top. The client tries direct and LAN for 3 s, then the relay. It is used only when the punch fails, so bandwidth stays small: a gameplay session sends one datagram a frame each way, about 45-50 kbit/s per player with UDP/IP headers (measured 2026-10-13, `harness/tools/gprb_traffic.py`; before that day's fix ~160 kbit/s from a joiner and ~740 from a host, see `gameplay-rollback-status.md` Phase 26). Rate-limit it per token and expire it at match end. It is not visible to users (no new UI), so it complies with "no novel UI".

### 2.8 Admin tooling

A CLI in the same binary (`ppo-admin user ban|unban|rename|reset-code|delete`, `match void`, `rating recompute --season`) plus a read-only `/admin` web page for flagged games. Every action goes into `audit_log`.

Scaling notes:
- **api:** stateless, so it scales by adding processes behind Caddy.
- **Postgres:** a single instance is ample to six figures of users. Add a read replica only for leaderboard queries, and recompute leaderboards every 2 minutes as Slippi does, not per request.
- **relay:** CPU-bound per packet: about 64 packets/s and 50 kbit/s per relayed player.
- **replays:** disk. 2-5 MB per gzipped game, ranked only, means 1 TB holds hundreds of thousands of games.
- **Friends-scale budget:** all services together need under 1 vCPU and under 2 GB RAM. The smallest OVH dedicated box is already oversized; buy for disk and bandwidth, not CPU.

---

## 3. Self-hosted auth (replacing Firebase)

- **Hashing:** Argon2id (m=64 MiB, t=3, p=1) via the `argon2` crate, as openmelee does (`OM/src/models.rs:249-256`).
- **Sessions:** opaque 32-byte tokens, hashed at rest, sliding 90-day expiry; the launcher stores them the way it stores Firebase refresh tokens. **Play key** as in 2.4: Dolphin never sees the password or session.
- **Client-visible flow** stays identical: launcher login → `GET /v1/me` → write `user.json {uid, playKey, connectCode, displayName, latestVersion}` → Dolphin's Rust crate watches it. Logout deletes it.
- **Email:** verification at sign-up and self-service password reset through a mail provider from day 1 (user decision, 2026-10-06). **Sign-up is open to everyone** (user decision, 2026-10-08): the invite codes of the friends phase are gone. Per-IP limits on new accounts and daily shares of the email cap for verification and reset emails keep abuse from using up the provider quota (`server/README.md`, "Rate limits"). The Quick Start `VERIFY_EMAIL` step is skipped when the server reports `emailVerificationRequired: false`.
- **Rate limiting:** per-IP and per-account token buckets on login, signup and reset (5/min, 20/h); mm `create-ticket` limited to 1 per 2 s per uid. Use fail2ban on Caddy logs for floods.

---

## 4. Rating system

### 4.1 What Slippi uses (evidence)

1. The API field is `ratingOrdinal` (`R/user/src/lib.rs:375`, `C/ExiSlippi.h:163`). "Ordinal" is OpenSkill's term for mu - 3 sigma.
2. Fizzi (Slippi's developer) said on 2022-03-07 that openskill.js is used for hidden unranked MMR (https://x.com/Fizzi36/status/1500897660932403204).
3. **New finding:** on **2022-03-16** Jas Laferriere (Fizzi36@gmail.com) authored openskill.js commit `624b777` "feature: add tau option to rate (#233)". It adds the `tau` additive dynamics factor ("ensure the rating will stay more pliable after many games") and `preventSigmaIncrease` ("prevents sigma from ever going up … helps prevent ordinal from ever dropping after winning a game which can feel unfair"). Upstream later renamed the option `limitSigma` (`50ccbed`, 2024) and removed the old name (`376a6ed`, 2026). Ranked launched nine months later. **Conclusion: Slippi ranked is almost certainly openskill.js (Weng-Lin) with `tau` and sigma limiting, displayed as a scaled ordinal.** The exact mu/sigma/beta/tau values and the display scaling are not public.
4. Placements: 5 sets (`PLACEMENT_THRESHOLD = 5`, `C/Scenes/CSS/RankInfo/RankInfo.h:93`). Before that the rank shows "PENDING".
5. Leaderboards: three regions (NA, EU, Other), refreshed every 2 minutes (Upcomer coverage of the launch). Decay: no evidence it exists; players were still asking for it in Jan 2024 (https://x.com/SsbmGinger/status/1744434985317089545). Treat it as **no decay**, with seasons resetting ratings instead (Season 4: 2025-10-20 to 2026-04-20; research 04 §3.4).
6. Ratings are updated per **set** (`ratingUpdateCount` is "sets played", `L/src/renderer/services/slippi/slippi.service.ts:44-45`).

### 4.2 Tier thresholds (copy exactly)

From `I/Slippi/SlippiMatchmaking.cpp:677-790`, `R/user/src/rank_fetcher/rank.rs:4-112` and `L/src/renderer/services/slippi/calculate_rank.ts` (via research 04 §3.4). Names come from `C/Scenes/CSS/RankInfo/RankInfo.h:55-76`.

| Rank | Ordinal (display) |
|---|---|
| Pending | fewer than 5 sets |
| Bronze 1 / 2 / 3 | ≤ 765.42 / ≤ 913.71 / ≤ 1054.86 |
| Silver 1 / 2 / 3 | ≤ 1188.87 / ≤ 1315.74 / ≤ 1435.47 |
| Gold 1 / 2 / 3 | ≤ 1548.06 / ≤ 1653.51 / ≤ 1751.82 |
| Platinum 1 / 2 / 3 | ≤ 1842.99 / ≤ 1927.02 / ≤ 2003.91 |
| Diamond 1 / 2 / 3 | ≤ 2073.66 / ≤ 2136.27 / ≤ 2191.74 |
| Master 1 / 2 / 3 | ≤ 2274.99 / ≤ 2350 / > 2350 |
| Grandmaster | ≥ 2191.75 **and** a global or regional leaderboard placement (top 300 global by community account; regional cut-off unverified) |

Verified against the launcher: `L/src/renderer/services/slippi/calculate_rank.ts:3-51`.
- 0 sets is NONE and fewer than 5 sets is PENDING (`:3-9`).
- Tiers are checked top-down with `>=` on the bucket floors (765.43, 913.72, … 2275, 2350), which is equivalent to the ≤ table above.
- **Grandmaster** = `rating >= 2191.75 && (dailyGlobalPlacement || dailyRegionalPlacement)` (`:12-14`; `slippi.service.ts:39-53`). The placement fields come from `rankedNetplayProfile{ratingOrdinal ratingUpdateCount dailyGlobalPlacement dailyRegionalPlacement}` (`graphql_endpoints.ts:61-108`).
- Cross-checked against Dolphin's copy `R/user/src/rank_fetcher/rank.rs:29-112` (same values, written as `<=` upper bounds). Fewer than 5 updates means Unranked. Grandmaster is tested **before** Master. Each lower bound is exclusive with a 0.01 gap, so a rating landing in a gap such as 765.425 falls through to Unranked in Dolphin. Our implementation should use one table with half-open intervals in all three places.

### 4.3 Our choice

**Decision (user, 2026-10-08): Elo, no ranks.** "No ranks, just elo. Standard elo algorithm, same / similar numbers as slippi, with high variance for the first few games to get people out of the default elo faster." Built as (`server/crates/common/src/ranked.rs`, `server/README.md` "Ranked"):

- Standard Elo with the 400-point scale (400 points = 10:1), one update per best-of-three set, score 1 or 0. No tiers, no placements: the launcher and the game show the number.
- Start **1400**, the middle of Slippi's range (Silver 3 / Gold 1 in the table above). A 1,200-point gap is a 999:1 favourite, so the field spreads over Slippi's few hundred to 2,500+.
- K is each player's own: **200** for the first set, falling linearly to **32** once the player's sets add up to ten sets' worth of evidence (an even set then moves ±16). Ten straight even wins (or losses) move a new player about 620 points.
- Since 2026-12-11 the rating takes Glicko-1's two uses of uncertainty (`common::ranked`), with a player's evidence (`settled`, in sets' worth) standing for Glicko's RD: `1/RD^2 = 1/350^2 + settled * q^2/4` (0 sets RD 350, 5 sets 142, 10 sets 105, about 47 sets 50, the most kept). Slippi's own numbers could not be copied: Slippi ranked is almost certainly OpenSkill, not Glicko (4.1), its parameters are not public, and it has no inactivity rule (seasons reset it).
  - **A set counts toward settling by how much it can tell** (`set_weight`): `4·g²·E·(1−E)` at least 0.25. Against settled opponents an even set counts 1, a 200-point gap about 0.73, a 400-point gap about 0.33; an even set against a new player about 0.46. A strong new player whose first sets are against much weaker opponents keeps a high K until they meet their own level. Simulated, a player of true skill 2000 whose 5 placement sets are all against 1200s reaches 100 points of it in a median of 25 sets instead of 35.
  - **A result counts by how settled the opponent is** (`opponent_weight`, Glicko's `g(RD)` scaled so a settled opponent counts 1; the expected score uses it too): a new opponent counts about 0.68, after 1 set 0.80, 5 sets 0.92, 10 sets 0.96. A settled 1600 losing to a 1400 loses about 24 to a settled one and 15 to a new one (who may be far better than 1400). Two new players' first set moves each by ±68 (±100 against a settled opponent).
  - **Time away gives uncertainty back** (`idle`, Glicko-1's `RD^2 + c^2·days`, counted from the player's last rated set in that game): `c` is set so a settled player away 90 days is back where a new player is after placement (the board card's 3 months). Away 30 days K stays 32; 45 days about 38; 60 days 75; 90 days 116; 180 days 163; a year 189; two years 200. Lichess, for comparison, takes RD from 60 to 110 over a year; Glickman's own guidance picks `c` from how long until a settled RD is back to 350, which here is about two years.
  - Glicko-2's third part, volatility, is left out: replayed per set it barely moves (an upset over a player 400 above, ten straight wins, or a player who suddenly got 400 better leave it at 0.0600-0.0601), so it would add a parameter and change nothing.
  - Placement still counts sets (exactly 5). `ratings.settled` holds the evidence after the player's last set (NULL = every set before the change, counting 1 each, so `sets_played`); `rating_events.settled_before` the evidence the set used, after time away (NULL marks a set rated under the old rule: plain Elo, which `pp-admin ranked void` replays as such). Nothing rated before the change is re-rated, and no rank changes on deploy.
- The set rules of 4.4 below, decided by the server from both clients' reports.

The rest of this section is the earlier OpenSkill recommendation, kept for the record.

**OpenSkill** (Rust crate or a direct port of openskill.js PL, MIT-licensed so it is GPL-compatible), not Glicko-2:
- It matches Slippi's behaviour, including "your rating never drops after a win" (`limitSigma`).
- It supports 2v2 natively, which Glicko-2 does not. Slippi has no ranked doubles, but our unranked teams MMR can use it.
- The AsheBennet ladder's Glicko-2 (`LAD/src/rating/glicko2.ts`) is per-game with a rating period of one, and the repo has **no license file**, so it is not reusable. Its one-report-decides-the-winner logic (`LAD/src/match/result.ts:57-104`) is also unsafe for ranked.

Parameters (initial, to tune on our data): mu = 25, sigma = 25/3, beta = 25/6, tau = 0.1, limitSigma = true, model Plackett-Luce. Display = `(mu - 3·sigma) · K + C`, chosen so a new player's first placed ordinal lands around 1100 (Silver 1). The game, launcher and website all compute the tier from the display value with the table above. One update per completed set (Bo3), matching Slippi.

### 4.4 Disconnects and desyncs (Slippi-equivalent)

- Abandon (a player closes Dolphin, or holds Z to disconnect in ranked): reported `abandoned` by the remaining side. The leaver takes a set loss and the remaining player the set win, also when no game has been played yet (the user's, 2026-10-23: a player who quit game 1 cost the one who stayed nothing; until then such a set rated only the leaver). Only a leave before game 1's setup began (before the opponent's name shows), with no game played, voids the set.
- `poor_performance` termination and `abnormal_completion` with desync recovery failing: **void the set, no rating change**, and log it per uid. Repeat offenders (more than 3 in 24 h) get a cooldown from ranked (Slippi's "ban warning"). Not built.
- A desync (built 2026-10-13, the user's rules; `docs/game-code.md` §11, desync recovery): the game starts again from the last frame whose checksums both machines compared equal (stocks, damage and time left), after both ready up on the CSS (45 s), and is reported under the same set game number. The server sees nothing of it, until the set's third desync (card 1012, 2026-11-29): that one cancels the set, both games report the leave `desync`, and the set is void (`TERMINATED`, "cancelled: desynced"); sets cancelled so against two different opponents in 24 h are a 12 h Ranked cooldown (`cooldowns`, server/README.md).
- The two clients' reports must agree on winner, stocks and end method. On disagreement the game is flagged, the rating is held, and the replay is kept for admin review.
- A game only one client reported (built 2026-10-21: before, a player could report their own wins as a set started and have them count after the 2-minute grace period): Ranked games are always streamed to mm, and each player's game tells mm how each game ended; the lone report counts when the other player's game told mm the same, voids the set as `ERROR` when it told mm another winner, and otherwise counts after the grace period only when the other player's game is gone from mm, or at once when that game stopped running before it (bug #105) or reported `left` itself (bug #519). While it is connected the report waits (the set is `ORPHANED` after 30 minutes). `docs/spectate-protocol.md` §1.1, `common::ranked::resolve`.

---

## 5. Game-integration contract

Extra path prefixes for this section:
- `BA` = `refs/brawlback-asm`
- `BD` = `refs/brawlback-dolphin` @ `savestates-efficiency-v2` (`55b817d`)
- `G2` = `refs/Project-Plus-Dolphin-brawlback` @ `rollback` (`b7d3413`), the base of our `dolphin/` fork
- `ORCA` = `refs/orca-netplay`

`BA` refs are on branch `origin/master` unless another branch is named.

### 5.1 How the online session starts (top risk 1)

_Decided and done: the user chose (C), the gameplay-only Slippi-style session (2026-10-06, against the recommendation below). Since 2026-10-07 it is the default online path (`[Online] SessionBackend = gameplay`, 5.5); the synchronized reboot (A) stays selectable as the fallback (`netplay`). How it works: `docs/gameplay-rollback-status.md` (Phases 1-7) and `docs/game-code.md` §11. The analysis below is kept as written._

**The problem.** Our fork's rollback is Brawlback Gen 2. It snapshots and restores the **whole emulated machine**:
- Changes are tracked at 64-byte granularity across MEM1/MEM2, plus Dolphin's non-RAM device state (research 01 §2.3).
- It runs from `scBoot` onward, menus included (`G2 Source/Core/Core/HLE/HLE_Misc.cpp:147-156`).
- Both machines boot together through Dolphin's netplay lobby. The host's `NetPlayServer` relays GekkoNet packets (research 01 §2.2).

Whole-machine rollback is only correct if both machines are **bit-identical when the session starts**. That holds for a synchronized netplay boot. It does not hold for Slippi's UX, where each player boots alone, plays with menus, searches from their own character select and connects there. By then the two machines have different heaps, RNG state, timestamps, loaded resources, name tags and saves. Our own measurement already shows menu history changing heap contents: StockResource was filled on one run and empty on the other at the same CSS frame (`docs/determinism-findings.md`, cause 3).

**What the others do**

| Project | Session start | Evidence |
|---|---|---|
| **Slippi** | **Gameplay-only rollback started at match start.** Each Dolphin keeps its own menus. At the CSS the players exchange selections and an RNG offset over ENet (`NP_MSG_SLIPPI_MATCH_SELECTIONS` 0x82, `I/Slippi/SlippiNetplay.cpp:550-559, 620-670`). Each game then builds the same match block (`prepareOnlineMatchState`, `I/HW/EXI_DeviceSlippi.cpp:2108-2744`) and starts the match. Savestates cover only fixed Melee RAM ranges plus the main heap (`I/Slippi/SlippiSavestate.cpp:50-119`). | It works for Melee because Melee's match init rebuilds gameplay state from the match block, and the engine is small. Desyncs still happen and ranked recovers from them (research 04 §2.8). |
| **Brawlback Gen 1** (2021 to mid-2025) | **Same as Slippi.** On entering the online "training room", `setNextAnyOkirakuCaseFive` sends `CMD_START_MATCH` with its `GameSettings` and then `CMD_FIND_OPPONENT` (`BA Brawlback-Online/source/Rollback_Hooks.cpp:1246-1262`). Dolphin merges both sides' `GameSettings` (characters, stage, the host's seed; `BD Source/Core/Core/HW/EXI/EXIBrawlback.cpp:722-805`), and the game boots `scMelee` itself (`BootToScMelee`, `Rollback_Hooks.cpp:1221`). | **It never reached playable** in four years (wiki: "BRAWLBACK IS CURRENTLY NOT PLAYABLE"). Brawl's gameplay state lives in 13+ heaps; Brawlback went from heap allow-lists to dirty pages to page deltas (research 01 §0). |
| **Brawlback Gen 2** (Dec 2025 to now) | **Synchronized boot.** Dolphin's netplay lobby boots both machines together, and rollback covers boot, menus and match. | It has no matchmaking or in-game online menus (research 01 §2.6). It works in our harness today (`two_player_netplay`, `harness/README.md`). |
| **Orca** | **Host-to-guest whole-machine keyframe ("drop-in").** The host plays solo with no rollback. When a friend or a matched stranger arrives, the host captures the machine at a frame boundary (8-10 ms) plus the session NAND, then compresses (zstd), encrypts and uploads it. The guest boots the same disc to `BootNandFrame` (`ORCA Data/Sys/Orca/PPLUS32.ini:25` = 600, `RSBE01.ini:13` = 1800), downloads, loads, and replays the host's logged pads to catch up. Both machines then plug port 2 in at an agreed frame (`ORCA ORCA.md` "Drop-in" §1-5; `Source/Core/Core/Orca/Session/Keyframe.h:17-19`). Queue matches use the same drop-in into the host's character select (`ORCA.md` "Matchmaking and results" §3-4). | Keyframes are **26-30 MB**. Over the internet a join took **5.7-7.2 s** (about 1.5 s with a local store). NAND files the boot writes anyway travel as XXH3 hashes, which halved the upload. Keyframes go through YouGame's HTTP store. Each port's name tag and controls travel as "port values" (`ORCA Source/Core/Core/Orca/UX/NameTags.h`). |

**Options for us**

**(A) Synchronized reboot of both games after matchmaking.** On a match, both Dolphins stop emulation and start a Dolphin netplay session, with `isHost` as the server. Then they boot P+ together into a rollback session.

Pros:
- No new rollback mechanics. This is exactly what our fork and harness run today.
- Determinism is the easiest of the three. The boot is identical, the netplay RTC uses emulated ticks (`docs/determinism-findings.md`, cause 1), and nothing is transferred.
- The CSS, SSS and ranked strike/counterpick become ordinary shared game state, driven by both players' inputs. No selection-exchange protocol is needed.

Cons:
- **Not Slippi's UX.** The screen goes black for a 10-15 s boot: P+ reaches the CSS at about VI field 640 with no input (`docs/brawl-memory-map.md:246`), plus Dolphin teardown and shader warm-up.
- The pre-search character pick must be re-applied after the boot.
- Dolphin netplay syncs the host's save, so the guest loses their own name tags and controls unless they are carried as port values (Orca's approach).
- Each requeue needs another reboot.
- Dolphin's `NetPlayClient` binds a random port, so it must learn to bind the hole-punched port. That change is small.

**(B) Host-to-guest state transfer at connect time (keyframe).** Both players play locally until they are matched. The host captures its machine at its next frame boundary after `get-ticket-resp` and the P2P connect. It sends the capture to the guest over the already hole-punched ENet link, or over our relay. The guest loads it and catches up through the host's logged pads. Port 2 is plugged in at an agreed frame S, carrying the guest's locked-in character/costume, name and controls as port values.

Pros:
- **Slippi's UX:** you search from your own CSS, and the opponent appears on it a few seconds later.
- Keeps whole-machine rollback, so there is no list of gameplay regions to get right.
- Rematches stay inside one session.
- Orca has proven the approach on P+ v3.2, with the same Brawl executable and numbers we can plan around. Orca is GPL-2.0-or-later, so its code is license-compatible.

Cons:
- **Transfer size.** At Orca's 26-30 MB, a 10 Mbit/s home uplink needs about 25 s; at 50 Mbit/s it is about 5 s.
- Our snapshots skip IOS HLE state (`G2 Source/Core/Core/HW/HW.cpp:117`, research 01 §2.4). A keyframe needs the full `DoState`, including IOS/SD file handles (P+ streams its files from the virtual SD), plus the save/NAND.
- Orca saw P+'s first frames after its launcher run differently on a machine whose JIT holds other blocks. It therefore refuses to keyframe during the first 300 frames.
- The guest's own machine is replaced. The guest sees the host's CSS and plays as port 2, not "you on the left" as in Slippi.
- Taking Orca code verbatim is a community-relations question (memory: "do not start from Orca"). Reimplementing on Brawlback's `RollbackManager` is cleaner.

**Size mitigation (to measure): an rsync-style delta keyframe.** Both machines run the same build and scene with the same archives loaded, so most of the 88 MB should already match.
- The guest sends 64 KiB block hashes of its own MEM1/MEM2 (1,408 × 8 B = 11 KiB).
- The host sends only the blocks that differ, zstd-compressed.
- Device state follows in full, and NAND files go as references by hash (Orca's `BootNandFrame` trick).

**(C) Gameplay-only rollback started at the CSS or match start (Slippi / Brawlback Gen 1).** Each machine keeps its own menus. Selections, seed and rules are exchanged, both enter `scMelee` with the same parameters, and the rollback session starts there.

Pros:
- Exactly Slippi's UX: no transfer and no reboot.
- Each player keeps their own save, tags and controls.

Cons:
- **Determinism risk.** It is the approach Brawlback spent four years on without a playable result.
  - Brawl's match init does not rebuild all gameplay state from a small block. Heap layout and contents depend on menu history (our StockResource finding).
  - P+ codes keep their own state, which affects gameplay and would need force-syncing. The Code Menu block alone is 0x2520 bytes at `0x804E0000` (`docs/brawl-memory-map.md`).
- It gives up Gen 2's main advantage, that nobody has to enumerate gameplay state.
- Desync detection must compare player state only, because whole-RAM hashes would always differ.

**Recommendation**
- **Target (B), keyframe at connect, for release.**
  - The guest's pre-search lock-in travels as port values.
  - The transfer runs over our own P2P link or relay, using rsync-style deltas.
- **Use (A), synchronized reboot, as the interim for Phase 1** (two friends, direct connect by code).
  - It needs no new rollback mechanism, so Phase 1 can ship while the keyframe work proceeds.
  - The in-game menus up to "match found" are identical under A and B, so no menu work is thrown away.
- **Reject (C).**
- **Go/no-go test for B:** in the harness, drop a guest into a host's CSS from a keyframe, with dual core on both machines.
  - Pass if confirmed-frame state hashes stay equal for 10 minutes across 20 runs, and the median delta keyframe on a P+ CSS is under 8 MB.
  - If B fails, ship A permanently and tell the user the UX differs from Slippi by one reboot.

The backend contract in section 2 is identical for A and B: it ends at `get-ticket-resp`. This choice does not block backend work.

### 5.2 The channel between game and Dolphin

Gen 2 has **no EXI device**. It was deleted in `10d50e5d2`, and `G2 Source/Core/Core/Config/MainSettings.cpp:136-137` sets Slot B to `None`. Gen 2 uses HLE hooks at the main-loop boundaries instead (`G2 HLE/HLE.cpp:125-141`):
- `BrawlbackGekkoNetUnconditionalFrame` at `0x800171b4`
- `BrawlbackGekkoNetFrameEnd` at `0x80017504`
- `BrawlbackGekkoNetLoopEnd` at `0x80017508`

Under whole-machine rollback, any game-to-Dolphin channel must obey two hard rules:
1. Nothing that differs between the two machines, or between a first run and a re-run of a frame, may flow into simulated state.
2. Side effects (search, report) must not fire again when a frame is re-simulated.

EXI makes both rules easy to break, because every DMA read is an input to the simulation. **Proposal: three memory blocks, serviced only at the `FrameEnd` boundary hook.** Slippi's command numbers are kept for familiarity.

| Block | Who writes | In rollback state / desync hash? | Used when |
|---|---|---|---|
| **MAILBOX** (request ring + response area, about 1 KiB) | The game writes requests; Dolphin writes responses at the boundary | **Excluded** | Only while **no session** is running, i.e. the game is alone: online menu, code entry, searching. The plugin must not read it during a session. |
| **SESSION** (about 4 KiB) | Dolphin, on both machines, at an agreed frame S announced in the session handshake (Orca's `RequireValues` pattern) | **Included** | During a session: opponent names and codes, mode, matchId, ruleset and server stage list, visible ranks, chat message sets, per-port values (name, controls, the guest's lock-in) |
| **LOCAL** (about 512 B) | Dolphin, per machine | **Excluded** | Draw-only data that legitimately differs per player: your rating change after a set, your own "Searching…" state, errors, ping. The plugin may only render it from preallocated buffers: no branching of game logic, no heap allocation. |

The blocks carry a magic header (`"PPOM"` plus a version) and live in the plugin's own `.data`, not in P+'s free space.

**Implemented for MAILBOX** (`Source/Core/Core/Online/GameBridge.{h,cpp}`, dolphin branch `game-bridge`; game side `game-code` `pponline`, `include/ppom.h`; layout in `docs/game-code.md` §5):
- **Locating the block.** No memory scan per frame and no scan of the Syringe heap. The plugin is a REL with a fixed module id (20560, `PPOnline/Makefile` `RELID`). Dolphin walks the game's own `OSModuleInfo` list (`0x800030C8`) to that module, and checks only that module's linked data sections for the header (magic, version 1, mailbox offset/size inside the block). This runs once per boot, retried every 30 frames until the plugin is loaded. After that, each frame reads one word: the magic at the known address. `HW::Init` forgets the block on every boot. The prototype's Syringe-heap scan could also match a stale copy of the REL file image (the initialised `.data` contains the magic); the module list cannot.
- **Servicing.** `BrawlbackGekkoNetFrameEnd` (`0x80017504`) calls `GameBridge::OnFrameEnd` on the CPU thread once per game frame, before its rollback work. Requests are consumed in order (`reqRead`). At most one response is written per frame, and only after the game has taken the previous one (`respSeen == respCount`), so no response is overwritten unread. The payload is written first, then `seq`/`cmd`/`status`, then `respCount` is incremented. `CLEANUP_CONNECTION` has no response. If the ring wrapped while nobody serviced it (more than 4 unread requests), the overwritten requests are skipped and counted (`lost`). Unknown commands get `status = 0xFF`.
- **Command mapping.** `0xB9` → `Online::Client::GetUser()`: app state 0/1/2, display name and connect code. `0xB4` → `Client::FindMatch` with the mode byte (Slippi's `OnlinePlayMode`), the typed code (full-width forms → ASCII) and the lock-in as `selections`; hand-off to the session backend is on. As in Slippi, a FIND while a search or connection exists first cleans it up. It is answered at once with a `0xB3` payload (a fresh search reads as `initializing`). `0xB3` → `Client::GetMatchState()`: `mmState` = Slippi's `ProcessState`; role 1 host / 2 guest once the match is known; peer name and code from the match's remote player; `errorText` = the server's or client's message in the error state; `sessionPhase` 0 none / 1 connecting / 3 running (from the hand-off and `Session::Status`). `0xBA` → `Client::Cleanup()`.
- **The game polls.** As Slippi's CSS does, the plugin asks `GET_MATCH_STATE` every frame while it searches or is connected, with one poll in flight (re-sent after 60 unanswered frames).
- **Rollback.** The mailbox is never serviced while `NetPlay::IsNetPlayRunning()`: whatever Dolphin would answer differs between the machines. The plugin is also booted again by the whole-machine netplay hand-off, and is found again there. Once found, the mailbox range is registered with `RollbackManager::SetMailboxRegion`. That range survives `RollbackManager::Init` and is skipped by rollback loads like the other excluded regions.

**Implemented for SESSION and LOCAL** (PPOM version 2, 2026-10-07, for the gameplay-only session; layout in `docs/game-code.md` §11). Under gameplay-only rollback the character select is not rolled back, so the per-match data travels as follows, at the frame-end hook (`GameBridge::SyncSession`):
- **LOCAL** (0x40) follows the mailbox and is excluded from rollback with it (one `SetMailboxRegion` range). Dolphin writes this machine's view: local in-game port, opponent locked in, `disconnected`, the opponent's name, the session state. The game writes its **lock-in** there (character, costume, the stage it picked, the game number it is for, ready), Slippi's `SET_MATCH_SELECTIONS`; Dolphin hands it to `Gprb::Session::SetLocalLock`, which sends it to the peer in its control messages. That is a deviation from the table above, where SESSION was Dolphin-only and the game wrote nothing during a session: the game writes its lock-in only on the CSS, never in a match.
- **SESSION** (0x110) is written by Dolphin only, the same on both machines, and **never while a match runs** (barrier to the end), so it is constant and equal during the match although it is in the region set: the lobby state, the mode, the next game's number and setup (stage, alternate-stage buttons, per in-game port the character and costume, names and codes), and the last game's winner. Once both players are locked in for the next game, the host's session decides the setup and sends it; the joiner takes it. Sized for 4 players.
- The plugin reads neither the mailbox nor anything else that differs between the machines during a match; LOCAL's `disconnected` changes only after Dolphin has ended the rollback session.
- **Per-port values** (PPOM version 3, 2026-10-07): each player's name tag and its controls (`PortValues`: the tag's name, rumble byte and P+'s 0x2D-byte controls layout) go with the lock-in (LOCAL `own`), travel in the session's control messages with the lock-in and the host's match setup, and are written into SESSION `players[i].pv` on both machines. The game applies each port's layout at the match start through ipPadConfig (`docs/game-code.md` §11, "Each player's own controls"); the setup key compared at the barrier includes the applied layouts.
- Ranks and chat messages are not in SESSION yet.
- **Harness.** `game_bridge_status`, `game_bridge_config` and `online_session_backend` (`docs/harness-protocol.md`). The end-to-end test is `harness/tests/test_online_game.py`.

During a session the game sends Dolphin **nothing** through the mailbox. Everything the game does is driven by input:
- **Chat and "hold Z to disconnect"** become one extra byte per player per frame in the GekkoNet input (`input_size = sizeof(gfPadStatus)+1`, `G2 NetPlayClient.cpp:1258-1316`). They are then confirmed and replayed exactly like pads.
- **Results, set state, banned-state flags and reports** are read by Dolphin from **confirmed frames only**. This is Orca's `Results` reader pattern, using the addresses in `ORCA.md` "Reading results" (`g_GameGlobal 0x805A00E0` and related; it is the same executable as P+). Each report therefore fires exactly once, after its frame can no longer roll back.

### 5.3 Command mapping

Slippi command bytes come from `I/HW/EXI_DeviceSlippi.h:45-111`. Brawlback Gen-1 bytes come from `BA Brawlback-Online/include/exi_packet.h` (master; `savestate-efficiency` adds 35-39) and are handled in `BD EXIBrawlback.cpp:1433-1510`. Brawlback's `project-plus-fork` branch uses a different, rollback-only protocol (1-18: `END_FRAME`, `GET_REMOTE_INPUTS`, `EXECUTE_SAVE/LOAD/ADVANCE`, …). It has no matchmaking commands and no Dolphin handler anywhere.

| Slippi | Brawlback Gen 1 | Ours (block, phase) | Notes |
|---|---|---|---|
| 0xB0 ONLINE_INPUTS, 0xB1/0xB2 savestate, 0xD5 GET_DELAY | 1 ONLINE_INPUTS, 2/3 CAPTURE/LOAD_SAVESTATE, 15 FRAMEDATA, 16 TIMESYNC, 17 ROLLBACK, 18 FRAMEADVANCE | **none** | Gen 2 does rollback inside Dolphin (HLE + GekkoNet). Input delay is a Dolphin setting. |
| 0xB9 GET_ONLINE_STATUS → `{appState 0/1/2, name[31], code[10]}` (`EXI_DeviceSlippi.cpp:3026-3052`) | 10 GET_ONLINE_STATUS (declared, never handled) | **0xB9 MAILBOX** → `{state: 0 logged out / 1 ok / 2 update required, name UTF-16[16], code UTF-16[9]}` | Brawl's text is UTF-16, not Shift-JIS |
| 0xB6 OPEN_LOGIN, 0xB7 LOGOUT, 0xB8 UPDATE | 9 UPDATE (declared) | **0xB6, 0xB8 MAILBOX**. Dolphin opens the launcher. Logout stays disabled in-game, as on Slippi ("use the launcher"). | |
| 0xB4 FIND_OPPONENT (mode u8 + Shift-JIS code[18], `:1916`) | 5 FIND_OPPONENT (sent with no payload; Dolphin forces UNRANKED, `BD EXIBrawlback.cpp:1114-1122`) + 13 START_MATCH (`GameSettings`) | **0xB4 MAILBOX** `{mode u8, code UTF-16[9], lockedChar u8, costume u8, team u8}` | The lock-in becomes the guest's port values (5.1 B) |
| 0xB3 GET_MATCH_STATE (962 bytes; state byte = `ProcessState` 0-5, `SlippiMatchmaking.h:34-42`) | Polls a DMA read for 14 SETUP_PLAYERS + `GameSettings` (`BA Rollback_Hooks.cpp:1043-1069`) | **0xB3 MAILBOX** `{mmState u8 (same 0-5 values), errorText UTF-16[120], peerName UTF-16[16], peerCode UTF-16[9], role host/guest, sessionPhase: none / connecting / transferring % / plugged}` | Valid only until plug-in; after that the SESSION block is authoritative |
| 0xBA CLEANUP_CONNECTION | 11 CLEANUP_CONNECTION (declared), 34 CANCEL_MATCHMAKING (`BD :1385-1392`) | **0xBA MAILBOX** (cancel search / leave). Inside a session, leaving is the "leave" flag in the input byte. | |
| 0xBE FETCH_CODE_SUGGESTION (31 B, `:2012-2105`) | none (no code-entry UI exists in any Brawlback branch) | **0xBE MAILBOX** `{prefix UTF-16[9], index i32, scroll s8, mode u8}` → suggestion | `direct-codes.json` / `teams-codes.json` reused unchanged |
| 0xE3 GET_RANK / 0xE4 FETCH_RANK (15-byte reply, `:3351-3373`) | none | **0xE3/0xE4 MAILBOX** before the search; **SESSION** for ranks both players see; **LOCAL** for your own post-set change | |
| 0xB5 SET_MATCH_SELECTIONS, 0x82 MATCH_SELECTIONS, 0xBC GET_NEW_SEED | 6 SET_MATCH_SELECTIONS (declared), 12 GET_NEW_SEED (declared), P2P `CMD_GAME_SETTINGS` merge | **none** | The CSS/SSS are shared state driven by inputs. RNG is shared state, seeded by the session RTC (`G2 HLE_Misc.cpp:607-621`). |
| 0xBB SEND_CHAT_MESSAGE, 0xC3 GET_PLAYER_SETTINGS | none | **Input byte** (chat id) + **SESSION** (each player's 16 message strings) | |
| 0xBF OVERWRITE_SELECTIONS, 0xC0/0xC1 GP_COMPLETE/FETCH_STEP, 0x85 COMPLETE_STEP | none | **none**: strike/counterpick runs as game logic on shared state, with the server's stage list in SESSION | |
| 0xBD REPORT_GAME (368 B), 0xC2 REPORT_SET_COMPLETE, 0xC4 REPORT_MATCH_STATUS_UPDATE | 4 MATCH_END (`GameReport` → POST `https://lylat.gg/reports`, `BD :1160-1215`; disabled on the game side with `#if 0`) | **none from the game.** Dolphin's confirmed-frame reader sends `reportOnlineGame`, `reportOnlineMatchStatus`, set completion and `bannedStateFlags`. | Fires once per confirmed event, never on re-sim |
| 0x86 SYNCED_STATE (ranked desync recovery) | none | Later: a recovery keyframe from the host. With option B, recovery becomes a reload instead of a reconciliation. | |
| 0x35-0x3C replay recording | 19-26 replay commands | **none**: Dolphin records the replay as the start keyframe (or the boot) plus the confirmed input log | Replay format still open (2.5) |
| 0xD1/0xD2 file load, 0xD3/0xD4 GCT | 30-33 allocs/dump (Gen-1 heap tracking) | none | |

**Dolphin-side matchmaking client.** Port `I/Slippi/SlippiMatchmaking.cpp`, as Brawlback already did in `BD Source/Core/Core/Brawlback/Netplay/Matchmaking.cpp`. _Done: see 5.5._
- Keep Slippi's wire format, but **add back** what Brawlback dropped: `user.connectCode` and `displayName`. Brawlback sends only uid and playKey (`:495`).
- Keep Brawlback's useful `search.game {id, revision, type, name}` block (`:496-506`) and add our `buildHash`.
- Hand the punched local port to Dolphin's `NetPlayServer` (host) or `NetPlayClient` (guest).
- Have the host send punch datagrams to the guest's external address while the guest connects. Slippi gets the same effect by connecting from both sides (`I/Slippi/SlippiNetplay.cpp:125-152`).
- Fall back to the relay after 3 s.

### 5.4 Menu screens to build

**Starting point.** Brawlback Gen 1 hijacked Brawl's own Wi-Fi flow (all hooks installed at `BA Rollback_Hooks.cpp:1539-1584`):
- `SkipDirectlyToCSS` at `sora_menu_main+0x2E4F8` sends the main-menu Wi-Fi path straight to the Wi-Fi character select.
- Other hooks fake the Nintendo WFC login, Mii rendering, friend code and connection: `setToLoggedIn` `0x8014B5F8`, `disableMiiRender` `0x80033b48`, `forceFriendCode` `0x8014b4bc`, `forceConnection` `0x8014b3b8`.
- The CSS/SSS countdowns and network-error dialogs are removed (`sora_menu_sel_char+0x4220/0x56A8/0x53A4`, `sora_menu_sel_stage+0x141C/0x30F0`), and so is the disconnect panel (`sel_char+0x4A70`).
- The game waits for a match in Brawl's online training room, with status text printed on its message bar through `MuMsg::printf` (`ReplaceTrainingRoomText` `0x800fd49c`).
- Exiting returns to the Direct/Quickplay screen (`sora_scene+0x3770C`).

**No code anywhere relabels the main-menu Wi-Fi button or adds code entry** (Brawlback sweep, all branches). The "Brawlback → Direct / Quickplay" menu in our memory notes is not in any public repo, and research 06 §5 is still pending.

The table maps each Slippi screen to the Brawl/P+ screen we reuse, using existing assets only.

| # | Slippi screen (source) | Our screen | Assets and work |
|---|---|---|---|
| 1 | Online submenu: Ranked, Unranked, Direct, Teams (+ Log In / Update when locked), a description line, name + code shown (`ASM/Online/Online.s:70-83`, `HandleOnlineLockedOptions.asm:27-79`) | Brawl's **Wi-Fi top menu**, reached from the main-menu Wi-Fi button. _Built (2026-10-07):_ WITH FRIENDS → Brawl's two-button page retitled WITH FRIENDS: BASIC VERSUS = Direct, TEAM BATTLE = Teams (the code-based modes). WITH ANYONE → Brawl's Wi-Fi OPTIONS page, the one page whose buttons are labelled with the game's font: "Unranked" / "Ranked". Slippi's descriptions in the description line. | Existing button frames and font; new strings only (`docs/game-code.md` §6, "The mode pages"). |
| 2 | CSS with a 3-line status panel, "Press START to lock in / search", spinner, "Hold Z to disconnect" (`LoadCSSText.asm:93-160, 509-905`) | Brawl's **Wi-Fi CSS** (`sora_menu_sel_char` in net mode) with Gen 1's timer and error hooks. Status text goes in the CSS's existing message window via `MuMsg`, using Slippi's strings verbatim. | No spinner art: use text dots, or the CSS's own "waiting" animation if one exists. **Wait on the CSS as Slippi does, not in Brawl's training room as Gen 1 did.** |
| 3 | Connect-code entry: Melee name-tag keyboard in code mode, 8 chars, full-width `＃`, L/R history scroll, Z to accept (`TextEntryScreen/*`, `Allow8Characters.asm`) | Brawl's **name-entry keyboard** (the Names screen used for tags), restricted to A-Z / 0-9 / `#` | Raise Brawl's tag-length limit to 8, as Slippi raised Melee's. History comes through mailbox 0xBE. Direct and Teams share the screen. |
| 4 | Opponent found: name on the CSS, both press START, VS splash | The CSS shows the opponent's panel (shared state after plug-in) and their name from SESSION | Brawl's Vs mode has no VS splash, so go to Brawl's normal loading screen. No new screen. |
| 5 | Stage choice: Unranked random, Direct loser picks, Teams P1 picks (research 04 §4.6) | Unranked: skip the SSS (random from the server list). Direct/Teams: P+'s **SSS**, unrestricted (_corrected 2026-10-07: Slippi does not restrict the loser's pick, so neither do we; only Ranked's strike screen restricts stages_) | P+'s own stage striking can mark stages unavailable (greyed with an X); kept behind a debug flag for Ranked (`docs/game-code.md` §11, "The stage select") |
| 6 | Ranked GameSetup: strikes 1-2-1, then winner bans and loser picks; step timers 30/30/10 s for strikes, 30 s ban/pick, 45 s character (`C/Scenes/Ranked/GameSetup.c`, `.h:16-19`) | P+ **SSS in a strike mode**: struck stages greyed, turn text and timer in the SSS message area. Character re-pick happens on the CSS in Slippi's order. | The largest game-side piece. Text plus existing stage icons only; no Slippi rank badges or other art. |
| 7 | Rank on the CSS: badge + "GOLD 2 1653.5", animated rating change after a set (`C/Scenes/CSS/RankInfo/RankInfo.c`) | A text-only rank line in the CSS info pane, with the rating change from LOCAL | Brawl has no badge art, so text only. Tier names are generic. |
| 8 | Results → back to the CSS still connected; START to rematch | Brawl's results screen, then back to the Wi-Fi CSS in the same session | Hook the results→CSS transition. Exiting goes back to screen 1 (Gen 1's `ExitWifiCSS…` hook). |
| 9 | "DISCONNECTED" (red), "DESYNC DETECTED", poor-connection OSD | Red text in the game's font: in a match drawn with the game's text renderer (`ms::CharWriter`) at the top of the HUD (no free `MuMsg` window exists there); none on the CSS, as on Slippi | Existing font. _DISCONNECTED built 2026-10-07_; _DESYNC DETECTED built 2026-10-09_ (ends the game on both, no winner, still connected); _Ranked and room sets restart it from the agreed state, 2026-10-13_ |
| 10 | Quick chat: D-pad category window, 16 messages (`C/Scenes/CSS/Chat/Chat.c`) | A text-only window in the CSS message pane; in-match notifications as text | Later phase |

All new visible content is text in Brawl/P+'s own fonts, placed in existing panes. **No new images, and no AI-generated graphics.** Where Slippi shows art we don't have (rank badges, the chat window frame), we show text instead.

### 5.5 Matchmaking client and the session hand-off (implemented)

_Added 2026-10-07 with the `matchmaking` branch of `dolphin/` (off `rollback-fixes`)._

**What exists.** `Source/Core/Core/Online/` in our Dolphin fork:

| File | What it is |
|---|---|
| `User.{h,cpp}` | Slippi's user handling (the Rust `user` crate behind `SlippiUser`): reads `<User>/Online/user.json` (`D_ONLINE_IDX`, the launcher's `DOLPHIN_ONLINE_DIR`), polls for it every 500 ms until it parses and then stops, fetches users-rest `GET <accounts>/user/{uid}?additionalFields=chatMessages,rank`, logout deletes the file, app state 0/1/2 by comparing `latestVersion` with `Online::APP_VERSION` (0.1.0). |
| `Matchmaking.{h,cpp}` | A port of `SlippiMatchmaking.cpp` plus the connect phase of `SlippiNetplay.cpp` (`ThreadFunc` up to "connection successful"), same states, timeouts, messages and wire format: punched port `41000 + rand % 10000`, mm connect 20 × 500 ms, `create-ticket` with `user{uid, playKey, connectCode, displayName}`, `search{mode, connectCode: [full-width Shift-JIS bytes]}`, `appVersion`, `ipAddressLan`; 5 s for `create-ticket-resp`; `get-ticket-resp` in 2 s windows with no client limit; Slippi's LAN rule; 8 s P2P window from both sides; Direct requeues with a new ticket on failure, Teams reports "Could not connect to players: ...". Deviations: no ISO-hash wait (the build-hash check is section 6 work), no default Melee stage list, an unusable peer address is an error instead of an exception, and a 500 ms settle after the P2P connect (see below). |
| `OnlineSession.{h,cpp}` | The hand-off interface (below). |
| `OnlineClient.{h,cpp}` | What Slippi's EXI device does with `user` / `matchmaking` / `slippi_netplay`: `FindMatch` (FIND_OPPONENT), `Cleanup` (CLEANUP_CONNECTION: a fresh IDLE matchmaking at once, the teardown on a thread), status for the mailbox and the harness. |
| `Timeouts.h` | Slippi's online timeouts in one place (5.6). |
| `Config/OnlineSettings.{h,cpp}` | `[Online]`: `MatchmakingHost` (`mm.brawlonline.net`), `MatchmakingPort` (43113), `UseDevServer` (127.0.0.1), `AccountsUrl`, `DevAccountsUrl`, and Slippi's `ForceNetplayPort`/`NetplayPort`/`ForceLanIP`/`LanIP`. |
| `Online/ServerAddress.{h,cpp}` | mm's IPv4 address for the search, the online connection and the rooms' endpoint probe. DNS is asked every time; its last answer is kept in the online folder's `server-address.json` and used only when a lookup fails (bug report #1047). |

The harness drives it with `online_status`, `mm_search_direct`, `mm_search`, `mm_status` and `mm_cancel` (`docs/harness-protocol.md`, "Online play"). The game drives the same calls through MAILBOX 0xB9/0xB4/0xB3/0xBA (`Online/GameBridge.cpp`, 5.2), verified end to end from the in-game menus by `harness/tests/test_online_game.py`.

**The hand-off contract** (`OnlineSession.h`). Matchmaking ends, like Slippi's, with a live ENet connection to every remote player, made from the punched local port. It hands over:

```cpp
struct Match {
  std::string match_id;
  bool is_host;                   // Slippi's "decider" (port 1)
  int local_player_index;         // 0-based
  u16 local_port;                 // the punched UDP port (mm and P2P)
  std::vector<PlayerInfo> players;  // uid, display_name, connect_code, port 1-4, is_local, ip_address, ip_address_lan, chat_messages
  std::vector<u16> stages; u32 items;
  std::vector<Endpoint> remotes;    // per remote player, Slippi's LAN rule applied
  std::vector<Endpoint> connected;  // the source address the P2P connection came up with
};
class P2PLink;  // the connected ENet host and peers; Release() or TakeHost()

class SessionBackend {
  virtual std::optional<std::string> Start(const Match&, P2PLink, const picojson::object& selections) = 0;
  virtual void Stop() = 0;           // CLEANUP_CONNECTION / leave
  virtual SessionStatus Status() const = 0;
};
namespace Online::Session { void SetBackend(std::unique_ptr<SessionBackend>);
                            std::optional<std::string> Start(const Match&, P2PLink, const picojson::object& selections); }
```

`Start` runs on the matchmaking thread and must return quickly. A backend that binds its own UDP socket calls `link.Release()` first: it disconnects every ENet peer, waits (up to 1 s) until the peer has acknowledged, and destroys the host, so the port can be bound again with the NAT mapping the peer already uses. Waiting for the acknowledgement matters: both sides release at the same moment and rebind the same ports, and a disconnect still being retransmitted reaches the peer's next socket, where ENet accepts it into a connection still being set up (the session id is not checked yet) and kills it; that made the guest's first netplay join fail for 5 s. For the same reason matchmaking waits 500 ms after the P2P connect before handing over, so the peer's side of the handshake has finished. A search that ends during the connect or the settle (the player cancelled it) disconnects its peers with the data `P2PLink::LEFT_DISCONNECT_DATA` ("LEFT"), and a side that gets that disconnect from a player it connected to gives the match up at once, as a failed connect does (1v1 searches again, Teams shows its error, without naming the leaver unreachable). Until 2026-12-18 the cancelled side destroyed its host without a word and the other handed the match to a session that waited 20 s for a player it never heard from (bug report #831). A plain disconnect (data 0) is not taken as a leave: it is the release after a connect that worked, which can reach a side still in its settle.

**Backend 1 (implemented): whole-machine netplay**, the synchronized boot of option A (5.1). It lives in `Online/NetPlaySession.{h,cpp}` (`NetPlayOnlineBackend`) with a `NetPlayUI` that has no UI, so no netplay window ever opens, as on Slippi. A frontend makes it available with `NetPlaySession::SetFrontend` (a callback that boots a game): **DolphinQt's main window does so at start-up** (the netplay game then boots through `MainWindow::StartGame`, in the usual render window), and DolphinNoGUI does so under the harness. Backends are named factories (`Online::Session::RegisterFactory/Select`); the one used is `[Online] SessionBackend` (default `netplay` until 2026-10-07, `gameplay` since). The Qt NetPlay window refuses to open while an online session runs, and the online session refuses to start while that window has a session. Verified from the launcher to the rollback session with two `Dolphin.exe` (`harness/tools/e2e_launcher.py`). The decider stops any running game, hosts a rollback `NetPlayServer` on its punched port and boots the game once the guest has joined and has it; the guest joins from its punched port (`NetPlayClient` gained a `local_port` argument) to the address the P2P connection came up with. Verified end to end (`harness/tests/test_online.py::test_direct_match_hands_off_to_rollback_session`): both instances boot P+ under GekkoNet with the host on the decider's punched port.

**Backend 2 (merged 2026-10-07, the default): the gameplay-only session** (`Gprb::Session`, `Core/Rollback/GameplayOnlineBackend.cpp`, from branch `gameplay-rollback`). Both frontends register it at start-up (`Gprb::RegisterOnlineBackend()`: DolphinQt's main window, DolphinNoGUI's `main`) and select `[Online] SessionBackend`, now `gameplay` by default; `netplay` stays selectable (`-C Dolphin.Online.SessionBackend=netplay`, or the harness's `online_session_backend` / `mm_search_direct backend=`). The server's `stages` list of the match goes to the session: the host draws every random stage from it with Slippi's stage pool (no repeats until the list is used up), i.e. every Unranked game and Direct's game 1 (empty: P+'s legal list, Slippi's fallback). Direct's loser picks from P+'s whole stage select, not restricted to the list, as on Slippi. The match then starts from both games' own character select (`docs/game-code.md` §11). The mapping as it was planned:

| `Online::Match` | `Gprb::Session` |
|---|---|
| `is_host` | `ConnectOptions::host` |
| `local_port` | `ConnectOptions::local_port` (after `link.Release()`) |
| `connected[0]` (guest) | `ConnectOptions::remote_host`, `remote_port` |
| the local player's `display_name` | `ConnectOptions::name` |
| `selections` | `SetSelections(selections)` |
| `Stop()` | `Gprb::Session::Stop()` |
| `Status()` | `Gprb::Session::Status()` (`phase`, peer, RTT) |

A `GameplaySessionBackend : Online::SessionBackend` of about 40 lines does it (`gameplay-rollback` already has it as `Gprb::MakeOnlineBackend`). After the merge it only registers its factory, `Online::Session::RegisterFactory("gameplay", Gprb::MakeOnlineBackend)` (at core start-up, before the frontends call `Online::Session::SelectConfigured()`), and is chosen with `[Online] SessionBackend = gameplay` (or `-C Dolphin.Online.SessionBackend=gameplay`, or the harness's `online_session_backend`); its branch's direct `SetBackend` call in `HarnessServer.cpp` goes away. Three points for the merge:
1. **The host must send first too.** `Gprb::Session` lets the host wait for the joiner's first packet (`HandleControl` learns `peer_ip` from it). Behind a NAT that only works if the host's mapping is open to the joiner, which the P2P window did a moment ago; to keep it open the host should send its control packets to `connected[0]` from the start, as Slippi connects from both sides.
2. **The peer timeout.** `Gprb::Session` sets `gekko_set_disconnect_timeout(..., 10000)`; it should use `Online::PeerSilenceTimeoutMs(delay)` (5.6).
3. **Leaving.** `Stop()` must tell the peer (a "leave" control message) so the other side reacts at once, as Slippi's graceful ENet disconnect does, instead of after the 7 s timeout.

Alternatively the gameplay session could keep the ENet link (`P2PLink::TakeHost()`), as Slippi's `SlippiNetplayClient` keeps its host; `Gprb::Session` speaks raw UDP today, so re-binding is the smaller change.

### 5.6 Disconnects: Slippi's behaviour and what our game must do

Source: Slippi Dolphin `SD` = `refs/slippi-dolphin/Source/Core/Core` (Ishiiruka has the same logic, e.g. `I/HW/EXI_DeviceSlippi.cpp:1286-1301, 1440-1462`), the game side `ASM/Online` and `C`. ENet defaults from `refs/slippi-Ishiiruka/Externals/enet` 1.3.13 and our `dolphin/Externals/enet` 1.3.18 (same timeout logic).

**Detection in a match.**
- **A silent peer: about 7.2 s.** The game asks Dolphin for inputs once per frame (ONLINE_INPUTS, hooked after `PAD_Read`, `ASM/Online/Core/TriggerSendInput.asm`). When the newest remote input is more than `ROLLBACK_MAX_FRAMES` (7) frames old, the frame is halted (`SD/HW/EXI/EXI_DeviceSlippi.cpp:1383-1384`; the remote input already carries its delay) and `stall_frame_counts[i]` grows by one per halted frame (`:1391`); any frame with enough input resets it (`:1387`). Above `60 * 7` (`:1394`) Dolphin force-disconnects that player (`:1399`, `SD/Slippi/SlippiNetplay.cpp:1577-1585`). That is (delay + 8 + 421) frames ≈ 7.2 s after the last packet at delay 2.
- **ENet's own timeout** runs alongside: Slippi never calls `enet_peer_timeout`, so the defaults apply (limit 32, minimum 5000 ms, maximum 30000 ms, ping every 500 ms). Pads travel unsequenced (`SlippiNetplay.cpp:707-714`), so only ENet's pings are reliable; ENet drops a silent peer somewhere between 5 and 10.5 s depending on RTT. Either detection leads to the same flow; the stall counter is the deterministic rule.
- **A peer that leaves on purpose** (closes Dolphin, holds Z) sends an ENet disconnect (`SlippiNetplay.cpp:741`), which the other side sees after RTT/2 plus a frame.
- No other timeout exists in a session: the CSS lobby and the selection exchange wait indefinitely ("Waiting on opponent"). Ranked's between-games steps have their own timers (`C/Scenes/Ranked/GameSetup.c:231-357, 848-853`).

**What we do now (Dolphin side).** GekkoNet's disconnect timeout is `Online::PeerSilenceTimeoutMs(delay)` (7191 ms at delay 2) instead of GekkoNet's 5000 ms default (`NetPlayClient::InitGekkoSession`). On the drop, whole-machine netplay stops the game on both sides (the server relays the stop) and shows an OSD `DISCONNECTED` in red until the game can show it itself. Measured (`test_direct_match_hands_off_to_rollback_session`): a guest frozen for 6 s stays in the match; a guest frozen for longer is dropped 7.22-7.23 s after the freeze (4 runs, polled every 50 ms), and both games stop, with both processes still alive.

Fixed on the way: the stopping side crashed every time a dropped peer ended the game (an access violation 5-7 s into the freeze, also on `rollback-fixes` `7b2227fd5e`). `NetPlayClient::StopGame` ran on the netplay thread and destroyed the GekkoNet session while the CPU thread was still in a frame whose queued save writes a checksum into GekkoNet's memory. The session now lives until the next game's `InitGekkoSession` or the client's destructor. (Round 3 reported that both games stop; with the round 3 binary, `run/bin/menu-7b2227fd5e`, the stopping host crashes in our reproduction, both early in the boot and on the CSS.)

**What we do now in the gameplay-only session (the default, 2026-10-07).** The same silence limit, for GekkoNet in a match and for the session's own check outside one; leaving sends a "leave" at once. The session ends on both sides (`peer timed out` / `peer left`) and Dolphin sets LOCAL `disconnected` (5.2). In a match the game plays the error sound and ends the game through its own end (the departed player loses its last stock, so the match reaches its ordinary game set), then goes straight back to the online CSS; the next `GET_MATCH_STATE` finds the session gone, cleans up and reads IDLE, so the CSS shows its idle prompt. On the CSS the same IDLE path runs at once. Since 2026-10-07 as Slippi: in a match the game draws `DISCONNECTED` in red at the top of its HUD and, 90 frames later, ends the match as Brawl's pause-screen quit does (end type 3: no "GAME!", "No Contest"), then goes back to the CSS with the character still selected. Dolphin's red OSD message is only a fallback for a game that did not show the text within 30 frames (`docs/game-code.md` §11). Measured: the drop 7.3-7.4 s after the opponent's Dolphin was killed, back on the CSS and idle a few seconds later (`test_opponent_leaves_in_the_middle_of_a_game`). Closing the game window is a leave, not a silence: emulation stops long before the process exits, so the gameplay backend leaves the session as emulation stops (`Gprb::RegisterOnlineBackend`, a `Core::State::Stopping` hook; Core notifies it before the CPU stops) rather than at process exit; the other side sees `peer left` within a round trip (0.06-0.08 s measured, `test_online_leave.py`).

**What the game must do (the in-game UI to build).** Dolphin reports a disconnect to the game as Slippi's ONLINE_INPUTS result 3 does: in the gameplay-only session as a `disconnected` flag in the LOCAL block (5.2), read at the frame-end boundary; under whole-machine netplay the game is simply stopped until the reboot model goes away. Copy Slippi's flow exactly:

1. **In a match** (`ASM/Online/Core/TriggerSendInput.asm:257-266`, `StartEngineLoop.asm:280-311`, `224-244`):
   - play the ERROR sound (Melee common sound 3; Brawl's equivalent system "error" sound);
   - draw `DISCONNECTED` in red (`0xFF0000FF`, scale 0.7) centred near the top of the HUD (`StartEngineLoop.asm:33-39`, canvas `Menus/InGame/InitInGame.asm:170-191`); it stays until the scene ends;
   - end the game as an LRAS-type end (end type 7, the local player as the "pauser"), with **no "GAME!"** graphic or announcer (`Core/CustomizeMessageLRAS.asm:58`), and an end screen of **90 frames (1.5 s)** instead of 110;
   - report the game with winner index −3 (`Core/InitOnlinePlay.asm:374-385`); ranked also reports set completion `abnormal_completion` (`SD/HW/EXI/EXI_DeviceSlippi.cpp:3218-3228`) and, on the side that closed Dolphin, `abandoned` (`:206-214`);
   - go straight to the **character select** (Unranked, Direct, Teams; no results screen). Party goes to the results screen (`Slippi Online Scene/main.asm:584-735`).
2. **On the character select** (also when the opponent drops while both wait there between games): the next GET_MATCH_STATE finds the peer gone, cleans up and becomes IDLE (`EXI_DeviceSlippi.cpp:2155-2208, 3000-3034`). The CSS plays the BACK sound and returns to its idle text: `<Mode> Mode`, "Character selected", and "Press START to enter code" (Direct, Teams) or "Press START to search" (Unranked, Ranked) (`ASM/Online/Menus/CSS/HandleInputsOnCSS.asm:72-85`, `LoadCSSText.asm:517-645, 762-905`). **No error state and no disconnect text**; the player's character stays locked in and START searches again.
3. **Ranked between games** (`C/Scenes/Ranked/GameSetup.c:793-806, 614-628, 1276-1307`): the red DISCONNECTED image (text in our case) and the ERROR sound; after 30 frames the "return to the CSS" prompt, and A or START goes to the CSS.
4. **Leaving on purpose**: on the CSS while connected, hold Z for 48 frames (`DISCONNECT_HOLD_DELAY = 0x30`, about 0.8 s; the hint reads "Hold Z to disconnect") sends CLEANUP_CONNECTION, a graceful disconnect; while searching, one press of Z cancels ("Press Z to cancel"); in the error state the header reads "Error" and Z clears it ("Press Z to clear error") (`HandleInputsOnCSS.asm:14, 172-205, 539-561`).
5. **LRAS** ends the game for both players without disconnecting: Direct through the real pause, Unranked and Teams through Slippi's client-side pause, none in Ranked and Party (`EXI_DeviceSlippi.cpp:2515-2518`, `Core/InitPause.asm:13-41, 65-101, 146-169`). No "GAME!"; the other player hears the PAUSE sound; both return to the CSS still connected. A disconnect while paused unpauses (`Core/PreventPauseStranding.asm:18-29`).
6. **Poor performance** (ranked only): Dolphin terminates the match and both sides show a red OSD message for 15 s (`EXI_DeviceSlippi.cpp:1220-1227, 1337-1348`). It is the only OSD message in Slippi's disconnect paths. Ranked does not exist yet.
7. **Teams**: one dropped player is despawned on every client at the same frame and the match continues; DISCONNECTED and the end only come once every remote player is gone (`EXI_DeviceSlippi.cpp:1674-1697`, `SlippiNetplay.cpp:1565-1585`).

In Brawl terms (built): the HUD text is drawn with the game's text renderer and font (no `MuMsg` window is free in the match HUD), the LRAS-style end is the pause screen's quit (the match's `stOperatorInfoMelee` flags), and the CSS idle state is screen 2 of 5.4.

---

## 6. Online-mode rules enforcement

QA finding (`harness/tools/qa_reachability.py`, run `run/artifacts/qa-reachability/report.json`, 2026-10-06, vanilla P+ v3.2 fixed-delay netplay):
- The joiner's controller opened the **Code Menu** on the CSS and in a match (`0x804E0034 == 4` on both instances), and turned on **Debug Mode** (`0x80583FFF = 1`).
- **Wario-Man / Giga Bowser** were reachable by holding L when leaving the CSS (CSS char 0x2D/0x2C, fighter 0x31/0x30).
- **Holding B** on the CSS took both players back to `muMenuMain`.

| | Direct | Unranked | Ranked |
|---|---|---|---|
| Code Menu (L+R+D-Down) | closed in the frame it opens: online CSS, stage select and match (built) | same | same |
| Debug Mode / other debug bytes | every Code Menu line at its default at each match setup, so they are off (built) | same | same |
| Giga Bowser / Wario-Man (hold L) | blocked (built): the hold-shield slots lock in as Bowser / Wario; Dolphin and the game refuse 0x2C / 0x2D from the peer | blocked | blocked |
| Hold B to the main menu | replaced by Slippi's "hold Z to disconnect" (cleanup, return to the online menu) | same | same, counts as abandon after game 1 |
| Stages | game 1 random from the server `stages` list, then the loser picks any stage on P+'s stage select (as Slippi Direct) | random from the server `stages` list | strike/counterpick from the server list |
| Rules | P+ competitive default (stocks/timer TBD with the P+ community); pause allowed | fixed, no pause | fixed, no pause |
| Characters | all P+ roster except transformations | same | same, locked for the set as Slippi |

- **Client side:** the netplay codes GCT that ships with our build gates the Code Menu input handler and the hold-L/hold-B paths while an online session flag is set. Its hash goes into every ticket and report.
- **Server side:**
  - The mm server refuses tickets whose `buildHash`/`isoHash` is not on the allow-list (Rev 1 and Rev 2 MD5s from the project memory file, plus the current codeset hash).
  - Game reports carry `bannedStateFlags`: Code Menu opened, debug byte set, transformed fighter, scene left. Dolphin samples them from **confirmed frames** (5.2), so a rolled-back frame never raises a flag.
  - Any flag or illegal stage/character voids the game in ranked and flags the account. The two reports are cross-checked, and replays allow audit.
  - The harness can drive exactly these probes against a test backend (phase tests).

---

## 7. Phased build plan

**Status (2026-10-07):**
- **P0, P1: Direct by code works end to end** (backend, Dolphin and game; `server/README.md`, 5.5, `docs/game-code.md`), with the gameplay-only session (5.1 C) as the session start instead of A or B. The section 6 rules locks (Code Menu, debug bytes, transformations) were built on 2026-10-09 (`docs/game-code.md` §6). Not done from P1: the NAT namespace tests.
- **P3: Unranked matchmaking done; reports and replays not started.**
  - Server (`server/crates/mm`): Slippi's Unranked queue, first come first served, with region buckets inferred from the source address through a prefix table (`MM_REGIONS_FILE`; no table = one bucket, which is the friends-only setting). No rating band yet (it needs P4's rating).
  - The failed-connect rule: after Slippi's 1v1 requeue, the two players are paired with someone else first, and with each other only after a backoff. The ticket TTL ends with an explicit `get-ticket-resp` error. Cancel removes the ticket.
  - Stage lists: `server/config/rulesets.json` has P+'s legal list (15 `srStageKind` ids) for Direct, Unranked and Ranked, sent as `get-ticket-resp.stages`.
  - Dolphin (branch `unranked`, `6449517bc1`, merged into `rollback-fixes` as `4944245954`): Slippi's stage pool over the server's list for every random stage (every Unranked game, Direct's game 1). At the merge the branch's check that replaced a Direct loser's pick outside the list with a random stage was dropped: Slippi does not restrict Direct, so the list only feeds random stages. The merge kept `rollback-fixes`' PPOM v3 GameBridge; the branch had been written against v2 but never touched the layout.
  - Verified from the in-game menus (`harness/tests/test_online_unranked.py`, plugin `pponline` `7ca3a7e`, PPOM v3, merged Dolphin): two strangers go WITH ANYONE → Unranked, search, are paired, and play a two-game set on both stages of a two-stage server list (no repeat); a lone search ends with the server's timeout error; a Direct set draws game 1 from the server's Direct list and plays the loser's Final Destination pick for game 2 although the list does not have it.
  - The game side needed no change: BASIC VERSUS already searches Unranked. Pending game-side items are in `docs/game-code.md` §12.
- **P4 Ranked (2026-10-08): the rating pipeline works end to end; the ranked set screens do not exist yet.**
  - Server: the Ranked queue (closest Elo within ±150, +50 every 15 s), both clients' game and leave reports, the set settled once from them with the 4.4 rules, Elo with no tiers (4.3), `GET /v1/ranked/result`, the rating in `/user/{uid}` (`server/README.md` "Ranked").
  - Dolphin (`Online/Ranked.cpp`): reports every ranked game and early leaves, counts the best of three, closes the connection once the games are back on the CSS after the deciding game, fetches the result; `GET_RANK` (0xE3) for the game.
  - Game: the Ranked CSS shows the rating (and the last set's change) where Direct shows the player's code. Launcher: the rating as a number instead of Slippi's tier, the leaderboard position, and the Leaderboard and Profile (match history) pages over `GET /v1/ranked/leaderboard` and `GET /v1/me/matches`.
  - Game setup (2026-10-08): Slippi's ranked steps on P+'s stage select with P+'s striking: game 1 strikes the five starters 1-2-1, later games the winner bans and the loser picks (Dave's stupid rule), then the winner and after it the loser choose characters (`docs/game-code.md` §6, "Ranked game setup"). Since 2026-10-19 characters come first (P+ is character first): game 1 both pick at once and blind once the opponent's name shows, games 2+ the winner then the loser, then the stages. The server sends `starters` with the ranked match.
  - Not built: poor-performance termination, the build-hash allow-list on reports, replays. Not wanted (user, 2026-10-08): cooldowns for repeat leavers (they take the loss), public replays, seasons.
- **P1.5, P5: not started.** P2 (keyframe start) was replaced by the gameplay-only session.

Effort is in developer-weeks for one experienced developer. **Backend** is this document's services. **Dolphin** is C++/Rust in our fork. **Game** is the Syriinge plugin plus the netplay GCT. **Launcher** is the fork of slippi-launcher. The Dolphin and game columns assume the rollback core (another workstream) already plays a stable 1v1 in a synchronized-boot session.

| Phase | Deliverable | Backend | Dolphin | Game | Launcher | Test approach |
|---|---|---|---|---|---|---|
| **P0** Skeleton | `backend/` Cargo workspace (`core`, `api`, `mm`, `relay`), Postgres migrations, docker-compose for dev, systemd units and Caddyfile | 0.5-1 | — | — | — | `cargo test`; `docker compose up` on Windows (Docker Desktop) or plain processes |
| **P1** Two friends, direct connect by code, with rollback (session start **A**) | Accounts (open sign-up with email verification; invite-only until 2026-10-08), connect codes, mm direct mode with hole punching and the LAN rule. Dolphin: `user` crate from slippi-rust-extensions (user.json watcher), port `SlippiMatchmaking.cpp`, the mailbox (5.2), match-found → netplay session on the punched port (5.3), banned-state blocks (section 6). Game: Wi-Fi menu repurposed (screen 1), code entry (3), CSS status (2, 4, 9), rules lock (section 6). Launcher: rebrand, login/sign-up against our API, `user.json`, ISO and SD/codeset check. | 2-3 | 4-5 | 6-8 | 2-3 | Unit tests for pairing and code assignment. Protocol golden tests using openmelee's JSON fixtures. **ppharness:** mm and api run as plain local processes; two DolphinNoGUI instances each get their own test `user.json` in the instance user dir, search for each other by code through the menus (scripted pads), and their P2P traffic goes through `netsim` presets. NAT tests on Linux CI use network namespaces + nftables masquerade for full-cone, port-restricted and symmetric NAT. `qa_reachability.py` rerun online must find nothing. |
| **P1.5** Relay fallback | Relay service; client falls back after 3 s | 1 | 1 | — | — | A symmetric-NAT namespace pair must connect through the relay |
| **P2** Keyframe session start (**B**) | Host→guest delta keyframe over P2P/relay, catch-up, port values (name, controls, lock-in), full `DoState` including IOS/SD | — | 5-7 | 1 | — | Go/no-go test in 5.1: 20 drop-in runs, dual core, confirmed-frame hashes equal for 10 min, keyframe size and join time measured under `typical`/`bad_wifi` |
| **P3** Unranked matchmaking | Unranked queue with region buckets; confirmed-frame result reader; match reports; replay = keyframe + input log, uploaded | 2 | 3 | 1-2 (random stage, unranked rules) | 0.5 | Harness runs N instance pairs queued at once: every pair matched exactly once, both reports agree, replays stored and re-simulated to the same result |
| **P4** Ranked | OpenSkill, sets, placements, abandon/void rules, rank fetch. Game: SSS strike/counterpick (screen 6), CSS rank text (7). Dolphin: set tracking, poor-performance termination, rank via mailbox/SESSION/LOCAL | 3 | 2-3 | 6-8 | 1 | Rating unit tests against openskill.js reference vectors. Harness scripts a full Bo3 with strikes on both instances. QA probes and forged reports (disagreeing winners, banned flags) must void the game. |
| **P5** Website, leaderboard, ops | Sign-up/profile/leaderboard pages, admin CLI and page, email, restic backups, monitoring | 2 | — | — | 0.5 (links) | Page snapshot tests, a restore drill from restic, an external uptime probe |
| **Later** | Quick chat (screen 10), teams 2v2 (needs rollback core N-player), spectating/broadcast relay | 1-2 | 3-4 | 3-4 | 1-2 | — |

**Totals to ranked (P0-P4):**

| Area | Weeks |
|---|---|
| Backend | about 9-11 |
| Dolphin | about 15-19 |
| Game | about 14-19 |
| Launcher | about 4 |

That is roughly **10-12 months for one person**, or 5-6 months with one person on backend and launcher and another on Dolphin and game. The game-side menus are the least certain estimate: they need Brawl menu reverse engineering beyond what Gen 1 left.

---

## 8. Risks (expanded)

1. **How the online session starts (5.1).**
   - Whole-machine rollback needs identical machines at session start, and Slippi's UX connects players mid-game.
   - Recommendation: option B (Orca-style keyframe at connect, with our own delta transfer), with option A (synchronized reboot) as the Phase 1 interim. Reject C (Slippi/Brawlback-Gen-1 gameplay-only rollback).
   - Residual risks for B:
     - transfer time on slow uplinks;
     - IOS/SD state in the keyframe;
     - P+'s JIT-dependent first frames;
     - dual-core determinism after a load. Our dual-core findings show render-side G3D state diverging, which makes a whole-RAM hash noisy.
   - Fallback: ship A permanently, which costs one visible reboot per connection.
2. **NAT.** Mitigated by the relay. It costs bandwidth and one more service to run.
3. **Client-reported results.** Mitigated by:
   - confirmed-frame reporting from both clients;
   - dual-report agreement;
   - replays;
   - banned-state flags;
   - the build-hash allow-list.

   There is no real anti-cheat; this is the same trust model as Slippi's.
4. **Single box.** An outage stops all matchmaking, though games already connected survive. Mitigated by backups and a documented rebuild; a second region can come later.
5. **Menu reverse engineering.** Gen 1's hooks cover the Wi-Fi CSS path only. The Wi-Fi top menu, the name-entry keyboard in code mode, and the SSS strike mode are new Brawl RE work.

## 9. Open questions for the user

1. **Session start.** Agree with option B as the target and A for Phase 1? If B's transfer is slow on someone's connection, is a visible reboot (A) acceptable for them?
2. **Orca code.** May we reuse Orca's GPL keyframe and result-reader code with attribution, or reimplement it? (Reuse is legal; reimplementing avoids "built on Orca" optics.)
3. **The "Brawlback → Direct / Quickplay" Wi-Fi menu.** Where did you see it? It is in no public Brawlback repo or branch. If it exists unpushed, asking the Brawlback team for it would save weeks.
4. **Email.** Is a friends phase without email (invite codes, admin password resets) OK? _Answered: email from day 1 (2026-10-06), and on 2026-10-08 invite codes were removed: anyone can create an account._
5. **Names.** What domain name and product name should the hostnames and website use? _Answered 2026-10-07: the product is **Brawl Online**. The hostnames stay placeholder subdomains of `fluffycat.gay` (`accounts.`, `mm.`, `updates.`) until the subdomains are chosen. Later the same day: the domain is **brawlonline.net**. The apex serves the website, the accounts API (`/v1`) and the launcher update feed (`/updates/launcher`); `mm.brawlonline.net` is matchmaking (UDP 43113, a DNS-only record)._
6. **Ruleset.** Stocks, timer, and stage lists for unranked and ranked: adopt P+'s current competitive ruleset, or ask the P+ team?
7. **Replay retention.** Keep ranked replays forever and the rest for 90 days?
