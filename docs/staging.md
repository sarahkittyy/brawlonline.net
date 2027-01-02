# Staging: test a build on Windows and the Mac before pushing

`tools/staging/staging.py` runs a staging server on this PC and builds packaged Windows and macOS
clients from one commit. The clients start like fresh installs and talk only to that server. Nothing
touches production, the real installs or the shared `dolphin/build`.

```
python tools/staging/staging.py server up           # Postgres + accounts + mm, reachable on the LAN
python tools/staging/staging.py win build            # package main (or --ref <commit>) for Windows
python tools/staging/staging.py mac build            # the same commit for the Mac (built on the Mac)
python tools/staging/staging.py win run --fresh      # first start, like a new install
python tools/staging/staging.py mac run --fresh
python tools/staging/staging.py server mail          # the sign-up verification links
python tools/staging/staging.py server seed-fake     # fake players, rooms, live games, history
python tools/staging/staging.py status
python tools/staging/staging.py down                 # stop clients and server; the database stays
python tools/staging/staging.py test                 # CI's tests on main: `linux test`, then `win test`
```

## What it sets up

| | Where | Lifetime |
|---|---|---|
| Staging database | `run/staging/pgdata` (the portable Postgres from `run/postgres-portable`, 127.0.0.1:54339) | kept; `server reset-db --yes` empties it |
| accounts | `http://<this PC's LAN IP>:18080` | `server up` / `server down` |
| mm | UDP `<LAN IP>:43213`, spectating on (`MM_SPECTATE`; config.json `"spectate"`: off, witness, on), no rematch hold (`MM_REMATCH_HOLD_SECS` 0: two who just played are paired again at once; config.json `"rematch_hold_secs"`, prod 60) | same |
| Website | `http://<LAN IP>:18097`, the checkout's `website/` as it is on disk (below) | `server up` / `server down` |
| Mail | `run/staging/mail.jsonl` (MAILER=file); `server mail` prints the links | kept |
| Windows build | worktree `run/staging/src` (own Dolphin build), packaged to `run/staging/win/app` | rebuilt by `win build` |
| Server binaries | `run/staging/cargo-target`, built from the same commit by `win build` | same |
| Windows profiles | `run/staging/win/profiles/<name>` | `win reset` / `run --fresh` delete one |
| Mac build | `~/code/brawlonline.net/brawl-staging/src`, app in `~/code/brawlonline.net/brawl-staging/app/Brawl Online Staging.app` | rebuilt by `mac build` |
| Mac profiles | `~/code/brawlonline.net/brawl-staging/profiles/<name>` | `mac reset` / `run --fresh` |
| P+ release zip | `run/staging/pplus/pplus-<version>.zip` (Mac: `~/code/brawlonline.net/brawl-staging/pplus/`) | kept; downloaded once per P+ release |

Ports and addresses are in `run/staging/config.json` (written on first use, with the database
password and play-key secret). The LAN IP is the one that reaches the Mac; edit `lan_ip` there if
it changes, then `server restart`.

## How the clients are pointed at staging

The packaged launcher runs in its test mode (`PPO_TEST_MODE=1`) with:
- `PPO_USER_DATA_DIR`: the profile folder. Settings, logins, logs, the replay database and the
  Dolphin the launcher installs all live there. Deleting it is a fresh install.
- `PPO_ACCOUNTS_URL` / `PPO_WEBSITE_URL`: the staging accounts server / the staging website.
- `PPO_UPDATES_URL`: a URL on the staging server that has no feed, so a staging build never
  updates itself to a release.
- `PPO_DOLPHIN_EXTRA_ARGS`: `-C Dolphin.Online.MatchmakingHost/MatchmakingPort/AccountsUrl=...`,
  so Dolphin's matchmaking and user lookups go to staging too.

The same settings are also baked into each staging app as `resources/staging-env.json`, which the
launcher applies at start-up. So a staging app started any other way (the Dock, Finder, a
double-click on the `.exe`) still uses the staging profile `a` and the staging servers, never the
real install. Releases never contain that file.

A second account on the same machine: `win run --profile b` (or `mac run --profile b`).

The Brawl disc: with `brawl_iso` in `config.json`, every `win run` points the profile's Settings
disc (and each mod build that read the same image) at that file before the launcher starts, so
Dolphin and EmissaryRecomp read it. Keep it on an internal drive: EmissaryRecomp reads the disc on
the game's thread, so a slow or sleeping USB disk freezes the window until the read finishes. A
fresh profile still picks its disc by hand in the first run; the next `win run` moves it.

### Against production

`win run --prod` starts this stage's Windows build against production instead: real accounts,
real live games to spectate, the prod catalog's games. It uses its own profile (`prod`, or
`--profile`), logs in to nothing (log in by hand with a real account) and leaves the shared games
folder out. The app's `staging-env.json` fills every `PPO_` variable that is unset, so `--prod`
sets the staging server ones to a blank, which the launcher reads as unset and takes its own
production defaults (Dolphin's are production's too). `PPO_UPDATES_URL` stays the dead staging
feed, so the build never updates itself to the release, and the stage's EmissaryRecomp build is
still the one installed. Anything played there is played on production with an unreleased build.

## Accounts

Each `run` starts the client logged in to a staging account of its own, so the board's runs (each
on the next free profile) and its 2v2 are always different players:

| Profile | Windows | Mac |
|---|---|---|
| a | Red | Yellow |
| b | Blue | Green |
| c, d, e, f, g, h | Orange, Pink, Lime, Gold, Brown, Black | Cyan, Purple, Teal, Silver, White, Gray |

The account is `staging-<name>@staging.test`, password `staging-pass`, made in the staging database
the first time it is used: email verified, rules accepted, a connect code (`RED#1`, ...). Before the
client starts, `run` logs in to the accounts server and writes that session into the profile:
Settings' `accounts` then list only that account, and `sessions.json` holds its token (`plain:`,
which the launcher reads as well as its own keychain-encrypted ones). The rest of the profile is
kept. If the server can't give a session, `run` says so and the client starts with the profile's
own login.

Every account in the staging database is an admin (the launcher's Admin entry, Mute, Ban, Rename), also one signed up by
hand: `server up` sees to it (`make_admins`). The fake players (`fake-…`, `seed-…@staging.test`) stay plain players, because
no admin can be muted or banned. A launcher that was open meanwhile shows the admin tools after a restart.

`--account <name>` picks another of the names, `--account none` keeps whatever the profile is
logged in as (an account you made by hand). `--fresh` logs in to nothing unless `--account` is
given, so its first start still signs up or logs in by hand. Fake players (`server seed-fake`)
give these accounts friends and history only once they exist: run the seed again after their
first use.

`--controls pad|keyboard` on `win run` / `mac run` sets port 1 for that profile before it starts:
`pad` is the GameCube adapter (`[Core] SIDevice0 = 12`), `keyboard` a standard controller
(`SIDevice0 = 6`, which Dolphin sets up on the keyboard in `GCPadNew.ini`), the other ports empty.
It is written into the profile's own `netplay/User/Config/Dolphin.ini` (made if the profile is new:
the launcher's installs keep it), not given as `-C`: this Dolphin defaults every port to the adapter
and opens it while any config layer names it, so a keyboard window with only `-C` would still take
the adapter from the other one. It also sets EmissaryRecomp's `[gc_keyboard] enabled` in the
profile's `netplay/emissary-recomp/UserData/Config.toml` (`pad`: port 1 is the first controller SDL
finds; `keyboard`: the keyboard, while its window has focus).

## Discord connect

With `discord_client_id` and `discord_client_secret` in `config.json` (the "Brawl Online" application's OAuth2 keys),
Settings > Social > Discord's Connect account goes through real Discord. The application's Redirects must include
`http://<lan_ip>:18080/v1/discord/callback`. Without the keys the staging server connects a made-up Discord account at
once. The server reads them when it starts: `server restart` after a change.

## Controller mode

`tools/staging/controller_walk.py --port <port> [page ...]` walks the launcher's pages with a simulated controller and
names every control it can't reach and everything only the mouse can click (docs/design/controller-mode.md). The
launcher runs with that remote debugging port (`PPO_REMOTE_DEBUGGING_PORT`) and is logged in; a page takes up to a
minute. Fake players (`server seed-fake`) give it something to walk through.

## Stages

`--stage NAME` before the command (or `STAGING_STAGE=NAME`) is a second staging beside the first,
for a branch whose server the first's database can't go back from: its own folder
`run/staging-NAME` (database, server binaries, client build, profiles), its own ports (the first's
+ 100, unless its `config.json` says otherwise; a new stage takes the first's Mac and LAN settings)
and its own Mac folder `~/code/brawlonline.net/brawl-staging-NAME`. Only P+'s release zip, the
downloaded games and mods ("Shared games" below) and the Mac's `ccache` shim are shared.

## EmissaryRecomp

Since the merge of `emissary-recomp` (439552bb4), main's launcher can play Project+ with
EmissaryRecomp, so any stage built from main can have it too:

```
python tools/staging/staging.py win build
python tools/staging/staging.py emissary build
python tools/staging/staging.py server up
python tools/staging/staging.py win run --profile a --engine emissary --controls pad
```

- `emissary build` builds EmissaryRecomp (`config.json` `emissary_repo`, default `E:/emissary/src`,
  at `emissary_ref`, default `brawlonline/windows-build`, or `--ref`) in a worktree in the stage's
  `emissary/src`, with the stage's `src/` as its Brawl Online core (`-DBRAWL_ONLINE=<src>`): the
  same core as the stage's Dolphin, server and launcher, whatever the recomp's `brawl_online.lock`
  pins. It uses that checkout's `toolchain/` and translates the extracted disc in `emissary_game`.
  The build is packed as a release `v<VERSION>-staging.<time>` in `emissary/releases/`, alone (a
  CI-style `EmissaryRecomp-<tag>-Windows.zip` + `manifest.json`, appVersion = the stage's
  `latest_version`, protocol 1). Full builds take ~15 min at 6 jobs; later ones are incremental.
  A change to the recomp alone needs only this, not `win build`; a change to `core/` needs
  `win build` first (the recomp takes its core from the stage's `src/`).
- `win run` gives the launcher that folder as its release feed (`PPO_EMISSARY_RELEASES`) whenever
  the stage has a build, so Settings > Add-ons installs and updates EmissaryRecomp from it (a running
  launcher takes a new build before its next game). `--engine emissary` sets the profile's "Play
  Project+ with" to EmissaryRecomp (`--engine dolphin` back); without `--engine` the profile keeps
  what was picked in its launcher. A profile that hasn't installed it yet is asked to on its first
  Play.
- `emissary build --mac` builds it on the Mac (Apple silicon) for the stage's Mac clients: the same
  `emissary_ref` (or `--ref`), pushed into `<Mac stage>/emissary/repo.git`, checked out in
  `emissary/src` and built by the recomp's own `tools/release-macos.sh` with the Mac's `src/` (the
  commit of its `mac build`, which must be 5310e80fa or newer) as its core. The disc is extracted
  once from `mac_emissary_disc` (default `~/Games/SSBB_NTSC.iso`) into `mac_emissary_game`
  (default `~/code/brawlonline.net/emissary-game/DATA`, shared by every stage). The release
  (`EmissaryRecomp-<tag>-macOS.tar.gz` + `manifest.json`) goes to the Mac's `emissary/releases/`.
  A full build takes ~40 min there; later ones are incremental. The recomp ref needs EmissaryRecomp's
  macOS build (`brawlonline/macos`, c02d7a0).
- `mac run` gives the Mac's launcher that folder as its feed in the same way; `--engine` there sets
  the Mac profile's "Play Project+ with". `PPO_REMOTE_DEBUGGING_PORT=<port>` before `mac run` opens
  DevTools on the Mac's launcher (127.0.0.1 there: tunnel it with `ssh -L`).
- The `emissary` stage (`run/staging-emissary`, a junction to
  `C:\Users\sarah\brawl-staging\staging-emissary`, its own server and the accounts
  `recomp@staging.test` / `dolphin@staging.test`, password `staging-pass`, from
  `run\emissary-test\seed.py`) was the branch's staging before the merge. Nothing builds it any
  more; `--stage emissary destroy --yes` removes it once its accounts aren't wanted.

## The website

`http://<LAN IP>:18097` (`tools/staging/site.py`) is brawlonline.net on staging: the files of this checkout's `website/`,
so an edit shows on a reload without a build, and accounts' pages and API behind the same address, as nginx has it. Log in
with a staging account (Sarah's for trying logins: email `sarah`, password `sarah`). There is no launcher release on it, so the home page's download buttons lead nowhere.

`/wii/` and the launcher's Wii page get their Brawl Online files from the test bench's last build
(`tools/wii/bench.py publish`, `run/staging/wii/feed`). A card made there plays on staging, not on brawlonline.net, and
needs `bench.py up`. Without a build, `/wii/` says "Coming soon" and the launcher can't make a card with Brawl Online.

## A real Wii

`python tools/wii/bench.py up` adds what a Wii needs beside the servers: updates over HTTPS, matches against a player on
the PC, a profiler. See "The test bench" in [wii.md](wii.md).

## The agent board's staging buttons

The board's header (D:\code\agent-board) has Run Windows and Run Mac (a client on the next free
profile of the first staging, built from `main`) and a Staging panel: what each build holds (its
commit, how far behind `main` it is, the recomp's core), whether the server is up, and the builds:
Windows, Windows recomp (`emissary build`), Mac, Mac recomp (`emissary build --mac`), Build
everything (Windows, its recomp, then the Mac) and Run 2v2. Each Run on a machine gets the other
controls: the controller while no staging client running on that machine (any stage) has it, else
the keyboard. Each Run is logged in to its profile's account ("Accounts" above), so Run 2v2 is
Red, Blue, Yellow and Green. Run 2v2 puts profile a on the controller and b on the keyboard on each machine. The
engine a client plays with is its profile's Settings > Game "Play Project+ with".

The panel's Tests section runs CI's tests on `main` ("CI's tests before a push" below): Linux,
Windows, or Test both. Each row shows the last run's commit, passed or failed, how far behind
`main` it is, and the failed steps with their first failed tests. Ship's Push launcher and Push
both are locked until both passed on exactly the commit they would push; the line beside them says
what is missing, with a Run tests button. Tests count as builds there: one at a time, never beside
a build.

## CI's tests before a push

`linux test` and `win test` run the tests CI runs on a commit (`.github/workflows/client.yml`), so
a test that fails does so before the push instead of in CI. Every step runs even after another
failed; the failed tests are named at the end, and each result is kept in
`run/staging/tests/<linux|win>.json` (what the board shows). `--ref` as for builds (default `main`,
committed work only). The slow launcher tests are `#[ignore]` and left out, as on CI; `--all` runs
them too (docs/ci.md, "Launcher tests").

- **Linux** (`linux test`): the `linux` job's steps, in the WSL distro `linux_distro` in
  `config.json` names (default `BrawlTauriLinux`: Ubuntu 24.04 with Node 24 in `~/node`, rustup and
  WebKitGTK's headers). A `git archive` of the commit is copied into `~/brawl-ci-tests/src` there
  with rsync by checksum, so only changed files get new times and cargo rebuilds only what changed;
  `src` is a repository of its own with one commit of those files, as the page's build stamps
  `git rev-parse --short HEAD`. The rank badges are placeholders (no token). Then `npm ci` when
  `package-lock.json` changed, `npm run typecheck`, `npm run build`, `npm test`, and the launcher
  crates' `cargo-nextest run --workspace --locked --profile ci` with `TZ=America/New_York`, target
  folder `~/brawl-ci-tests/target`.
  At the same time as the typecheck and the page's build, the server's e2e tests
  (`server/crates/e2e`), which no CI job runs (`server.yml` deploys without tests):
  `cargo-nextest run -p e2e`, target folder `~/brawl-ci-tests/server-target`, against a Postgres of
  its own (cluster `~/brawl-ci-tests/pgdata` on 127.0.0.1:54349 there, started for the step and
  stopped after it, log `~/brawl-ci-tests/postgres.log`). They catch what only a real database
  shows, such as a query of mm's its `pp_mm` role is not granted (`mm_grants.rs`; the 2026-12-20
  outage). A failed test is tried once more; one that passed then shows as FLAKY in the log. The
  distro needs Postgres 16's programs, without a cluster of the package's own: as root,
  `echo "create_main_cluster = false" >> /etc/postgresql-common/createcluster.conf`, then
  `apt-get install --no-install-recommends postgresql-16`. (Until 2026-12-23 they ran in `win test`,
  where their loopback connections set off this PC's loopback stalls: 3 minutes or more, for 30 s
  in WSL.)
  Last, Dolphin's Linux build with the job's own `.github/scripts/build-dolphin-linux.sh`, since GCC
  refuses code that MSVC and Apple's clang take (a missing `<utility>` stopped launcher 0.2.65's CI):
  a shallow checkout of the commit with its submodules in `~/brawl-ci-tests/dolphin-src`, build tree
  and ccache in `~/brawl-ci-tests/ci-cache`. It is skipped when `dolphin/` and `core/` are those of
  the last build that passed (`run/staging/tests/linux-dolphin.json`), and otherwise compiles only
  what changed; the first one takes about 20 minutes. The distro needs the packages of `client.yml`'s
  "Build packages" step.
- **Windows** (`win test`): the `windows-tests` job (CI runs it only when `CLIENT_WINDOWS_TESTS` is
  `true`, so otherwise this is where they run): the commit in `run/staging/src` (as `win build`),
  `npm ci` when needed, then `cargo-nextest run --workspace --locked --profile ci` with the dev
  profile's debug info and incremental files off, target folder `run/staging/test-target`. This
  PC's time zone should be Eastern, as two tests' reference data are; a test that fails with "a
  connection of this computer to itself did not get through" met this PC's loopback stalls.
- cargo-nextest is the version and sha256 the commit's `client.yml` pins, downloaded once into
  `run/staging/tools`.
- The macOS job runs no tests: what fails there fails to build (`mac build`).

## Builds

`--ref` is a commit, branch or tag (default `main`); only committed work is built.

- **Windows** (`win build`): checks out the commit in `run/staging/src`, links the submodules and
  `toolchains/` to this checkout's copies, builds the server (`cargo build --workspace`),
  Dolphin (the `ninja-release-x64` preset, as CI configures it), the plugin and the launcher. It
  then stages Dolphin as `build-dolphin-windows.ps1` does and runs
  `launcher/src-tauri/packaging/win/package.mjs --build --folder` (no installer). Builds run at
  below-normal priority. The first build is a full Dolphin build; later ones are incremental.
- **Mac** (`mac build`): pushes the commit to `~/code/brawlonline.net/brawl-staging/repo.git` (a stage's own folder) over
  SSH, copies the plugin built here, and runs CI's `build-dolphin-macos.sh` and
  `launcher/src-tauri/packaging/mac/package.mjs --build --app-only` on the Mac without a signing
  identity (ad-hoc signed, not notarized).
  Qt comes from `~/code/brawlonline.net/brawl-dev/qt/6.6.3/macos` (`mac_qt`; the version
  `build-dolphin-macos.sh` builds with, the last Qt that runs on macOS 11: its bundle check refuses
  6.8.3's frameworks, which need macOS 12), and Node 24 from your nvm.
  Dolphin is built with Homebrew hidden, as on CI: Homebrew's Qt 6.11 had leaked in through an
  rpath and made Dolphin abort at start, and a build that still refers to `/opt/homebrew` is
  refused. `mac setup` checks these and writes a pass-through `ccache` into
  `~/code/brawlonline.net/brawl-staging/bin` (nothing is installed).
- The Dolphin bundle's version is `0.1.0-staging.<commit>`, so a new build replaces the Dolphin an
  existing profile installed.

Logs: `run/staging/logs/` (`win-build.log`, `mac-build.log`, `accounts.log`, `mm.log`,
`postgres.log`).

## Fake players

A staging server has only your own test accounts on it, so most of the launcher is empty. `server
seed-fake` fills it with made-up players (staging only: production never sets the variable that
turns the live part on).

```
python tools/staging/staging.py server seed-fake            # after `server up`; again after new sign-ups
python tools/staging/staging.py server seed-fake --remove   # take every fake row out again
```

It needs a staging server built from a commit that has `server/crates/accounts/src/staging_fake.rs`
(`win build`, then `server restart` once, so accounts starts with `STAGING_FAKE_STATE`).

**In the database** (`tools/staging/seed_fake.py`, the same rows the server writes):
- 60 fake accounts, `fake-<name>@staging.test`, password `staging-pass` (any of them can log in).
  Profiles with a country, 1-3 mains and a few socials; a few hide their flag or main.
- Ranked: every tier, Bronze 3 to Legendary, plus three still placing and four who never played
  Ranked. Each fake's rating history follows the server's Elo rules: an early climb 60-26 days ago
  against opponents without accounts (shown as deleted accounts), then sets among the fakes.
  `admin ranked recompute` gives the ranks from the history.
- Unranked, Direct, room (1v1, FFA, teams, some with a published fake ruleset) and 2v2 matches among
  the fakes over the last 30 days, with the game reports the match history reads. `admin unranked
  rebuild` rates the Unranked games; the 2v2 ratings are rated as the server does. About a fifth of
  the Unranked, Direct and room matches are on a mod (Cobalt 1.34, REX 0.5 or vBrawl V4,
  `MOD_GAMES`: `mm_matches.game`, that game's stages from `server/config/games.json`), so Match
  history shows its per-game rows ("Cobalt 1.34 - Unranked"). Ranked and 2v2 stay P+.
- Six published rulesets by fakes: Auto L Cancel v4, Catfight BO5, Friday Doubles, and one per mod
  with its `game` and its own starters and counterpicks (Cobalt Weekly, REX Saturdays, vBrawl
  Classic; a mod's room matches play its own or none). They stay when the seed runs again (an
  account may publish 10 an hour); `--remove` deletes them.
- Every real account with a connect code (not seed_ranked.py's `seed-*` accounts, unless
  `--include-seed-ranked`): 8 fake friends, 2 friend requests from fakes and 2 to fakes, and 40
  matches against fakes over the last two weeks, more of them lately: 22 Ranked sets (their rating
  goes on from where it was, after their own last set, so rating history and rank move; a few
  against the same player), 7 Unranked, 3 Direct with friends, 5 room games and 3 2v2 matches.
  Four of them are on mods: Unranked on Cobalt and REX, Direct on vBrawl, a room on Cobalt.
  Accounts made later get theirs when the seed runs again.
- `queue_searches`: two weeks of searches by the fakes. Unranked waits about 0:22, Ranked about
  0:40, 2v2 about 1:00 most hours; late at night (UTC 11-14) Ranked and 2v2 searches mostly give up
  ("never") and Unranked has too few to tell.

**Live** (`run/staging/fake-state.json`, which accounts reads while `STAGING_FAKE_STATE` names it and
reads again when it changes; `accounts/src/staging_fake.rs`): about 34 fakes online in the social
stream's list, 6 P+ rooms (Peachy's friends-only FFA, a named waiting FFA, two full 1v1s and a
teams room in game, a lone waiting 1v1), 3 Brawl Mods rooms (REX with an SD card and codes,
Tatsunoko vs. Capcom with codes, Mario Kart Wii) plus one for each of the first three games of the
stage's games store ("Built-in games" below), and 7 live games (2 Ranked with the top players,
Direct, 2 Unranked, a room's game and a 2v2), with spectator counts and the queue and in-game
counts. Every real account's friends are spread over it: Peachy in her friends-only room, one
friend in a live game, two in the launcher, four offline.

**What fails when clicked**, each with the server's usual answer: joining a fake P+ room (the game
says the room doesn't exist), joining a fake Brawl Mods room (its game isn't yours), watching a fake
game ("This game has ended."), and a message or invite to a fake ("That player is offline."). Friend
requests, profiles, the leaderboard and match history work as with real players.

`--remove` deletes the fake accounts and every row naming one (matches, reports, rating changes,
friends, requests, searches, rulesets), takes the fake sets' changes back out of the real accounts'
ratings and 2v2 ratings (as they were, if they played nothing since), recomputes ranks and Unranked
ratings, and deletes the state file, which turns the live fakes off at once.

## Tournaments: a second staging, and being many players alone

Playing a tournament alone takes many accounts and a server of its own to fill and empty, so it has **a
second staging** beside the first: `--stage tournaments` before any command (or `STAGING_STAGE=tournaments`).
Everything of it is in `run/staging-tournaments/` (database, server binaries, worktree, client build,
profiles), on its own ports (accounts 18180, mm 43313, Postgres 54439: the first's + 100), so both
servers run at once and neither touches the other. For the first one, leave `--stage` out.
`--stage tournaments destroy --yes` removes it.

These lines work in PowerShell and in cmd as they are:

```
python tools\staging\staging.py --stage tournaments win build --reuse-dolphin
python tools\staging\staging.py --stage tournaments server up
python tools\staging\staging.py --stage tournaments server seed-tournaments
python tools\staging\staging.py --stage tournaments win run --profile a
python tools\staging\staging.py --stage tournaments server seed-tournaments --remove
```

`win build` makes the server and the launcher (with `--reuse-dolphin`: Dolphin and the plugin are the first
staging's); `server up` starts the server when it is not running (a board run's server ends with the run);
`server seed-tournaments` makes 40 accounts and 14 tournaments in every state, and again any time for a fresh
set (clocks start over); `win run --profile a` is a launcher (log in as me@staging.test / staging-pass). The same lines are
scripts in `run\tournaments-test\` (not in git): `start.bat` (server, fresh seed, one launcher),
`seed.bat`, `stop.bat`, `build.bat`, `build-dolphin.bat`, and `stage.bat <any staging.py command>`.

`--reuse-dolphin` takes the first staging's built Dolphin, game plugin and node_modules instead of half an
hour of compiling, and says so when `dolphin/` or `game-code/` differ between the two commits. They do
since `tournaments` made the game always offer a set's games to spectators and open an Other Games
room for a set: with the reused Dolphin a set can be watched only when its players show their games, as
before, and an Other Games set's Play opens an ordinary room instead of the set's (mm is not told which
set it is for). Leave the flag out (when nothing else is using the PC) for a Dolphin built from the
branch.

**Being someone else.** In a staging launcher the sidebar has one more button, bottom left beside the fold
arrow (test mode only, never in a release): every account of the stage's server, searchable, one click
each: yours and the clients' first, then the seeded ones, the fake players last. `server up`, each `win run` /
`mac run` and the seeders write the list (`<stage>/tournament-accounts.json`) from the database, so an account
signed up since is there at the next start. Each has a session of its own in it, so no password is asked for. A click
opens **another launcher** as that account, beside the one clicked in, so every player has a window
(`launcher/src-tauri/app/src/test_accounts.rs`). Each account has a profile of its own next to the first
(`run/staging-tournaments/win/profiles/acct-<name>`), made on the first click from the clicked
launcher's settings (the disc, the interface; not its logins), its extracted game assets and disc check,
and the Project+ that launcher has installed (`share_project_plus` there: the 2 GB card as a hard
link, the launcher DOLs, the save template and the install's marker), so the new launcher downloads,
verifies and extracts nothing. It still makes its own patched SD card on its first start (2 GB, a few
seconds: the copy games write to). Its replays go to its own `Replays` folder in the profile (with the
default, Documents, two players on one PC wrote the same file name into one folder and the second game said
"Your replay folder refused the replay"). The new launcher logs in by itself. A second click on an account whose launcher is open brings
that one to the front (the one opened by `win run` itself stays where it is). `win stop` closes them all; `win reset --profile acct-<name>` deletes one.

**The accounts** (`tools/staging/seed_tournaments.py`), all with the password `staging-pass`:

| Account | Is |
|---|---|
| `me@staging.test` (sarah, SARA#001) | The one that plays every part. `--me <email>` uses an account of yours instead |
| `t-ash@staging.test`, `t-birch@staging.test` | TOs: Ash owns Catfight 3, Midnight Brawl, Check-in Cup; Birch owns Doubles Night, Sunday Doubles |
| `t-cedar@staging.test` | The banned TO of No TOs Left (cannot log in) |
| `t-admin@staging.test` | An admin account: Featured, every tournament's staff threads, changes any tournament's TOs |
| `t-<name>@staging.test`, 36 of them | Players: io, vex, nyx, pip, juno, wren, rook, onyx, quill, ember, sable, lumen, kestrel, ... (names of 2 to 15 characters, each with a main and a flag) |

**The tournaments**, by what `me` is in each:

| me is | Tournament | State | Try |
|---|---|---|---|
| owner | Kitty Weekly 12 | Registration: Singles (12), Doubles (3 teams, players without a partner; Sable and Lumen ask me, I ask Ember) | Accept a partner, pair players as staff, seed, open check-in, start |
| owner | Start Me Up | Check-in, 6 of 8 checked in | Start: the two who did not check in are dropped |
| owner | Auto Forfeit Mini | Check-in, all 4 in; 60 s clocks that forfeit | Start it and answer nothing: it plays itself out in a few minutes |
| owner | Draft Bracket | Draft, link only | Settings, add an event, publish, delete |
| admin | Catfight 3 | Featured, running, 16 players, several rounds | Every staff act. Sets: G answered by one player, H held, I has an objection, J 1-0 with stopped clocks, K disputed, P a DQ, Q an absent player, R a reported game waiting. Chat with pins, four staff threads |
| mod | Doubles Night | Running doubles, 8 teams | A mod's acts (no Details editing): finished sets with games, one held |
| entrant | Midnight Brawl | Running, my set is called against Ember | Play; on a second launcher be Ember and Play too |
| entrant | Sunday Doubles | Check-in: my partner Juno checked in, I have not | Check in |
| entrant | Check-in Cup | Check-in open | Check in, leave |
| entrant | Vanilla Night | Running; an Other Games event (vanilla Brawl on the disc alone, two codes that do nothing); my set is called against Ember | Play: the Other Games page opens the set's room with my own game of that disc; as Ember on a second launcher, Play joins it; report the score; as Ash, Join the room from the set. Needs a Dolphin built from the branch (below) |
| nobody | Winter Arcadian | Featured, registration, 20 entered | Enter |
| nobody | Ladder Finals | Featured, complete | Placings, every set's games |
| nobody | Rainy Day Bracket | Cancelled | Only by its link: a cancelled tournament is in no list |
| nobody | No TOs Left | Registration; its only TO is banned | No TOs in People; as `t-admin` the staff threads of Zephyr and Harbor |

Clocks are the API's longest (an hour for each thing a player owes, staff decide, a reported game
waits for its answer, an hour to object), except in Auto Forfeit Mini. An hour after seeding every
called player reads as absent: seed again. Three things no API call reaches are written into the stored
bracket by the seeder: the absent player's clock (moved back an hour) and the stage and characters of
finished games (staff-entered games have none; a set played in its room records them).

A set played for real needs two launchers with a game each: profiles `a` and `b`, each on its own
account, both pressing Play on the same set. A tournament set's room takes only its own players.

**Seeing it as someone outside the closed beta** (docs/design/tournaments.md section 12.1): the seeder opens
tournaments to everyone, and an admin account always sees them, which every account here is. So close them again
(`server admin tournament who-sees testers`, `server admin tournament who-creates admins`), make the account a plain
player in the stage's database (`UPDATE users SET role = 'user' WHERE email = 't-juno@staging.test';`, until the next
`server up`), and restart its launcher.

## Connections: start.gg and parry.gg without anyone's real account

A staging server never talks to start.gg or parry.gg. `server up` starts a stand-in for both beside it
(`tools/staging/fake_platforms.py`, the stage's `fake_platforms_port`: 18090, a named stage's 18190) and
points accounts at it (`PARRY_URL`, `PARRY_API_KEY`, `STARTGG_*`). What the stand-in answers is one file,
`<stage>/fake-platforms.json`, read again on every request: who signed up for a tournament there and what
they typed, whether the Brawl Online bot is a manager of it, its sign-up's questions, start.gg's users.
Edit it to play the platform's side; the launcher's button that reads the platform now (the round arrow on
a linked tournament's page) shows the change at once.

```
python tools\staging\staging.py --stage tournaments server seed-connections
python tools\staging\staging.py --stage tournaments server seed-connections --remove
```

`server seed-connections` (`tools/staging/seed_connections.py`; docs/design/tournaments.md section 21) makes
eight accounts (`c-<name>@staging.test`, password `staging-pass`, added to the launcher's account list) and
four tournaments, and gives `me@staging.test` a part in each:

| Tournament | What it shows |
|---|---|
| Parry Weekly 7 | parry.gg, run by Marlo (`c-marlo`). Nine signed up: me (a request waits: the corner card, "Is this you?"), Ember (linked), Rook (typed a name), Vexa (said No), Juno (typed Ember's code), Pip (matched by hand), Moss (no answer), Quill (their own request waits), and one added by name. As Marlo: what each typed, whom it asked, Match |
| Parry Setup Night | parry.gg, run by me. Hidden there and the bot not in it: the Staff tab's alert. Set `"bot": 2` (and `"hidden": false`) for it in the file: the next alert is the missing question, and Add adds it |
| Start.gg Open | start.gg, run by Marlo, who linked as an organizer. Me, Ember (linked), Rook, Vexa and one added by name |
| Start.gg Setup | start.gg, run by me, who has not linked as an organizer: the alert, and the words for the sign-up with the address players link at |

Linking start.gg, from the launcher (Settings > Connections, or a start.gg tournament's page) or from the
website's page (`<accounts address>/link/`), opens the stand-in's consent page in the browser: a list of
its users, one click to be one of them (me is the user called like the account). `"auto": "<key>"` in the
file picks one with no page at all, for scripts.

To add a sign-up on the stand-in's parry.gg by hand: one more entry in a tournament's `signups`
(`{"user": "p-new", "tag": "someone", "typed": "SARA#001"}`), then the round arrow.

Linked events on the stand-in (docs/design/tournaments.md section 7.3): "Start.gg Open" has one event there,
`tournament/startgg-open/event/singles`, which its event here follows; Ember, rook, Vexa and the guest are
entered, me is not (Enter asks me to link start.gg first, as the real server does). To start its bracket as
its TO would on start.gg, set `"started": true` on that event in the file, then the round arrow: the stand-in
makes a single elimination of the entrants in their order, takes every write (called, in progress, results,
corrections, taken back) and keeps the bracket in the file (`"sets"`); edit a set's `winner` there to play
start.gg's staff. parry.gg's brackets are not stood in for: use the real test tournament (next section).

## Linked brackets on the real test tournaments

To play a linked bracket from several staging launchers while start.gg and parry.gg show it: the stage's server
talks to the real platforms, with an admin's personal start.gg token and the Brawl Online parry.gg key from
`run/secrets` (read by `server up`, never printed), and writes to two tournaments only: start.gg's
`tournament/test-9197` and parry.gg's hidden `test-01a1f586` (`PLATFORM_WRITES_ONLY`; the server refuses any
other). Linking a start.gg account is off in this mode (start.gg's OAuth app sends people back to prod only),
so everyone there is matched to a staging account by hand.

After `run\tournaments-test\build.bat`: double-click `run\tournaments-test\larp-platforms.bat`.
It does, on the `tournaments` stage:

```
python tools\staging\staging.py --stage tournaments server platforms real
python tools\staging\staging.py --stage tournaments server restart
python tools\staging\staging.py --stage tournaments server seed-linked --reset
python tools\staging\staging.py --stage tournaments win run --profile a
```

`server seed-linked` (`tools/staging/seed_linked.py`) makes eight accounts, `l-alder` ... `l-hazel@staging.test`
(password `staging-pass`, added to the launcher's account list), and two tournaments run by `me@staging.test`:

| Tournament | Played from | Who is who |
|---|---|---|
| test-9197 (start.gg) | start.gg `tournament/test-9197`, event `project-singles`: nine entrants, the bracket started there | the admin's own start.gg entrant is me; gamer1 ... gamer8 are Alder ... Hazel |
| test (parry.gg) | parry.gg `test-01a1f586`, event `p-singles`: eight added by name, not started | Alder is me; Birch ... Hazel are the accounts of their names |

`--reset` first takes both brackets there back to the start (start.gg: `tools/startgg/testbed.py reset --go`,
every result taken back, the bracket still started; parry.gg: its `ResetBracket`, not started), so the two can
be played again and again. The parry.gg bracket is started from the launcher: the event's Details tab, Start.

Then play: the sidebar's account button opens another launcher as any of them; a called set's Play takes both
into its room; staff report and correct in the set's panel. Watch it happen on
`https://www.start.gg/admin/tournament/test-9197/brackets` and `https://parry.gg/test-01a1f586/p-singles` (logged
in: neither page shows to anyone logged out). A result entered or taken back there shows in the launcher within
ten seconds (the round arrow reads it at once).

Back to the stand-in: `run\tournaments-test\larp-platforms-off.bat` (the seeded tournaments and accounts go, both
brackets there are taken back to the start, `server platforms fake`, `server restart`).
`server platforms` with no value says which the stage is on.
## Brawlback

Brawlback crossplay (docs/design/brawlback-crossplay.md) needs Brawlback's server and a second
player on Brawlback's own client. Staging has a stand-in for both, all on this PC:

```
python tools/staging/staging.py brawlback up        # the stand-in server (tools/staging/fake_brawlback.mjs)
python tools/staging/staging.py win run --brawlback # a launcher pointed at it
python tools/staging/staging.py brawlback peer      # a player on Brawlback's own client, searching
python tools/staging/staging.py brawlback peer --room project-plus   # ...or hosting a room (also: brawl)
python tools/staging/staging.py brawlback down
```

- **The stand-in** speaks what Brawlback's client v1.0.0 speaks: the session and WebSocket
  endpoints, the Project+ queue, the connection check, rooms (its "lobbies"), `match_found`, and
  the UDP rendezvous Brawlback's Dolphin registers with. It pairs two players whose game hashes accept each other.
  Port 18590 (config.json `brawlback_port`), log `logs/brawlback.log`, one JSON line per event.
- **`win run --brawlback`** gives the launcher `PPO_BRAWLBACK_SERVER` (the stand-in),
  `PPO_BRAWLBACK_TEST_PLAYER` (profile a is the stand-in's test player 1, b is 2, ...: Settings >
  Add-ons > Brawlback > Connect account signs in as that player, no browser), `PPO_BRAWLBACK_ZIP`
  and `PPO_BRAWLBACK_PPLUS_ZIP` (Brawlback's release and Project+'s from the kept zips, no
  download) and `PPO_BRAWLBACK_DOLPHIN_INI` (Brawlback's Dolphin without sound: it takes that from
  its Dolphin.ini, `[DSP] Backend = No Audio Output`, not from arguments as ours does). Without the
  flag a staging launcher talks to Brawlback's real server, as a released one does.
- **`brawlback peer`** signs in as test player 9, joins the queue and, on a match, has Brawlback's
  own client program write the launch ticket and starts Brawlback's Dolphin on it. Search Unranked
  in the staging launcher's game and the two are matched: the launcher closes its game and opens
  Brawlback's Dolphin. `--once` leaves after one match; closing either Dolphin ends the match.
  With `--room project-plus` or `--room brawl` (vanilla Brawl; `--password` to lock it) it opens a
  room instead, which shows in the staging launcher's Home > Other Games under Brawlback; it starts
  the game two seconds after someone joins. The peer's Dolphin has no sound either.
- Brawlback's release (~600 MB, downloaded once) and Project+'s unchanged card are kept in
  `run/staging/brawlback/` for every stage; the peer's own files in `<stage>/brawlback/peer-9/`.
- Brawlback's Dolphin opens its window where it last was, whatever the launcher asks: move it if it
  lands on the wrong screen.

## Built-in games (Other Games)

The launcher reads the catalog of built-in games from `<site>/downloads/games/catalog.json` (docs/design/play-anything.md), which staging's server does not have. Staging serves a store folder of its own instead (one made by `tools/games/games.py publish`):

- The store is `config.json`'s `"games_store"` (a folder with `catalog.json`), else `run/staging/games-store` if that is there. A named stage starts with the first stage's.
- `server up` starts `tools/games/games.py serve` on it (port `games_port`, 18095; log `logs/games.log`), `server down` stops it, and `server status` has its line. Without a store nothing is started and Other Games has only the player's own games, as on a launcher whose site has no catalog.
- Every client gets `PPO_GAMES_CATALOG=http://<lan ip>:<games_port>/catalog.json` (`win run`, and in the app's `staging-env.json` at the next `win build` / `mac build`), so the games show as downloadable and download from this PC.
- `server seed-fake` adds a room for each of the catalog's first three games (their real cards), so their players count on games that are not downloaded.

By hand, for a test-mode launcher that is not staging's:

```
python tools/games/games.py serve --store <store folder> --port 8787
set PPO_GAMES_CATALOG=http://127.0.0.1:8787/catalog.json
```

`tools/games/games.py fetch` and `publish` make the store, `art` changes a game's picture and `icon` sets one for a mod players add themselves (by its launcher file).

## Shared games

The games and mods a launcher downloads (Other Games, the game chips, Settings > Mod Versions: each
game's release, launcher, SD card and save in `<game files>/games/<id>`) are downloaded and set up
once for every profile of every stage, here and on the Mac:

- Windows: `run/staging-shared/games`. `win run` makes the profile's `netplay/games` a junction to it.
- Mac: `~/code/brawlonline.net/brawl-staging-shared/games`. `mac run` makes it a symlink there.
- A profile that already had games of its own moves them in at its next `run`: one copy of each game
  is kept (a complete download before an unfinished one, else the shared folder's), the other is
  deleted. If a running game holds its files, `run` warns and the profile keeps its own folder until
  the next `run`.
- `win reset` / `mac reset`, `run --fresh` and `destroy` remove only the link: the games stay. To get
  a game again from nothing, remove it in a launcher (Settings > Mod Versions) or delete its folder in
  the shared one.
- Launchers running at once see the same games; one sees a game another installed the next time it
  lists them (its start, or opening Other Games). Don't download the same game in two at once.
- The shared cards are never written. Players' launchers write the online plugin into a game's one
  card (docs/design/pplus-mods.md, "One SD card per game"), but a profile whose `netplay/games` is a
  link keeps a copy of its own with the plugin (`netplay/pponline-sd-<id>`): each stage's build puts
  its own plugin on it, and the game's Dolphin writes to it. The launcher makes it from the shared
  card at the profile's first Play of that mod.
- A stage can't be named `shared`.

## First-time notes

- Windows asks once whether `accounts.exe`, `mm.exe` and the staging `Dolphin.exe` may accept
  connections. Allow them on private networks, or the Mac can't reach the server or play against
  this PC.
- A fresh profile goes through the real first run: pick the Brawl ISO, install P+, sign up. Sign-up
  needs the verification link: `server mail` prints it, or `server verify <email>` skips it.
- P+ is downloaded once, not by every profile. `win run` / `mac run` give a profile without the
  launcher's pinned P+ release (a new profile, `--fresh`, or one on an older release) a hard link to
  the kept release zip in its `netplay/pplus/downloads/`, where the launcher looks for a download it
  can reuse: it checks the zip's sha256 and installs P+ from it (the install's own progress, no
  download), then deletes its link. The first time, `run` downloads the zip itself (1.9 GB) and keeps
  it. The release is the one `pplus_release.rs` (`launcher/src-tauri/crates/dolphin_install`) pins in the commit that was built.
- The Mac connection settings (`mac_host`, `mac_user`, `mac_key`, `mac_qt`, `mac_ssh`) are in the
  config file. On Windows the Mac commands use Git's `ssh`/`scp` (`<Git>\usr\bin`), not Windows'
  own: its OpenSSH 9.5 stopped passing on a remote command's output after the first chunk and never
  exited, so `mac build` hung after the Mac had finished. `"mac_ssh"` names another `ssh.exe` (its
  `scp` is the one beside it); empty picks Git's, else the one on PATH.
- Start the staging commands (and the agent board's staging buttons) from the same kind of window
  each time. A server started from an administrator window can't be stopped from a normal one, so
  `win build` (which stops it to replace `accounts.exe`/`mm.exe`) says which pid to stop from an
  administrator PowerShell. `server up` finds a running `accounts.exe`/`mm.exe` from the staging
  ports when `pids.json` has lost it, and keeps it.
- A Visual Studio update reinstalls `cl.exe` and the Windows SDK in their same folders with their
  old file dates, and ninja doesn't notice: the old precompiled header fails every Dolphin object
  with C1853 ("from a different version of the compiler"), and old objects don't link with new ones
  (LNK2038 'C++/WinRT version'). `win build` stamps the compiler's and the SDKs' files in
  `staging-toolchain.txt` in Dolphin's build dir and, when they change, cleans the build dir first,
  so that build is a full one.

## Tear down

- `down`: stops the clients (here and on the Mac) and the server. The database stays.
- `win reset` / `mac reset [--profile b]`: deletes a profile (the next start is a fresh install). The
  shared games stay.
- `server reset-db --yes`: deletes the staging database.
- `destroy --yes [--mac]`: everything but the shared games. It unlinks the worktree's and the
  profiles' junctions before removing them, then deletes `run/staging`, and with `--mac` also
  `~/code/brawlonline.net/brawl-staging` on the Mac.

## start.gg OAuth on staging (a "dev" app of its own)

Brawl Online's start.gg OAuth app sends the browser back only to prod
(`https://brawlonline.net/v1/link/startgg/callback`), and start.gg checks the address it is sent
back to against what the app registered, so linking a real start.gg account on staging needs a
second app that names a staging address. Nothing here is reachable from outside: the address is
`localhost` (or a Tailscale one, below), and only the browser on that machine goes there.

**What start.gg takes** (its documentation does not say; checked 2026-11-19): the developer docs
(developer.start.gg/docs/oauth/oauth-overview) only show `http://exampleurl.com/oauth`, with no
rule on the scheme, host or port, and other people's start.gg apps register
`http://localhost:3000/...` and even a custom scheme (`startgg-ss23://login-callback`), so plain
`http` and `localhost` with a port are accepted. Not known: a raw IP address (a Tailscale
`100.x.y.z`), and whether one app takes several redirect URIs. Try the IP in the form; if start.gg
refuses it, see "Other machines" below.

**1. Make the app** on start.gg: Developer Settings (`https://start.gg/admin/profile/developer`),
OAuth applications, create one:

- Name: `Brawl Online (dev)`
- Application URL: `https://brawlonline.net`
- Redirect URI: `http://localhost:18180/v1/link/startgg/callback` for the `--stage tournaments`
  staging (its accounts port is 18180); the first staging's is
  `http://localhost:18080/v1/link/startgg/callback`. Exactly as typed here: no `/` at the end,
  `localhost`, not `127.0.0.1`.

**2. Put its id and secret** in `run\secrets\startgg-dev.env` (next to the real app's
`startgg.env`; `run/` is not in git):

```
STARTGG_CLIENT_ID=<the app's client id>
STARTGG_CLIENT_SECRET=<the app's client secret>
# Optional: the part of the redirect URI before /v1/link/startgg/callback
# (default http://localhost:<the stage's accounts port>), and the stage it is for
# (its folder in run/: staging, staging-tournaments; default every stage).
STARTGG_CALLBACK_BASE=http://localhost:18180
STARTGG_STAGE=staging-tournaments
```

**3. Restart the stage's server** (PowerShell, from `D:\code\pm_rollback`):

```
python tools\staging\staging.py --stage tournaments server down
python tools\staging\staging.py --stage tournaments server up
```

`server up` then says `start.gg: the app in run\secrets\startgg-dev.env, redirect URI
http://localhost:18180/v1/link/startgg/callback`: accounts talks to start.gg itself (parry.gg stays
the stand-in). It sends the browser to start.gg with that redirect URI, and the link's first page
(`/v1/link/startgg/start`) is on the same address, so the browser's cookie comes back with
start.gg's answer whatever address the launcher reaches the server by (its LAN IP). Take the file
away (or rename it) and restart to go back to the stand-in. The stored links are sealed under the
app's secret, so links made under the stand-in read as gone with the real app, and the other way
round (link again).

**4. Try it**: start the stage's launcher on the same PC (`run\tournaments-test\start.bat`, or
`win run --profile a`), Settings > Connections, start.gg's Link. The browser opens
`http://localhost:18180/v1/link/startgg/start?t=...`, then start.gg's consent page (log in there
with a real start.gg account); Allow brings it back to the callback, which says "start.gg linked",
and the Connections page shows the start.gg account. The website's way in is the same:
`http://<the stage's address>/link/` while logged in, Approve. The accounts log
(`run\staging-tournaments\logs\accounts.log`) has `start.gg linked` with the start.gg user's id, or
`start.gg link: ...` with what went wrong (a redirect URI start.gg does not know shows as an error
page on start.gg itself, before coming back).

**Other machines** (a laptop or the Mac on the tailnet): their browser's `localhost` is not this PC.
Put this PC's Tailscale address in the app instead (`tailscale ip -4` prints it):
`http://<that address>:18180/v1/link/startgg/callback`, and the same as `STARTGG_CALLBACK_BASE`
(`http://<that address>:18180`). This PC's own browser reaches that address too. Accounts listens
on every interface, and the tailnet is only the tailnet's. If start.gg refuses an IP address (or
wants `https`), use the machine's Tailscale name over HTTPS from `tailscale serve`, which stays
inside the tailnet (never `tailscale funnel`, which puts it on the internet):
`tailscale serve --bg --https=8443 http://127.0.0.1:18180`, then
`https://<this PC's MagicDNS name>:8443` is the base (`tailscale status` shows the name; HTTPS
certificates must be on for the tailnet). One app has one redirect URI as far as is known: a
second address is a second app (and a second env file swapped in).
