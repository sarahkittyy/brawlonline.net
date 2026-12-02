# Brawlback crossplay

Sarah's board, 2026-12-01: "so! brawlback is finally out. ... what would it take to get account
linking and crossplay on our end. so that anyone queueing into unranked gets to play with people on
either client. if it requires shipping their own dolphin and plugin, we could have it be an
add-on, that's downloaded automatically when they auth." Then: "uses their dolphin. unranked
launches their dolphin. ... dual queue, first match cancels the other. i have permission, it's ok
if the api breaks later."

Brawlback v1.0.0 (github.com/Brawlback-Team/brawlback-client) is another rollback client for Brawl
and Project+. A rollback match needs both players on one emulator build, one SD card image and one
wire protocol, and Brawlback's are not ours: its own Dolphin (private source; the release ships the
program), Project+'s unchanged v3.2.1 card, no game plugin. So a match between a player of ours and
one of theirs is played in **Brawlback's Dolphin**, found by **Brawlback's matchmaking**, with the
player's **Brawlback account**. The launcher does what Brawlback's own client does, beside ours.

Code: `launcher/src/dolphin/brawlback/` (main), `launcher/src/renderer/lib/brawlback/`,
Settings > Add-ons' card, the sidebar's queue box. Everything about Brawlback's side was read from
its client's source (`protocol.ts` names the files) and checked against its released programs.

## 1. What the player sees

1. **Settings > Add-ons > Brawlback > Connect account.** Brawlback's sign-in page opens in the
   browser (its accounts are WorkOS ones). Back in the launcher the account's name shows.
2. **The set-up runs by itself**, one step after another, each with its progress and a Cancel:
   - *Dolphin*: Brawlback's Dolphin and its Project+ game config, out of its release zip.
   - *SD card*: Project+'s unchanged `sd.raw` (§3).
   - *Disc image*: the Settings disc's MD5, checked against the discs Brawlback pairs (§4).
3. **Ready.** From then on, when the game searches **Unranked**, the launcher searches
   Brawlback's Project+ queue too (the sidebar's search line gets Brawlback's mark; so does Home's
   Unranked button). A switch on the card turns that off without disconnecting.
4. **Whichever finds a match first wins.**
   - Ours: nothing changes; the launcher leaves Brawlback's queue.
   - Brawlback's: our game closes, Brawlback's Dolphin opens on the match, and the sidebar's box
     shows "Brawlback", the opponent's name and where it stands (starting, connecting, playing).
     When that Dolphin closes the match is over and the player is back in the launcher.

Ranked, 2v2, Direct and rooms never search Brawlback. A player who never connects an account sees
the card's one line and nothing else: no download, no connection.

## 2. The two searches

Our own search is the game's: the game talks to our matchmaking, the launcher only learns of it
through the social link's `queue` (`ourSearchOf`: mode `unranked`, and only while the game is open).
`Brawlback` (brawlback.ts) follows that:

| Our search | Brawlback's side |
|---|---|
| starts | connect to its server, say "Do Not Disturb", `queue_join` |
| is cancelled, or the game closes | `queue_leave`, disconnect |
| matched (`playing`) | `queue_leave`, disconnect |

| Brawlback's side | What the launcher does |
|---|---|
| `match_probe` (a candidate) | pings them over UDP as its client does; accepts under 150 ms (its default) and only while our search still runs |
| `match_found` | closes our game (`DolphinManager.closeNetplayForBrawlback`: asked to quit, so its search is cancelled and its connection to our matchmaking drops; ended if it does not), copies the player's controller settings over, writes the launch ticket, starts Brawlback's Dolphin |
| `match_found` after ours matched in the same moment | gives it up (`match_ended`); the other player's Dolphin times out waiting |
| `match_cancelled` before the game runs | ends Brawlback's Dolphin |

The link to Brawlback's server is open **only for a search and its match**. In between the player
is not listed as online there, so its players can't challenge or invite someone whose launcher
shows none of that; while connected the launcher sets "Do Not Disturb" for the same reason.

While a Brawlback match is on, the launcher counts as busy (no self-update) and Play, rooms and
Other Games answer "Dolphin is already open with a game": one game at a time has the controller
adapter.

## 3. The SD card

Brawlback requires Project+ v3.2.1's `sd.raw` byte for byte (2,097,152,000 bytes, SHA-256
`c0bb317a…`): the same file that is inside the Project+ release zip our launcher installs from, and
whose netplay launcher DOL is the one Brawlback ships. Ours can't be used: it carries our plugin.
So Brawlback gets a card of its own, `<netplay>/brawlback/sd.raw`:

1. the card in the netplay User folder, when its SHA-256 is the release's (a fresh install's is):
   copied, no download;
2. otherwise the `user/Wii/sd.raw` entry of Project+'s release zip, read out of the zip on GitHub
   by itself (`remote_zip.ts`), continued where a broken download stopped.

Either way the result's SHA-256 is checked, and its size and time are remembered: a card that
changed since is checked again. Brawlback's Dolphin does not write to it (checked: unchanged after
matches).

## 4. The disc

Brawlback pairs two players when each one's *game hash* is among the other's accepted ones. The
hash is SHA-256 over the launcher DOL (salted with the card's SHA-256) and the disc's MD5 as
Dolphin's Verify computes it; the accepted ones are the same with each disc of its Project+
config's `known_good_hashes` (six NTSC-U dumps today). The launcher has Brawlback's Dolphin read
the Settings disc (`--brawlback-disc-hash`, about half a minute, remembered by path, size and
time), so an RVZ of a good dump counts and a scrubbed image (WBFS) does not.

A disc that is not on the list could only ever meet its exact twin, so the launcher does not
search with it: the card says the disc is not one Brawlback's players use and shows its MD5.
Our own play is not affected (ours accepts discs by their game data, any format).

## 5. Brawlback's Dolphin as an add-on

`<netplay>/brawlback/client/` mirrors Brawlback's portable folder (`Dolphin/` with its own `User`,
`GameConfigs/project-plus/`). It comes from Brawlback's own release on GitHub (the latest; looked
up at the launcher's start and every six hours while connected, never during a search or a match).
Only the needed entries are downloaded (Range requests into the zip): about 25 MB of the 570 MB
archive, without its debug symbols, its other programs and vanilla Brawl's card. Files already
there and whole (size and CRC) are kept, so an update fetches what changed and the player's files
in its `User` folder stay. Remove deletes the folder; Disconnect only signs out.

Windows and Linux (x64) have a download; macOS does not yet (its Dolphin.app needs links and file
modes this plain file copy does not keep): there the card is not shown.

A match's Dolphin is started as Brawlback's client starts it: `--user <User> --batch
--brawlback-ticket <file>`. The ticket (Managed Launch V1) names the match, the rendezvous, the
launcher DOL, the card, the disc, an empty NAND folder of its own (every player starts from
Dolphin's bundled save) and the **session fingerprint**: a SHA-256 over what both players must
share. Brawlback's Dolphin refuses a peer whose fingerprint differs, so ours must be exactly what
Brawlback's client computes; `protocol.test.ts` holds a ticket that client wrote.

Before each match the player's controller profiles and port devices are copied from the netplay
Dolphin's User folder (`carryOverSettings`); the video backend, internal resolution and fullscreen
go into the ticket. Name tags and controller layouts (Brawlback's "controller tags") are not sent.

## 6. Tests and staging

- Unit tests beside the code. `brawlback.test.ts` runs the whole class against
  `tools/staging/fake_brawlback.mjs`, a stand-in for Brawlback's server (HTTP, WebSocket, the UDP
  rendezvous), with the connection check made for real over loopback.
- `brawlback.e2e.test.ts` (off unless `BRAWLBACK_E2E=1`, see its head) is the real thing on this
  PC: Brawlback's release zip, its Dolphin, Project+'s card, a Brawl disc; the other player is
  driven by Brawlback's own client program, which writes that player's ticket. Both Dolphins must
  start the game.
- Staging: docs/staging.md "Brawlback".
- Never tried here: Brawlback's real server (sign-in and queue need a real account), and a match
  over the internet.

## 7. What a Brawlback match does not have

It is Brawlback's game, not ours: no ruleset or stage striking, no name tags, quick chat or pause
rules of ours, no replay in our format, no stats, no hidden rating, no desync recovery, no report.
Brawlback's Dolphin saves its own replays under `<netplay>/brawlback/replays` when "Save replays"
is on. After the match the player is back in the launcher, not in our game's Unranked screen.

It goes one way: our players join Brawlback's queue as Brawlback players. Brawlback's players are
never put into ours.

## 8. When Brawlback changes

"it's ok if the api breaks later" (Sarah). What breaks, and how it shows:

- **A new release of its client** is installed by itself. If its Dolphin wants another ticket,
  a match fails at its start and the card shows Dolphin's own reason.
- **Another Project+ card** (a new P+ release): the card's size and SHA-256 are in `protocol.ts`
  (`BRAWLBACK_PPLUS_CARD`), copied from Brawlback's client (`src-tauri/resources/project-plus-sd.json`),
  which the launcher does not download. Until that constant follows, searches there find nobody:
  the game hash no longer matches anyone's. Nothing says so by itself.
- **Its server** (the address is `BRAWLBACK_SERVER` in `server_api.ts`, an IP as in its client):
  the search on its side fails quietly and ours goes on; the card shows the server's error.

## 9. New words for review

- Card: "Unranked also searches Brawlback" (the line while signed out, and the switch),
  "Your disc image is not one Brawlback's players use."
- The browser's page after the sign-in: "Authentication complete. You can return to the
  launcher." / "Authentication failed. You can return to the launcher." (Brawlback's own client
  says the same with "Brawlback" for "the launcher".)
