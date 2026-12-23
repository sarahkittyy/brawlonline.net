# Match history and Replays as one page (design)

_2026-12-18. Board card: Match history and Replays are two separate pages, both left over from Slippi's launcher, and it makes little sense to keep them apart. This is a design with mockups only; nothing is built._

Mockups: `run/design/history-replays/` (gitignored). `bash render.sh [-w 980] [-q cal=1] a b c` renders them with headless Edge at 1264x711, Sarah's window size, into `out/`. The sidebar and the players rail are crops of the staging launcher (`depth-motion/staging/r3-matches.png`, `r4-play.png`). The page uses the launcher's colours from depth and motion round 3, Brawl's fonts, stock icons and stage pictures from the extraction cache (`%APPDATA%\Brawl Online\game-assets\theme`), and the rank badges from `components/rank_badge/images/small`.

## 1. Today

| | Match history | Replays |
|---|---|---|
| Source | The server (`GET /v1/me/matches`), all modes, from any computer | Files on this computer (`.brep` in the replay folders), indexed into `replays.sqlite` |
| Unit | A match (a set; a room's games in a row with the same players are condensed into one row, `room_runs.ts`) | A game (one file) |
| Knows | Mode, score, rating change, ruleset, rank at the time, places, the opponents' accounts | Stage, characters, costumes, duration, stocks, highlights, stats, the P+ release, the file |
| Doesn't know | Stages, characters, how a game went | The score of the set, rating, ruleset, mode label as the server has it |
| Actions | Player filter, mode filter, "Show N games", which opens Replays with those games pulsing gold | Play, stats and highlights, render, delete, drag the file, search (Slippi's query language), sort, hide short games, folder dropdown |

The link between them is the match id: every recorded game writes the server's `matchId` into the file's `INFO`, the indexer stores it as `game.session_id`, and `findReplaysForMatches` finds a page of matches' games by it (replays.md §9.2). The pages have the same data on both sides of that join, but they show it in two places, and the player has to go back and forth between them to see a set's games.

## 2. The idea

**One page of sets.** The set is what people remember ("I lost 1-2 to zenkraken"), so it's the row. Its games are inside it, shown as what the replay files know: the stage, both characters, who won and with how many stocks, and whether it has highlights. A game is the thing you play, render or open stats for.

- **A set row is the server's match plus the games on this computer with that match id.** The server gives the mode, the score, the rating and the opponents; the files give the stages and characters. A set whose games aren't on this computer (played on another PC, or the folder was cleared) still shows, with its game tiles dashed (tooltip "Not on this computer").
- **Games with no server match** (an old account on this PC, another account's replays, a friend's folder added in Settings > Replays, a `.brep` from before match ids were written) are grouped by `session_id` from the local database alone and listed by time among the rest. They show what the files know. When nobody is logged in, the page is these alone. A room game that no launcher reported (quit before anybody won: the server lists a room match only once it has a game report) is taken into the server's room run of the same room code (in its match id) and players that it was played among or within 30 minutes of (`roomRunsOf`; in the Rooms tab too), its ending looked up by match id, so a run doesn't show it as a set of its own (board card, 2026-12-19). The no-win note under the score has no tooltip.
- **The Replays page's file browser goes.** Its jobs move: Play / stats / render / delete / drag are on a game; the player search covers what the query language was mostly used for; the folder buttons sit on the title line as icons; the folder dropdown becomes unnecessary because every folder in Settings > Replays is included.
- **Highlights** stays its own view (the all-highlights list, as today), opened from a "Highlights" button on the title line (icon only in a narrow window) with a back arrow, instead of a tab.
- **The stats page** stays and opens from a game (the star / "Show stats & highlights"); "Previous replay" / "Next replay" step through the set's games first.
- **Opening a `.brep`** (file association, drag onto the window) still opens its stats page.

The sidebar has one item where it had two. The mockups keep the name **Match history** (an existing string); "Replays" or a new word are the alternatives (open question 1).

## 3. Three concepts

### A. Sessions (`out/a.png`, `out/a-cal.png`, `out/a-980.png`)

The list is the set rows, split into **play sessions**: sets less than an hour apart are one session, under a line with the date, the start and end time, the session's record (`3W-2L`, ProfileMessages.recordValue) and rating change, and a sparkline of the rating through it.

A set row: a strip on its left edge in the result's colour; the mode and time; the opponent's main, rank badge, name, code and rating; the score and rating change; then **a stage tile for each game**: the stage picture, framed green or red by who won it, with both characters' stock icons at its foot (the loser's greyed) and a gold star with a count when it has highlights. Up to 4 tiles fit beside the row at 1264 px ("+4" for more); in a narrow window the tiles move to a line of their own under the row. The row's buttons: **Play** (the playlist icon: plays the set's games in order, the comm file's `queue`) and the arrow that opens the row.

Open, a row lists its games: number, stage, both characters with their stocks left as pips, the duration, the highlights count, and on hover the star (stats & highlights), "…" (render, show in folder, delete, drag) and Play. At its foot: "Render (w/ Music)" for the whole set and Play.

`?cal=1` adds an optional strip over the list: the last 26 weeks, one square a day (green = rating up that day, red = down, grey = unrated games only, brighter = more games), with the current rating, its sparkline and the season record beside it. Clicking a day scrolls the list to it.

### B. Set sheet (`out/b.png`, `out/b-980.png`)

The list on the left is narrow (opponent's main, name, mode, time, score, rating change), by day. The selected set fills the rest as a sheet: both players and their mains, the score, the buttons (Play, Render, the highlights count), and a card per game.

The game card has the stage picture (hover: Play) and **a stock ribbon**: one lane a player, the game's length left to right, each stock a segment, the character's greyed icon where a stock was lost and a gold star where a highlight starts. A click on the ribbon plays from there (the highlights mode's seek, as "Play from here"). Under it, three of the stats page's numbers for both players: Kills, Openings / Kill, L-Cancel Success Rate. In a narrow window the list shrinks to icons and scores.

### C. Rivals (`out/c.png`, `out/c-980.png`)

When the player search has a player tagged, a **head-to-head** card sits over the list: their main, name and code; the set record (14 - 9) with a bar and the game record under it; when you last played. Under it, the **character matchups**: your characters down, theirs across, the game record in each cell, tinted by how it went; and **stages**: every stage you played them on, best to worst, with the record under each. The list under it is concept A's rows, only the sets with them.

## 4. Recommendation

Build **A** as the page, with **C's head-to-head** when one player is tagged (it adds to A, nothing moves). B's ribbon is the most new information, but it needs each game's stats computed first; put it on the stats page and in A's open row later (§5, step 4), not as the page's layout. The calendar strip is optional: it costs a server endpoint and space on a short window.

## 5. What it takes

1. **A merged list** (launcher). Pages of the server's history as today (`useCursorPages`); for each page, the local games in its time range by `session_id` (a new `replayService` query that returns games with stage, characters, costume, winner, duration and `game_number`, not only paths as `findReplaysForMatches` does), plus local sets with no server match in the same range. Room runs stay condensed (`room_runs.ts`). Logged out: local sets only.
2. **Game tiles and rows.** Everything but the stocks left and the highlights count is in the index already. Stocks left and highlight counts come from the highlight cache (`ReplayHighlights.stocks`, DETECTOR_VERSION 6); for games not analysed yet, the tile shows no star and the row no pips until `all_highlights.ts` gets to them.
3. **Sessions.** Client-side, from the loaded pages (a gap of an hour splits). The session's rating change is the sum of its sets'. The sparkline is the rating after each set (`ratingAfter`).
4. **Stock ribbons.** KO frames per player and highlight start frames: the stats pass has them (`brawl_stats`, about 0.2 s a game, not cached). Cache them with the highlights (a field in `highlight_cache`, a DETECTOR_VERSION bump) so a list of ribbons costs nothing.
5. **Head-to-head.** The set and game records can come from the server (`GET /v1/me/opponents/<uid>/record`, new: counts over `matches`). Characters and stages are only in the replay files, so the matchup grid and the stage records come from the local database (games with that player's code), and so only count games recorded on this computer.
6. **Calendar.** A new `GET /v1/me/history/days` (per day: games, rated sets, rating change) since the page only loads a few pages of history.
7. **Remove** the Replays page's browser (folder dropdown, query-language search, sort by length, Hide short games), the separate sidebar item, and the "Show N games" jump with its gold pulse.

Steps 1-3 and 7 are the page; 4-6 add to it one at a time.

## 6. New words

Every label in the mockups is an existing string (`match_history_page.messages.ts`, `replay_file.messages.ts`, `highlight_list.messages.ts`, the stats tables, `folder_buttons.messages.ts`, `profile.messages.ts`) or data, except:

- `G1`, `G2`… for a game's number in a set (the file names already say `G2`).
- Places in a free-for-all (`2nd`, `3rd`) are `formatPlace`'s.

## 7. Open questions

1. The sidebar item's name: **Match history** (as drawn), **Replays**, or a new one?
2. Which concept: A (recommended), B, or A with C on top?
3. Drop the query-language search, "Longest game" / "Shortest game" sorts and "Hide short games"? Nobody would find them on a page of sets; a set's games all show when it is opened.
4. The calendar strip: in, out, or only when the window is tall enough?
5. Where should a friend's folder of replays (Settings > Replays > extra folders) show: mixed in by time as drawn, or behind a filter?

## 8. Built (2026-12-18)

Sarah's calls on the mockups: concept A with the record against a tagged player; no calendar, no sparklines, no character matchup table and no stage records (too detailed); the sidebar entry is **Matches & Replays**. Built as follows.

- **One sidebar entry**, Matches & Replays (History icon) at `/main/replays`; the `matches` entry is gone. `replays_page.tsx` routes `list` to the page (`pages/match_history/match_history_page.tsx`), `highlights` to the all-highlights list under a back arrow and its name (with the game filter and the folder buttons), and a file path to the stats page as before.
- **The list** (`match_sets.ts` `mergeSets`): the server's sets (`/v1/me/matches`, room runs condensed as before), each with its games on this computer, as cards: a strip on the left in the result's colour, the mode, note, ruleset and time of day (the date is over the session), the other players (their character in the set's last game here, name and rank badge, their rating in Ranked; no connect codes), the score in the result's colour with the player's rating change and the no-win note, up to 4 stage tiles ("+N"), Play (the set's games in order as the playback's << >>) and the arrow. Under 700 px of page the tiles go to a line of their own. Sets less than an hour apart are a session under the date and its hours. A set none of whose games are here says "Not on this computer".
- **A tile** is the stage's icon in its game's stage select (`useStageIcon`), framed green or red by whether the player won that game (found by their account in the replay, else their connect code), with every player's stock icon at its foot, the losers' greyed.
- **An opened set** lists its games a line each, as in mockup A: G1, G2..., the stage's icon and name, the characters (the player's first, the losers greyed), the length, Render (w/ Music / No Music), the "…" menu (Reveal location, Delete) and Play; a click opens the stats page, which steps through the set's games (the replays store's `files` are the set's). The Replays list's rows were used at first, and repeated the date and the connect-code pills of Slippi's list.
- **A set with one game here** has nothing to open, so it has no arrow: its game's line is the row (`OneGameSet`), and it looks like a line, not a set: flat (no card shadow, a see-through background with a thin outline), lower, and with the stage's picture faded in behind its right side where a set has its tiles (the stage's name on hover). There it shows the game's length (while it renders, the render's progress, a click cancels it; under 700 px neither, as they would need a line of their own). The buttons are Play and the "…" menu with Render (w/ Music / No Music) first, then Reveal location and Delete; a click on the row opens the game's stats page. Only sets of two games or more open. (The first version had a stage tile with the stage's name beside it, and looked too much like a set.)
- **Games of no server set** (another account's, a friend's folder) are sets of their own among the server's, by time: a match id's games, and a room's games in a row with the same players as one (each room game is a match of its own; `localSets`, a gap of 20 minutes ends a run). Their mode comes from the file's name (`2026-12-17 0227 Room G42 - ...`, `modeOfFile`); when the player is not in them, every player is listed, the winner first, with the score in that order (a free-for-all: each player's wins). They show only in All (their mode is only the file's name), and with players tagged only the ones every tagged player is in. Logged out, the page is these alone, without the filters. Spectated games are not among them: they have a sixth tab of their own (below).
- **Spectated** (bug report #855, 2026-12-19): a sixth tab after 2v2 lists the spectated games kept on this computer (a clipped spectated game's copy in `<Root Replay Folder>/Spectated`, highlights.md §12), as sets of games of no server set, with every tagged player in them; All no longer lists them, so Ranked, Unranked, Rooms, 2v2 and All are the player's own games. The old Replays page had them apart in its folder dropdown, which the new page removed. A spectated game is found by its file's name (`2026-12-17 2349 Spectated Unranked G6 - ...`, `manual_clips.rs` `spectated_name`; `match_sets.ts` `localGamesFilters`, a file-name text search). Logged out the page still lists every game here. New string: the tab's name, Spectated (the folder's).
- **Favorites** (bug report #965, 2026-12-22): a star on every set with games here, on every game of an opened set and on a set of one game: hollow, gold once starred (the highlights' star and its tooltips). A set's star is gold when any of its games is starred; a click on it stars them all, or clears them all. The Favorites list shows the whole set of every starred game, spectated ones too, with every tagged player; one unstarred there stays until the list is opened again, as on the Highlights page. The stars are the `favoriteReplays` setting, by replay path (the multiview's files are `Game 1.brep` in every folder, so a name is not enough), and the launcher's move of its main folder rewrites them with the starred highlights (`main_folder.rs`). The list is made from the replays on this computer (`listGames` with the new `fileName` filter, then those games' matches), so a star of any age shows without paging the server's history; its rows are those of games of no server set, without the rating change and rank badges.
- **The mode is a select** (`list_mode_select.tsx`) at the start of the filters, each with its icon, as the Highlights page's categories: All, Ranked, Unranked, Rooms, 2v2, Spectated, Favorites. It was a bar of six buttons, with no room for a seventh. Logged out it has All, Spectated and Favorites (the lists of this computer alone), without the player search. New string: "No favorites yet. Click the star on a replay to add it here." (the Highlights page's, for a replay).
- **A page under 560 px** (a small window with a large Interface Size) has its rows' buttons closer together, and an opened set's lines leave out the length.
- **A tagged player** (exactly one) puts a card over the list: their picture and name, the set record big, a bar and the game record under it. It counts the server's sets with them in every mode (`GET /v1/me/matches?opponent=`, the newest 500 in 10 pages of 50, each set's score as its row shows it) and the games on this computer of no server set (`headToHead`: a set is won with more game wins than losses). No server change: the server keeps every mode's sets and their scores, but not stages or characters. Counting from the local replays alone said 0 - 0 on a computer without the replays, over a list of the sets it did not count.
- **The player search** suggests the account's opponents from the server (`/v1/me/opponents`), then the players of the replays on this computer whose code none of them has (`searchPlayers`, with their most played character as the picture). Tagging one of those finds no server sets (it has no uid; none are asked for) and lists the games here with them, and their head-to-head counts those games alone. On staging every replay on the PC is production's players, whom the staging server does not know, so the server's suggestions alone found none of them.
- **The fighter picker** (2026-12-23), after the player search and logged out too, is the Skins page's (`pages/skins/fighter.tsx`): stock icons in a popover, an X back to All. It lists the sets somebody played the fighter in, each whole. A mod's form of a P+ fighter counts as it (`game_characters.ts` `isCharacter`); a mod's own fighters can't be picked. The server doesn't store characters, so the matches come from the replays on this computer (`useCharacterGames`, the newest 2,000 games) and a set with no games here isn't listed. The server is then asked for those sets alone, 20 at a time (`GET /v1/me/matches?matches=`), so their rows keep the score, rating change and rank badges. A room's best-of set comes with all its games; a run of single room games has only the ones with the fighter. In Favorites, Spectated and logged out the filter is on the games here. With one player tagged too, the head-to-head counts the matches here with them that the fighter was played in. No new strings.
- **The replay count** ("1,234 replays found.", the Replays page's string over its list) sits beside the title: every game the launcher has indexed from the replay folders (`versionCounts` summed, after the folders are indexed), counted again when the window regains focus and after a delete. The new page left it out at first.
- **Replays' file browser is removed** (`replay_browser.tsx`, the folder dropdown, the query-language search, the sorts, Hide short games, the folder tree and `play_from_list.ts`), and so is Match history's "Show N games" jump.
- **The replays module** (`L/src-tauri/crates/replays`): a game's `FileResult` carries `sessionId` and `gameNumber` and a player's `userId` (left out when the replay has none); a new `listGames` channel answers the games some filters keep, newest first, at most 2,000, and no later call cuts it short (`searchGames` drops any search a newer one overtakes, and the page asks several at once). The golden files were recorded from the TypeScript launcher, so their checks leave out of ours the keys added since (`tests/common/mod.rs` `ADDED_SINCE_RECORDING`) and the `listGames` channel; `record_mapper.rs`'s own tests cover the new keys.
- The only new strings are the page's name and the games' numbers (G1, G2...). Match history's column titles and "Show N games" strings went with the table.
