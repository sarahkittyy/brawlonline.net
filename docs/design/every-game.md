# One launcher for every game (card 1266, 2026-12-05/06)

Branch `every-game` (worktree `D:\code\eg-wt`). Mockups: `run/design/game-chips/` (rounds 1-3, Sarah's
picks). Base: PR #87 (AlephZeroChill, contains #59) merged unchanged, card 1267's research
(`docs/design/plugin-every-build.md`), then this.

Sarah's words (2026-12-06): "go full steam ahead and impress me. do a full thorough implementation of all
these features. the user UX comes first. get the plugins working for all of these games-- remember all of
the features the plugin provides. replays, spectating, leaderboard, ranked, stage picking, stage layout,
etc. it either all needs to work, or those non-working parts need to be unavailable for those games, so you
don't get confused." And: "be sure to test on windows, linux, and mac".

## 1. The model: the game is a filter, not a place

- **A game** is one row of the library (today's Other Games list, `game_items.ts GameItem`): Project+, a
  catalog game (REX, Cobalt X, vBrawl, Mario Kart Wii, ...), or a game the player added.
- **Two kinds of game**, by what our plugin can do there:
  - **Plugin games**: a build listed in mm's games table (`server/config/games.json`): Project+ and the
    builds the plugin plays (Cobalt, Project+ Ex, REX, vBrawl V4). P+'s online flow: the game's own online
    menus, Unranked / Ranked / Direct / rooms, gameplay rollback, replays, leaderboards.
  - **Machine games**: everything else (whole-machine rollback, `docs/design/brawl-mods.md`): lobbies
    (rooms) and Play (the client-side search of `play-anything.md`).
- **What a game can do** (`capabilities`) comes from its kind and its games-table entry (`modes`), never
  from its name. A feature a game cannot do is not shown for it (Sarah: "those non-working parts need to be
  unavailable for those games").
- **Chips** are the player's starred games (the same stars as the library's). The **ticked** chips are the
  filter: Home's searches and rooms, the Leaderboard (one at a time), Match history, Spectate.
  - One ticked game: the launcher takes its look and name ("REX Online"), its Launch, its ladder, its rooms
    (what PR #87's switcher did, now chosen with a chip).
  - Several ticked: each Play row covers the ticked games that have that search (their pictures beside it);
    the rooms list shows every ticked game's rooms, each with its picture.
  - A player who only has Project+ sees today's Home: one game, no chips.
- **The "+" chip** sits at the row's left edge and opens into one panel: the search box where the + was,
  the library with stars (a star adds or removes a chip), and "Add mod folder" / "Add game" (Sarah, round 3).

## 2. One plugin for every build

`PPOnline.rel` is built once with every switch of `variant.h` on (card 1267 measured: P+ big costumes still
load online, Cobalt/REX/vBrawl V4 sets in sync). The games table's `plugin`, the launcher's and harness's
variant files and the "wrong plugin" lock are gone. A build that does not meet the plugin's contract (no
Syringe, no P+ codes) is a machine game.

## 3. Capabilities per game

| | Project+ | Cobalt X 1.34 | REX 0½ HF1 | P+ Ex 1.8 | vBrawl V4 | machine games |
|---|---|---|---|---|---|---|
| Unranked | yes | yes | yes | yes | yes | Play (client search) |
| Ranked + leaderboard | yes | yes | yes | not listed | not listed | no |
| 2v2 queue | yes | no | no | no | no | no |
| Direct (connect code) | yes | yes | yes | yes | yes | no |
| Rooms | P+ rooms | its rooms | its rooms | its rooms | its rooms | lobbies |
| Replays | yes | yes | yes | yes | yes | no |
| Spectate | yes | see §5 | see §5 | see §5 | see §5 | rooms' watch |
| Potato mode, Project Punch | yes | no | no | no | no | no |
| EmissaryRecomp | yes | card 1285 | card 1285 | card 1285 | card 1285 | no |

## 4. Delay: "How do you want to play?"

Sarah's design and words (rounds 2-3): a popup once (first install, and everyone once after the update)
"How do you want to play?" with "Lowest input delay possible" (checked, "Recommended") and "Match offline
always", "You can change this later in Settings > Game", "Ok". Settings > Game > Input Delay gets the two
buttons "Lowest Input Delay Possible" / "Match Offline" over today's Automatic/Fixed slider; a button moves
the slider, a slider moved by hand lights neither.

## 5. Open

- Several games in one search (mockup a3): needs a server change and a game switch on a match; see the
  card's question.
- Spectating a plugin game other than P+: the spectator's Dolphin must run that build.
- What "Match offline" matches (our Dolphin offline, the official P+ Dolphin, console).
