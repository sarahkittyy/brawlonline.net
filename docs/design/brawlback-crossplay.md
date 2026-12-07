# Brawlback crossplay

Sarah's board, 2026-12-01: "so! brawlback is finally out. ... what would it take to get account
linking and crossplay on our end. so that anyone queueing into unranked gets to play with people on
either client. if it requires shipping their own dolphin and plugin, we could have it be an
add-on, that's downloaded automatically when they auth." Then: "uses their dolphin. unranked
launches their dolphin. ... dual queue, first match cancels the other. i have permission, it's ok
if the api breaks later." And after the first build: "how does it work with emissary? the ui will
need to be obvious that we can't use emissary. we'll need options to toggle between queueing with
brawlback and brawl online, versus queueing brawl online only. ... brawlback rooms are also sorta
equivalent to our "other games" rooms ... would be cool if we can have ui and integration where
their rooms show up in other games, maybe in a separate section", "we also need to automatically
handle future brawlback updates", "Be sure to test things with sound off".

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
2. **The set-up runs by itself**, one step after another, as one progress line with a Cancel:
   - *Dolphin*: Brawlback's Dolphin and its Project+ game config, out of its release zip.
   - *SD card*: Project+'s unchanged `sd.raw` (§3).
   - *Disc image*: the Settings disc's MD5, checked against the discs Brawlback pairs (§4).
3. **Ready.** From then on, when the game searches **Unranked**, the launcher searches
   Brawlback's Project+ queue too (the sidebar's search line gets Brawlback's mark). The choice is
   on Home, beside the Unranked button after its ETA: **Brawlback's logo as a small button, crossed
   out while it is off** (Sarah, 2026-12-01, of the two-sided bar that was there first: "i don't
   like that this slider's here. maybe a separate icon button that's brawlback's logo, and it's
   either crossed out or not, default to not crossed out when you set up brawlback"). The card has
   the same as a switch (setting `brawlbackCrossplay`, on by default and turned on again whenever
   an account is connected). Neither disconnects the account. A player who is not connected (or
   whose set-up has not finished) sees the same button crossed out; a click opens Settings >
   Add-ons, scrolled to Brawlback's card, which flashes gold twice (Sarah, 2026-12-02: "show the
   brawlback icon on the main menu next to unranked. if you don't have it linked, it opens settings
   > addons and gives a little glow flash to the brawlback add-on."). Other Games' "Set up" goes
   there the same way. Only where Brawlback has no release (macOS) is there nothing on Home. The
   card's last switch, in every state, "Hide Brawlback on homepage" (setting `hideBrawlbackOnHome`,
   off by default; Sarah, 2026-12-02), takes the button and the lines under Unranked's row off Home;
   Unranked's search still follows the switch above it.
   Once set up, the card's right side, under Disconnect, has the match settings of Brawlback's own
   client ("Advanced settings" there): Delay, Buffer frames and Max ping (Sarah, 2026-12-04: "let's
   add the delay, buffer frames, and max ping from the original brawlback launcher here, on the
   right, under disconnect."). Their choices are its client's: Delay 0-10 frames and Buffer frames
   1-10 (its "Rollback"), both also "Automatic" (the default: their Dolphin picks them from the
   ping); Max ping 75-300 ms, 150 by default. Their client has one "Override" switch for delay and
   rollback together; here each has its own "Automatic". Delay is the ticket's
   `input_delay_override`, this player's own (not in the session fingerprint). Buffer frames go to
   the server with each search and room join as `rollback_window_override`; the server settles one
   value for the match (it is fingerprinted), and their Dolphin still widens it when the ping needs
   more. Max ping is the connection check's limit (§2). Settings `brawlbackDelay`,
   `brawlbackBuffer`, `brawlbackMaxPing`.
4. **Whichever finds a match first wins.**
   - Ours: nothing changes; the launcher leaves Brawlback's queue.
   - Brawlback's: our game closes, Brawlback's Dolphin opens on the match, and the sidebar's box
     shows "Brawlback", the opponent's name and where it stands (starting, connecting, playing).
     When that Dolphin closes the match is over and the player is back in the launcher.

5. **Brawlback's rooms** are listed in Home > Other Games, in a section of their own (§6).

Ranked, 2v2, Direct and our own rooms never search Brawlback. A player who never connects an
account sees the card's one line and the section's Connect account, nothing else: no download, no
connection.

### EmissaryRecomp

A Brawlback match is never played in EmissaryRecomp (nor in our Dolphin): it needs Brawlback's
Dolphin on both ends. With "Play Project+ with: EmissaryRecomp" the search still runs in the
recomp, beside Brawlback's; when Brawlback's side finds the match (or a room's host starts), the
launcher closes the recomp and opens Brawlback's Dolphin, as it closes our Dolphin. The UI says so
only while EmissaryRecomp is picked and Unranked also searches Brawlback, in full and in the
warning colour: on Brawlback's card and under EmissaryRecomp in Settings > Game. Not under
Home's Unranked row: it is self-explanatory once one opens (Sarah's board, 2026-12-02). The words are Sarah's, "Emissary does not support Brawlback." and "Dolphin will
be used.", each on a line of its own ("this should be two lines").

### One Dolphin at a time

Brawlback's launcher is never used, and not even downloaded: of its release only its Dolphin and
its game configs are installed (§5), and that Dolphin is started straight into a match with a
ticket, without its own window of menus. (Its client program is used by this repo's tests and by
staging's stand-in player only.)

While a search runs, only our game is open; the launcher itself holds the place in Brawlback's
queue. Brawlback's Dolphin is not opened ahead of a match: it starts from the match's ticket (who
the opponent is, where to meet), so there is nothing to start it on before. When Brawlback's side
finds the match, the game changes hands (§12): a small window says so at once, our game closes and
Brawlback's Dolphin opens where it was. It can't be one Dolphin for both: a rollback match needs
the same emulator build on both ends, Brawlback's players have Brawlback's, and its source is not
public, so ours can't be made to speak to it (nor theirs to ours).

### What the UI leaves out

An independent pass over the UI (Sarah: "it should be self explanatory, obvious, easy, and fit our
existing style. it shouldn't clutter the ui, so buttons and icons and stuff should be absolutely
minimal") took out: the set-up's three-step row (one line: what, how far, Cancel), the online count
on the card, and buttons that were not the state's own. On the card Remove shows only after
Disconnect, and Retry only where there is something to try again. The mark is Home's button, and
stands in the two section titles and in the sidebar, where it is the only sign that a search runs
on both. Home has no words of Brawlback's but two lines that show only when they apply: the
EmissaryRecomp sentence, and "Updating Brawlback" (§9).

## 2. The two searches

Our own search is the game's: the game talks to our matchmaking, the launcher only learns of it
through the social link's `queue` (`ourSearchOf`: mode `unranked`, and only while the game is open).
`Brawlback` (brawlback.ts) follows that:

| Our search | Brawlback's side |
|---|---|
| starts | look up Brawlback's latest release and install it if it is newer (§9); after our search has run alone for 10 seconds (`OUR_QUEUE_HEAD_START_MS`), connect to its server, say "Do Not Disturb", `queue_join` with the player's controller kind and name tag (§11) |
| is cancelled, or the game closes | `queue_leave`, disconnect |
| matched (`playing`) | `queue_leave`, disconnect |

The head start (Sarah, 2026-12-02: "should the brawlback crossplay have some sort of extra cooldown so
there's a chance you actually match with a brawlonline player?" then "i'd wait like 10 seconds"):
our players first get a chance to meet each other, and two of ours who are both searching are less
likely to be paired by Brawlback's server into a match in Brawlback's Dolphin. Prod's Unranked,
2026-11-18..12-02: 25% of searches matched within a second, 33% within 10 s, 53% within 30 s. A
search that matches or ends within the head start never joins Brawlback's queue; each new search
(also the one after a match) has its own.

| Brawlback's side | What the launcher does |
|---|---|
| `match_probe` (a candidate) | pings them over UDP as its client does; accepts at or under the card's Max ping (150 ms, its default, unless the player picked another) and only while our search still runs |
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
whose netplay launcher DOL is the one Brawlback ships. The player's own card can't be used as it
is: the launcher and the game have written to it. So Brawlback gets a card of its own,
`<netplay>/brawlback/sd.raw`, and it is **built on the player's PC**, not downloaded whole (Sarah,
2026-12-01, watching it download 1.8 GB: "why am i downloading an sd card? can't i build it
locally?"):

1. From the card in the netplay User folder (`card_build.ts`). A card that was played on differs
   from the unchanged one in about 80 MB of its 2 GB (the file tables, the files added or
   replaced). The launcher carries the unchanged card's block list (`pplus_card_blocks.ts`: 8,000
   blocks of 256 KiB, the first 8 bytes of each one's SHA-256, 64 KB; written by
   `tools/brawlback_card_blocks.mjs`). The player's card is copied block by block and each block
   compared; only the blocks that differ are fetched, by their offsets, out of the plain `sd.raw`
   that Project+'s own release has as a file of its own (`PPlusReleases/releases/download/v3.2.1/
   sd.raw`), four requests at a time, each fetched block checked against the list. On Sarah's own
   card: 497 blocks, 124 MB, the whole card in place after 68 seconds. A card never played on
   fetches nothing. The player's card is only read.
2. When that can't be done (no card of that size here, one that is mostly different such as
   another build's, or a download that is no longer the listed card): the `user/Wii/sd.raw` entry
   of Project+'s release zip, read out of the zip on GitHub by itself (`remote_zip.ts`, 1.8 GB),
   continued where a broken download stopped; and after that Project+'s current `sd.raw`.
3. A card Brawlback moves to later has no block list in this launcher: the card here is used when
   it is that card exactly, else it is downloaded (2), until the list is written again.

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
`GameConfigs/`). It comes from Brawlback's own release on GitHub (the latest: §9). Only the needed
entries are downloaded (Range requests into the zip, always by offsets: GitHub's release
downloads answer "the last N bytes" with HTTP 501): about 25 MB of the 570 MB archive, without
its debug symbols, its other programs and vanilla Brawl's card (§6). Files already
there and whole (size and CRC) are kept, so an update fetches what changed and the player's files
in its `User` folder stay. Remove deletes the folder; Disconnect only signs out.

Windows and Linux (x64) have a download; macOS does not yet (its Dolphin.app needs links and file
modes this plain file copy does not keep): there the card is not shown.

A match's Dolphin is started as Brawlback's client starts it: `--user <User> --batch
--brawlback-ticket <file>`. The ticket (Managed Launch V1) names the match, the rendezvous, the
launcher DOL, the card, the disc, an empty NAND folder of its own (every player starts from
Dolphin's bundled save) and the **session fingerprint**: a SHA-256 over what both players must
share. Brawlback's Dolphin refuses a peer whose fingerprint differs, so ours must be exactly what
Brawlback's client computes; `protocol.test.ts` holds a ticket that client wrote. The Gecko codes
file goes in as Brawlback's client in the installed release hashes it (`codesHashing`): v1.0.0
hashes the file as it lies and ships Project+'s with CRLF on Windows, LF on Linux, so Windows and
Linux players never matched ("This player is not part of the managed match roster.", bug #435);
ours hash the Windows file on every system with v1.0.0, and every CRLF as LF after it, as their
client c29ed8f does.

Before each match the player's controls are copied from the netplay Dolphin's User folder (§11);
the volume too, and the video backend, internal resolution and fullscreen go into the ticket.

## 6. Brawlback's rooms

Brawlback's rooms (its "lobbies") are any game its Dolphin plays, two to four players, with an
optional password; the host starts the game and it becomes a match like the queue's. They are the
nearest thing on its side to our Other Games rooms, and are listed there, under our own, while that
page is open (`watchRooms`: the launcher is connected to Brawlback's server for as long, set to Do
Not Disturb, and asks for the list every five seconds).

What can be joined is what the launcher can start, which is what Brawlback's release bundles a
launcher config for (`parseGameConfig`, `GameConfigs/*/game.json`):

- **Project+**: with the set-up done, at once.
- **Super Smash Bros. Brawl** (vanilla; Brawlback's key `brawl`): its own launcher DOL comes with
  Brawlback's Dolphin and it boots the same Brawl disc, but its SD card (700 MB) does not come with
  the install. The first join gets it out of Brawlback's release zip (about 400 MB, continued
  where a broken download stopped, checked against the zip's CRC), then joins.
- **Anything else** (a plain disc such as Melee, or a config of the host's own) is listed, dimmed,
  and can't be joined: the launcher would need that disc and Brawlback's key for it. Not built.

Joining answers with the server's own reason when it is refused (wrong password, full, gone). In
a room the section shows its members and Leave; when the host starts, our game closes if one is
open and Brawlback's Dolphin starts on the room's game. A room's match is played whatever the
Unranked choice says. Opening a room from the launcher is not built: a player of ours can join
Brawlback's rooms, not host one.

For vanilla Brawl the ticket names the config's own NAND folder and SD card; its session
fingerprint carries the card's size rather than an exact image (`protocol.test.ts` holds that
fingerprint too, from Brawlback's client).

## 7. Tests and staging

- Unit tests beside the code. `brawlback.test.ts` runs the whole class against
  `tools/staging/fake_brawlback.mjs`, a stand-in for Brawlback's server (HTTP, WebSocket, the UDP
  rendezvous), with the connection check made for real over loopback.
- `brawlback.e2e.test.ts` (off unless `BRAWLBACK_E2E=1`, see its head) is the real thing on this
  PC: Brawlback's release zip, its Dolphin, Project+'s card, a Brawl disc; the other player is
  driven by Brawlback's own client program, which writes that player's ticket. Both Dolphins must
  start the game: once from the Unranked queue on Project+, once from a vanilla Brawl room. Our
  player there is set up as one who plays ours on port 2 with a keyboard mapping and a name tag of
  their own (§11): pressing the mapped keys (F13 to F15, which nothing else listens to) moved that
  player's hand in Brawlback's Dolphin, and the tag with its controls was in both players' saves of
  the match (`User/WiiSession`), the other player's being on Brawlback's own client.
- Sound: Brawlback's Dolphin does not take settings as arguments the way ours does, so tests and
  staging silence it through its Dolphin.ini (`dolphinIni` / `PPO_BRAWLBACK_DOLPHIN_INI`:
  `[DSP] Backend = No Audio Output`). Checked with Windows' audio sessions: none for either Dolphin.
- Staging: docs/staging.md "Brawlback".
- Never tried here: Brawlback's real server (sign-in, queue and rooms need a real account), a
  match over the internet, Linux, and a real GameCube adapter or Wii Remote in Brawlback's Dolphin.

## 8. What a Brawlback match does not have

It is Brawlback's game, not ours: no ruleset or stage striking, no quick chat or pause rules of
ours, no replay in our format, no stats, no hidden rating, no desync recovery, no report.
Brawlback's Dolphin saves its own replays under `<netplay>/brawlback/replays` when "Save replays"
is on. After the match the player is back in the launcher, not in our game's Unranked screen.

It goes one way: our players join Brawlback's queue as Brawlback players. Brawlback's players are
never put into ours.

## 9. When Brawlback changes

"it's ok if the api breaks later", and "we also need to automatically handle future brawlback
updates" (Sarah). What the launcher follows by itself:

- **A new release** is looked for **before every search and every room join** (Sarah, 2026-12-01:
  "Brawlback update check should be automatic before you queue, you should never be allowed to
  queue brawlback without updating to their latest version"), and also at the launcher's start
  and every six hours so that the look before a search rarely finds anything. A look counts for
  one minute. Brawlback's queue is joined only when the installed Dolphin is the release just
  looked up: a newer one is installed first (the search on Brawlback's side waits for it; ours
  goes on meanwhile), and when the look fails (GitHub not reachable) Brawlback's queue is not
  joined at all, the look is tried again every 15 seconds while the search lasts, and a room join
  answers "Could not check for a Brawlback update.". GitHub's API first, its release page when the
  API has answered too often. Only changed files are downloaded. An update shows as two words,
  "Updating Brawlback", with its bar on the card and in Other Games' section and as a line under
  Home's Unranked row (`job.kind` `update`); nothing asks the player anything.
- **What that release's own client is built with** is read from its source at the release's tag
  (`releaseSettings`): its server's address (`src/app-model.ts`), its sign-in client id
  (`src-tauri/src/lib.rs`) and the Project+ card it requires
  (`src-tauri/resources/project-plus-sd.json`). So a release that moves its server, or moves to
  the next Project+ card, is followed without a launcher update: the new card is taken from the
  PC's own, from the Project+ release the launcher installs from, or from Project+'s current
  `sd.raw` download (where Brawlback's FAQ sends its players), whichever has that SHA-256. Values
  that can't be read, or are not a `wss://` address, a client id or a card, are left as known.
- **Whether its Dolphin still takes our tickets** is asked of that Dolphin after every install
  and after every launcher update (`--validate-brawlback-ticket` on a sample ticket). When it
  refuses, the status is `outdated`: no search, no rooms, and the card and Other Games' section
  show that Dolphin's own words, nothing of ours (the sentence that was there first, "Brawlback
  changed. Update the launcher to play with it again.", read as if every Brawlback update needed a
  launcher update: Sarah, 2026-12-01). Our own play is untouched. The answer is kept, so it is not
  asked again until one side changes.
- **Its game configs** (frame boundary, Gecko codes, the discs it pairs, vanilla Brawl's files)
  are read from each release, never from the launcher.

What it can't follow without a launcher update: a changed server protocol (new or renamed
messages, another `contract_version`), a changed ticket (that is the `outdated` case), a sign-in
that is no longer WorkOS, and source files that move (then the three settings above stay as known).

## 10. New words for review

- Card: "Unranked also searches Brawlback" (the line while signed out, and the switch),
  "Your disc image is not one Brawlback's players use.",
  "Emissary does not support Brawlback. Dolphin will be used." (Sarah's own; also under
  EmissaryRecomp in Settings > Game),
  "Updating Brawlback" (Sarah's own; an update's progress line, and under Home's Unranked row).
- Card, at its right (Sarah's words, 2026-12-04): "Delay", "Buffer frames", "Max ping"; their
  choices reuse Settings > Game's "Automatic" and "N frames", and "150 ms".
- A join that can't be made, said by the launcher itself (the server's own reasons are shown as
  they come): "Brawlback is not set up yet.", "This launcher can't start that game.",
  "That room is gone.", "Already in a Brawlback room.", "Brawlback's server did not answer.",
  "Could not check for a Brawlback update." (new on 2026-12-01: a room join while GitHub can't be
  reached).
- The browser's page after the sign-in: "Authentication complete. You can return to the
  launcher." / "Authentication failed. You can return to the launcher." (Brawlback's own client
  says the same with "Brawlback" for "the launcher".)

## 11. The player's controls

Sarah, 2026-12-01: "can we make sure the dolphin like, controller configs are 1-1? like, that the
dolphins use the same controller config and stuff?" The player sets nothing up for Brawlback: what
they play ours with is what plays there (`controls.ts`).

- **Which controller.** Our game plays whichever controller the player presses with. Brawlback's
  Dolphin reads **port 1 only** (tried with its real Dolphin: a keyboard mapping on port 1 moves
  the hand, the same mapping on port 2 alone moves nothing). And the two Dolphins differ in what a
  port with no setting is: ours takes it for the GameCube controller adapter, Dolphin's own default
  is a standard controller on port 1. So nothing is left to defaults. The controller the player
  last picked a character with on our online CSS (our Dolphin keeps each controller's pick in
  `Online/css-picks/<n>.ini`, so the newest file names it; else the first one set up) becomes
  Brawlback's port 1, or its Wii Remote 1, and all four ports are written out.
- **Its mapping.** `GCPadNew.ini` and `WiimoteNew.ini` are our Dolphin's, with that controller's
  section as the first one; the adapter's rumble, background input, Wii Remote scanning and
  Bluetooth passthrough settings go along where ours has them set. Brawlback's Dolphin read a
  keyboard (DInput) mapping written that way and played with it. Its input backends are NOT all
  ours: Brawlback's Dolphin v1.0.0 to v1.0.2 has no SDL (Brawlback-Dolphin defines `HAVE_SDL3`
  only since e4f25d9, 2026-12-04; v1.0.2's zips carry a Dolphin of 12-02), so a controller our
  Dolphin reads as `SDL/0/...` did nothing there (bug reports #484, #502, both Linux; about one
  bug-report player in six maps port 1 through SDL, on Windows too). For those releases the SDL
  section is moved (`sdl_mapping.ts`): on Linux to evdev, the pad found in `/sys/class/input`
  (its codes and axes as Dolphin's evdev backend numbers them, each SDL control as SDL's own
  guess for a kernel-gamepad-API pad takes it: Xbox X/Y = BTN_X/BTN_Y, Sony and Nintendo by
  position, triggers as the axis's full range); on Windows an Xbox or XInput pad becomes
  `XInput/<n>/Gamepad` (SDL's names are XInput's but the face buttons), and a Switch Pro
  Controller becomes `DInput/<n>/Wireless Gamepad` (bug report #508: the name Windows gives it
  paired by Bluetooth, and its only listing in Brawlback's log besides a WGInput "HID-compliant
  game controller"). There the buttons and hat are SDL's own DirectInput mapping of the pad
  (`SDL_gamepad_db.h`); its four axes are X, Y and Rx, Ry by Bluetooth (Z, Rz in its USB
  descriptor), so the right stick reads either pair; Windows reads the pad's simple report, whose
  sticks reach about half their range, so the sticks are read twice as far. SDL switches the pad
  to its full reports and back only when it lets the pad go, so with this pad our game gets 8 s,
  not 1.5, to close by itself before it is ended (`padNeedsOurGameToLetGo`; ended, the pad stays on
  reports DirectInput reads nothing from until it is paired again). Other pads (PlayStation on
  Windows, generic HID joysticks on Linux) stay as they are, and the `Controls:` log line says so.
  The Switch Pro move is not tried with a real pad (none here). Not tried on a real Linux pad (none here). When Brawlback ships a release
  with SDL, `brawlbackReadsSdl` passes it and the mapping goes 1-1 again.
- **The in-game controls.** In Project+ they are the name tag's (tap jump, the buttons' actions),
  and Brawlback carries a tag with the match ("controller tag": a name and the tag's four
  controller layouts, as hex). The tag of the player's last lock-in in our game (`Online/
  last-tag.json`) is read out of the Brawl save of the netplay NAND (`autosv0.bin`: 120 records of
  0x124 bytes from 0x3DD8) and sent with the search and with a room's join, for games whose config
  takes tags (Project+ and vanilla Brawl). A player with no tag plays on the game's defaults, as in
  ours. The layouts go as Brawlback's Dolphin takes them (`brawlbackLayout`): its check refuses
  the whole match ("The matchmaking ticket contains an invalid controller profile", bug #426) for
  a flag byte with other bits than GameCube 0xF0 / Nunchuk 0xC3 / Classic 0x80, or an action past
  0x0E, and real tags have GameCube flags 0x01. Those bits go, and an action out of range is the
  default's, as our game does when it applies a tag (`online_match.cpp` `layoutByte`). Seen with the real Dolphins: the tag, with exactly our bytes, is the first name tag of the
  match's save on both machines. The player's name plate on Brawlback's character select still
  said "PLAYER 2" at first, so the tag is there to pick, not picked by itself as on our CSS; that
  is Brawlback's game and the same as for a player on its own client.
- **The kind of controller** (GameCube or Wii Remote) is said with the search; the match is made
  with it, so the copy before the match follows the match's.

One thing can't be carried: a GameCube adapter user whose controller is plugged into the
adapter's port 2 to 4. Our game plays it; Brawlback's Dolphin reads the adapter's port 1, and a
setting can't move a plug. The log says so (`Controls: ...`). Not tried with a real adapter or a
real Wii Remote (no hardware in tests).

## 12. The hand-over

Sarah, 2026-12-01: "any way to get the transition to brawlback dolphin to not be so jarring? it
suddenly closes your own client and then just sits on the desktop like it crashed for 5 seconds
before loading brawlback. it needs to load faster, and maybe show some sort of prompt like our
update prompt as it transfers you." And: "find out what the longest wait time is for the
transition and see how much we can minimize it."

**Measured** (the built launcher against staging, the other player on Brawlback's own client, a
watcher logging each process and window by the millisecond; `match found` is 0):

| | before | now, a shared controller | now, the adapter |
|---|---|---|---|
| our game has stopped its game | 0.1 s | 0.1 s | 0.1 s |
| our Dolphin is gone | 4.1 s (3.5 in another run) | 1.7 s | 1.7 s |
| Brawlback's Dolphin is started | 4.2 s | 0.1 s | 1.7 s |
| something says what is happening | never | 0.15 s | 0.15 s |
| Brawlback's window is on the screen | **7.7 s** | **3.8 s, 4.2 s** | **5.2 s** |
| its game runs | 9.3 s | 5.3 s, 6.2 s | 6.5 s |

The two long waits were, one after the other: **our own Dolphin closing** (it stops its game in a
tenth of a second, then takes 2 to 4 more to exit; nothing of that is logged), and **Brawlback's
Dolphin from its start to its window** (3.6 to 4.2 s: 0.8 to connect, 0.8 to meet the other
player, 2 until both are ready and its window opens; the other player's Dolphin waits for ours
through all of it). The second is Brawlback's own and not ours to shorten. One run in four took 19
seconds with every step of both Dolphins slow, while this PC was busy with other work.

**What changed.**

- *Side by side.* Our game is asked to close and Brawlback's Dolphin is started in the same
  moment, unless the player's controller is one only one program can hold: the GameCube adapter
  (both Dolphins find it by USB hotplug, and one that finds it taken does not look again until it
  is plugged in anew) or a real Wii Remote (`controllerIsHeldByOurGame`). Then Brawlback's Dolphin
  still waits for ours to be gone, as before.
- *Our game is ended sooner.* Once it has answered that it is closing (its game stopped, its
  search cancelled, its save and card closed) it gets 1.5 s, not 4, before it is ended (8 s with a
  Switch Pro Controller through SDL and a Brawlback without SDL, see the controls above). Its
  settings are written by rename, so an ended Dolphin leaves no half-written file; the place of
  its window in that session is not kept.
- *The hand-over window* (`transition_window.ts`). From the moment of the match until Brawlback's
  game runs, a small window sits where the game was: Brawlback's mark in a turning ring,
  "Brawlback", "vs <the opponent>", and "Starting Dolphin…" then "Connecting...": the sidebar's
  Brawlback match box on its own, in its words, as the installer's "Updating Brawl Online..." box
  is during an update. It takes no focus, is in no taskbar, stays over a game that fills the
  screen, and is a page with nothing to load, so it is up 0.15 s after the match.
- *The same place.* Brawlback's Dolphin opens its window in the middle of a screen of its own
  choosing (on this PC: another monitor than the game's). Our Dolphin's kept geometry of the
  window the game played in (`Config/Qt.ini`: `[renderwidget]`, or `[mainwindow]` only with
  Dolphin.ini `[Display] RenderToMain = True`; otherwise the main window is the game list, which
  bug report #442 had on a second screen) is written into Brawlback's as its game window's
  (`[renderwidget]`, `qt_geometry.ts`), so its window opens exactly where ours was, at its size,
  and its fullscreen goes to that screen. None kept: Brawlback's own stays.
  Brawlback's Dolphin does not read a window's place from Dolphin.ini's `[Display]` (tried).

So the desktop is never bare without a word: our game's window stays until Brawlback's is up (a
shared controller), or the hand-over window stands in the gap (the adapter, 3.5 s).

**What is left.** Our Dolphin's slow exit is the adapter players' wait: finding what it does in
those seconds (a thread it joins, a connection it waits out) and cutting it is work in Dolphin,
not done here; with it gone, an adapter player's wait would be Brawlback's own 3.7 s too. Not
tried with a real adapter or with EmissaryRecomp as our game (it closes in 0.4 s).

## 13. The sign-in's way back

Sarah, 2026-12-02: "staging isnt connecting my account when i auth. stuck on connect acc". Her
three tries left one line each in the log ("Cancelled") and nothing else: the launcher had waited
for the browser, and she had cancelled each time.

The sign-in ends with the browser coming back to a listener of the launcher on `127.0.0.1`
(Brawlback's own client does the same). On her PC a connection to a program on the same computer
does not always get through: at times, for a minute or two, each one hangs 21 seconds and fails
(known on this PC for months; nobody knows which piece of security software does it). Measured on
the staging launcher she ran: the first five connections to its sign-in listener failed, 105
seconds in all, then every one got through; started again, none failed. At the minute of her first
try the same launcher could not reach the staging account server on the same PC either. Her
browser could not make the one connection the sign-in ends with, so it never arrived.

What the launcher does about it (`auth.ts`):

- **One listener, open from the launcher's start** (`SignInListener`), not one per click. The
  launcher tries it from this computer every two seconds until a connection gets through
  (`ready`), and a sign-in opens the browser only then (it waits up to 150 s with the spinner the
  card has anyway, then opens it regardless). On a PC without the trouble the first try gets
  through at once and nothing waits.
- **The browser goes to the listener first** (`/auth/start`, which sends it on to Brawlback's
  sign-in page). So it already has a connection to the launcher while the player signs in, and it
  comes back on that connection rather than a new one (browsers keep one open for a minute or two;
  tried with Firefox: the answer came on the same connection 40 s later). A browser that can't
  reach the launcher at all shows so at once, before anyone has signed in.
- **Every step is logged** (never the code or the state): the browser opened, the browser reached
  the listener, it came back with a code or an error, a cancel or a timeout with how many requests
  the listener had seen, the listener reachable late. The exchange of the code at Brawlback's
  server has 20 seconds, then "Brawlback's server did not answer."

A sign-in that takes longer than the browser keeps its connection (about two minutes) and ends in
one of those bad minutes can still fail; the log then says the browser never came back.
