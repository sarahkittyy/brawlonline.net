# Tournament API

One optional, read-only call for a tournament site that runs its brackets on Brawl Online: given
the event's connect codes, the Direct and room matches among those players, each game's reports,
and which of them are in a room right now. The site reports sets from it instead of players
copying results by hand, and starts no-show timers for the right player. Code:
`server/crates/accounts/src/tournament.rs`; tests: `server/crates/e2e/tests/tournament.rs`.

It writes nothing. It reads `users`, `mm_matches`, `game_reports` (the rows a player's own match
history is built from) and mm's status snapshot. Ranked, Unranked and the 2v2 queue are never listed.

## Turning it on and off

**Off by default**: with `TOURNAMENT_API_TOKEN` unset or empty, `/v1/t/games` answers 404, with or
without a token. To turn it on: `admin gen-secret`, set the output as `TOURNAMENT_API_TOKEN` in
accounts' env file, restart accounts. To turn it off or rotate it: unset or change it, restart. The
site sends `Authorization: Bearer <token>` from its server only. The check is the bot feed's
(`global_chat::bearer_is`, constant time), done before the query is read: 401 for a missing or
wrong token, then 429 after 5 a minute or 20 an hour from one IP (the right token is never locked
out); 120 calls a minute and 3,000 an hour with it. Errors: 400 `invalid_query`, `invalid_code`,
`too_many_codes`, `invalid_since`, `since_too_old`, `invalid_cursor`.

## `GET /v1/t/games?codes=CODES&since=TIME[&cursor=]`

- `codes`: the event's connect codes, comma separated (`#` as `%23`), at most 512. Only matches
  whose players are **all** among them are listed, so a whole event is one call per poll.
- `since`: RFC 3339 (`+` as `%2B`), at most 48 hours ago, inclusive. A match is listed when it was
  made or one of its players reported a game at or after `since` (matches made more than 12 hours
  before `since` are not looked at).

```json
{
  "asOf": "2026-12-17T20:05:00.123456Z",
  "unknownCodes": [],
  "matches": [{
    "matchId": "mode.direct-…", "mode": "direct", "game": null,
    "createdAt": "…", "updatedAt": "…", "codes": ["ANN#1", "BEN#2"], "ports": null, "teams": null, "room": null,
    "games": [{
      "id": "mode.direct-…/1", "gameIndex": 1, "winnerCodes": ["ANN#1"],
      "reports": [
        {"by": "ANN#1", "at": "…", "winnerCode": "ANN#1", "stageId": 33, "durationFrames": 7200,
         "players": [{"connectCode": "ANN#1", "characterId": 7, "stocksRemaining": 2, "damage": 30.0}, …]},
        {"by": "BEN#2", "at": "…", "winnerCode": "ANN#1", …}]
    }]
  }],
  "nextCursor": null,
  "inRooms": [{"connectCode": "CYY#3", "roomCode": "PBJN", "status": "waiting", "host": true}]
}
```

- A match with `games: []` is a pairing: the players found each other and nothing is reported yet.
- `room` (room matches): code, mode (`1v1`, `ffa`, `teams`), published ruleset (`code`, `name`,
  `version`, `link`) and set (`id`, `bestOf`), as in `GET /v1/me/matches`. `ports` and `teams`
  follow `codes`. `game` is the build when it was a mod of P+.
- `reports`: every player's report as stored, oldest first, each player's `uid` replaced by their
  connect code. Each client reports its own view of the game, so the facts can differ.
- `winnerCodes`: the match history's own reading (`history.rs`): for Direct, the winner every
  report names (`ranked::count_wins`); for a room, the first places more than half the reports
  give (`room_places`, `room_wins`). Empty when the reports disagree or it was a draw; one report
  is enough. Deciding a set, and what to do with a disagreement, stays the site's.
- **Doubles**: the site checks that `teams` split the players as its bracket says. A teammate who
  left mid-game has no place, so they are missing from `winnerCodes` even when their team won.
- `inRooms`: the named players who are in a room right now (mm's snapshot, refreshed about every
  second), so a site can tell which player of a set is missing. Null when mm can't be read.
- `unknownCodes`: codes nobody has (a site's check of entrants' codes).

**Polling.** Matches come oldest `updatedAt` first, at most 200 a page; when there are more,
`nextCursor` is set: ask again with the same query plus `cursor`. Pages are cut by match in
(`updatedAt`, match id) order, so equal times are never skipped. Poll with `since` = the previous
answer's `asOf` minus 60 seconds: a report is stamped when its transaction starts, so one that
committed just after a poll can carry an earlier time. A match comes again whenever it changes or
falls in the overlap: keep the latest copy of each `matchId` (and each game's `id`).

## What a token holder can see

The token can name any players, not only an event's entrants: for those players, which Direct and
room matches they had among themselves in the last 48 hours, every game's reported facts
(characters, stages, stocks), and whether they are in a room now. Game facts are returned whatever
"Let others stream my games" says; that setting is about watching a game, and this API streams
nothing. Matches with anyone not named are never listed.
