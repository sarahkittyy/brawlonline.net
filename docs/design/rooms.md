# Rooms: Direct 1v1, Create Room, Join Room (design, nothing built)

_2026-10-09. The user's decisions from a question round, plus the defaults chosen without asking (marked **default**: say if one is wrong). This replaces TEAM BATTLE (Slippi's shared-code Teams) and settles most open questions of `drop-in-ux.md` §9: a room is Concept 2 ("everyone plays") with its own code, host and slots._

---

## 1. Decisions

| # | Topic | Decision |
|---|---|---|
| 1 | Order of work | **3-4 player rollback first.** Rooms ship together with 2v2 and free-for-all, not as a 1v1-only lobby. |
| 2 | Menu | WITH FRIENDS page: **Direct 1v1 / Create Room / Join Room**, three buttons. If the third button needs serious menu RE, the RE is done anyway (no fallback to two buttons). Labels are textures rendered from the game's own font (as Orca's `make-labels.py` does). No AI art. |
| 3 | Direct 1v1 | Today's Direct, unchanged (**default**). |
| 4 | Joining | Join Room opens the room CSS; START opens Brawl's keypad in a **room-code mode**; START on the keypad joins. Same screens as Direct. |
| 5 | Room code | **4 letters, no vowels** (20 letters: `BCDFGHJKLMNPQRSTVWXZ`, Y left out too; 160,000 codes), e.g. `KFQB`. Letters page only, no '#', no page switching. Unique among live rooms; freed when the room empties (**default**). Shown at the top of the CSS, in the window that shows the connect code in Direct (**default**). |
| 6 | Slots | 4 panels. A new room has slots 1-2 open, 3-4 **closed**. Open and empty = "Searching...". **Only the host** opens and closes slots, between games only. |
| 7 | Open slots | ~~Open slots must fill before a game starts.~~ **Replaced 2026-10-18** (§1.2): open slots wait for nobody. A game starts once every player in the room is ready or sitting out and at least two play; an open slot is only where someone can join. |
| 8 | Host | The creator. ~~Marked with a reused Brawl icon next to their name plate~~ (until 2026-11-30: one win star, which read as a win, bug report #196). Shown by "Host: <name>" under LEAVE (the host sees "A: open/close / Hold A: kick" there; since 2026-12-18 as tags of the room's bar, `docs/game-code.md` "The room's bar and tags"); the panels' win stars are each player's room wins (`docs/game-code.md`, "Win stars"). |
| 9 | Host leaves | **Host passes to the earliest-joined player**; the icon moves; the room keeps its code. The room closes when the last player leaves. |
| 10 | Kick | **Host closes an occupied slot = kick**, between games only, by **holding A** on the player's panel (48 frames; a tap only buzzes, so a press meant for the team flag kicks nobody). With only 2 slots open the kick leaves the slot open (a 1v1 room's player can be removed too; player feedback 2026-10-12). An empty slot opens or closes with a press. The kicked player goes idle with "Removed from the room." **Not a ban** (user decision, 2026-10-10): they may join again once a slot is open, so a misclick is undone by opening the slot. |
| 11 | Teams or FFA | **Host toggles Teams on/off** for the room. With Teams on, **each player picks their own color** on their own panel (Slippi Teams): A on their panel or its flag, as P+'s team battle. **Any costume on any team** (the user's, 2026-10-12): X / Y change the costume, as in FFA and in P+'s rainbow TEAM BATTLE (the user's, 2026-10-15, after bug #22; until then X / Y were the team and A the costume), and the game plays the costume picked, not the team's. **Two kinds of Teams** (the user's, 2026-10-21), as P+'s VERSUS: the host's FFA / TEAMS button goes **FFA → TEAMS in rainbow letters → TEAMS → FFA**. (The host's R does the same, and L Public / Private, except with the hand on their own player box, where L / R are P+'s player colour: a player's report, 2026-10-21.) Rainbow TEAMS (the first) is P+'s rainbow TEAM BATTLE: any costume, and in the match each fighter has its team's glow outline (P+'s `Teams.asm`, `gmSelCharData+0x33` = 2). Plain TEAMS is its TEAM BATTLE: every player in their team's costume; a costume of another colour on a player's panel goes back to the team's at once (switching from rainbow, a team change), and the switch takes back every lock-in. There A on the panel is the only way to change team, and X / Y go through the shades of the team's colour the character has (a second green and so on), staying on the team (the user's, 2026-10-21; P+'s own TEAM BATTLE steps the team with X / Y). In rainbow TEAMS X / Y go through every costume. The glow is rainbow TEAMS only. Both play sets as any team room. **RANDOM** (Sarah's board, 2026-11-30): a fourth press, **FFA → rainbow TEAMS → TEAMS → RANDOM (rainbow letters) → FFA** until 2026-12-01, is P+'s random teams (its VERSUS's fourth team option, `Teams.asm`: the first player and a random partner, random colours) in the rainbow team battle (any costume, the glow), with the teams dealt by mm, not the games. mm deals when the host picks RANDOM (going round to it again deals again) and every time the room is back from a game; the teams are on the CSS at once and each player can change theirs with A on the panel, as in rainbow TEAMS. Two players get a colour each, three a random **two against one** (P+ gives each their own team), four a random two against two, and two who are teammates when it deals (the last game's, or the last deal's) are never dealt together again. A set: the deal before game 1 plays the whole set; the game that ends it deals again. A player who joins, or plays again after sitting out, goes on the smaller team; one who leaves leaves two against one; players sitting out are not dealt. Switching to RANDOM takes back every lock-in, as every switch. Not taken from P+: its deal when Teams is first switched on in TEAM BATTLE, and its deal on coming back from the stage select. **RANDOM in the teams' costumes** (2026-12-01): the same deal in plain TEAMS (every player in their team's colour, no glow), its button RANDOM in white letters, and the press goes **FFA → TEAMS → rainbow TEAMS → RANDOM → rainbow RANDOM → FFA** (her order: plain TEAMS now before rainbow TEAMS). Going from RANDOM to rainbow RANDOM keeps the teams just dealt; only the costumes change. |
| 12 | Splits | **Any split except everyone on one color** (2v2, 2v1, 3v1 allowed, as Brawl's Versus). All on one color: status "Pick different teams", no start. With 2 players the Teams switch has no effect: 1v1 (**default**). |
| 13 | Start | **Automatic once every player is ready or sits out, and two or more play** (§1.2; until 2026-10-18 every open slot had to be filled). START = lock in (ready); unlocking takes the ready back. As Direct. |
| 14 | Stage | Game 1 random from the legal list (Slippi). Then the **loser picks**: 1v1 the loser; Teams the losing team's lower slot; FFA last place (a tie: the lower slot, **default**). A draw: the lower slot picks (2026-10-09: everyone locks in first, then one player picks). |
| 15 | Other players' panels | **Username, "Ready" / "Choosing...", and their character and costume** as soon as their coin is put down (§1.2, 2026-10-18; until then only once they were ready). No live cursor or hover sync: a coin still in the hand shows nothing. |
| 16 | Sounds | **Join: an existing Brawl menu sound. Leave: the back sound** used today when an opponent leaves. |

### 1.1 Launcher: players online and public rooms

The two empty columns of Home > Overview (where Slippi shows news and tournaments) show the number of players online and the list of public rooms.

| # | Topic | Decision |
|---|---|---|
| 17 | Public / private | A room is **public by default**. The host toggles it with **a controller button on the room CSS** (e.g. Y, at any time). The top window shows "KFQB Public" / "KFQB Private". A private room is joinable by code only. |
| 18 | Room row | **Host name, players (3/4), mode (1v1 / FFA / Teams), status (Waiting / In game), and every player's name.** |
| 19 | Click, game not running | **Launch and go straight in**: Play starts, the game skips the menus and lands on that room's CSS, joining. |
| 20 | Click, game running | From the menus or an idle online CSS, the game jumps to the room. **Busy** (in a match, searching Unranked or Ranked, in a single-player mode): **refused with a launcher message**, "Finish your current game first"; nothing changes in the game. |

Defaults: "online" counts players whose game is running and logged in (Dolphin keeps a heartbeat with the server), not launchers left open. The list updates live (server push or a few-second poll). Full rooms are shown but can't be clicked; "In game" rooms can be clicked only if a slot is open and empty (the joiner waits on the CSS). The launcher hands the room code to Dolphin through a file next to `user.json`, which Dolphin already watches; the game reads it from the mailbox. A room code box with Join, under the list's header, joins any room by its code, private ones too (2026-10-24); the header itself holds only the title and the players in game, the ruleset box and Create room sharing the code box's row.

### 1.2 Open slots, sitting out and the placed coin (the user's, 2026-10-18)

Asked for by players: start a 3-4 slot room with two people and let others join meanwhile; see the opponent's character before readying; rotations in a room of three (one sits out each game, by whatever rotation the players use: loser out, even turns).

| # | Topic | Decision |
|---|---|---|
| 21 | Open slots | **Always play with open slots.** All players fully readying up starts the game; nobody waits for an empty slot. A player who joins during a game waits on the CSS ("Waiting for the game to end") and plays the next one, which waits for them as for anyone. |
| 22 | Placed coin | **The character goes to the others when the coin is put down (A), not at START.** Others see it on that player's card with "Choosing...". START with the coin still in the hand readies nobody (it readied the player with the portrait under the hand; all online CSSs, Direct and Unranked too): it puts the coin down on the character under the hand, as A, and START again readies (2026-10-19, bug reports #63-#65: in Unranked and Ranked it had locked in the last game's character instead). A START while the coin flies to its place (just after A) waits for it to land. Game 1 of a set stays a blind pick (the server withholds it). |
| 23 | SIT OUT | **A SIT OUT / PLAY button** under RULES (level with FFA; since 2026-12-18 the last of the room's bar's four buttons, a chair seen from 45 degrees, and someone sitting on it while sitting out; `docs/game-code.md` "The room's bar and tags"), **the player's own name plate** (the box with the name: offline Brawl's player / CPU switch), or START toggle it. **START while sitting out plays again, it does not ready.** The host may toggle anyone (A on their plate); the others only themselves. The pencil's backdrop left of and below the plate opens the name tags and their controls, as offline: until 2026-10-23 the plugin's plate reached into the strip below it, and players changing their tag sat out (the user's report). Sitting out takes a ready back. |
| 24 | Look | A card sitting out is **a CPU's grey card**, its plate reading **SIT OUT** for everyone, no state box. |
| 25 | Lasts | **Sitting out stays until the player plays again** (START, the plate, the button); ready is still cleared after every game. |
| 26 | Joiners | **Join playing** (not sitting out). |
| 27 | Stage pick | Loser picks: **when the last game's loser sits out (or left), a random player of the next game picks** (mm's draw, one per game, the same on every screen). A player sitting out never picks. A draw's other picker still picks. |
| 28 | Sets | A set starts between the players who play then (a 1v1 set in a room of three: one sits out). **Everyone else sits out until the set is over** (joiners too) and can't play; the set's players can't sit out ("Wait for the set to end."). With more players than two sides, the note reads "Sets require 2 or 4 players." (the user's wording, 2026-10-19). |
| 29 | Too few | Only one player not sitting out: **"Need 2 players"**. |

Defaults chosen without asking: the room's host who sits out stays the host; the game's decider is then the earliest-joined player of the game (mm's `room-start.host`). A player who sits out can toggle back during a game they are not in. Their coin still shows (grey card). Watching the game in progress while sitting out is §1.3.

### 1.3 Watching the room's game (the user's, 2026-10-19)

A member who is not in the room's game (sitting out, or joined during it) watches it live in their own game, from the room CSS, and is back on the room CSS for the next game.

| # | Topic | Decision |
|---|---|---|
| 30 | Start | **Automatic.** Everyone in the room who is not in the game is taken into watching it from the room CSS once its setup comes, in the players' countdown: the watcher's stage loads while the first frames come (about a second after the players' GO; the upload trickles from the game's start, `spectating.md` §4.3 "The start"), and its countdown starts with them, so it watches about 4-5 s behind (2026-10-19; about 13 s or more before). No WATCH button. A player who joined well into a game catches up to the live edge first, as a spectator does. A player of the game never watches it, also once back on the room CSS while the others are still on its results (2026-10-24, mm `Room::played_game`). |
| 31 | Leave early | **START or B** ends the watch at once: back on the room CSS, and nothing more of that game is watched. The room's next game is watched again. Also while it buffers (bug report #171, 2026-10-27): the game stands still then, and so does its pad thread, so the watch reads the host's controllers instead (the GameCube ports, mapped or a Wii U adapter's, and emulated Wii Remotes' B and +; a Classic Controller's own buttons not). Before, START and B did nothing until frames came again, and a sitter whose view stood still closed Dolphin (which left the room). |
| 32 | The next game | **Finish, never block.** The watcher sees the game's end (normally about 4-5 s behind), then goes back to the room CSS. The room never waits for a watcher: while watching, a member is not waited for (a joiner who would play next too), so the next game can start without them, and they watch that one. |
| 33 | The end line | Once the players' game is over and it still plays on the watcher's screen: **"Game ended, press B to return to CSS."**, a line top left (Dolphin's on-screen messages). |
| 33a | Buffering | When the players' upload pauses (players first: their connection is busy, `spectating.md` §4.3; up to about 12 s, then a witness or the same uploader goes on) the watch runs out of frames and stands still. After 1 s of it: **"Buffering (the players' connection is busy), press B to return to CSS."**, the same line top left, yellow (bug report #171, 2026-10-27). The players' game is not affected by any of it. |
| 34 | Launcher | **Not busy.** A launcher click (another room, an invite, Play unranked/ranked) while watching ends the watch and goes ahead once the game is back on the room CSS. |
| 35 | Others' cards | A watcher's card is the grey SIT OUT card with **WATCHING** on its plate (default, not asked). |
| 35a | Clips | **Clip and Render as in any replay** (2026-11-26): the seek bar's Clip, Save as highlight and Render work on the watched game. Only a clipped game is written to a file (`<Online>/RoomWatch/`, cleared at the next start); the launcher keeps a copy of it in Replays/Spectated with the clip in Highlights > Manual Clips (`highlights.md` §12). A game nobody clipped is discarded. |

### 1.4 Room names (the user's, 2026-10-27)

Hosts name their rooms in the launcher, P+ rooms and Other Games rooms alike. The design was a mockup the user approved (a little pencil icon).

| # | Topic | Decision |
|---|---|---|
| 36 | Where | **The name is edited where it is shown**, not in a box at Create room (P+ rooms are mostly made in game, where nothing can be typed). Home's room list **pins the player's own room on top** (a tinted row with an accent edge, "Yours" where the others say Join; not clickable); Other Games' room panel has the name as its title, the code in a small chip (a click copies it). |
| 37 | Who | **Only the room's host**: a small pencil next to the name, and a click on the name, open a box in place: Enter or a click elsewhere saves, Esc goes back, empty is no name. At most 32 characters (a counter beside the box). |
| 38 | Shown | The name is the row's bold line; a room nobody named reads **"alice's room" in grey**, so a real name stands out. The players line under it puts a crown before the host's name. The game does not show it (default, not asked: the list is where rooms are chosen). |
| 39 | Remembered | The name is the account's, **one for P+ rooms and one for Other Games rooms**: the host's next room of that kind gets it too, rooms created in game included (default: a P+ room's name would rarely fit a Mario Kart room). |
| 40 | Host leaves | **The room keeps its name**; the new host's pencil renames it. |
| 41 | Slurs | Through the slur filter of display names (`server/README.md`): a flagged name is **replaced by a kind one at once** and the box shows it; DeepInfra failing, it is stored as typed and replaced by the background re-check. |

How it works: `PUT /v1/me/room-name {kind, name}` (accounts, `server/README.md`) stores `users.room_name` / `users.mods_room_name`; mm reads them with the account (a room takes its creator's at creation) and through its account poll (`changed_users`, every 3 s) renames the room the account hosts. The lists (`GET /v1/rooms`, `docs/rooms-protocol.md` §4) carry each room's `name` and the caller's own room (`yourRoom`: code, whether they host it, its name), private ones too. The launcher shows a saved name at once, before the list has it (`use_room_name.ts`).

How it works (`docs/rooms-protocol.md` §2 `room-watch`, `docs/rooms-game-interface.md` "Watching the room's game"): the players' games upload the game exactly as for spectators (nothing changes on their side, so their games are unaffected); mm sends the kept chunks to the room's watchers on the online connection's watch channel (ENet channel 2), and the watcher's Dolphin plays them as a live replay (`Online/RoomWatch.cpp`, the playback of `spectating.md` §6.2 in the netplay Dolphin). A game nobody streams (`MM_SPECTATE` off, or every player's "Show my games on the Spectate tab" off) is not watched: the watcher stays on the CSS with "Waiting for the game to end", as before.

### 1.5 Invite only (Sarah's board, 2026-12-17)

A fourth kind of room besides public, friends only and private: no code lets anyone in; players get in through the launcher's invites.

| # | Topic | Decision |
|---|---|---|
| 42 | The button | The host's ITEM button goes **PUBLIC, FRIENDS, INVITE, PRIVATE**, then PUBLIC again (Sarah's order). Since 2026-12-18 it is a button of the room's bar with an icon for each (an open padlock, two people, an envelope, a shut padlock), its word on a tag under the hand (`docs/game-code.md` "The room's bar and tags"). |
| 43 | Who gets in | A player who **accepted a launcher invite to the room** (Invite to game, the envelope; any player in the room can invite, as in every room: **default**), and anyone who **has been in it** (a player who left or dropped comes back; a set that waits gets its player back; mm's restart puts everyone back). A player the host removed (hold A) needs a new invite (**default**). Anyone else's join, by the code on the keypad or in Home's box, is refused: `This room is invite only.` (new text, awaiting review). |
| 44 | The code | The room keeps its code inside (mm, a dropped link's rejoin, the launcher handing an accepted invite to the game), but **the game shows none**: the top window is empty (Sarah's call, 2026-12-17; first built showing the player's own connect code). |
| 45 | Lists | Never listed: not in Home's rooms or the Friends tab (a friend in one is "In the launcher"), no Discord Join button, as a private room. |
| 46 | Sets | A set that waits for a player leaves an invite-only room as it is (a waiting set makes other rooms private, which would let in anyone with the code). |
| 47 | Older versions | A Dolphin from before it shows an invite-only room as PRIVATE with its code, and its button skips INVITE; mm still refuses the code to anyone not invited. Invites need the accounts and mm deploy together. |

How it works: mm keeps a room's `invite` flag beside `public` / `friends` (`room-public {public, friends, invite}`, `docs/rooms-protocol.md`) and its `allowed` players (everyone who joined it, plus accepted invites; kept for the room's life, saved with the room across an mm restart). When an invitee accepts an invite to a P+ room, accounts posts `POST /room-invite {code, uid}` to mm's status listener before it answers the invitee's launcher, so the join that follows finds them allowed (mm takes queued invites before each packet it reads). The game gets invite only as `RF_PUBLIC | RF_FRIENDS` in SESSION's room flags (no flag bit was left) and sends `ROOM_PUBLIC` 3 for it. Tests: mm `rooms::tests::invite_only_rooms_take_invited_players_only`, e2e `social::presence_dms_and_invites`, Dolphin `RoomMessages.InviteOnlyRooms`, harness `test_rooms_ui.py::test_the_room_button_goes_public_friends_invite_private`.

### 1.6 Create room's menu (Sarah's board, 2026-12-30)

Home's Create room has a part at its right end: the icon of the kind of room it makes (the icons of the game's button, §1.5) and an arrow, which opens a menu of the four kinds: Public, Friends Only, Invite only, Private.

| # | Topic | Decision |
|---|---|---|
| 48 | A row | **Opens a room of that kind at once.** Create room's own kind stays what it was. |
| 49 | Its box | **Only the box changes what Create room makes**: that kind is ticked (one at a time) and kept on this computer; the menu stays open. It is the box of Customize's games (`tick_box.tsx`). Clearing the ticked one goes back to Public (**default**). |
| 50 | Machine games | Their lobbies are public or private only, so the menu has those two; a default of Friends Only or Invite only is Private there, never Public (**default**). |

How it works: `join-room.json`'s create carries `public: false` with `friends: true` or `invite: true` (`docs/rooms-protocol.md` §5), Dolphin passes them on in `room-create`, and mm makes the room of that kind from its first state, so it is never listed to everyone in between. A game or mm from before 2026-12-30 reads `public: false` alone and makes a private room, whose kind the host can change on the room's button.

## 2. Defaults (not asked)

| Topic | Default |
|---|---|
| Who may join | Anyone with the room code. The random code is the consent; no friends list. |
| Errors (status line, red, server text) | "Room not found.", "This room is full.", "Removed from the room." Version mismatch: the server refuses with its text, as Direct. |
| Joining during a game | Into an open, empty slot. The joiner waits on their own CSS: "Waiting for the game to end", and plays the next game (§1.2). |
| Ports | Slot = in-game port, stable for the life of the room. Port gaps allowed (P1, P3). |
| Rules | P+ competitive (4 stocks, 8 minutes, items off), pause on, as Direct. |
| After a game | Everyone back on the room CSS, characters kept, ready cleared. |
| Disconnect in a match | 1v1: today's DISCONNECTED flow. 3-4 players: the dropped player is despawned at an agreed frame and the match goes on (Slippi's rule); their slot stays open and empty. |
| Leaving | Hold B: leave to the menus (WITH FRIENDS, the room's button highlighted). No hold Z (the user's, 2026-10-12): it was Direct's, carried over, and P+ picks AltZ characters with Z held, so picking one left the room. |
| Host limits | The host can't close their own slot. At least 2 slots stay open (a kick of 2 open leaves its slot open). |
| Ranked / Unranked | Rooms are never ranked and never change a rating. Matchmade sessions stay closed. |
| Recent codes | None for rooms (codes are throwaway). |

## 3. Status lines

| Situation | Text |
|---|---|
| Room created, waiting | "Waiting for players" (the code is in the top window; 2026-10-10: the line was shortened so its text stays large next to the room's buttons) |
| Open slots still empty | "Waiting for players (2/4)" |
| Everyone present, some not ready | "Waiting on: BO, CY" |
| Teams all one color | "Pick different teams" |
| Your stage pick | "Press START to select stage" (Direct's) |
| Another player on the stage select (the room's game started, everyone locked in) | "P2 choosing stage..." (the picker's slot; also in Direct) |
| Joined during a game | "Waiting for the game to end" |
| Joining | "Joining room KFQB" > "Connecting to room KFQB" |

## 4. Reverse engineering needed (game side)

1. **A third button on the WITH FRIENDS page** (Brawl's WITH ANYONE page, `muProcWifiAnybody`, two image buttons), and font-rendered label textures for all three.
2. **The CSS with 4 panels.** Brawl's Wi-Fi CSS (`sqNetAnyOkiraku`) shows only the player's own panel today, as on Slippi. Find which CSS state draws 4 panels (`sqNetAnyTeamMelee`'s?) and how to print a name and "Searching..." / "Ready" / "Choosing..." on each, and how to show a remote player's character and costume in a panel.
3. **Slot toggle:** the panel control the host presses to open or close a slot (the Versus panel's HMN/CPU/NA button, if the Wi-Fi CSS has it).
4. **Team color** on each player's own panel, and the room's Teams/FFA switch (Brawl's CSS rule toggle, if the Wi-Fi CSS has one).
5. **The host icon:** a Brawl texture that fits next to the name plate, and how to draw it on another player's panel.
6. **Keypad room-code mode:** 4 letters from the 20-letter set, no '#' key, the other letters' keys refused with the error sound.

## 5. Order of work

1. **3-4 player gameplay rollback.** The session runs 2 players today (`gameplay-rollback-status.md`; SESSION is sized for 4). Needed: N-player sessions over GekkoNet, connections between every pair (or the relay), the match setup for N players and port gaps, despawn at an agreed frame, determinism checks with 3-4 fighters on the stage (region set, sync tests, network sessions under `netsim`).
2. **Server rooms:** create (code generation), join, leave, roster, slots, host and host hand-over, Teams switch, public flag, readiness, kick; pushed to every member. Replaces the Teams ticket path. Plus the online count (heartbeat) and the public room list for the launcher.
2b. **Launcher:** the online count and the room list on Home > Overview; click to join (launch if needed, or hand the code to the running game; refuse when busy).
3. **Dolphin:** room state between the server and the game's mailbox; connections to every member; the lock-in (character, costume, team, port values) shared with the room; start the session when all are ready.
4. **Game plugin:** the menu page, the keypad mode, the 4-panel CSS (names, ready, characters, host icon, slot and team controls), status lines, sounds.
5. **Tests:** harness tests with 2, 3 and 4 instances: create, join by code, slots, kick, host leaves, Teams split rules, loser's pick, a dropped player despawned.
