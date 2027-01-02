# Tournaments (design)

_2026-11-18, revised 2027-01-01. The server's part (`server/crates/tournament`, `accounts/src/tournaments`, the set's room in mm), the launcher's pages and the website's page are built. **They are in a closed beta: hidden from every account that is not on a list, and the server refuses the rest (§12.1).** The decisions are in §0.1. Everything else is a proposal: defaults chosen without asking are marked **default**, and what was not checked against the real services is listed in §14._

## 0. What it is for

- One central tournament abstraction that can work with start.gg and parry.gg, so players can use the platform and the Brawl Online client interchangeably, and it is obvious to them that they can.
- Every state a player can be in is obvious, and the player is directed to where they need to go.
- A whole bracket and tournament system in Brawl Online, even without the integrations: anyone can host a small bracket, and people join it, play it through and see the results in Brawl Online.
- Both directions of linking: create a tournament on Brawl Online and integrate it with start.gg a bit after (players without a start.gg account are marked unlinked and link one), or set up a start.gg bracket and put it on Brawl Online (whoever integrates it is its TO in the launcher).
- Sensible defaults for tournament settings, and sync between the settings on start.gg / parry.gg and the launcher.
- TO support made easy: admins and mods of one tournament, assigned and removed, without changing existing tables.
- A pretty, comprehensible, well-principled design: see the bracket, spectate matches as a spectator, a clean TO UI to adjust things, DQ people and edit details. A separate agent does that design pass later.
- Fully end-to-end testable before launch, including pretending to be several players and switching between their views quickly, and several views open at once.
- Start with start.gg, kept abstract so parry.gg plugs in.

What went wrong at the first one (https://start.gg/catfight): players matched among themselves; some used Direct instead of the ruleset's room link; start.gg's stage strikes do not apply (the game has its own); holding top 8 for the stream went through Discord; finding a set to watch meant searching names in the Spectate tab.

### 0.1 The decisions (2026-11-18, and after)

| # | Topic | Decision |
|---|---|---|
| 1 | start.gg login | **OAuth.** |
| 2 | Where a set is played | **A private room.** |
| 3 | Watching | A tournament set **can be watched even when a player has spectating turned off** in their client. |
| 4 | Rules | The room is made from **a ruleset set in the tournament's settings**. Players join a room that is already set up, whatever ruleset they have chosen for themselves. |
| 5 | Check-in | Tournaments have check-in. |
| 6 | No-shows | **Both ways**: some tournaments want timers for failing to show up, some want the TOs to handle it by hand. |
| 7 | Absence | For **every state a player can be in while a set expects them**, what happens when they are not there is thought through: waiting in a room for the stream, checked in and gone for good, in the room and AFK, AFK after game 1. §4.1. |
| 8 | Set length | **Best of 5 from top 8 is the default, and it is the tournament's to change.** |
| 9 | Outside the tournament | Tournament sets **show in the match history and do not affect Ranked**. |
| 10 | Who makes one | **Anyone creates, edits and deletes their own tournament**, and it can show in the list. |
| 11 | The list | **The tournaments the player is in first, then the ones an admin approved or featured, then everyone else's.** |
| 12 | Home | The launcher's Home may glow for, or prominently feature, **live** tournaments: **approved ones only**. For the design pass. |
| 13 | The web | A tournament has **a web view without login or controls**: something good to look at, with links that open the launcher on the right page. |
| 14 | Absence defaults | **Five minutes, and staff decide.** |
| 15 | A no-show | **Loses that set and nothing more**, as on start.gg: in a double elimination a player has to do it twice to be out, unless staff disqualify them by hand. |
| 16 | Staff's hand | **TOs can change anything by hand**: undo sets, set a set's game count even where it disagrees with what the server counted, un-DQ people. |
| 17 | Hand warmers | As in set rooms today: players start a game, warm up, and **quit with L+R+A+START without it counting**. A quit never counts as a loss, so a real game that was quit (in anger, at the last stock) is played again, or settled by a TO or by the players reporting it. |
| 18 | Chat | **One or two pinned chat rooms in the tournament's view**: one for the entrants, and one that is a player's own line to the TOs. History is kept, at least locally. §17. |
| 19 | Bans | A banned account is **disqualified from the tournaments being played and taken off the entrants of the ones that have not started**. |
| 20 | Neither player comes | **Both are DQ'd from the set.** For the bracket to go on, one of them goes on by a coin's toss. |
| 21 | Held for the stream | **Nothing starts in a held room, and the players are free to leave it** (training mode, anything). They only count as absent once the hold is lifted, they are called back, and do not respond. Starting games in a hold that would not count was the other idea; it could not be made obvious in the game. |
| 22 | Reporting | **As on start.gg: both players report, each for themselves, and a disagreement brings a TO in.** A quit is not a loss in a set room and the UI says so; a real quit is reported as a loss by the players or a TO, and **the room shows the set as the server has it and uses that for the next game's strikes** (option b, §4.2). |
| 23 | Chat history | **The server keeps the tournament room's history**, so someone who arrives late reads it, and the staff thread's too. **Kept for a year.** |
| 24 | The line to the TOs | **One thread shared by all the tournament's staff: a group chat of every TO and the one player.** It looks like a DM with a coloured @ icon; hovering it says "Staff chat". |
| 25 | After a ban | An unbanned account **stays DQ'd unless staff put them back**. A banned account's own tournament **stays running**: a tournament with no TO is a state to handle (the staff thread, above all). **An admin account can change a tournament's TOs.** |
| 26 | Staff who play | **TOs and admins can play in their own tournaments.** |
| 27 | A live feed (idea) | For TOs and players: the sets being played at the top, the sets that just finished under them; a click watches a set or opens what the viewer can do with it. |
| 28 | A reported game's stage | **Counts as played**: the stage a game was quit on is one its winner may not be taken back to. |
| 29 | The confirm time | Reporting by hand is rare: most of the time the server has the right count. **A small timer, about 60 seconds, starts (a) when one player reports and (b) when the game, set or room ends on the server, to confirm the result.** |
| 30 | Disputes | **No fall back: a TO handles every dispute.** |
| 31 | Admin accounts and staff threads | **Brawl Online admins see every tournament's staff threads**, whatever its staff. A tournament whose TOs are all banned simply shows no TOs where they would be listed. |
| 32 | The side bar | On a tournament's page **the friends side bar shows the tournament's people instead**: its TOs at the top when there are any, as Discord shows role categories in its online list. |
| 33 | Who reads the chat | **Anyone reads the tournament's chat; only entrants, TOs and admins post.** |
| 34 | The web page | **No chat on it.** It is a good-looking view of the bracket as it stands, with links that open the launcher on what matters: watching a game, the bracket in the launcher. |
| 35 | Handing over, and levels | **The primary TO can pass the torch.** Levels as start.gg has them: one main owner; people who edit details (rules, descriptions, links, titles) and edit games by hand; people who only edit match details. |
| 36 | The feed | **Everyone sees it.** A player also sees what matters to them: where their next game stands (waiting for the stream, asking them to join, being played, or waiting on another game for their opponent). |
| 37 | Formats and 2v2 | **Double and single elimination both. 2v2 brackets too**, the abstractions extended to teams, taking start.gg's behaviour as the default wherever it makes sense. |
| 38 | Events | start.gg tournaments can have several brackets ("events"), and one start.gg connection is a whole tournament, so one tournament = one bracket does not fit them. A 1v1 and a 2v2 event usually do not overlap, which spares the hard cases. Undecided how far to go: §18. |
| 39 | A result that ends in its room | **Stands at once; a player can object for about 2 minutes after.** The objection changes nothing by itself: if the next set has started and the objection conflicts with it, **the TOs are told of the discrepancy and resolve it**: players do not change matches after their own. (Decision 29's timer stays for a game one player reported.) |
| 40 | Events | **A tournament has one or more events.** |
| 41 | Doubles | **Entering needs a partner.** |
| 42 | Substitutes | **TOs can substitute people in.** |
| 43 | Check-in | **Per event.** |
| 44 | ~~A fourth level~~ | ~~One that only reports scores.~~ Replaced by decision 49. |
| 45 | A team's check-in | **Each member checks in.** |
| 46 | A team's chat | Probably **a chat with your partner**, with its history. |
| 47 | Seeding doubles | **The average of the two players' Ranked ratings.** |
| 48 | Entering doubles | A player is **registered as one person**: when the partner they asked declines they ask someone else, or the TO pairs them. **Several players can ask the same one.** |
| 49 | Staff | **Three levels.** The TO owner; **admins, with the owner's rights except handing the tournament over and deleting it**; **mods, who change the brackets' results, current and past, but not the tournament's details** (name, dates, rules). No reporter: nearly every game is set by the server. |
| 50 | Two events at once | **Both clocks run, and the player is absent in one.** Not scheduling two events at once for the same people is the TO's to see to. |
| 51 | Substitutes in singles | Meant for teams; kept for singles too since it costs nothing (a player on another account). |
| 52 | The partners' chat | **Their own ordinary DM.** |
| 53 | Unpaired players | **A view of the doubles players without a partner**: each can be DM'd, a TO pairs them up, and players find one another there to ask. |
| 55 | Getting into a set | **Through the launcher is enough.** Not the Home screen's Play button: the tournament's view has its own, on the player's set and in the side bar. |
| 56 | A TO and the room | **No TO enters a set's room.** A TO **queues to watch** a set, as sitting out in a room works: they are taken in as soon as the game's stream is there. |
| 57 | The room's rules | **The host player may edit the rules**: some players agree on other stages, or play with ALC. |
| 58 | The tournament's ruleset | A tournament has a ruleset assigned; the set lengths (top 8 against pools) come from the tournament's own settings and everything else from that one ruleset. Built so: one ruleset an event, the lengths from the event's settings. |
| 59 | What the room calls its rules | **"Tournament Ruleset"** in the game, and **"Altered Ruleset"** once the host changes anything in it. |
| 60 | Rule changes | **Only before the set**, as in every set. Altering is never forbidden. |
| 61 | A crash | Disqualified, crashed, or their own internet went out: **the player loses that game**. The room stays open; if they come back, the set goes on from there. |
| 62 | Undoing it | A TO can always override a result and report another score. When the players agree it was a crash and to run it back, **the TO undoes the loss in the bracket**, and the room reads the changed score from the bracket and sets its strikes, score and game count by it. |
| 63 | Reporting | start.gg takes a winner, a raw score (1-3), each game's W / L (WLWW), and characters and stages. Most of it is filled in automatically. After a score set by hand, who strikes next: §4.3. |
| 64 | After the set | At first: the room became an ordinary private room. **Changed 2026-12-30** (the walk of `tournaments-ux-review.md` §1.1: players took that room for their next set's, and nothing they played counted): nothing starts in it any more; the same two players keep it for their next set against each other (a grand final's reset). |
| 65 | "Not in a tournament set." | Fine as mm's answer to what a set's room refuses. |
| 66 | The launcher | No test UI first: the pages are designed once, familiar to people who know other bracket sites, in the launcher's own look (`tournaments-ui.md`). |
| 67 | Unpaired at the start | A player of a doubles event who has no partner when it starts is **dropped**. |
| 68 | start.gg's OAuth app | Registered (2026-11-18) with the two addresses in §6.4; its id and secret are in `run/secrets/startgg.env`, not in git. |
| 69 | The room's refusal | **"Disabled in a set."** ("Not in a tournament set." read as "this won't work because you're not in a set".) |
| 70 | A set opened again | When a room turns back into a set's, **anyone in it who is not of the set is taken out**, as the host's kick does. |
| 71 | Stopping the clocks | **A TO can stop a clock**: with five minutes left before a player is out, a TO can pause it and let them take as long as they need. |
| 73 | Other Games events | As §19 has them: a mod named by the event, whole-machine rooms, the players reporting. **A hold is shown, not enforced**; **files are neither hosted nor redistributed**; **the host's card is the room's**; **one player's report counts at once**, as on start.gg; **the event declares its codes** (all characters unlocked, for vBrawl); **a TO is a third player for now**, no watching yet; **doubles has no way to get a TO in**, to be looked at again with watching (GitHub issue 31); **the opponent reports** a player who is gone. |
| 74 | What start.gg's API cannot do | **Said plainly, with a link to start.gg**: the button opens it, or a small popup says so and then does. Today: adding an entrant who has no start.gg account, starting the bracket, making the tournament or the event, fees and sign-up questions. |
| 72 | The launcher's first build | Made after researching UI design principles, with staging filled with tournaments, accounts and long clocks so one person can play every side. |

## 1. What exists today

| Piece | Where | Use for tournaments |
|---|---|---|
| The header's trophy | `docs/trophy-button.md`: opens `TOURNAMENTS_URL` in the browser | Becomes the way into the Tournaments page |
| Published rulesets, `brawlonline://room/create?ruleset=` | `docs/rulesets-protocol.md` | A tournament names one ruleset; its hash already travels with every match and result |
| Room sets | `docs/design/room-rules.md`, `server/crates/mm/src/room_set.rs` | The server keeps a set's score, both games report each game, a set waits for a player who dropped and goes on when they are back, the set length can be set per room |
| Watching | `docs/design/spectating.md`, room watch | Any listed game can be watched; people in a room who are not playing watch its game |
| Accounts | `users.role` is `user` or `admin` only (`0001_init.sql`) | No roles system: tournament staff is new tables (§9) |
| Server e2e tests | `server/crates/e2e`: own accounts, mm and database per test | A whole tournament can run headless (§12) |
| Staging | `docs/staging.md`: several Windows profiles and the Mac at once, fake players | Several players' views on several screens (§12) |

## 2. Principles

1. **Brawl Online holds the tournament.** Details, settings, entrants, staff, the bracket and every set live in our server, for every tournament. A tournament that never touches another platform is complete.
2. **A link is optional and can come first or later.** A tournament has zero or one link to a platform (start.gg first). Linked or not, players and TOs see the same pages.
3. **One master for the bracket at a time.** Unlinked: our engine (§5) decides who plays whom. Linked: the platform does, and we mirror it. Never both, so they can never disagree about the structure.
4. **We always own the live match.** Called, present, held for the stream, playing, reported: that is ours on every tournament (§4), because it is where the client knows more than any web page (who is online, who is in the set, the real result).
5. **Every step can happen on either side.** On a linked tournament a result typed into start.gg closes our set, and a set played in the client is written to start.gg. Nothing requires one side.
6. **Never overwrite a disagreement.** If the two sides hold different results for a set, it is flagged for the TO.

## 3. The model

- **Tournament**: name, description, start time, visibility, the ruleset, settings (§8), state, at most one link.
- **Entrant**: one player (teams later, §13), a seed, and two identities: a Brawl Online account and, on a linked tournament, the platform's entrant. Either can be missing (§6.3).
- **Staff**: account + role (§9).
- **Bracket**: format + entrant count + results + disqualified seeds (§5), or the mirror of the platform's.
- **Set**: one bracket set with its live state (§4), its best-of, its games (stage, characters, stocks, replay) and the room it is played in.

One tournament is one bracket in the first version. A start.gg tournament has several events (Singles, Doubles): each linked event is its own tournament here.

### 3.1 Tournament states

| State | What happens | Leaves when |
|---|---|---|
| Draft | Only staff see it; everything is editable | The owner publishes |
| Registration | Listed; players enter and leave; staff seed | Registration closes (a time, or the start) |
| Check-in (optional) | Entrants confirm they are here; entering stays open | The TO starts; entrants who did not check in are dropped |
| Running | The bracket is fixed; sets are called and played | The last set has a result |
| Complete | Placings and every set's games stay viewable | Never (staff can reopen a set, which makes it Running again) |
| Cancelled | | |

### 3.2 What a player is doing

A player in a tournament is always in exactly one of these, and the client shows that one with its one action. The wording is not decided here: this table names the states, not the text.

| State | The one action |
|---|---|
| Not entered | Enter |
| Entered, a link is missing (§6.3) | Link the account |
| Entered, before the start | Check in, when check-in is open |
| Waiting for a set (who they might play is known from the bracket) | Watch a set of the tournament |
| Set called | Play: one button, puts them in the set |
| Held for the stream | None: wait |
| Playing | In the game |
| Opponent absent | None: the timer shows |
| Out | See their placing; watch |

## 4. A set's life (built as logic: `LiveSet`)

The same for every tournament; the bracket (ours or the platform's) only says when a set has both players and takes its result.

| State | Enters when | Notes |
|---|---|---|
| Waiting | A player is not known | |
| Held | Staff hold it (the stream, a dispute), or it was marked for the stream before its players were known | No clock runs. The players can be in the room; nothing starts |
| Called | Both players are known and it is not held; or a hold is released | Both players are told wherever they are in the launcher or the game |
| Setting up game N | Called, and after every game | Each player locks in on the room's CSS; with both locked in the game starts |
| Playing game N | Both locked in | The room's set as today: strikes, bans, picks, the game |
| Done | A player has most of the games, or a forfeit | Written to the bracket; on a linked tournament to the platform |

Staff, at any time (decision 16): hold and release, mark for the stream, call again (every clock starts over), forfeit a set for a player, DQ a player from the tournament and put them back, set the games so far of a set being played whatever its room counted, enter a result, correct the games of a result (the same winner: nothing else changes), change who won (the set is reset and entered again; once sets were played with its players, those are reset too and staff have to say so), reset a set.

### 4.1 When a player is not there

**One clock per thing we need from a player.** A player owes an **answer** when the set is called (one press of Play, which brings them to the room), then **being ready** for each game (locking in). The clock for what they owe starts when we ask. Three rules make it fair:

1. **Anything the player does proves they are there** and starts a new clock: answering starts the clock for being ready; being busy in the room without locking in (the coin is put down, the character changes) starts it over.
2. **A hold stops every clock, and the release asks everyone again.** Being there before a hold says nothing about being there after it.
3. **Leaving never buys time.** A player who leaves the room or drops keeps the clock they had.

A player whose clock ran out is **absent**: staff and the opponent see it, with the time. What happens then is the tournament's one setting (§8): **staff decide** (nothing happens by itself), or **the absent player forfeits the set** the moment their opponent is there. The clock always shows to both players, so the one who waits knows how long.

| Where the player is | What we wait for | If they are not there |
|---|---|---|
| Checked in to the tournament, away from the desk for good (or the launcher is closed) | The answer, from the call | Absent after the time. Forfeits: the set is lost and nothing more (decision 15); in a double elimination they are called once more in the losers' bracket and are out after that one. Staff can disqualify them from the tournament at once |
| Neither player comes | Both answers | Both absent. Where absent players forfeit: both forfeit the set (decision 20), and one goes on by a coin's toss; each is called again for their next set, so both are out after the next one they miss (the one who went on has one more) |
| Pressed Play, in the room, then gone | Being ready, from their answer | Absent after the time from the answer, not from the call: a slow game start does not count against them |
| In the room, picking a character, not locked in | Being ready | Never absent while they do things; absent after the time with no sign of life |
| Held for the stream, for however long (decision 21) | Nothing | Nothing: no clock runs in a hold, nothing starts in the room, and they may leave it. Being in the room or not makes no difference until the release |
| Was there before the hold, gone when it is released | Being ready (or the answer), from the release | Absent after the time from the release |
| Away during a game | Nothing | The game deals with it: they lose it or its time runs out. No clock |
| Away after game 1 (or any game) | Being ready for the next, from the game's end | Absent after the time. The two games are still connected to each other then, and the room can't see which player is waited for: both show as absent, for staff, and nobody forfeits by it. Back in the room (one left, or the set was held), as before any game |
| Dropped or left mid-game | The answer, from the drop | The room counts that game as their loss (as room sets do). Back in time: the set goes on. Otherwise absent after the time from the drop |
| Dropped or left before a game | The answer, on the clock they already had | Absent when that clock runs out |
| Both there, and the game does not start (their connection to each other fails) | Being ready again | Nobody is absent. After the second failed start staff are told; nobody forfeits for it |
| A game that did not count (quit from the pause screen, a desync) | Being ready again, from then | As before any game |
| A real game was quit from the pause screen (decisions 17, 22) | Nothing by itself: the room counts no game | The players report it (§4.2), or staff set the games. Otherwise the game is simply played again |

Not handled by a clock, on purpose: a player who is there and stalls (takes the ready back for ever, quits every game from the pause screen). That is a person misbehaving, not an absence; staff forfeit the set.

### 4.2 Reporting a game the room did not count

Decision 22. A set room never counts a quit (hand warmers are quit out of), so a real game that was quit leaves the room's score where it was. Two ways out: (a) count quits as losses in tournament sets, or (b) report such a game by hand and have the room follow the server. **(b)**: (a) would end hand warmers, which decision 17 keeps.

- **Each player reports for themselves** which of the two won the game. Saying the opponent won it counts at once: a player can always give a game away, and that is also how they agree with what their opponent reported. Saying they won it themselves waits for the opponent.
- **Only a game that was played** (2026-12-30: until then "I won" worked before any game, and three of them took a set): the room saw its match and did not count it (it was quit, or the players' games disagree about it), and after a report the next game has to be played before it can be reported (`live.reportable`; otherwise 409 `bracket`). An Other Games set can be reported once both players were in its room together. What was played anywhere else is for staff, who enter it.
- **The others hear of it**: a score a player or staff enter (a reported game, a result, a forfeit) sends the set's other players `reported`, a card in their launcher's corner with the report and Confirm, or the new score.
- **Two players who each say they won it are a dispute**: the set is held (no clock runs, nothing starts) and the tournament's staff are told. Staff set the games, or say it counts for nobody and is played again. One of the players backing down settles it without staff.
- **A report nobody answers counts after the confirm time** (decision 29, a minute by default): reporting is rare, and a player who is there has a minute to say otherwise. It is dropped when the two simply play the game instead. A hold stops this clock too.
- **A set that ends has its result at once** (decision 39), and the sets it makes ready are called then. For a while after (two minutes by default) either of its players can **object**. An objection changes nothing: the result stands and the sets after it go on. It is shown on the set with what correcting the result would take with it (the sets already played or being played with its players), and the tournament's staff are told. They correct the result (the games only, or the winner, which resets the set and, when they say so, the sets after it) or turn the objection down.
- **Staff stop a set's clocks** (decision 71, `stop-clock` / `start-clock`): nobody in it is absent however long they take, in this game and the ones after, until staff start them again from that moment. Unlike a hold, games start as usual. The set says so (`live.clockStopped`).
- **No fall back** (decision 30): a dispute or an objection waits for a TO, however long.
- **The room follows the server** (for the mm phase): a game counted this way goes into the room's set as if it had been played to its end on the stage it was quit on (decision 28), so the score in the game, who picks, who bans, and the stages a player may not pick again are right for the next game. Without that the score in the game would be behind (a set would end 0-2 there) and game 2 would be struck as a game 1.

Built: the reports, the confirm clock, the dispute, the objection and staff's answers, in the crate and the API, and the room following it (§10.1).

Two things the client must do for this, not built: tell a called player wherever they are (in another room, in a Ranked match, on the launcher's other pages), and send the room's signs of life (mm already hears each coin put down and each character change, `docs/design/rooms.md` decision 15).

### 4.3 A set's games, and who strikes next (built)

Decisions 61 to 63. What a room needs for the next game is **who won the last one** (the winner bans, the loser picks) and **the stage each side last won on** ("no stage you won on"). So the tournament keeps a set's games **in order**, each with its winner, and where the room played it its stage and both sides' characters, and who says so (`room`, `players` for a quit game they reported, `staff`).

- **Played in the room**: everything is recorded by itself. That is start.gg's fullest report (each game's winner, stage and characters) with nobody typing anything.
- **Leaving a game** (a crash, the connection gone, closing the game) loses that game, as in every set room. The room stays, the player comes back into their slot, and the set goes on from there.
- **A quit game the players report** (§4.2) is a game on the stage that was quit.
- **Staff enter a score** (`score`). One more game for a player, or the last games taken back, keeps the order known: 2-0 back to 1-0 leaves game 1 as it was played, and its winner is the last winner again. Any other score (1-0 to 1-1 by taking one away and giving one) does not say how it came about: **nobody is known to have won the last game, so the next game is struck from the start**, as game 1 is and as the game after a draw is (the game already does exactly this for a draw, so nothing in it changes).
- **Staff enter it game by game** (`games`, each by the slot that won it: start.gg's W / L per game) when the order matters to them: then the winner of the last one bans and the loser picks. A result staff enter or correct (`report`) takes `games` too (since 2026-11-19, `tournaments-polish`): the set keeps them in order, with what was known of the games that stay the same (the room's stage and characters); without them a corrected result has its score only.
- **Opening a set again**: `score` on a set that has its result resets it and calls it again at that score, with what is known of the games that stay. That is the crash both players agree to play again: the TO sets 2-0 back to 1-0, and the room (the same one, if they are still in it, §10.1) goes on at game 2 with the bans, the pick and the score right. Once sets were played with its players it needs `withLater`, as a reset does.

No launcher-only "who strikes next" setting: it would be a third thing to keep in line with start.gg and parry.gg, which have none. The order of the games says it, and where it is not known the fair answer is the strike from the start.

A set's games are in its view (`games`) while their order is known, called or ended; a result entered as a bare score has none.

## 5. The bracket engine (built)

## 5. The bracket engine (built)

`server/crates/tournament`: pure logic, no clock, database or network. 18 tests (and 15 more for §4).

- **Formats:** single elimination (optional third place set) and double elimination (grand final with or without the reset set). 2 to 1024 entrants.
- **Seeding and byes:** seeds meet as late as they can (1 v 16, 8 v 9, ...); with a count that is not a power of two the best seeds have the byes. Sets with one player are not sets: the structure only holds sets that are played.
- **Losers' bracket:** the losers of each winners' round come in so that the first possible second meeting of two players is as late as moving whole halves and quarters of the bracket allows: losers' round 4 of 6 with 16 entrants, 7 of 10 with 64, 9 of 14 with 256. A test checks the limit for every size and that no rematch ever happens where none is possible.
- **Results:** `report` (games won by each), `forfeit` (one set lost without playing; the player goes on, in the losers' bracket if there is one), `disqualify` (out of the tournament: every set they are in or reach is forfeited as soon as its other player is known), `reinstate`, `reset` (a set's result is taken back; the sets already played with its players are named, and are reset with it only when asked).
- **Placings:** 1, 2, 3, 4, 5, 5, 7, 7, 9, ... ; everyone has exactly one place when the bracket is complete.
- **Storing:** a bracket is its format, entrant count, results and disqualified seeds; `restore` builds it again and refuses results that cannot be. Sets are named by their index, so the structure a format and a count give must never change: `BRACKET_VERSION` and a test that pins the structure.

Not built: round robin pools, Swiss, pools into a bracket, teams. The engine's model (sets, where each player comes from, places) has room for them; they are later formats, not a redesign.

## 6. Linking a platform

### 6.1 Two directions

| | A platform bracket put on Brawl Online | A Brawl Online tournament linked later |
|---|---|---|
| Who | The TO connects their start.gg account in the launcher and picks one of the events they administer | The owner creates the event on start.gg (its API cannot create tournaments or events), then connects and picks it |
| Becomes | A tournament here with them as owner; details, entrants, seeds and bracket are read from start.gg | The same tournament, now linked |
| Entrants | Arrive from start.gg; each is unlinked until matched to a Brawl Online account (§6.3) | Already have Brawl Online accounts; each is unlinked until they are an entrant of the start.gg event (§6.3) |
| When | Any time before or during the event | **Only before the bracket starts.** Once sets were played on our engine there is no way to give the platform that history |

From the moment of linking the platform is the bracket's master (principle 3): our engine's bracket for that tournament is dropped, and seeding is done there or pushed there (`updatePhaseSeeding`).

### 6.2 What is synced, and who owns it

| Setting | Unlinked | Linked to start.gg |
|---|---|---|
| Name, description, start time, registration close | Ours | Read from start.gg; shown read-only with a link to edit it there |
| Format, seeds, the bracket, best-of per round | Ours | Read from start.gg (seeds can be pushed) |
| Entrants | Ours | Read from start.gg; entering from the client goes through start.gg's registration (§6.3) |
| Ruleset, absence timer, auto-DQ, stream holds, staff, listing in the launcher | Ours | Ours: start.gg has no place for them |
| A set's state | Ours | Ours, mirrored: called and in progress are written (`markSetCalled`, `markSetInProgress`), a set started or completed there is read |
| A set's result | Ours | Written at once (`reportBracketSet` with each game's winner, stocks, stage and characters); read when it was entered there |
| Stream | Ours | Both ways: a set given a stream there is held here; marking it here calls `assignStream` |

The rule behind the table: **the platform owns what it can show and edit; we own what only the client knows.** A setting never has two owners, so there is nothing to merge.

Reading is polling (start.gg has no webhooks in its documentation): about every 10 s while Running, every few minutes before. start.gg allows 80 requests a minute and 1000 objects a request per token, which is several tournaments at once on one token at that rate.

If the platform is down: sets that are Playing go on, results queue and are written when it is back, and no new sets are called (we cannot know who plays whom). Staff see that the link is down.

### 6.3 Unlinked entrants

| Case | What they see | How it is fixed |
|---|---|---|
| A start.gg entrant with no Brawl Online account matched | In the launcher: their state is "a link is missing" | They connect start.gg in the launcher (OAuth, `user.identity`): the entrant carries their start.gg user, so the match is exact. Or staff match an entrant to an account by hand |
| A Brawl Online entrant who is not in the start.gg event | The same state | They connect start.gg and are registered in the event. `registerForTournament` and `generateRegistrationToken` exist for this; whether a third party's app may use them is not verified (§14). Otherwise the button opens the event's registration page, and they are matched once registered |

An unlinked entrant can still be played against the old way (the result typed into start.gg), so a tournament is never blocked on one person's link.

### 6.4 Whose key

Whose key writes to the platform: the TO's own, one of ours, or a Brawl Online user that TOs add to their tournament.

| Way | Works for | For | Against |
|---|---|---|---|
| **The TO connects their account (OAuth)** | start.gg | No key to paste; proves they administer the event; the grant is only seeding and reporting (`tournament.manager`, `tournament.reporter`); they can revoke it on start.gg; each TO has their own request budget | Needs one registered OAuth app; tokens last 7 days and are refreshed by the server |
| An admin's own key | Tournaments that admin administers | Nothing to build: enough for the first tournaments and for the tests against the real API | A key acts as its user, so it does nothing for anyone else's tournament |
| A Brawl Online user that TOs add as an admin | start.gg, parry.gg | One key on the server, no token refresh | Every tournament shares its 80 requests a minute; whoever has that key administers every linked tournament; the TO still has to prove the tournament is theirs, which needs their login anyway |
| The TO pastes a personal key | start.gg, parry.gg | Works without anything from the platform | We would hold a key to their whole account |

**start.gg: OAuth** (decided, §0.1), for TOs and for players (players only grant `user.identity`). An admin's own key for the test tournament in §12. parry.gg has no OAuth, so there the Brawl Online user added as an admin is the better of the two that remain: as a reporter, which is enough to call and report (parry.gg lists a tournament's admins to anyone, so we can check it was added, and players are matched through the accounts they linked on parry.gg). §20.2 and §20.3 have it whole. Tokens and keys stay on the server, encrypted, never in the launcher.

**The OAuth app's two addresses** (decision 68), for start.gg's developer page:

- Application URL: `https://brawlonline.net`
- Authorization callback (redirect URI): `https://brawlonline.net/v1/link/startgg/callback`

The callback is accounts' (everything under `/v1/` on the apex goes to it): start.gg sends the browser there with the code, accounts trades it for the tokens with the app's secret (which never leaves the server) and files them under the Brawl Online account that started the link, then shows a page that says to go back to the launcher. The app's client id and secret go into accounts' environment (`STARTGG_CLIENT_ID`, `STARTGG_CLIENT_SECRET`), never into the repository or a board card. On the development PC they are in `run/secrets/startgg.env` (ignored by git); prod's accounts needs the same two lines in its environment before a deploy that has the link.

### 6.5 Linking an account (built)

`server/crates/accounts/src/links.rs`, migration `0040_platform_links.sql`, `e2e/tests/links.rs` (against a stand-in for start.gg).

| Request | Who | |
|---|---|---|
| `GET /v1/me/links` | a session | `{available, links: [{platform, id, name, slug, manage, linkedAt}]}`; `available` is `["startgg"]` where the server has the app, `[]` where it does not |
| `POST /v1/me/links/startgg {manage?}` | a session | `{url}`: what the launcher opens in the browser, good once, for ten minutes. A player asks for `user.identity`; `manage: true` (someone who runs tournaments on start.gg) adds `tournament.manager` and `tournament.reporter`. 503 `link_unavailable` without the app |
| `GET /v1/link/startgg/start?t=` | the browser | Sets the ticket as a cookie and sends the browser to start.gg's consent page |
| `GET /v1/link/startgg/callback?code=` | the browser, from start.gg | Trades the code for the tokens, asks start.gg who it is (`currentUser`: id, gamer tag, slug), keeps that aside for the browser that began it (its cookie `pp_link_key`, HttpOnly) and sends it to `brawlonline.net/link/`. **Nothing is linked yet** |
| `GET /v1/link/startgg/pending` | that browser, by its cookie alone | `{startgg: {id, name, url}, account: {displayName, connectCode}}`: the page shows both accounts and asks |
| `POST` / `DELETE /v1/link/startgg/pending` | that browser | Approve: files the link and tells the launcher on its social stream (`{"type": "link", "platform": "startgg"}`). Cancel: forgets what waited |
| `DELETE /v1/me/links/startgg` | a session | The player's own Unlink, the one thing that removes a link |

- **Whose link a return is** comes from `state` when start.gg passes it back, and from the browser's cookie when it does not (start.gg's OAuth page documents no `state`; both are sent).
- **One start.gg account is one Brawl Online account's**: linking one that another account has is refused. Linking again replaces an account's own link; linking again as a player keeps the grant of someone who runs tournaments.
- **The server never removes a link by itself.** When start.gg will not renew a token, the link stays and a write for it fails until it does: a renewal that failed is tried again after 15 minutes, and a token that is still good is used meanwhile. Only the player's Unlink (or start.gg account given to another link by its owner) ends one.
- **A player's tokens are not stored**: a player's link only says who they are on start.gg. Only the grant of someone who runs tournaments there is kept.
- **The tokens are stored encrypted** (XChaCha20-Poly1305) under a key derived from the app's secret, so a copy of the database alone cannot act as anyone on start.gg. Changing the secret makes the stored tokens useless (the links stay; who runs tournaments links again).
- **A token lasts a week**; `links::access_token` renews one that has less than a day left, one renewal at a time.
- Where it has no app, the API says "Linking start.gg is not set up on this server."

Not built: anything that uses the link (a tournament's link to a start.gg event, entrants matched by their links, seeding and reporting: §6, §7), and the launcher's button for it. Not tried against start.gg itself: that takes a person at its consent page, and the app's only registered return address is prod's, so the first real link is made on prod, or on staging with an app of its own registered for a staging address: `STARTGG_CALLBACK_BASE` (accounts) is that address when it is not `PUBLIC_BASE_URL`, used for the redirect URI and the link's first page, and `tools/staging/staging.py` reads such an app from `run/secrets/startgg-dev.env` (docs/staging.md, "start.gg OAuth on staging").

### 6.6 Signing up for a linked event from the launcher (tried 2026-11-19)

How does a player sign up through the launcher, when the API cannot add an attendee? A tournament that is not linked takes its entries here and start.gg has no part in it. For a linked event start.gg holds the entrants, and its API (20 mutations in all, listed from its schema; none adds an attendee by name) has two ways in, neither of which makes an attendee from nothing:

- **A player with a start.gg account they linked** (§6.5) can be entered from the launcher: the TO's token asks start.gg for a registration token for that player's start.gg user (`generateRegistrationToken(registration: {eventIds}, userId)`), and that token registers them (`registerForTournament`). Tried on a test tournament with an admin's own account and personal token: it made the attendee and the entrant, with registration closed. Not tried: with an OAuth token instead of a personal one; an event with a fee or questions to answer.
- **Someone without a start.gg account** cannot be added by the API at all. The TO adds them by hand on start.gg (name only), as was done for the test tournament: they come here as entrants with no account behind them (`participants { user }` is null), **unlinked** until a TO says which Brawl Online account each is, or until the player makes a start.gg account and links it.

So Enter on a linked event asks a player who has not linked start.gg to link it first (one visit to start.gg's consent page), and then enters them there and here.

- **Nobody sets up a token.** A TO links their start.gg account the same way, granting what running a tournament needs (§6.5), and the server keeps and uses their token: reading the event, entering players, reporting sets. The personal token in `run/secrets` is only what this was built and tried with. Not tried: that an OAuth token with `tournament.manager` may do each of these as a personal token may. If it may not, the other way stands (§6.4): one Brawl Online account on start.gg that a TO adds as an admin of their tournament.
- **parry.gg** is the same in what its API publishes (protos of 2026-10-22): `CreateEventEntrant(event_id, entrant_id)` enters an entrant that exists, and nothing makes one from a name or registers a user. Enter on an event linked to parry.gg opens its page there (§20.5).
- **A bracket has to be started on start.gg by hand.** Tried on the test tournament: calling or reporting a set under its `preview_...` id is refused ("Must start bracket before performing action"), and no mutation starts one (`upsertPhase` takes a name, a group count and a bracket type).

## 7. The adapter

One trait, implemented by `Native` (over §5), `StartGg`, later `Parry`, and `Fake` for tests (Native in memory, with delays, failures and outside edits injected).

| Call | start.gg | parry.gg |
|---|---|---|
| Read the event: details, entrants, seeds, sets (players, state, score, stream), best-of | GraphQL queries | `GetEvent`, `GetEventEntrants`, `GetBracket` (no best-of: §20.5) |
| Has anything changed | The sets query again | `GetBracketTimestamp` |
| Call a set, mark it in progress | `markSetCalled`, `markSetInProgress` | `CallMatch`, `SetMatchCheckIn`, `StartMatch` |
| Report (winner, per game: winner, stocks, stage, characters), forfeit | `reportBracketSet` (`isDQ`, `gameData`) | `BatchReportMatchGames`, `SetMatchResult`, `FinalizeMatch` |
| Correct a result, reset a set | `updateBracketSet`, `resetSet` | `SetMatchResult`, `ResetMatch` |
| Seed | `updatePhaseSeeding`, `swapSeeds` | No call: seeded on parry.gg |
| Add an entrant | `generateRegistrationToken` + `registerForTournament` (§6.6) | `CreateEventEntrant` for an entrant parry.gg already has; else on parry.gg |
| Stream | `assignStream` | `AddMatchToStreamQueue`, `RemoveMatchFromStreamQueue` |
| Start the bracket | No call: on start.gg | `StartBracket` |
| What it cannot do | Reported as capabilities, so the UI hides what a platform has no call for | |

Stage and character ids differ per platform: each adapter has its own table from our ids, and a game it cannot name is reported without the detail.

### 7.1 A start.gg bracket here (the engine's part: built)

Read from start.gg's API, 2026-11-19 (reading only): the finished Catfight #1 (48 entrants) and two public Project+ brackets, one being played (11) and one not started (19). What it sends, and what is built on it (`tournament::mirror`, `Run::mirror`, `tests/mirror.rs` with those three brackets as fixtures, no names in them):

- **An event has phases, a phase has groups, a group has the sets.** A linked event here is one phase with one group, single or double elimination; pools and several phases are refused for now.
- **A group lists every set of the full bracket** when asked for its byes (`filters: {showByes: true}`): the ones nobody plays too (a seed against nobody, nobody against nobody). Each slot says where its player comes from: `prereqType` `seed` (with the seed's id, whose number is in the phase's seeds), `set` (with the set's id and `prereqPlacement` 1 for its winner, 2 for its loser), or `bye` (nobody, whichever set it names). The second grand final set is in the list while the bracket is played ("Grand Final Reset", both players from the grand final) and gone from it once the bracket finished without it.
- **Before the bracket is started on start.gg its sets have ids like `preview_3534173_1_0`**; the real ids (numbers) come when it is started there. So a link follows a bracket's sets from its start on start.gg, and shows its entrants and seeds before.
- **`mirror`** takes those sets, in any order, and gives this crate's: the byes taken out (a set with one player is not a set: its player is whoever plays next), each set after the sets its players come from, each with its side (the grand final, its reset and a third place set recognised by where their players come from), the grand final's first slot the winners' side whichever way round the platform has it, the places from start.gg's `wPlacement` and `lPlacement` (they count ties as we do: 5, 5, 7, 7, 9), and the results it already has. `Run::mirror` runs that bracket: the sets that can be played are called, as in any run, and the run is stored with its sets.
- **A set's length** is the round's on start.gg when the event has them (`rounds { number bestOf }`: Catfight had 3, and 5 from the quarter-finals), else the event's settings here; `Run::mirror` takes them set by set. A set's own `totalGames` is not it (5 on every Catfight set).
- **A set that was not played out** has `displayScore` "DQ" and its loser's score -1: a forfeit here.
- Checked on the finished bracket: run here with start.gg's results, every one of its 94 sets has the players start.gg has in it, slot for slot, and the placings are start.gg's standings for all 48. On the one being played: what is called here is exactly what can be played there.

Reading an event over HTTP is built too (`accounts/src/tournaments/startgg.rs`: an event by its slug, its seeds with each player's start.gg account, a group's sets as the mirror takes them, each set's length from its round; an ignored test reads Catfight #1 from start.gg itself). Not built: linking an event to a tournament here (entrants matched to accounts by their start.gg links, §6.3), following it while it is played, and writing results back. Writing needs a tournament to write to: see §15.

### 7.2 Writing to start.gg (tried 2026-11-19, on a test tournament)

`tournament/test-9197`, nine entrants (eight added by hand, one account entered through the API), its bracket started by hand on start.gg, then every set of it written through the API with a personal token:

- **A set's state** is a number: 1 not ready, 6 called (the sets that can be played are 6 the moment the bracket starts), 2 in progress, 3 finished. `markSetInProgress` makes it 2, `markSetCalled` 6.
- **`reportBracketSet(setId, winnerId, gameData)`** finishes a set. `gameData` is a list of games: `gameNum`, `winnerId`, and where known `stageId`, `entrant1Score` and `entrant2Score` (stocks), and `selections` (`entrantId`, `characterId`). The set's score becomes the games each entrant won (3-1 for four games), and each game keeps its stage and characters. It answers with every set that changed: the one reported and the ones its players moved into, byes finished by themselves.
- **A winner alone** (no `gameData`) finishes the set with no score at all (both null): the won-and-lost-only report. Read back here as one game to none.
- **`isDQ: true`** makes it "DQ" with the loser at -1. The loser goes on in the losers' side, as a no-show does here (decision 15).
- **`updateBracketSet`** replaces a finished set's games while its winner stays; **`resetSet`** takes its result back, and its players out of the sets after it (`resetDependentSets` for when those were played; not tried with played ones).
- **Played to its end by reports**, the losers' side taking the first grand final: the reset is a set whose first slot is the grand final's winner and whose second is its loser. That bracket is a fixture too (`startgg_reset_9`): run here it has start.gg's players in all 17 sets and start.gg's standings as its placings.
- **start.gg knows Project+** (videogame 33602) with 44 characters and 57 stages of its own ids: reporting a game's stage and characters needs a table from ours to theirs.
- **What the API cannot do** (decision 74), where the launcher sends the TO to start.gg with a link: add an entrant who has no start.gg account (`https://www.start.gg/admin/tournament/<slug>/attendees`), start the bracket (the event's bracket page), make the tournament or an event, and anything about fees or sign-up questions.

Not tried: any of it with an OAuth token (a personal one was used), a set's own player reporting it, the request limit under load.

### 7.3 Linked events (built 2026-11-19)

Where it is: `accounts/src/tournaments/follow.rs`, migration `0066_linked_events.sql` (was 0044 before main took that number), e2e `linked_brackets.rs` (stand-ins) and `linked_live.rs` (the real test tournaments, ignored unless asked for).

**Linking an event.** A tournament here linked to one there (§21) has its events linked one by one: `PUT /v1/tournaments/<code>/events/<n>/platform {event}` (its admins; the event's address there, or its name in it; null takes the link away), before it starts here. A tournament with one event here and one there links the two by itself at the platform's read. From then on the event's entries are the platform's entrants (one entry each: `tournament_entries.platform_entrant`, `platform_name`), each with the accounts its people are (a TO's match for this tournament, else their link), and an entrant nobody is matched to has no members. Entries made here before the link go.

**Following** (`follow::follow`; every 10 s while the bracket runs, every minute before and after, at once when something waits to be written, and on the launcher's "read now", `POST .../platform/check`):

1. What is queued is written first, in order.
2. The event is read: entrants and seeds; the bracket once started there (start.gg: its sets' ids are numbers, not `preview_`; parry.gg: the bracket in progress or complete).
3. Started there and not here: `Run::mirror`, set lengths start.gg's rounds' (3, 5, 7) or the event's settings (parry.gg has none, §20.5), and its playable sets called there too. The same bracket seeded or started again there (other set ids) is mirrored again; its reset there (not started any more) takes the run here back.
4. Only when nothing waits to be written (else the platform is behind us, not changed): its results are the results here (`follow::reconcile`: entered, corrected, a DQ, taken back there), in the sets' order. A set put on stream there is held here (start.gg: a set with a stream; parry.gg: a match queued for one), and released when it is taken off.

**Writing** (`tournament_platform_writes`, the outbox): every change of a linked event's run, from anywhere (a room's game, a player's report, staff, a clock running out, a ban), is compared with the run before it (`follow::writes`) in the change's transaction, and what the platform should know is queued and written at once:

| Here | start.gg | parry.gg |
|---|---|---|
| A set is called | `markSetCalled` | `CallMatch` |
| A player answers (Play) | (nothing: no check-in there) | `SetMatchCheckIn` for their slot |
| Game 1 starts in the room | `markSetInProgress` | `StartMatch` |
| A game is counted | (start.gg takes the games with the result) | `BatchReportMatchGames` without `finalize` |
| The result | `reportBracketSet`: winner, each game's winner, stage and characters (start.gg's Project+ ids, `tournaments/ids.rs`) | `BatchReportMatchGames` with `finalize`: each game's winner and characters (no stages there yet) |
| A forfeit, a DQ, both absent | `reportBracketSet` with `isDQ` | `SetMatchResult` with the loser's slot DQ |
| A result corrected (same winner) | `updateBracketSet` | `BatchReportMatchGames` again (`ResetMatch` first if refused) |
| A result taken back | `resetSet` with `resetDependentSets`, the latest first | `ResetMatch`, the latest first |

A score staff entered without its games goes as games made up from the score (the loser's first). Stocks are not sent: the room does not count them. A write the platform does not answer stays queued and is tried again at each follow, holding back the ones after it; one it refuses is tried three times (parry.gg makes a match ready a moment after the result before it), then kept as failed for the staff.

**When the platform does not answer** (§6.2): sets being played go on and their results queue; the sets called meanwhile are held (`linkHeld` in the view) until it answers again; the event's `platform.down` says so, and its staff see why (`problem`: `down`, `token`, `key`, `bot`, `missing`, `shape`) and what was refused (`writes`).

**Whose credentials.** start.gg: the owner's OAuth token (linked with `tournament.manager`); for testing and staging a personal token in `STARTGG_TOKEN` (never on prod). parry.gg: `PARRY_API_KEY`. `PLATFORM_WRITES_ONLY` (`startgg:<name>,parry:<name>`) keeps a testing server's writes to its test tournaments.

**Entering, and what the API cannot do** (decision 74). Enter on a linked start.gg event enters the player's linked start.gg account there with the TO's token (`generateRegistrationToken` + `registerForTournament`, §6.6) and reads the event back; without a start.gg link it is 409 `link_first`. On parry.gg there is no such call: 409 `on_platform`, and the launcher opens the event's page. Leaving, substituting and seeding a linked event are 409 `on_platform` too. Starting: parry.gg's `StartBracket` from here; start.gg's on start.gg (409 `on_platform`; the view gives the staff the admin page, `platform.admin`).

**The view.** Each linked event has `platform`: `{event, url, name, started, readAt, down, queued}` and for its staff `{problem, detail, done, failed, admin, writes: [{set, what, error, at}]}`; each entry `platformId` and `name`; each set `platformId`, `onStream`, `linkHeld`.

**Tried** (2026-11-19, the server of this branch in an e2e stack against the real platforms, `linked_live.rs`):

- start.gg `tournament/test-9197` (reset first with `testbed.py reset --go`): its nine entrants hand-matched to accounts here, the bracket run here, its first set played in its room (four games: Fox against Marth on Smashville, Battlefield, Final Destination, Yoshi's Story), every other set reported by staff. Read back from start.gg: all 16 sets finished with this bracket's winners, the room's set with its four games' stages and characters, the grand final's reset not needed.
- parry.gg `test-01a1f586`: it had no event, so one was made there through its site's calls (`run/scratch/parry/make_test_event.py`: `CreateEvent` for a P+ singles event, which comes with a double elimination phase, `CreateUsers` for eight name-only players, `CreateTournamentRegistrations`); the bracket started from here (`StartBracket`), then played as above. Read back: all 14 played matches completed with this bracket's winners, the room's set with its games and characters (`fox`, `marth`). Learned there: a game's slots need explicit placements (0 the winner, 1 the loser): its own site's stored -1 is refused ("All match games must set non-tied placements for both participants"); and a match is ready a moment after the result before it.
- Neither public page renders logged out (start.gg's test tournament is not published, parry.gg's is hidden): both were read back through the API instead.

Not built: a set held for stream here is not put on a stream there (`assignStream`, `AddMatchToStreamQueue`): the stream goes one way, from the platform. Not tried: a TO's OAuth token doing any of it (a personal token was used), the request limit with several linked tournaments at once, a set on stream on a real platform (neither test tournament has a stream; read as the APIs describe it, and not on the stand-ins either), a doubles event, `ResetMatch` on a parry.gg match whose players played on, entering from the launcher on a real start.gg event (tried on the stand-in; the calls themselves were tried on test-9197 earlier, §6.6).

## 8. Settings and defaults

Every one is a **default**, not asked.

| Setting | Default | Notes |
|---|---|---|
| Format | Double elimination, grand final with reset | |
| Ruleset | The host's remembered ruleset; without one, Ranked's rules | In the tournament's settings, picked as beside Create room (the code box, the host's own and recent rulesets). Fixed once the tournament is Running (§10) |
| Best of | 3; 5 from top 8 on (decision 8) | Three numbers the tournament sets: the length, the longer length, and the top N it starts at (0: every set the same). Top 8 of a double elimination is the winners' semifinals on and the losers' rounds from the one whose losers are 7th. Overrides the ruleset's set length, as a room's set length does today |
| Seeding | Staff's order first, then by Ranked rating, unrated entrants after them in the order they entered | Staff reorder freely until the start |
| Entrant cap | 64 | Up to 1024 |
| Registration | Open until the start | |
| Check-in | Opened by staff, per event (decision 43) | Each player checks in for themselves, a team's two members each (decision 45). An entry with a member who did not is dropped at the start; staff can check anyone in. Opening by itself 30 min before the start: not built |
| Visibility | Listed (decision 10) | Or by link only. Featured is not the tournament's setting: an admin account's choice (decision 11) |
| Absence time | 5 min for each thing a player owes (§4.1; decision 14) | The clock shows to both players |
| When it runs out | Staff decide (decision 14) | Or: the absent player forfeits the set (decision 6: both exist) |
| Confirm time | 60 s (decision 29) | For a game one player reported to count unanswered. 0: it waits for its answer |
| Time to object | 120 s (decision 39) | After a set ended, for one of its players to object to its result. 0: nobody can |
| Late entry | Off | |

## 9. Staff

New tables only; nothing existing changes. Three levels (decision 49):

| Role | Can |
|---|---|
| Owner | Everything. Whoever created or integrated the tournament; they alone hand it over (and become one of its admins) and delete it |
| Admin | Everything the owner can but those two: details, events, settings, entrants, seeds, substitutes, opening and starting, and the staff (admins and mods) |
| Mod | The brackets: every result, of a set being played or one that is past (enter, correct, reset), holds, calls, forfeits, DQ and putting back, disputes and objections. Not the tournament's details |

`users.role = 'admin'` counts as owner of every tournament, makes anyone a tournament's owner and takes an owner off (decision 25). Anyone creates, edits and deletes their own (decision 10; 5 an hour and 20 a day per account, the name goes through the name filter), as anyone can publish a ruleset.

**The list** (decision 11) has three parts, and a tournament is in the first one it fits:

1. **The player's own**: every tournament they are entered in (asked by a partner counts) or run, their drafts and link-only ones too.
2. **Featured**: the ones an admin account approved (`PUT /v1/admin/tournaments/<code>/featured`).
3. **Everyone else's** listed ones, newest first, at most 100.

Within each: running first, then the ones taking entries, then finished. Drafts, cancelled and link-only tournaments are never in parts 2 and 3. Home's glow (decision 12) is part 2's running ones.

## 10. Playing and watching a set

- **A tournament set is a private room the server makes** for the two players (decision 2), with the tournament's ruleset and the round's best-of. That reuses what room sets already do: in-game striking, the score kept by the server, results reported by both games, waiting for a dropped player and resuming, and people in the room watching the game.
- **The room is the tournament's, not a player's** (decision 4): its players, their slots and teams, and the set's length are the tournament's. Its ruleset comes from the event's settings, and **its host may change the rules** as in any room (decision 57; the first player in is the host). The room calls its rules **Tournament Ruleset**, and **Altered Ruleset** once they differ from the tournament's (decision 59); staff see which rooms were altered. A player's own remembered ruleset has no effect on it.
- **A player gets in from the tournament's view in the launcher** (decision 55): their own set, or the box in the sidebar's feed that says they are called. Not the Home screen's Play button. Nobody types a code, and Direct is never part of it.
- **Always watchable** (decision 3): a tournament set's games are streamed and listed whatever the players' "Show my games on the Spectate tab" says, as a Ranked set's games are always streamed today (`docs/spectate-protocol.md`). Entering a tournament is where a player is told. The players-first rule of `docs/design/spectating.md` stays: uploading still yields to the game under a bad connection.
- **Watching:** every set of the bracket that is being played has a watch button on it, for anyone. That replaces searching names in the Spectate tab. **Nobody but its players is in the room**: a TO who wants a set **queues to watch it** and is loaded in the moment its game's stream is there (decision 56, as a room's sitter is today).
- **Stream:** staff mark sets for the stream. A marked set is Held when its players are known. In a held room START does not lock in and the room says it is held; the players can be in it or leave it for anything else (decision 21). Staff release it when the stream is free, everyone is asked again (§4.1), and the released set is the one their watch button opens. A queue of marked sets, in order.
- **After the set** (decision 64 as changed 2026-12-30): its players can stay in the room, which shows the result, but no game starts in it; it closes when they have left. If the two meet again (a grand final's reset) while one of them is in it, it is that set's room, from 0-0; if staff open the set again, it is the set's room again.
- **Hand warmers** (decision 17): the room is a set room, so a game quit with L+R+A+START did not happen, whoever was ahead. Nothing about a tournament changes that.
- **Announcements and chat:** §17.

### 10.1 How the room is made (built on the server)

`server/crates/mm/src/rooms.rs` (the room), `server/crates/accounts/src/tournaments/set_rooms.rs` (keeping it and the set in line), `tournament::LiveSet::observe`. Nothing new in the game is needed to get into a set and play it: to a game that knows nothing of tournaments it is an ordinary room.

1. **accounts tells mm the rooms it wants kept**, the whole list once a second, over HTTP on loopback (`PUT /tournament-rooms` beside mm's `GET /status`): for each called set its key (`<code>/<event>/<set>`), each side's accounts, the event's ruleset in full (none: P+'s default with the server's match rules), the set's length, whether it is held, and the games each side has as the tournament counts them, with who won the last one and the stage each side last won on (§4.3).
2. **mm makes the rooms it does not have.** A room no longer asked for (its set has its result) is over (decision 64 as changed 2026-12-30): empty it closes; with players in it, it stays as it is (`kind`, slots, who gets in), its status line is the set's result ("The set is over" where staff ended it), nothing starts in it, nobody's ready is kept, and a set the tournament ended otherwise than the room did is dropped once the game being played is over, with no next game. When a set of the same players is asked for while one of them is still in it (their next one against each other, or the same one opened again, §4.3), it is that set's room: at once on its character select, else once they are back on it (no second room is made meanwhile). Another set starts from nothing, with its own ruleset and length and each player in their slot of it; the same set keeps the games the room counted. **After a crash of mm** (its rooms are gone; a normal stop saves them) a set's room is made again with the code it had (`code` in the list), and for mm's first 3 s a join by a code no room has waits for the list, so the players' games, which join their room again when they reconnect, are back in it. A room whose set has other players now (a substitute) is closed (`room-left`) and made again. Such a room has an ordinary room code, is in no list, and stays while it is empty. Only the sides' accounts get in (anyone else: "Room not found."), each in their own slot: singles 1 and 2; doubles the first side in 1 and 2, the second in 3 and 4, teams on, each side a team. The room's `mode` is its set's (1v1, or teams) however many are in it, and in a doubles set's room each empty slot carries the team it is kept for (`room-state` slot `team`), which games from 2026-11-19 on show on its panel (before that, an empty slot had no team, which the game draws as red, so one player alone in a doubles set's room saw every empty panel red and open, and with one player of each side in it the room said 1v1: found on staging, 2026-11-19). The first one in is its host; `room-state` says `kind: "tournament"`.
3. **What the room refuses** ("Disabled in a set.", decision 69): opening and closing slots, Teams, a team colour, making it public, sitting out, ending the set, changing its length. **Rules, stages, the format and picking another ruleset are the host's**, between sets as in any room (so before game 1); another ruleset keeps the set's length. The ruleset's name in `room-state` is `Tournament Ruleset`, or `Altered Ruleset` when it is not what the tournament gave.
4. **Nothing starts** in a held room, in a room missing one of its players, or once the set has its winner.
5. **mm's status lists these rooms** for accounts only (`tournamentRooms`, never served to launchers): the code, who is in, who is locked in, how long since each did anything, whether it is on its character select, starting, or in a game not counted yet, the set's score, the games the room itself has counted since it was made (in order, each with its winner, stage and both sides' characters), the stage of the game last quit, and whether the rules were altered.
6. **accounts brings each called set in line with its room** by looking (`LiveSet::observe`): coming into the room is the answer, going out is leaving; locked in owes nothing, taking it back owes it again, anything done in the room restarts the clock; starting or in a game is the game being played; back on the character select without a counted game, the game did not happen (quit) or its start failed; each game the room counted since the last look counts. Looking at state, not hearing events, means a missed second or a restart of either service loses nothing. A set called again (staff reset it) does not take the games its room counted before.
7. **The tournament's count reaches the room**: a game the players reported or staff entered (§4.2) is in the next list, and a room on its character select moves its set to that score, with the last winner and the stages won on that the tournament knows, so the next game's bans, pick and "no stage you won on" are right; where the tournament does not know who won the last game, the next one is struck from the start (§4.3). A score sent before a game the room has counted since is ignored until accounts has seen that game (`counted`), so a late list cannot undo a game. **Players who stay in the set's session** (the game plays a set's games one after another without going back to the room's CSS, and keeps the score itself) get it the same way between two games (fixed 2026-11-19; until then it waited for a room's CSS that such players never saw, found in a staging mm.log): with the next game's match not started, mm takes the set out of the room's state, as the host's End set does, so their games end the session and come back to the room's CSS, where the next session starts from the tournament's count. A hold put on between games does the same (the session would start the next game by itself), and a hold or a whole set's score while a start is connecting calls the start off ("Wait for stream", "Results differ: TO decides", or for a whole set "Disabled in a set."). Never mid-match: a game whose match has started is played out and counted, and the count is taken after it. Games from 2026-11-19 on (`tournaments-polish`) end such a session without a line; older ones show the End set line, "The host ended the set.". The race End set has is this one's too: a game whose match starts in the same moment, before its game said so, is played, but not counted by the room (its players report it, §4.2).
8. **The room's code** is in the tournament's view of the set's own players (`you.set.room`): their launcher hands it to the game as a click on any room does (`join-room.json`).
9. **A restart of mm**: a room with players in it is saved and put back as the set's; an empty one is made again, with a new code.

As in every set room: leaving during a game's match loses that game; a game quit with L+R+A+START did not happen; different results from the two games pause the set until the host has it played again.

Rule changes are before the set only, as in every set room (decision 60).

Not built: a clock for a player who is gone while the game sets up a game after the room has started it (the stage strikes); anything in the game that says the room is held or why it will not start.

### 10.2 Watching, the match history, and what the game says (built)

- **Always watchable** (decision 3). The game reads `kind: "tournament"` from `room-state` and offers such a room's games to spectators, listed, whatever the player's "Show my games on the Spectate tab" says (`ReplayRecorder::Streamed`, as it does for Ranked). A game from before this change streams a tournament set only when its player shows their games, so a set between two such players who both hide theirs cannot be watched until they update.
- **A TO's watch queue** (decision 56) is the launcher's: it waits for a game of the set's players in `GET /v1/live` and opens it. Nothing on the server.
- **In the match history** (decision 9). A room's game was always in its players' history (`mode: "room"`); a tournament set's games now say whose they were: mm records the set's key with each game it starts (`mm_matches.tournament`, migration 0041) and `GET /v1/me/matches` gives `room.tournament: {code, name, event, eventName, set, round, result}` (`tournaments/played.rs`): the names empty once the tournament is gone; `round` is `{side, number, of, double}`, from which the launcher names it as the bracket does; `result` is the bracket's, `{winners, score}` with the winners' games first, left out until there is one and when both sides forfeited. One item a game, as for every room; `mode=tournaments` lists these alone, and `mode=rooms` no longer has them. `POST /v1/tournaments/matches {matches: [ids]}` (at most 500, no session needed, behind the same gate as the rest) says the same of matches by id, for the replays of sets the player was not in. How the Replays page shows them: `match-history-and-replays.md` §8. `GET /v1/live` gives a set's game the same key (`tournament`, filled in by accounts from mm's `tournament_rooms`), which the Spectate list shows in the mode's place. **Never Ranked**: a room's game changes no rating.
- **Why a held room does not start**: its status line in the game reads "Wait for stream" (mm's `statusText`), or "Results differ: TO decides" when what holds it is the players' disagreement about a game (§4.2; after the room sets' "Results differ: host decides"). After the set, the line is its result ("amy wins the set 2-0", as in every set room) until the room is released.

Not built in the game: telling a player that their set is called while they are somewhere else in the game (the launcher tells them), and anything about the absence clocks.

## 11. Surfaces

For the design agent. No wording here: the launcher's existing strings only.

| Surface | Holds |
|---|---|
| A live feed (decisions 27, 36) | For everyone: the sets being played first, then the sets that just finished, newest first (`bracket.sets[].live` and `endedAt`). A click watches the set, or opens what the viewer can do with it: staff's controls, a player's own set. A player's own next set is on top with where it stands: held for the stream, asking them to join, being played, or waiting on another set (`you.next`, with the sets it waits for) |
| The side bar (decision 32) | On a tournament's page the friends side bar becomes the tournament's people: its TOs first, under their own heading as Discord groups roles, then its entrants. No TOs heading when it has none |
| Tournaments page (the trophy) | The list's three parts (§9): the player's own, featured, everyone else's; create |
| Home | Live featured tournaments shown prominently (decision 12) |
| A tournament | The player's state and its one action (§3.2) above everything; the bracket; entrants; results; details |
| The bracket | Every set with players, score and state; a live set opens to watch; a finished set opens its games and replays |
| Staff view | The same pages with the controls of §4 on each set and each entrant, the stream queue, settings, staff, the link and its health |
| In game | Set called, held, opponent absent, announcements; the set itself is the room CSS as today |
| Website | A public page per tournament at `/t/<code>` (decisions 13, 34): the bracket as it stands, good to look at, no login, no controls and no chat, with links that open the launcher on the tournament's bracket and on a set to watch (new `brawlonline://` links, as `/r/<code>` has). Its data is `GET /v1/tournaments/<code>`, which needs no session |

## 12. Testing before launch

1. **The engine** (done): every entrant count, random results, DQs, resets, stored and restored.
2. **A set's life on a made-up clock** (done): one test per row of §4.1, and random events in any order checked against the rules after each. Still to do at the tournament level: a platform that is slow or down, an outside edit in the middle of a set.
3. **Whole tournaments headless.** Done in the crate on a made-up clock (`tests/run.rs`: 2 to 32 entrants, players who walk away for good at random moments, with forfeits and with staff forfeiting by hand: every one ends, and only players who walked away ever forfeit) and over HTTP (`e2e/tests/tournaments.rs`: one tournament from draft to placings with every permission and the list's three parts, and one real 3 s clock running out). Still to do, with the room, in `server/crates/e2e`: N accounts, the Fake adapter, scripted players that press Play and report games through mm as real clients do. Random runs check after every step that our state and the bracket agree.
4. **The start.gg adapter against recorded answers**, and on a schedule against a real hidden start.gg tournament with test accounts. That tournament is also how §14 gets answered.
5. **Several players at once:** a staging command that seeds a tournament at a chosen point (registration, round 2 with one set held, top 8, complete) with fake entrants; a staging-only switch on the tournament page to see it as any entrant or as staff; and a page that shows several entrants' views side by side. Real launchers on several screens through staging's profiles and the Mac.
6. **A rehearsal** with real people on staging, then a hidden tournament on prod, before the first public one.

### 12.1 The closed beta (built 2026-11-19, the lists in the launcher 2027-01-01)

Tournaments are tried on prod by people who were asked, and are not there for anyone else. Two switches and two lists in the database (migration 0042: `tournament_access`, one row, and `tournament_testers`; 0079: `tournament_organizers`), read by accounts on each request (`accounts::tournaments::access`), so a change needs no restart. **The server is what keeps people out**; what the launcher leaves out is only for looks.

The launcher's Admin window shows both as one list of everyone in the beta, folded up until it is clicked, with a search, a button that adds a player, a switch on each player for whether they are a TO, and an X that takes them off both (`GET /v1/admin/tournaments/beta`, `PUT` / `DELETE /v1/admin/tournaments/beta/<testers|organizers>/<uid>`, admin accounts only). Who is on the organizers' list creates tournaments and is in the beta without being on the first list. All of it is in `pp-admin tournament` too (`tournaments` works as well):

| Command | What |
|---|---|
| `pp-admin tournament status` | Both switches and both lists |
| `pp-admin tournament testers add <player>...` / `remove <player>...` / `list` | The testers (a connect code, email or uid; several at once) |
| `pp-admin tournament organizers add` / `remove` / `list` (or `tos`) | The organizers ("TO") |
| `pp-admin tournament who-sees testers` / `everyone` | Hidden from everyone but the two lists and admin accounts, or shown to all. No value: which it is |
| `pp-admin tournament who-creates admins` / `everyone` | Only admin accounts and the organizers create tournaments, or everyone who sees them. No value: which it is |

As on the first push (the migration's row): `who-sees testers`, nobody on either list, `who-creates admins`. Each change is in `audit_log` (`tournament.tester_add`, `tournament.tester_remove`, the same for organizers, `tournament.who_sees`, `tournament.who_creates`).

- **Hidden** (`who-sees testers`): every tournaments route (`/v1/tournaments...`, `/v1/admin/tournaments...`) sits behind `access::gate`. To an account outside the beta there are none: the list is `{visible: false, canCreate: false}` with nothing in it, and every other call is 404 `no_tournament`, the answer for a code that does not exist. A bad session is still 401. Taken off the list, a tester sees none, even a tournament they own or are entered in (their entry stays until staff take it off).
- **The website's page is public** (`/t/<code>`, and its link preview): reading one tournament without a session passes the gate. The list without a session is still empty.
- **Nobody puts an account into a tournament it cannot see**: entering, a partner, a substitute, staff and matching an entrant by hand are 403 `not_in_beta` ("This person is not in the closed tournament beta.") for one outside the beta. On a linked event, an entrant whose linked account is outside the beta is shown to staff as not in the beta, and is asked nothing.
- **In the launcher, outside the beta**: no Tournaments page and no parry.gg in Settings > Connections. A tournament's name on the Spectate page and in the match history can be read by anyone; a click on it, or on a `brawlonline://tournament/` link, says it is a private beta (`lib/tournaments/beta.ts`).
- **Put on a list or taken off it**, an open launcher is told at once (`access`, §16.1), from the Admin window and from `pp-admin` alike.
- **The launcher remembers the answer** for each account on the computer (`TOURNAMENTS_SHOWN` in its local storage), so a tester's Tournaments page is in the sidebar at once at the next start and after Settings, and stays while the server cannot be reached. The server's next answer overrides it.
- **Who creates** (`who-creates admins`): `POST /v1/tournaments` from anyone but an admin account or an organizer is 403 `admins_only`. Only creating is limited: a tournament can be handed to anyone in the beta, at any staff level or as owner, who then runs it in full; owning one does not let them create another. The list says `canCreate`, and the launcher leaves out its Create button without it.
- Not hidden: start.gg account linking (`/v1/link/startgg`, Settings > Connections), a tournament game's tag in the match history and on the Spectate page.
- Staging: `staging.py --stage tournaments server admin tournament ...` runs the same commands; the tournaments seeder sets both switches to everyone (its players create tournaments). e2e: both everyone, except `tournaments_for_testers_then_everyone` and `tests/tournament_beta.rs` (`StackOptions::tournaments_first_push`).

### 12.2 Testing start.gg end to end

Three layers, cheapest first:

1. **A start.gg stand-in, for mock tournaments with mock players** (built for e2e 2026-11-19, `e2e/tests/linked_brackets.rs`: a start.gg and a parry.gg that keep their bracket with this repository's engine and take every write; staging's `fake_platforms.py` on the UI branch): a fake GraphQL server answering the queries and mutations the adapter uses, its brackets loaded from recorded ones (`crates/tournament/tests/fixtures`) or made up with N entrants, each a fake start.gg user linked to a staging account. accounts points at it with `STARTGG_API_URL` and the OAuth URLs (as e2e's `startgg_url` already does for linking). e2e and staging's seeder use it, so a whole linked tournament with 40 players runs locally, any number of times, with no real accounts.
2. **One real test tournament, used again and again** (`tools/startgg/testbed.py`): `status`, `reset --go` (every reported set taken back, newest first, with start.gg's `resetDependentSets`), `play --go` (every set reported, the better seed 3-0). Writes only to tournaments in its `TEST_TOURNAMENTS` (`tournament/test-9197`). A reset bracket stays started: its sets read 1 "not ready" (not 6 "called" as right after the start) and the first round is playable again (tried 2026-11-19: 17 sets taken back). By hand on start.gg, as the API cannot: start a bracket, add attendees without accounts, add an event, change dates or publishing. For the before-the-start half (sign-up, seeds, `preview_` sets), a second event of the same tournament that is never started.
3. **Real accounts**, only for what needs a person on start.gg: the OAuth link, signing up from the launcher (§6.6), a set between two linked players, a TO's OAuth token writing results (§14). Two start.gg accounts are enough (one as TO and player, one more as the other player; the rest of the bracket name-only attendees, which unlinked entrants need tested anyway); a third keeps the TO out of the sets. start.gg's OAuth app only sends players back to prod's callback, so this layer is tried on prod in the testing phase (§12.1), with the test tournament linked to a tournament an admin made there.

### 12.3 Promoting tournaments held elsewhere (built 2026-12-30)

A tournament on start.gg, parry.gg or a site of its own can be promoted on the Tournaments page: a name, a link and a date, under Featured after our own featured ones. Nothing of it is read from its site, and nobody enters it here: its row opens its page in the browser. To feature one of our own tournaments, an admin account uses Featured on its Details instead.

| Command | What |
|---|---|
| `pp-admin tournament promo add "<name>" <link> <YYYY-MM-DD>` | Promote it. `--until <YYYY-MM-DD>`: its last day, when it is longer than one. The same link again changes its name and date |
| `pp-admin tournament promo list` | All of them with their numbers, the soonest first, the ones that are over too (`status` lists them as well) |
| `pp-admin tournament promo remove <number>...` | Stop promoting it |

- Table `tournament_promos` (migration 0071), `accounts::tournaments::promos`; `GET /v1/tournaments` answers them as `promoted`: `[{id, name, url, startsOn, endsOn}]`, read on each request, so no restart. Open launchers have a change within 30 s.
- The dates are days without a time zone. It goes off the page by itself once its last day is over everywhere (12 hours behind UTC).
- They are behind §12.1's switch like the rest of the page: while `who-sees testers`, only testers and admin accounts see them.
- In `audit_log`: `tournament.promo_add`, `tournament.promo_remove`.

## 13. Plan

| Phase | Work |
|---|---|
| 1 (done) | Bracket engine; a set's life and absence rules |
| 2 (done) | Tournament, entrants, check-in, seeds, staff and sets in accounts (tables, API §16), on the engine and `LiveSet`; headless tournaments |
| 3 (done, §10.1 and §10.2) | mm: the server makes a set's room (the tournament's players, ruleset and length) and accounts follows its answers, readies, signs of life, drops and results; its games are always streamed; a held room says so in the game; the sets' games are in the match history as theirs and never Ranked |
| 4 | Launcher: Tournaments page, a tournament, the bracket, the staff view (after the design pass) |
| 5 | start.gg: OAuth, the adapter, both link directions, unlinked entrants |
| 6 | Stream queue, announcements, the website's `/t/<code>` page and its launcher links |
| Later | parry.gg (its calls and its brackets read here are built: §20; the link itself comes with start.gg's); round robin, Swiss, pools; doubles |

Phases 2 to 4 are a complete built-in tournament. start.gg is phase 5 and changes none of them.

## 14. Not verified

Read from documentation only, 2026-11-18; a hidden test tournament answers each.

- start.gg, reading: verified 2026-11-19 (§7.1), with a personal token. Not seen: an event with pools or several phases, a bracket whose reset was played, a set reported as won and lost without its games.
- start.gg, writing: verified 2026-11-19 with a personal token on a test tournament (§7.2, §6.6). Not tried: whether an entrant's own token may report their own set; whether the request limit is per token or per app; whether an OAuth token can do everything a personal token can; where player score reporting and the stage-strike step are turned off for an event.
- A set's room has only been played by headless clients (`mmclient`, the e2e test): the game itself has not been in one. It treats the room as any room (it reads `kind` for `twos`, and for `tournament` only to always offer the stream) and should show mm's refusals as it shows others; not looked at. The always-streamed change compiles and its parser test passes (a scratch link against another build tree's libraries); no Dolphin was built or run with it.
- An Other Games set's room (§19.5) has only been opened and joined by headless clients; the game's one change (`tournament` in a host's arming JSON) compiles and was not run.
- parry.gg: reading is verified on real brackets with no key (§20.1, §20.4). Nothing was ever written to it: there is no key yet (§20.7 lists what a key and a test tournament answer). Its API changed as recently as 2026-10-22.

## 15. Open questions

Answered 2026-11-18: everything in §0.1.

1. **An OAuth token to try the same calls with.** Everything in §7.1, §7.2 and §6.6 was done with a personal token. What players and TOs will have is an OAuth token; the first real link (on prod, or on staging with a staging return address added to the app) says whether it may do the same.
2. **The website's page** (`/t/<code>`): after the UI pass (answered).
3. **The words** for a player's states (§3.2) and the game's notices (answered by the design pass).

Left on the server and in the game: a tournament's link to a start.gg event (reading it over HTTP and following it: next; writing: waits for 1); the website's page (2); telling a player in the game that their set is called (the launcher tells them today).

## 16. The server's tournaments (built)

`server/crates/accounts/src/tournaments.rs`, migration `0039_tournaments.sql` (six new tables: `tournaments`, `tournament_staff`, `tournament_events`, `tournament_entries`, `tournament_entry_members`, `tournament_partner_requests`; nothing existing changes).

**A tournament has one or more events** (decision 40, at most 8); an event is one bracket of single players or of teams of two. The tournament holds the name, description, start time, listing, staff, and whether it is a draft, open or cancelled. An event holds its name ("Singles" or "Doubles" unless one is given), its settings (§8, with `players` 1 or 2), its state (registration, check-in, running, complete), its entries and its run. A tournament's `phase`, for lists, is where the furthest of its events is. A started event's bracket and called sets are one document in its row (the crate's `Run`), changed under the row's lock; the clocks are looked at whenever the tournament is read or changed, and every 5 s.

**An entry** is one side of the bracket: a player, or a team. **Doubles** (decisions 41, 48): a player is entered as one person, an entry of one. Entering with a partner named (a connect code, a profile address or a uid) asks that player (`tournament_partner_requests`; an event on their launcher's social stream); several players can ask the same one, and a player can ask several. The two are a team when the one asked enters naming the asker back: one entry of two, and everything else either of them asked or was asked is over. A request is taken back or turned down with `decline`. Staff pair any two players who are not in a team, entered or not. A player whose partner leaves stays entered, alone. At the start an entry that is not a whole team is dropped. Each member checks in for themselves (decision 45); either teammate answers a call, reports a game and objects for the team. **Substitutes** (decision 42): the tournament's admins put a player in another's place in an entry at any time, the middle of the event included.

| Call | Who | What |
|---|---|---|
| `GET /v1/tournaments` | anyone | `{visible, canCreate, mine, featured, others}` (§9), each tournament with its `phase` and its events (name, players, state, entries, cap); `visible` false (and nothing listed) while tournaments are hidden from the caller, `canCreate` whether the caller may create one (§12.1) |
| `GET /v1/tournaments/<code>` | anyone; a draft only its staff | Details, staff, `you.role`, and `events`: each with its settings, state, `entries` (id, seed, `whole`, checked in, place, out, members with whether each checked in), `you` (the caller's entry, whether they checked in, the set they are called to, `next`: the set they play next with the sets it waits for, `askedBy` and `asking`: who asks them to be their partner and whom they ask, which nobody else sees) and, once started, `bracket.sets`. Without a session: limited per client IP, and the view is made at most once in 5 s per tournament and shared (only a read that makes it counts against the tighter limit), with an `ETag` that `If-None-Match` answers `304` (`server/README.md`, "Rate limits") |
| `POST /v1/tournaments` | any account with a connect code; only admin accounts and the organizers while `pp-admin tournament who-creates admins` (403 `admins_only`, §12.1) | A draft, the caller its owner, with the events given (one of singles when none are) |
| `PUT /v1/tournaments/<code>` | its admins | Name, description, start time, listed |
| `DELETE /v1/tournaments/<code>` | its owner alone | Not while it is open, somebody has entered and an event is not over: cancel it first |
| `POST .../state {to}` | its admins | `open` (publish), `cancelled` |
| `POST .../events`, `PUT` / `DELETE .../events/<n>` | its admins | Add an event; its name and settings (once started: its name and clocks only; singles or doubles is fixed once it has entries); delete one that has not started, while another is left |
| `POST .../events/<n>/state {to}` | its admins | `check-in`, `registration` (closes check-in again; whoever checked in still is when it opens again), `running` (the start: drops who did not check in and teams that are not whole, seeds, calls the first sets) |
| `POST .../events/<n>/players/<uid> {do}` | the player for themselves; admins for anyone | `enter {partner?}`, `decline {partner}`, `leave`, `check-in`; admins: `substitute {for}`; mods: `disqualify`, `reinstate` (the sets already forfeited stay until staff reset them) |
| `PUT .../events/<n>/seeds {order}` | its admins | Before the start, by one player of each entry |
| `PUT` / `DELETE .../staff/<uid>` | its owner and admins; an admin account | `admin`, `mod`. `owner` hands the tournament over, the owner's alone (decision 35). An admin account does that for any tournament and takes an owner off (decision 25) |
| `POST .../events/<n>/sets/<id> {do}` | a player of the set: `answer`, `game {winner}`, `object` (§4.2); mods: `report {winner, score, games?, withLater}` (a set being played, or one that has a result; `games` the same game by game, W / L in order, which the set keeps: §4.3), `score {score, games?, withLater?}` (the games so far, as a count or game by game; on a set that has its result: opens it again at that score, §4.3), `forfeit {loser}`, `forfeit-both`, `dismiss`, `reset {withLater}`, `hold`, `release`, `call`, `stop-clock`, `start-clock` | |
| `PUT /v1/admin/tournaments/<code>/featured` | an admin account | Decision 11 |

A player's own `you.set` has the code of their set's room (`room`) once mm has made it (§10.1); nobody else's view has it. An Other Games set's room (§19.5) is there once one of its players opened it, and for the tournament's staff in the set's `live.room`; its `live.otherCard` says its card is not the event's.

A set in the view: where each side comes from, its `entries`, status, length, result, its `games` in order while that is known (`{winner, stage?, characters?, by}`, §4.3), `held`, `endedAt`, `objection` (who objected, when, and `later`: the sets a correction would take with it) and, while it is called, `live`: the games so far, who is waited for with their deadline, what its players reported (`claims`), whether they disagree (`disputed`) when a report counts by itself (`confirmBy`), and when its players were last asked to play (`calledAt`: called, called again, or let go from a hold or a dispute before a game started; it only grows, and each time is told). A tournament's view says `staffless` when nobody on its staff can act (banned, or gone).

**Two TOs on one set** (migration 0074, `tournaments/staff_acts.rs`): for the staff a set in the view has `seen`, a mark of what it is now, and `act`: who of them did what to it last, when, and `own` when they play in it (`tournament_set_acts`, a row for every act). An act sent with `?seen=<mark>` is refused with 409 `changed` when the set is no longer that, naming who changed it. A launcher that sends no mark is not checked.

**Bans** (decision 19): every 5 s the banned accounts are taken off the entries of events that have not started (a partner stays entered, alone) with what they asked and were asked, and their entry is disqualified from events being played, whoever banned them. A ban that ends does not put them back. A TO who substitutes another player for the banned one can put the entry back.

**Told on the social stream** (`{"type": "tournament", "code", "event", "change", ...}`): `called` (the players of a set, with `set`; also when it is held or let go, or its clocks are stopped or started, for their launchers to read it again), `partner` (a player asked by `from`), `teamed` (a player whose partner `from` accepted), `partner-left` (a player whose partner `from` left them), `staff` (someone newly on the staff, or at another level), and for the tournament's staff `disputed` and `objected` (with `set`).

### 16.1 Nothing is asked again and again (2027-01-01)

A launcher reads a tournament when its page opens, and again when the server says it changed; the list the same way. Nothing about tournaments is asked while no tournaments page is open, except the list once when the launcher connects (is there a Tournaments page, and is the player called to a set).

- **What is open** is said with `POST /v1/tournaments/watch {code?, list?}` and holds for as long as the launcher's social stream does. `accounts/src/tournaments/changes.rs` keeps it, marks whatever a request, a clock, mm or a platform changed, and tells those who have it open, one tournament at most once in 3 s (the first change at once).
- On the social stream, beside the notices above: `changed` (read this tournament again), `list` (`code` empty: read the list again), `access` (`code` empty: whether tournaments are there for this account, or whether it may create them, changed) and `needs` (to a tournament's staff: which sets need a TO changed). A tournament's chat lines go to those who have its page open as they are written.
- A player's own sets reach them whatever page is open.
- A launcher whose stream is down reads its open page every 30 s until the stream is back, and everything once when it is.

**Told whenever their launcher is next open** (2026-12-30): a notice reaches only who is connected, so what a player has to know can always be read from where they stand.

- In the list, each event of a tournament of theirs has `you`: `entered`, `checkedIn`, `out` (disqualified), `place`, `askedBy` (who asks them to team), and `note`: the last thing somebody else or the start did to them there (`{what, from, fromName, at}`; an event's own `you.note` is the same). `what` is `entered`, `removed`, `reinstated`, `teamed`, `partner-left`, or why the start took them out: `missed-check-in`, `partner-missed-check-in` (`from` did not), `no-partner`. Table `tournament_notes` (migration 0072), one a player and event; entering again or leaving by themselves clears it.
- Each tournament of theirs has their `role`, and `newStaff` for a week after they were put on the staff by someone else.
- `you` is null once the event has been over for 7 days, and a tournament a player was taken out of is in `mine` for 7 days (`NEWS_DAYS`).
- A disqualified player's `you.next` is null: nothing is next.

The code is six letters, as a ruleset's. Reads without a session are limited per IP (120 a minute, 2,000 an hour).

Differences from the proposal above, for now: check-in is opened by staff, not by the clock; an event has one ruleset, and its set lengths are its own settings (decision 58), each best of 3, 5 or 7 (what a room's set can be in the game; a best of 1 or 9 would have no room to be played in); names are screened once when they are set and not checked again later as a room's name is; doubles are seeded by the average of the two players' Ranked ratings.

## 17. Chat (built)

Decisions 18, 23, 24, 31, 33, 46 and 52. `server/crates/accounts/src/tournaments/chat.rs`, tables `tournament_messages` and `tournament_chat_reads`.

| Room | Who | Notes |
|---|---|---|
| The tournament's | **Anyone reads it; entrants, its staff and admin accounts post** | Staff pin lines to its top (five at most): that is the announcement of §10. The player's own state (§3.2) stays above it. Its history is the server's, so someone who arrives late reads it. Not on the web page |
| A player's thread with the staff | One player and every member of the tournament's staff, as one group chat; **admin accounts read every tournament's** | The player's side is one thread; staff see a list of the players who wrote, the latest first. This is where a quit game, a lag complaint or "we cannot connect" goes; a line can name the set it is about. It looks like a DM with a coloured @ icon; hovering the icon says "Staff chat". Anyone with an account can write to a tournament's staff (someone asking before they enter). With no TO left on a tournament, the admin accounts are who reads it |
| A set's | The players of its two sides (all four of a doubles set) and the tournament's staff | From when both sides are known. Opened from the set's panel. It is the set's: if a TO's reset puts somebody else in it, they read what was written there before. A TO who only looks in gets no counts from it; one who wrote in it does |
| The partners' | The two players of a team | Their ordinary DM (decision 52): nothing of the tournament's |

All of the tournament's are relayed and stored by accounts, without a padlock (the game's chat is end-to-end encrypted between at most four players and stores nothing, `docs/design/chat.md`; a room of up to 1024 with readers who are not in it, and a thread several staff read with a stored history, are past what that does; the spectators' chat is relayed the same way, `docs/design/spectating.md` §6.4). **Kept for a year**, then deleted (hourly).

| Call | Who | What |
|---|---|---|
| `GET /v1/tournaments/<code>/chat?before=<id>` | anyone | A page of the room (50 lines, oldest first) and its pinned lines |
| `POST /v1/tournaments/<code>/chat {text}` | entrants, staff, admin accounts | A line: 100 code points, cleaned as every chat line is |
| `PUT .../chat/<id> {pinned}` | its staff | Pin a line of the room, or take it down |
| `DELETE .../chat/<id>` | the author; its staff | A line goes |
| `GET .../threads` | its staff, admin accounts | The players with a thread, each with its last line |
| `GET` / `POST .../threads/<uid> {text, event?, set?}` | that player; its staff | The thread, and a line in it: 300 code points |
| `GET` / `POST .../events/<n>/sets/<id>/chat {text}` | the set's players; its staff | The set's chat, and a line in it: 300 code points |
| `PUT .../read {chat, last}` | anyone logged in who reads that chat | They have read it up to that line. `chat`: `room`, `@<uid>` (a thread), `<event>/<set>` |
| `GET /v1/tournaments/chats/unread?code=<code>` | anyone logged in | What waits for them, by tournament (below). `code`: that one too, for an admin account on its page |

Every page of lines says how far the caller has read (`read`). A line goes through the name filter first, as the global chat's do (422 `filtered`; one the filter answers too late for is taken down again); admin accounts' lines do not.

**What waits for somebody** (`tournament_chat_reads` keeps what each account has read, so it is the same on every computer):
- **A player:** lines they have not read in their thread with the staff and in the chats of the sets they play in.
- **The staff:** a player's lines in a thread that nobody of the staff has answered yet, from when they were on the staff; lines in the chats of sets they wrote in; and each set that is disputed, objected to, or has an absent player where the staff decide about absences.
- **Never the tournament's room:** it is counted on its own page alone.

A line is told on the social streams of who is concerned and connected (`"change": "chat"`, with `chat`, `thread` and `message`; `removed`, a line's id, when one is taken down): the room's to the tournament's entrants and staff, a thread's to its player and the staff, a set's to its players and the staff. Everyone else reads the room when they look at it. A muted account's lines are kept for the author alone. 5 lines in 10 s and 30 a minute per account.

**No one chat with start.gg or parry.gg** (looked at again 2026-12-30, reading only). start.gg's API has 20 queries, 22 mutations and no subscriptions, and none reads or writes a set's chat: the one message in its 153 types is the note on a shop order. parry.gg's published calls (its protos of 2026-10-22, 39 files) have no chat either; the nearest are reading one's notifications and the emoji reactions to a match. A linked tournament's sets have our chat alone. start.gg's own site talks to an API that is not published, which we do not use.

Not built: the game's side (the chats are meant to show in the game's chat window too); reporting a line (the existing reports are for signed, encrypted chat); telling the admin accounts of a thread on a tournament without staff as it is written (they see it when they look).

## 18. Events and 2v2

Decisions 37, 38 and 40 to 43. Built on the server (§16): events, entries of one or two players, the partner flow, substitutes, check-in per event. What follows is what is left, and the rules behind it.

**How start.gg does doubles**, as far as its own posts say (its help pages for this were not found): on an event with teams the registration offers to create a team, join one, or do it later; the team's creator invites players, who accept from their own dashboard; a team that is short is flagged to its members; the organiser's panel approves requests, removes players and can put anyone on a team. Ours is the same idea with two players (decision 48): everyone is entered as one person, asks whom they like, and is a team with whoever asks them back; the TO pairs the rest.

**Unpaired players** (decision 53). A doubles event's view has every entry with `whole`: the ones that are not are the players without a partner, by name and uid, for anyone. That is the list a TO pairs from (`enter` with `partner`, as staff), a player asks from (`enter` with `partner`), and anyone DMs from. The screen is the launcher's to build.

**Players in two events** (decision 50). A singles and a doubles event usually do not overlap, and nothing is built for when they do: a player called in two events at once has two clocks running and is absent in one of them. That is the TO's to avoid. Their own state (§3.2) shows both.

**Still to build for 2v2:**

| Topic | Rule |
|---|---|
| A set | A room in Teams mode with four slots; 2v2 sets exist in rooms today (`docs/design/room-rules.md` D): either teammate strikes, bans and picks |
| Being there | A team owes what a player owes, and has given it when both teammates have: both in the room, both locked in. A team with one member missing is absent. Until the room exists, either teammate's press of Play answers for the team |
| The team's name | The two names, as start.gg shows them |
| Linking | One start.gg tournament is one of ours; each of its events one of our events |

## 19. Events of Other Games (built on the servers and in the game, 2026-11-19; the launcher's side is the UI work's)

An event of an Other Games mod (REX, Cobalt, Minus, another game) differs in four ways. Its results are reported by hand, never scored automatically. It has no ruleset of ours. Its rooms are Other Games' whole-machine rooms with the event's mod. And a set waiting for the stream is not held in the game: the launcher only shows it. Watching such a set means being in its room, so a private room of this kind has three slots: the two players, and a TO or mod.

What an Other Games room is (`docs/design/brawl-mods.md`): one machine rolled back whole, hosted by a player (the room is their running game; a joiner gets the machine from them), up to four members who are all players, the launcher holding the room. mm knows who is in it and nothing of what is played. A joiner must have the room's disc; the room's SD card is its host's, and a joiner downloads what differs before joining, after being asked.

### 19.1 What stays, what changes

| | A P+ event (built) | An Other Games event |
|---|---|---|
| Bracket, entries, check-in, staff, chat, start.gg link, absence for the call | | The same |
| What it plays | A ruleset, or P+'s default | **A build**: the mod, by what Other Games already names a game with (its disc, its launcher `.dol`, its SD card's root). No ruleset; the rules are the description's |
| A set's length | 3, 5 or 7 | Any odd number: nothing in the game counts it |
| The room | mm makes it, empty, before anyone comes | **mm reserves it; the first of the set's players to press Play hosts it** (their launcher starts the mod and opens the room under the reserved set), the other joins. Private, three slots open (four for doubles) |
| Who gets in | The set's players | The set's players, and **the tournament's staff** |
| Following the set | mm's room says who is in, who is ready, each game's result | Only who is in the room. "Answered" is being in it; there is no "ready" and no game count |
| Results | The room counts; a quit game is reported | **Reported by a player**: the score one of them enters is the result at once, as on start.gg (decision 73); the other can object for the event's time (§4.2), which tells staff. Staff enter any result, as always |
| Held for the stream | Nothing starts in the room | **Shown in the launcher only** (decision 73): the two may be in the room and play what they like meanwhile; nothing they play counts by itself anyway |
| Watching | Spectate, always streamed | **A TO joins the room** (as Rex Saturdays and Cobalt's tournaments do today) |
| Match history | Each game, with the tournament | Nothing: Other Games rooms record no games |

### 19.2 Naming the mod

- **The TO picks one of their own Other Games games** when making the event. The launcher already has its three hashes, and already uploads a card's listing (what files, what chunks) when it hosts: the event keeps the build and the card's root, and the description carries the download link.
- **Store the fingerprint, not the files.** Prod has 18 GB free of 99, and one REX card is about 5.5 GB; the listings it already keeps are about 2 MB each (621 of them, 1.3 GB). And hosting a mod's files is redistributing them. The card itself goes from player to player as it does today, only what differs, checked chunk by chunk against the root.
- **Before the event, each entrant's launcher can say where they stand**: has the disc and the launcher file or not (an entrant without them cannot play at all, and nothing can send a disc), and how far their card is from the event's ("12 MB different"), with the existing compare. Entering could require the disc.
- **In a set's room the host's card is the room's**, as in every Other Games room (decision 73: cards often differ slightly). The disc and the launcher file have to be the event's; a card that differs from the event's is shown, to the players and to staff, and keeps nobody out.
- **The event declares its codes** (decision 73): the Gecko and Action Replay codes its rooms run, for a tournament of vanilla Brawl with every character unlocked. A set's host runs exactly those, whatever their own are.

### 19.3 What breaks, or is different, that is easy to miss

1. **The host's card is the game.** A joiner plays the host's card, so a host with changed character files plays a changed game and the joiner cannot see it. Today's rooms are between friends; a bracket pairs strangers. The event's card root is what makes it checkable (§19.2), and the question the joiner is asked today ("Only download from a friend you trust, never a stranger") has to become "this is the tournament's card" when the roots match.
2. **The host's codes run for everyone** (Gecko and Action Replay codes, `room-codes.md`). mm only knows their names. An event's rooms run the event's own list (decision 73), none when it declares none.
3. **The host's save is everyone's save**: unlocks, and for REX the name tags and custom controls kept in its save. The joiner has none of their own tags or controls in a set they do not host.
4. **A TO in the room is a third player.** Their controller is plugged into port 3: it can pause, move the menus, even enter the match. Their connection and PC count like a player's (the set's input delay follows the worst link, and everyone waits on the slowest). Joining in the middle of a game stops it for everyone while the machine is sent. Watching without being a player is GitHub issue 31 (designed, not built): it is the real fix, and it would give these events a watch button for everyone.
5. **Doubles has no room for a TO**: four players fill the four slots. Accepted for now (decision 73: they stream it some other way); to be looked at again with watching (issue 31).
6. **Nothing can be timed after the call.** The room has no lock-in and mm sees no games, so "in the room and gone", and "gone after game 1", are for the opponent to tell staff. The clocks cover coming to the room only.
7. **A hold stops nothing in the game.** It is shown, and the two may play meanwhile (decision 73).
8. **A wrong report stands until someone says so.** One player's report is the result at once (decision 73); the other objects, or staff correct it.
9. **Who hosts matters a little**: the joiner waits for the card's difference and the machine. The first to arrive hosting is simplest; the one whose card is the event's would be better when only one has it.
10. **If both leave, the game is gone** (it lives in their two machines), and the next one in hosts a fresh boot. The score is the tournament's, so only the game in progress is lost.
11. **A desync is repaired with the host's machine**: the host's version of the game goes on.
12. **Other Games rooms have no ping limit, no pause rules, no stock rules**: nothing in the game is ours.
13. **A different disc revision is fine** (Rev 1 with Rev 2), a different launcher file is another game.

### 19.4 What it takes

- **Server, the bracket's side** (built): an event's settings have `game` when it plays an Other Game (`{build: {hash, name, disc, discLabel, sd}, codes: [{name, kind: "gecko" | "ar", lines}]}`, no ruleset); a set of such an event is followed by presence only; a player reports the set's score (`result {score}`); any odd length up to 9.
- **mm** (built, §19.5): the sets that may have a room, from accounts; one of the set's players opens it; only the set's players and the tournament's staff join.
- **Dolphin** (built, §19.5): hosting a room for a set.
- **Launcher** (for the UI work): picking the mod for an event; an entrant's "you have it / your card differs"; Play that hosts or joins by itself; reporting a score; a TO's button into a set's room; the hold shown.
- **Not needed**: any change to the games, a ruleset, mod files on the server.

All four choices this section left open are decision 73.

### 19.5 The set's room (built)

**The key.** A set's room is named by `<tournament's code>/<event's number>/<set's id>` (`ABCDEF/1/12`), the key accounts and mm already use for a P+ set's room. The launcher makes it from the view it has.

**accounts to mm.** Beside the P+ sets' list, once a second: `PUT /tournament-mod-rooms` on mm's status listener, the whole list of called sets of Other Games events, each `{key, players, staff, build, codes}` (the accounts of both sides, the tournament's staff, the event's build, its codes' names). mm's status answers with `tournamentModRooms`: for each such room that is open, `{key, code, here, build}`. As with P+ sets nothing is told as it happens, so a missed second or either service starting again loses nothing; a room that was open when mm stopped is the set's room again once its host is back (Other Games rooms come back with their members).

**Opening it.** `mods-create` takes `tournament: "<key>"`. mm then:

| | |
|---|---|
| The set is not in the list, or the account is not one of its players | "Room not found." (a TO does not open a set's room; they come into it) |
| The set's room is open | "This set's room is open. Join it." (the launcher joins instead: both players can press Play at once) |
| Another disc than the event's, or a card where the event has none (and the other way round) | What a joiner of any Other Games room is told ("Your disc image is not the room's ...") |
| Other codes than the event's, by name | "Use the tournament's codes." |
| Otherwise | The room: private whatever was asked, its players' slots and one more open (singles: three; doubles: all four, so no TO) |

The host's SD card is the room's, whatever the event's is (decision 73). Dolphin: the arming JSON (`--mods-room`, `PPR_MODS_ROOM`) of a host takes `"tournament": "<key>"` and sends it with `mods-create`, again on a new connection.

**Coming in.** `mods-join` with the room's code, as any room: mm lets in the set's players and the tournament's staff and tells anyone else "Room not found.". The code is in the players' view (`you.set.room`) and, for these rooms, in the staff's (`live.room` of the set).

**While it is the set's.** Its host cannot open or close slots, remove anyone, make it public or move players ("Disabled in a set."). A member who stops being one of the set's players or the staff (a substitute took their place, a mod was taken off the staff) is removed at the next list.

**Following it.** A side is there when all its members are in the room; "answered" is that, and there is no lock-in. With both sides there the set reads as being played, with nothing owed. A side that is not in the room owes coming, on the set's clocks (§4), as a P+ side that left its room does: a player whose game closed has the time a P+ player has to come back. A hold changes nothing in mm (decision 73).

**The card.** A set whose room's card is not the event's says `otherCard` in its `live`, to everyone. It keeps nobody out.

**Ending it.** A result (a player's report, staff's, a forfeit) takes the set off the list; the room is an ordinary private Other Games room from then on, its host's again, open to anyone with its code; when its players meet again in the event while both are in it, it is that set's room. Staff opening the set again makes it the set's again while one of the set's players is still in it: private, its slots as when it was opened, and whoever else came in meanwhile is removed (as from a P+ set's room, §10.1). When none of them is in it any more the room stays an ordinary one and the next of them to press Play opens a new one.

**New words, for review**: "This set's room is open. Join it." and "Use the tournament's codes." (`mm/src/mod_rooms.rs`). A launcher only shows the second when it hosted with the wrong codes, which is its own mistake.

**Tests.** mm: `a_tournament_sets_room_is_opened_by_one_of_its_players_for_them_and_the_staff`. End to end (accounts and mm, headless clients): `an_other_games_set_in_its_room` in `server/crates/e2e/tests/tournaments.rs` (an outsider and a wrong code list refused; the host's own card; the room in the players' and the staff's view and nobody else's; the second player's create told to join; a TO in as the third; a player gone owes coming back on a clock; a player's 2-1 ends the set and the event; then anyone joins with the code; the TO's reset makes the room the set's again and takes the outsider out). Not done: two games in one (the game's side compiles; no Dolphin was built or run with it), and the launcher.

## 20. parry.gg (its calls and its brackets read here: built, 2026-11-19; nothing was ever written to it)

What parry.gg's API can do for a tournament here, how its accounts and keys work, what a player and a TO go through, and where it does not fit the design above.

Sources: parry.gg's protos (github.com/parry-gg/protos, last changed 2026-10-22), its developer pages (developer.parry.gg), its game list (github.com/parry-gg/game-metadata), and its API itself, read without a key on 2026-11-19: all 2,097 public tournaments' headers and 17 brackets whole. The code is `server/crates/accounts/src/tournaments/parry.rs`.

### 20.1 The API

- **gRPC, with a JSON form.** `api.parry.gg:443` is gRPC; `https://grpcweb.parry.gg/parrygg.services.<Service>/<Method>` takes the same request as a JSON POST (field names in lowerCamelCase, enums by name) and answers JSON with default values left out (slot 0 has no `slot`, a score of 0 no `score`). The JSON form is what `parry.rs` speaks: no protobuf build step, and the same `reqwest` as start.gg's.
- **Errors** are an HTTP status with `{"code": <gRPC status>, "message"}`: 404 / 5 for an id it does not have, 403 / 7 for a call the caller may not make, 400 / 3 for a bad id. Unknown fields in a request are ignored.
- **Reading needs no key.** Every public tournament answers to anyone: the tournament and its events, an event's phases and brackets, a bracket whole (every match and seed), entrants, admins and what each may do, streams and their queues, placements, the game list. A key parry.gg does not know is ignored on these calls. Not seen: a link-only or hidden tournament, or a bracket whose visibility is hidden (admins only); those must need a key.
- **Writing needs a key** (§20.2).
- **No webhooks and no streaming in the JSON form.** `GetBracketTimestamp` says when a bracket last changed, so following one is that call every few seconds and `GetBracket` when it moved.
- **No request limit is documented**, and no answer carried a limit header. About 60 calls, a second apart, were all answered.
- **It changes.** The protos gained match calls and check-ins, the stream queue, pagination and identity actions on 2026-10-13, and round labels on 2026-10-22. `parry.rs` reads a state or a type it does not know as unspecified, never as an error.

What its 15 services have, and what a linked tournament uses:

| Service | Calls | Used for |
|---|---|---|
| Tournament | `GetTournament`, `GetTournaments` (by owner, by admin, by name), `GetTournamentAttendees`, `GetTournamentAdmins`, `UpdateTournament` | Finding the tournament, checking who administers it |
| Event | `GetEvent`, `GetEvents`, `GetEventEntrants`, `GetEventPlacements`, `GetEntrantResult`, `ResetEvent` | The event, its one bracket, its entrants |
| Bracket | `GetBracket`, `GetBracketTimestamp`, `GetBracketPlacements`, `StartBracket`, `ResetBracket` | The bracket, following it, starting it |
| Match | `GetMatch`, `GetMatches`, `CallMatch`, `SetMatchCheckIn`, `StartMatch`, `SetMatchResult`, `FinalizeMatch`, `ResetMatch` | A set's life |
| MatchGame | `CreateMatchGame`, `UpdateMatchGame`, `DeleteMatchGame`, `BatchReportMatchGames` | A set's games: winner, characters, stage |
| Stream | `CreateStream`, `UpdateStream`, `DeleteStream`, `GetTournamentStreams`, `GetStreamQueue`, `AddMatchToStreamQueue`, `RemoveMatchFromStreamQueue`, `ReorderStreamQueueEntry` | The stream hold |
| Entrant | `GetEventEntrant`, `CreateEventEntrant`, `UpdateEventEntrant` (the name), `DeleteEventEntrant`, `RemoveFromEventEntrant`, `DisbandEventEntrant`, `CreateTeam`, `UpdateTeam` | Withdrawing; teams |
| User | `GetUser`, `GetUsers` (by gamer tag, by event), `UpdateUser`, `GetUserPlacements`, `GetIdentityActions` | Whose account is whose (§20.3) |
| Game | `GetGames`, `GetGame` | Characters and stages by name |
| Phase, Hierarchy, ProgressionGroupSettings, Notification, PageContent, Reaction | reads | Not used |

**Not in the public API at all:** making a tournament or an event; registering a user for a tournament or an event (the models for it are there, no call); setting seeds (a `SeedMutation` message, no call); a set's length (no best-of anywhere, on a match, a round or an event); "who am I" for a key.

### 20.2 Keys, OAuth, and a Brawl Online account on parry.gg

- **There is no OAuth.** parry.gg's own login is its own (a Keycloak behind it); nothing lets another application send a user there to grant it access, and its developer pages name no scopes. Its "linked accounts" are the other way round: a parry.gg user links their start.gg or Discord account to parry.gg.
- **A key is a person's.** A logged-in user makes one on their profile page (Developer settings, API Keys, shown once) and it is sent as `X-API-KEY`. It acts as that user everywhere they may act: their profile, every tournament they administer. No scope, no expiry is documented.
- **What a call needs** is a level in the tournament: admin, manager or reporter (`GetTournamentAdmins` lists them). Starting a match without a key is refused with "User lacks required permission is_reporter on tournament"; `SetMatchCheckIn` "may be sent by a user competing in that slot, or by a tournament reporter". Which level `StartBracket`, the stream queue and the entrant calls want is not known.

Whose key (the table of §6.4, for parry.gg):

| Way | For | Against |
|---|---|---|
| **One Brawl Online account on parry.gg, which a TO adds to their tournament as a reporter** | One key, in accounts' environment only. The TO gives exactly what a set needs, in one tournament, and takes it back by removing the account; parry.gg shows it in the admin list, to them and to us (so the server knows without asking). Results read as reported by "Brawl Online" | Every linked tournament shares one key and whatever request limit there is. Whoever has the key can report in every linked tournament (and no more than report) |
| The TO pastes their own key | Nothing to add on parry.gg | It is their whole parry.gg account, with no way to narrow it, kept on our server. A key cannot say whose it is, so the server cannot even check it is the TO's |

**Recommended: the Brawl Online account.** One parry.gg account is made for it ("Brawl Online"), with a key, and the key goes into accounts' environment as `PARRY_API_KEY` (as `STARTGG_CLIENT_SECRET` did). Nothing reads that variable yet: it comes with the link (§20.6). This is the only "bot" there is: an account on parry.gg. The Discord bot has no part in it.

### 20.3 Who is who

There is no "log in with parry.gg", so an account here cannot prove a parry.gg account the way it proves a start.gg one (§6.5). What there is instead:

- **parry.gg tells anyone which start.gg and Discord accounts each of its users linked** (the platform's own id of the user, so the match is exact). A player who linked start.gg in the launcher (built) and the same start.gg account on parry.gg is matched with nothing more to do. In the brackets read: 45 of 69 users had start.gg linked and 18 Discord; 64 and 15 of 74 (a doubles bracket); 9 and 9 of 14 (Project+); 5 and 4 of 19 (Project+); none of 20 (Project+).
- **`GetIdentityActions`** lists every account linked, unlinked or merged since a time (2,566 in all since 2025-12-31: 1,208 start.gg links, 1,169 Discord links, 131 merges, 58 unlinks), to anyone. A table of whose account is whose is kept up with one call a minute, and a link taken away on parry.gg is seen.
- **A user a TO added by name** (`isAnonymous`) is nobody's account: 127 of 128 in one 2024 bracket, 9 of 74 in a recent one. A TO says which Brawl Online account each is, as for a start.gg entrant with no account (§6.3).

**No Discord link** (2026-11-19). The idea was linking Discord to a Brawl Online account as a second way to match, going by how many Discord links parry.gg has in all. Counted per user in the 17 brackets read (588 users), it would match almost nobody the start.gg link does not: 182 linked start.gg on parry.gg (63 of them Discord too), **19 linked Discord alone (3%)**, 215 linked nothing and 172 were added by name. In the eight Project+ brackets among them (91 users): 21 linked start.gg, 8 Discord alone (5 of those at one weekly), 62 nothing. So the players a link cannot match are the ones with nothing linked on parry.gg, and Discord does not reach them.

For those, in order: a TO matches them by hand (§6.3); the player links start.gg on parry.gg (their profile page there), which matches them at the next read; and, if a real tournament leaves too many to the TO, a code the player pastes into their parry.gg bio for the server to read back (`GetUser` is public, so it would work with no link at all).

### 20.4 A parry.gg bracket here (built)

`parry::platform_sets` turns a bracket into what `tournament::mirror` takes (§7.1). How parry.gg's differs from start.gg's:

- **Only the matches that are played are listed.** A bracket of 11 has 21 matches, none a bye; a seed that waits a round simply starts in a later match. (start.gg lists 190 sets for 48 entrants, 94 of them played.)
- **A slot says where its player comes from by the match before it**: `prevMatchId1` feeds slot 0 and `prevMatchId2` slot 1 (over 1,100 slots of 17 brackets checked: the player always came from that match), its winner when that match's `winnersMatchId` is this one and its loser when its `losersMatchId` is. A slot with no match before it holds its seed from the start.
- **The second grand final is always listed**, fed twice by the first, and stays pending with empty slots when it is not needed, in a bracket that is completed. (start.gg takes it out.)
- **Ids are UUIDs**, and the engine's entrants are numbers: an entrant here is its seed's number, which is one entrant for the whole bracket.
- **A finished match's winner** is the slot with `placement` 0 (the loser's is 1). The score agrees wherever one side has more; in 36 of 829 finished matches the score was level (1-1, 2-2) and the placement alone said who won. A set not played out has `SLOT_STATE_DQ` on the loser's slot (its score 0 or -1), and both slots can be disqualified, one of them still placed first.
- **A match's `winnersPlacement` and `losersPlacement`** are the place its winner and loser finish at when it is their last, counted as ours are (5, 5, 7, 7, 9).
- **States**: a match is pending, ready (both players, can be called), called, in progress or completed; an event, a phase and a bracket are pending, ready, in progress or completed.
- **A linked event here is one phase with one bracket**, single or double elimination, as for start.gg (`Event::bracket`). Of 3,814 public events 3,621 have one phase; of 4,074 phases 3,275 are double elimination, 181 single, 618 round robin.

Checked (`parry.rs` tests, fixtures of 8 real brackets in `server/crates/accounts/fixtures/parry`, with no names and every id replaced): three finished double eliminations (20 and 14 entrants of Project+, 69 of Melee; the second grand final played in one), a doubles bracket of 37, two single eliminations (16, and 31 with sets not played out), one being played (17) and one not started (7). Run here with parry.gg's results, every set has the seeds parry.gg has in it, slot for slot, the placings are parry.gg's for everyone, and what is called here is exactly what is ready, called or in progress there. An ignored test reads a finished Project+ bracket of 20 from parry.gg itself and checks the same.

### 20.5 What does not fit our design as it is, and what I would do

| | parry.gg | Our design | Recommended |
|---|---|---|---|
| A set's length | Nowhere in its API | Read from the platform (§6.2), as start.gg's rounds give it | For a parry.gg event the lengths are the event's settings here (best of 3, 5 from top 8 by default, the TO's to change). One row of §6.2 becomes ours for parry.gg |
| Seeds | Read only: no call sets them | "Seeding is done there or pushed there" (§6.1) | Done on parry.gg. A doubles event's order by Ranked average (decision 47) is shown to the TO to enter there |
| Entering | No call registers a user; `CreateEventEntrant` wants an entrant parry.gg already has (someone who entered something before), and would pass by the tournament's own sign-up (fee, questions). Not tried | Enter in the launcher enters the player on the platform (§6.6) | Enter opens the event's page on parry.gg (decision 74's way). The entrant is here at the next read and matched by their links (§20.3) |
| Making the tournament, its events | No call | The same as start.gg | On parry.gg, with a link |
| Starting the bracket | **`StartBracket`** | The TO goes to start.gg | A button here can start it, when the Brawl Online account's level allows (not known: §20.7); else a link |
| A set is called | **`CallMatch`, and each slot checks in** (`SetMatchCheckIn`, by a reporter for them) | Our set is called and each player answers (§4) | The best fit of anything on either platform: call when we call, check a slot in when its player answers here, `StartMatch` when game 1 starts. Someone watching parry.gg sees who is there |
| Games as they are played | `BatchReportMatchGames` without `finalize` records the games so far | start.gg only takes a finished set | The score on parry.gg follows the room game by game; `finalize` with the last one |
| A game's stage | By name, from the game's list; **Project+ has no stages there** (45 characters, 0 stages) | Each game's stage is reported | Games go without their stage until parry.gg's community list has Project+'s (github.com/parry-gg/game-metadata takes pull requests: not asked) |
| A game's characters | By name, per user of the slot's entrant; all 43 of ours are in its list (`parry::character_slug`) | Reported | Reported, for users that are matched |
| Stocks | A game's score is 1 for its winner and 0 for its loser on parry.gg's own site | start.gg takes stocks | Not sent |
| Correcting a result | `BatchReportMatchGames` replaces a match's games; `ResetMatch` takes a result back. What happens to the matches after it is not known | `updateBracketSet`, `resetSet` on start.gg; ours: a TO alters anything (decision 16) | Our undo is `ResetMatch` and a new report. Try on a test tournament before relying on it |
| Both absent | Both slots can be disqualified, one still placed first | Both DQ'd, a coin flip for who goes on (decision 20) | Fits as it is |
| Stream | A queue per stream: the first `capacity` matches are on stream, the rest wait | A set held for stream starts nothing until released (decision 21) | A match waiting in a queue is held here ("Wait for stream"); on stream, released. Queueing from the launcher is `AddMatchToStreamQueue`. Closer to our hold than start.gg's one stream per set |
| Check-in for the event | No call | Ours, per event and per member (decisions 43, 45) | Ours only |
| Doubles | An entrant with two users; `CreateTeam` from two user ids; partner requests have no call | Players enter alone and pair up (decision 48) | Pairing is done on parry.gg; here a team is read as one entry of two members |
| Staff | Admin, manager, reporter, to anyone who asks | Owner, admin, mod | Whoever links the event is its owner here once their account is matched to one of its admins there (§20.6). The rest of the staff is ours |
| People's details | The API hands anyone each user's first and last name and city | | `parry.rs` reads only the id, the gamer tag, whether the user is nobody's account, and the linked accounts' ids. Nothing else is kept |
| How much Project+ is there | 80 of 3,814 public events (Project M 115, Melee 2,055); 176 of 2,097 tournaments are online | | start.gg first, as decided; parry.gg after |

### 20.6 The flow, for people

**A TO**

1. Makes the tournament and its event on parry.gg, seeds it there.
2. In the launcher, on a tournament of theirs (or a new one): links the event by its address (`parry.gg/<tournament>/<event>`). The server reads it; it needs nothing from parry.gg for that. Entrants, seeds and the bracket show here from then on, and results entered on parry.gg are followed.
3. To prove the tournament is theirs: their Brawl Online account's start.gg link is the one a parry.gg admin of that tournament linked there. Without that, an admin account of ours makes the link for them.
4. For the launcher to write (call, check in, start, report): adds the "Brawl Online" account on parry.gg as a reporter of the tournament. The server sees it in the admin list within a minute; until then the link reads only, and says so.
5. Starts the bracket (here if the level allows, else on parry.gg). From there it runs as any tournament here, each result on parry.gg as it happens.

**A player**

1. Signs up on parry.gg (Enter in the launcher opens the page).
2. Is matched to their Brawl Online account by a start.gg account linked on both sides; if they have none, the launcher says a link is missing (§6.3), and a TO can match them by hand.
3. Plays from the launcher as in any tournament here. They never need a parry.gg key, and are never sent to parry.gg during the bracket.

### 20.7 Built, and not

Built (`parry.rs`): every call above as a function (`Client`: 15 reads, 14 writes), parry.gg's answers as types, a bracket for the engine (`platform_sets`), `Event::bracket`, `permission_of` (what a user may do among a tournament's admins), `User::linked`, `character_slug`. Tests: the 8 real brackets (§20.4), the calls against a stand-in that answers as parry.gg does (the key sent, each request's JSON, each refusal as its own error), and the ignored one against parry.gg.

Built since (§7.3): linking an event, matching its entrants, following its bracket and writing results, once for both platforms behind `follow::Platform`.

Not verified, each answered by a key on a parry.gg account and a test tournament there:

- Every write: only their shape is known, from the protos and from what parry.gg's own site stored in the brackets read (a game: its winner's slot score 1, its loser's score 0 and placement -1).
- What a reporter may do, and what wants a manager (`StartBracket`, the stream queue, entrants).
- Whether a key reads a hidden or link-only tournament it is a reporter of.
- A request limit.
- `ResetMatch` on a match whose players have played on.
- `CreateEventEntrant` for a user who entered another event before.

Things only parry.gg can answer or add, should they be asked: a way for a user to grant an application access (OAuth, or a call that says whose a key is); a call that registers a user for an event; a call that sets seeds; a set's length; webhooks.

### 20.8 The calls parry.gg's own site makes (not published; looked at 2026-11-19)

An idea for matching players: a parry.gg tournament's sign-up can have its own text questions, so it can ask for the Brawl Online connect code, which the server then reads. Against someone typing another player's code, that account is asked in the launcher, "Is this you?", with the parry.gg profile's address, and the answer is kept.

The published API (§20.1) does not return a sign-up's answers. parry.gg's site does more than is published: its scripts name 170 calls of 25 services on the same `grpcweb.parry.gg`, against the 70 or so of the protos. Among them `RegistrationService` (`GetTournamentRegistrations`, `GetTournamentRegistration`, `CreateTournamentRegistration`, `UpdateTournamentRegistration`, `ExportTournamentAttendees`), `SeedService` (`GetSeeds`, `UpdateSeed`, `SwapSeeds`, `BatchUpdateSeeds`), `TournamentService` `CreateTournament`, `CopyTournament`, `CreateTournamentFormField`, `GetTournamentPermission`, `UpdateTournamentPermission`, `EventService/CreateEvent`, `EntrantService/GetOrCreateEntrant`, `ApiKeyService`.

Tried, reading only:

- **The JSON form does not have them** (404 "Resource not found"). **Binary gRPC-web does** (`Content-Type: application/grpc-web+proto`, the request as protobuf behind a 5-byte frame), and **they take the key**: `TournamentService/GetTournamentPermission` says "No user identity provided." without a key and answers with ours; `ApiKeyService/GetApiKeys` answers with ours.
- **`RegistrationService/GetTournamentRegistrations` wants a manager**: for a tournament the Brawl Online account has no part in it is refused with "User lacks required permission is_manager on tournament". A registration (`TournamentRegistration` in the published protos) carries `form_responses`: each answer with its field's id and label.

So it can be built, with two costs: the Brawl Online account is added as a **manager**, not a reporter (§20.2), and the call is one parry.gg has not published, so it can change or be closed without notice. Not seen yet: an answer coming back (it takes a tournament the account manages, with a question on its sign-up).

The flow that follows from it (built since: §21):

1. The tournament's sign-up on parry.gg has a text question for the Brawl Online connect code. (`CreateTournamentFormField` could add it for the TO; not tried.)
2. The server reads the registrations of a linked tournament, and for each answer that is a connect code here files a claim: this parry.gg user says they are that account.
3. That account is asked in the launcher whether the parry.gg user is them, with the profile's link: at once if it is running, and at every start until answered. Yes stores the pair for good (`platform_links`, platform `parry`), and every later parry.gg tournament matches that player with no question. No drops the claim; a code typed by someone else matches nobody.
4. Two entrants with one code are two questions to the same account.

**Tried since (2026-11-19, on a hidden test tournament, the Brawl Online account its admin):**

- **The answer comes back.** `RegistrationService/GetTournamentRegistrations` gave the one registration with its `form_responses`: the question's id, its label ("code"), its type and what was typed. With `TournamentService/GetTournamentPermission` the key's own level in a tournament is read (1: admin).
- **A hidden tournament is read with the key** (`GetTournament`: 404 without it).
- **A page can be kept on the tournament on parry.gg** (`PageContentService`, published, JSON form): made, changed (markdown, a table) and deleted again. The first writes ever made to parry.gg.
- The question has to be **text**: the test one is numeric, and a connect code is letters, `#` and a number, the number alone being nobody's.

## 21. Connections: linking an account to start.gg and parry.gg (built 2026-11-19: 21.7; a linked tournament's bracket: §7.3)

How an account here is tied to one on start.gg or parry.gg, what a player and a TO see of it, and what happens when it goes wrong.

### 21.1 What it has to do

- Linking must not get in the way of ordinary play: it lives in the tournament pages, in Settings, and in the corner cards.
- **A request from parry.gg** shows as a card at the bottom right: "Link with parry.gg account", a green "View" as its only button, and an X. The X puts it away until the launcher is next opened.
- **View** opens a popup in the middle: "Is this you?", the parry.gg profile's address (`https://parry.gg/profile/<id>`), "You can adjust this later in Settings > Connections", **Yes** and **No**. Yes links. No blocks that parry.gg account from asking this Brawl Online account again.
- **Settings gets a page, "Connections"**, in its sidebar: parry.gg and start.gg, both unlinked to begin with; a linked one can be unlinked at will. Under parry.gg: "Reset declined links" (hover: "Allow old rejected link requests to go through again."), which asks "Account link requests you previously said No to don't get resent. Reset this?", smaller "This is useful if you accidentally declined a link with a parry.gg account that's actually yours.", **Yes** / **No**.
- **The Tournaments page** says at its top who you are and which accounts you have linked.
- **A tournament that needs start.gg or parry.gg** (one, never both) says so plainly: an icon with a tooltip, or better.
- That someone is not linked should show somewhere: in the launcher and, if it can be, on parry.gg.

### 21.2 What start.gg can show of it

| | |
|---|---|
| Telling an entrant they are not linked | start.gg's API sends nothing to a player and writes nothing a player sees (its 20 mutations are sets, seeds, streams and the token's own sign-up). An entrant who is not linked is, to us, a start.gg user and no Brawl Online account, so there is nobody here to tell either. What we can do: the tournament's page here and its web page mark each entrant that is not linked, so they see it by their own name; a launcher that opens a start.gg tournament without a link has the link button first; the TO sees the list |
| The TO seeing it on start.gg | No. Nothing of ours shows on start.gg. The TO sees it in the launcher (and on the web page): how many are not linked, and who |
| Making it a condition | Not at sign-up: start.gg's sign-up takes connections to Discord, Twitch and the like, not to us, and its API shows no answer to a sign-up question. It is a condition from our side: only a linked entrant can check in here and be called here, so one who is not linked is absent when their set is called and loses it by the event's absence rule (§4.1), or the TO takes them out on start.gg before the start (no call removes an entrant there) |

parry.gg can do more of each: the sign-up question can be required (it cannot check what is typed), a page on the tournament there can list who is not linked (§20.8), and `DeleteEventEntrant` takes an entrant out of the event.

### 21.3 The flows

**start.gg** (its own login, §6.5): the "Connections" page and a start.gg tournament's page have the link button; it opens start.gg's consent page in the browser, and the launcher hears the moment it is done. The server then knows the account's start.gg user, and every start.gg tournament linked here that has that user as an entrant is theirs in the list, now and later, with no further step.

**parry.gg** (no login of its own to offer, §20.2; the sign-up question, §20.8):

1. The TO adds the Brawl Online account as a manager and gives the tournament's address in the launcher. The sign-up has a required text question for the connect code (the server can add it: not tried).
2. A player signs up on parry.gg and types their code.
3. The server reads the registrations (every minute while the tournament takes entries, and when someone asks). An answer that is a connect code here is a request to that account from that parry.gg user.
4. The account gets the card, at once if its launcher is open and at every start until answered. Yes stores the pair for good; from then on that parry.gg user is that account in every tournament, with no card.

### 21.4 Rules that keep it simple

- **One parry.gg user is one account's, and one account has one parry.gg user** (as for start.gg, §6.5). A request to an account that is already linked to another parry.gg user is not shown; staff see it as a conflict.
- **A stored link beats what is typed.** A linked parry.gg user who types another account's code in a later sign-up stays who they are.
- **No is for that parry.gg user only**, and is undone by "Reset declined links".
- **Yes to one request leaves the others** to that account unanswerable (one account, one parry.gg user): they turn into conflicts for the staff.
- **A TO matching an entrant by hand** holds for that tournament only. It makes no link: a link is only ever the account's own Yes (or its own start.gg login).
- **Unlinking** drops the pair and start.gg's tokens. An entrant of a tournament that is being played who unlinks is not linked in it from then on.
- parry.gg users merged there (`GetIdentityActions`) carry their link to the user that remains.

### 21.5 Edge cases, and what I would do

| Case | What happens | Recommended |
|---|---|---|
| The code is typed loosely ("sara#694", "SARA 694", "sara694", full-width) | | Read as the game reads a typed code (`decode_search_code`), and a prefix and a number with nothing between them as a code too |
| What is typed is no code here (a name, a typo) | No request. The entrant is not linked | Staff see what was typed beside the entrant; the player corrects their answer on parry.gg (if it lets them: not tried) or the TO matches them |
| Someone types another player's code | That player gets a card about a stranger's profile and says No | That. The tournament's name on the card says where it came from |
| Someone types a friend's code and the friend says Yes | The friend plays that seat, and the friend's account is now that parry.gg user's for good, so their own parry.gg account cannot link | Cannot be told from the real thing (they could share an account as well). The popup shows the profile's name, not only its address; Connections shows who the account is linked to, with Unlink |
| The card was put away with X and the set is called | The player is not linked, so nothing calls them | The request is also in "Connections" and on that tournament's page for the whole session, not only in the card; the card's X never drops a request |
| Signed up, opened the launcher, nothing yet | The server reads registrations once a minute | The tournament's page has a way to look now (one read, limited to a few a minute) |
| Signed up before the question was there, or added by the TO by name | No answer | The TO matches them for that tournament |
| A parry.gg link has nowhere to start in "Connections" | start.gg has a button; parry.gg can only begin at a sign-up | The parry.gg row shows its state and any open requests. A way to link without a tournament (a code pasted into the parry.gg bio, §20.3) only if it is missed |
| A TO unlinks start.gg while their tournament runs | Nothing can be written to start.gg | Ask before doing it, naming the tournament |
| An account with no connect code yet | Cannot be asked | Nothing: a player has one before they play |
| The bot is taken off the tournament, or made less than a manager | Reading registrations stops | The tournament's page says the link is down, to staff |
| A paid sign-up where one person pays for two | parry.gg files the answers under the payer | The second player is matched by the TO |

### 21.6 What it takes

- **Server**: `platform_links` takes `parry` (no tokens); a table of requests (parry.gg user, account, tournament, open / declined); `GET /v1/me/links` grows the open requests and the tournament each came from; answer, unlink and reset calls; a push on the social stream when a request arrives; the registrations read (binary gRPC-web, one call: §20.8); the tournament's view says which platform it needs, each entrant's link state to everyone and what was typed to staff.
- **Launcher**: the card in the corner stack; the popup; Settings > Connections; the strip at the top of Tournaments; the platform's icon on a tournament in the list and on its page; "not linked" on entrants; for staff the count and the list.
- **parry.gg**: optionally a page on the tournament listing who is not linked, kept up by the server.

### 21.7 What is built (2026-11-19)

| | Wanted | Built as |
|---|---|---|
| start.gg from the website | An address a TO can put into start.gg's sign-up, where a player links the two accounts and sees both before saying yes | `brawlonline.net/link/` (`website/link/`), with the site's own login. To show the start.gg account it has to have been to start.gg first, so the order is: login, start.gg's consent page, back to "Connect start.gg account?" with both accounts, Approve. "Cancel" goes to the home page. No stock icon: the website has none (the launcher takes them from the player's own game files); the name and the code show. Since 2027-01-01 a link begun in the launcher ends on the same page (§6.5) |
| A friend's code | Allowed: who says Yes to it agreed to play for them. The popup shows the parry.gg profile's name | The popup has the profile's name and its address |
| Not linked when called | Shown as not linked; a TO decides. Nobody is disqualified for it automatically | A red broken chain beside everyone not linked; nothing is done to them by itself |
| The code as typed | With `#`, a space, `-` or nothing between the letters and the number | `platform::typed_code`: letters, then `#`, a space, `-`, `_` or nothing, then digits; full-width too. (A code's letters are 2 to 4; anything longer reads as not found, and the TO sees what was typed) |
| A typo | Shown to the TO, and the question gives an example | Staff see what was typed beside the entrant. The question the bot adds is labelled "Brawl Online connect code (CODE#123)" |
| Alerts | The staff read at the top of their tab what is missing on the platform: the code's question, the Brawl Online account as a manager | The Staff tab's first rows, counted in its badge. "Add" adds the question on parry.gg (tried on a test tournament there) |
| Matching by hand | A TO matches a player by hand, for that tournament only, over a link too | `PUT .../platform/match`. One account is one person in a tournament |
| parry.gg in Connections | A grey "Link (i)" that only explains, on hover | "Link by entering your connect code (CODE#123) when registering on parry.gg for a brawl online tournament"; the same on a parry.gg tournament's page |
| Unlink | The question says what it breaks, and Cancel is the obvious button | "CAREFUL. This will break ALL tournaments you are involved in that use (start.gg/parry.gg)." with a filled Cancel and an outlined Unlink. Someone outside the closed beta is asked "Unlink start.gg?" alone |

Built:

- **Server**: §21.6's list, all of it, except that nothing is pushed to parry.gg as a page yet.
- **Launcher**: Settings > Connections (start.gg's row has Connect account; no row while the server has no start.gg app); the linked start.gg account on the player's profile, connected and disconnected in its edit mode too (profiles.md §7); the corner card and the popup; over the Tournaments list the player's name, code and what is linked; a plate with the platform's name on a linked tournament, in the list and on its page; on its page where the player stands (who they are there; View for a request from it; not linked, with Link for start.gg and how for parry.gg; a button that reads the platform now); on Entrants everyone signed up there with the chain, and for the staff what was typed, whom it asked and Match / Unmatch; on Staff the alerts, and for a start.gg tournament the words for its sign-up with the address to copy; on Details which tournament it is played from.
- **Website**: `/link/`.
- **Staging**: a stand-in for both platforms (`tools/staging/fake_platforms.py`, started by `server up`) and `server seed-connections` (docs/staging.md "Connections").
- Screenshots of every state: `run/design/connections/` (not in git).

### 21.8 The four ways in, and what is left open in each

| | The steps | Open |
|---|---|---|
| start.gg, from the launcher | Sign up on start.gg. Open the tournament in the launcher: "Not linked", Link. The browser opens start.gg's consent page, then our page with both accounts and Approve; back in the launcher the player is their entrant. Linked before: nothing to do, the tournament is among theirs | **No start.gg account**: start.gg itself needs one to sign up, so the player makes it there. Someone the TO added by name has none: the TO matches them by hand. Signing a linked player up from the launcher (§6.6: the TO's token can) is not built. No call from start.gg is needed for any of it |
| start.gg, from the website | The TO's sign-up text has `brawlonline.net/link`. The player logs in there with their Brawl Online account, approves on start.gg, then sees both accounts and Approve on our page | **No Brawl Online account yet**: the login page says to sign up in the launcher; an account is made there only. The website has no sign-up |
| parry.gg, from the website | Sign up on parry.gg and type the connect code. That is all there is on the web: the question is answered in the launcher | The account has to exist first (the code is the account's). The website does not ask "Is this you?"; it could (the same page, after the login) |
| parry.gg, from the launcher | Open the tournament in the launcher; its plate opens the page on parry.gg. Sign up there with the code; back in the launcher the card comes within a minute, or at once with the button that reads the platform now. View, Yes | Nothing tells the player in the launcher that the tournament is entered on parry.gg, beyond the plate and the grey Link's sentence |

For all four: **the tournament's own events are linked too** since 2026-11-19 (§7.3): entries, seeds, bracket and results are the platform's, it is played here, everything is written there, and Enter works on start.gg (on parry.gg it opens the page).

### 21.9 Holes found building it

- **An organizer who never plays** sees "Not linked" on their own parry.gg tournament's page. It is true, and not their problem.
- **Two parry.gg users, one code**: both ask. Yes to one makes the other a conflict, which only the staff see. The second player sees "Not linked" and no reason.
- **Unlinking parry.gg and linking again** asks again at the next read, by every parry.gg user that typed the code, declined ones excepted.
- **A code with zeros in front** (`SARA#001`, made by hand on a staging server) was read as `SARA#1` and found nobody: both are looked up now.
- **The popup inside Settings**: Settings covers the pages that hold it, so View did nothing there; it is mounted in Connections too.
- **Not tried**: start.gg itself (the stand-in answers as its documentation says; the real consent page and an OAuth token's rights are still untried, §15), a parry.gg tournament with more than 200 sign-ups (one page), the page the bot could keep on parry.gg.

## 22. On the newest main (2026-12-20)

`tournaments-ui` was 1714 commits behind main: from before plugin games (Cobalt, vBrawl, P+ Ex... played in the server's rooms, `Room::game`), the catalog's built-in games in Other Games, lobbies, and the launcher in Rust. `tournaments-next` is main with both branches merged in, and works as they did. Main was merged in again on 2026-12-30.

- **What an event plays.** Three kinds, never two at once:
  - **Project+**: no `pluginGame`, no `game`. As before.
  - **A plugin build** (`pluginGame`, an id of mm's games table: `cobalt-1.35.2`, `vbrawl-v4`): its sets are played in the server's rooms of that build (`TournamentRoomSpec::game`, `Room::game`; mm takes back only a room of the same game), its ruleset has to be one of that build's ("That ruleset is for another game."), and seeding reads that build's Ranked ladder (`ladder`). Checked against mm's table when saved: a retired build or an unknown id is refused; with mm down the save waits ("Try again in a moment."). The event editor lists P+, then every build the client can switch to, then the TO's own Other Games games.
  - **Any Wii or GameCube game or mod** (`game`, §19): one of the TO's games in Other Games: their own, Brawl itself (the disc alone), or a catalog game they downloaded (not one that is a plugin build: that is the plugin choice). The editor's list is those. Seeded by P+'s ratings, as before (an Other Games game has no ladder).
- **A retired release**: an event keeps the id it was made with, and what reads it takes the current release of the same catalog game (`current_release` in tournaments.rs: the room, the ladder, the list), so a tournament made before Cobalt's update is played on the Cobalt its players have.
- **Play on a called set** opens the event's game: the launcher switches to it (closing an idle one, as a match found in another game does; "Finish your current game first." while one is in a match or a search) and then joins the room.
- **A player leaves after the start** (`{"do": "leave"}` by the player themselves while the event runs): their side is disqualified as staff would do it, the set they are in included, and staff can put them back. A team goes as one and the partner is told. With no sets left it is refused. Staff use Disqualify.
- **A dropped connection** (main, bug report #1102): a room keeps the slot of a player whose connection drops for 60 s. In a set's room they are not there meanwhile: no game starts and accounts does not count them as present (`Room::tourney_waits`, `tournament_status`).
- **Migrations.** Main had kept 0039-0043 for this branch, and they keep their numbers; the branch's 0044 (linked events) is 0066 now, as main took 0044. sqlx runs a lower number that a database has not run yet, so a staging database of the old branch takes it.
- **The launcher's main process** was TypeScript on the branch; its parts are Rust now:
  - accounts: the tournaments call (`accounts_tournament`, client.rs `is_tournament_path`: only `/v1/tournaments...`, `/v1/admin/tournaments...` and `/v1/me/links...`);
  - social: the `tournament` and `link` notices;
  - dolphin_mods: a set's Other Games room (`mods_host_set`, `mods_check_games`, `mods_event_game`; mods_manager/tournament.rs), `discOnly` and the room's `tournament` key;
  - the app: test mode's seeder accounts and "open another launcher as this account" (app/src/test_accounts.rs; in test mode with `PPO_TEST_ACCOUNTS` the profile's single instance lock is taken too, so an account's launcher opened twice comes to the front);
  - common: `brawlonline://tournament/<code>` links.
- **Settings is one page on main**: Connections is a group of Social (`/settings/connections` scrolls to it).
- **The sidebar** (and controller mode's bottom bar, `page_bar.tsx`, since main of 2026-12-30: the page, the trophy link and the called sets): the Tournaments page while the server shows this player tournaments; otherwise main's trophy button to the server's page, when it has one.
