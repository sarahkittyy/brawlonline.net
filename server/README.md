# Brawl Online backend

Accounts, connect codes, and Direct and Unranked matchmaking for Brawl Online, the Project+ rollback client. Phase 1 goal: two friends log in, get connect codes and connect to each other by code, the way Slippi's Direct mode works. Phase 3 (started): strangers meet through Slippi's Unranked queue. Phase 4: Ranked, best-of-three sets rated with Elo (see "Ranked"). Design: `docs/backend-design.md` (sections 1-4 and 7).

| Crate | What it is |
|---|---|
| `crates/accounts` | HTTP service (axum + sqlx): open sign-up with email verification, login, sessions, password reset, connect codes, play keys, the data for `user.json`, Slippi's users-rest endpoint. |
| `crates/mm` | Matchmaking server: ENet over UDP 43113, speaking Slippi's `create-ticket` / `get-ticket-resp` JSON protocol. Direct, Unranked and Ranked (rating band); per-mode stage lists. Rooms and the online count (`docs/rooms-protocol.md`), with a loopback status listener for accounts. End-to-end encrypted chat relay for rooms and matches (`docs/chat-protocol.md`). |
| `crates/admin` | Admin CLI: users, password resets, bans, account deletion, chat reports. |
| `crates/mmclient` | Ticket client library and CLI that behaves like Slippi's `SlippiMatchmaking.cpp`, plus a room client (`online`, `room`). For tests, ppharness and game-integration work. |
| `crates/common` | Shared code: connect-code and display-name rules, the mm message types, play keys, rate limiter, migrations, the chat types, crypto and text cleaner (`chat.rs`). |
| `crates/e2e` | End-to-end tests (Postgres + both services + fake game clients). |
| `crates/fakesmtp` | A tiny in-process SMTP server for tests (records what it receives, counts connections). |
| `migrations/` | Postgres schema (applied by `accounts` on start, or `admin migrate`). |
| `config/rulesets.json` | Per-mode rules: the stage list sent in `get-ticket-resp` (P+'s legal stages), items, stocks/timer. See "Rulesets and stage lists". |
| `deploy/` | systemd units, Caddyfile, env examples, backup notes for the OVH box. |
| `tools/c-enet-interop/` | Manual check against Slippi's own C ENet. |

Parts of `common` are derived from [openmelee](https://github.com/panchaea/openmelee) (GPL-2.0): the message shapes and test fixtures, and the Shift-JIS + NFKC decoding of codes. The workspace is GPL-2.0-or-later.

## Running locally

Needs Rust 1.85+ and a Postgres: Docker (for Postgres only; the services run as plain processes) or the portable Postgres below.

### Windows (PowerShell)

```powershell
cd D:\code\pm_rollback\server
docker compose up -d --wait                  # Postgres 16 on 127.0.0.1:54329
Copy-Item .env.example .env
cargo run -p admin -- gen-secret             # paste into PLAY_KEY_SECRET in .env
cargo build --workspace
# two terminals:
.\target\debug\accounts.exe                  # http://127.0.0.1:8080, runs migrations
.\target\debug\mm.exe                        # udp 0.0.0.0:43113
```

### Linux / macOS / Steam Deck

```sh
cd server
docker compose up -d --wait
cp .env.example .env
sed -i "s/^PLAY_KEY_SECRET=.*/PLAY_KEY_SECRET=$(cargo run -q -p admin -- gen-secret)/" .env
cargo build --workspace
./target/debug/accounts &
./target/debug/mm &
```

Without Docker, point `DATABASE_URL` at any Postgres 14+ database you own.

**Portable Postgres (Windows, no install, no Docker).** When Docker Desktop is broken, the EDB "binaries" zip runs from any folder without touching the system or WSL. The ppharness online tests use it automatically when it is at `run/postgres-portable/pgsql`:

```powershell
# once: https://get.enterprisedb.com/postgresql/postgresql-16.10-1-windows-x64-binaries.zip
# extracted to D:\code\pm_rollback\run\postgres-portable (pgAdmin, StackBuilder and doc can be deleted)
$pg = "D:\code\pm_rollback\run\postgres-portable\pgsql\bin"
"pp-dev-password" | Out-File -Encoding ascii pw.txt
& $pg\initdb -D pgdata -U pp -A scram-sha-256 --pwfile=pw.txt -E UTF8 --no-locale; Remove-Item pw.txt
& $pg\pg_ctl -D pgdata -l pg.log -o "-p 54329 -h 127.0.0.1" -w start   # same URL as the compose service
# ... cargo test --workspace / the services ...
& $pg\pg_ctl -D pgdata -m fast -w stop
```

With another port, set `TEST_DATABASE_URL=postgres://pp:pp-dev-password@127.0.0.1:<port>/postgres` for `cargo test` (the e2e tests create and drop their own databases).

Every setting is an environment variable (or a flag; `--help` lists them). The binaries load `.env` from the current directory. With `MAILER=stdout` (the default when `RESEND_API_KEY` is empty) emails are printed instead of sent, so the verification link appears in the accounts terminal. `MAILER=file` appends them to `MAIL_FILE` as JSON lines. `MAILER=smtp` sends through a real provider (see "Email providers").

### Try it end to end

```sh
# 1. Sign up (open to everyone); the verification link is printed by accounts (MAILER=stdout)
curl -s localhost:8080/v1/auth/signup -H 'content-type: application/json' \
  -d '{"email":"alice@example.test","password":"a long password","displayName":"alice"}'
#    -> {"sessionToken": "...", "user": {...}}
curl -s "localhost:8080/verify-email?token=..."

# 2. Pick the code prefix; the server appends #N
curl -s localhost:8080/v1/me/netplay -H "authorization: Bearer $SESSION" \
  -H 'content-type: application/json' -d '{"codeStart":"alic"}'

# 3. Write user.json exactly as the launcher would
curl -s localhost:8080/v1/me/user-json -H "authorization: Bearer $SESSION" > alice.user.json

# 4. Do the same for bob, then search for each other
cargo run -p mmclient -- search --user-json alice.user.json --code BOB#123 --punch &
cargo run -p mmclient -- search --user-json bob.user.json --code ALIC#456 --punch
```

Both print a JSON result with `"status":"matched"`, the full `get-ticket-resp`, the peer address chosen with Slippi's LAN rule, and (with `--punch`) whether a P2P ENet connection from the same port succeeded.

## Accounts API

JSON in and out. Errors are `{"error": {"code": "...", "message": "..."}}`. Authenticated endpoints take `Authorization: Bearer <sessionToken>`. Names mirror the Slippi launcher's GraphQL operations.

| Endpoint | Slippi equivalent | Notes |
|---|---|---|
| `POST /v1/auth/signup {email, password, displayName}` | `createUserNew` | 201 with a session. Open to everyone. Sends a verification email. 409 `email_taken`; 429 when a limit below is reached. |
| `POST /v1/auth/login {email, password}` | `signInWithEmailAndPassword` | `{sessionToken, user}`. Sessions slide for 90 days. |
| `POST /v1/auth/logout` | | |
| `POST /v1/auth/verify-email {token}`, `GET /verify-email?token=` | Firebase verification | The GET is the page the email links to. |
| `POST /v1/auth/verify-email/resend` | | Rate-limited (see below). |
| `POST /v1/auth/password-reset/request {email}` | Firebase reset | 202 whether or not the account exists (429 only from the per-IP and per-address limits). Emails a 1-hour link. |
| `POST /v1/auth/password-reset/confirm {token, newPassword}`, `GET/POST /reset-password` | | The page is the emailed link's form. Rotates the play key and ends all sessions. |
| `POST /v1/auth/change-password {currentPassword, newPassword}` | | Same rotation; returns a new session. |
| `POST /v1/auth/change-email {email}` | | The launcher's "Wrong email? Change email" (a typo at sign-up), only while the email is not verified (else 409 `already_verified`). Voids the verification and reset links mailed to the old address, and emails the new one a verification link (the resend's limits). Returns the user. 409 `email_taken`, 400 `same_email`. |
| `GET /v1/me` | `getUser` | Includes `playKey` and `userJson` once the email is verified and a code is set. |
| `POST /v1/me/netplay {codeStart}` | `userInitNetplay` | Assigns the connect code (once). A code start the slur filter flags gets a kind one (below). |
| `POST /v1/me/rename {displayName}` | `userRename` | A name the slur filter flags is stored as a kind one (below). 403 `rename_locked` while `admin user lock-name` holds the account. |
| `POST /v1/me/accept-rules {num}` | `userAcceptRules` | |
| `GET /v1/me/user-json` | launcher `user.json` | Exactly `{uid, playKey, connectCode, displayName, latestVersion}`. |
| `GET /v1/me/matches?mode=all\|ranked\|unranked\|rooms&limit=&before=` | | The player's match history, newest first (see "Match history"). `{matches: [{matchId, mode, createdAt, status, ranked, players: [{uid, displayName, connectCode, wins, ratingBefore, ratingAfter, ratingChange, port, team, place}], winner, endReason, room}], next}`. `mode` is `ranked`, `unranked`, `direct` or `room`; a room's game has `room: {code, mode}` (`1v1`, `ffa`, `teams`) and each player's `port` (slot), `team` (team battles: 0 red, 1 blue, 2 green) and `place`, all null for the other modes. `limit` 20 by default, at most 50; `before` is the previous page's `next`. |
| `GET /user/{uid}?additionalFields=chatMessages,rank` | users-rest | Public, as on Slippi. Default chat messages; `rank.ratingOrdinal` is the Elo rating (1400 before the first set), `rank.ratingUpdateCount` the rated sets, `rank.position` the leaderboard position (null before the first rated set), `rank.rankedPlayers` the players on the leaderboard. No daily placements. |
| `POST /v1/ranked/report-game {uid, playKey, matchId, gameIndex, winner, stageId, durationFrames, players}` | `reportOnlineGame` | Play key, as mm's ticket. One client's result of one game (`winner` a uid, null for a draw) of a Ranked, Unranked or Direct match or a room's game. A room game's `players` are every player of the game, `{uid, port, characterId, stocksRemaining, damage, place, team}`, or `{uid, port, left: true}` for one who left it. Idempotent; another winner for the same game is 409. Answers the set's state (below); Unranked, Direct and room games are stored for the history and never rated (status always `ASSIGNED`, `rating` null, `wins` per player by winner). |
| `POST /v1/ranked/report-leave {uid, playKey, matchId, kind, beforeStageSelect?, early?, cause?}` | `reportOnlineMatchStatus(abandoned)` | `kind`: `left` (this player left the set), `opponent_left`, `match_quality` (the game was aborted for its match quality), or `ping_declined` (the set ended in its ping check, before game 1). `beforeStageSelect` (with `left`): the player's game had not been sent to the set's stage select yet. `early` (`opponent_left`, `match_quality`): it came in the set's first 15 s or after a first game that was poor from its start (missing: taken as early). `cause` (`match_quality`): `self` (this PC missed its own frame schedule), `peer` or `link`. |
| `GET /v1/ranked/result?matchId=&uid=` | `getRankedMatchPersonalResult` | Public. `{matchId, status, players, wins, winner, reason, rating: {before, after, change, setsPlayed} \| null}`. |
| `GET /v1/ranked/leaderboard?limit=&after=&q=&game=&changes=` | | Public. `{entries: [{position, uid, displayName, connectCode, rating, setsPlayed, wins, losses, positionChange}], next, total}` (see "Leaderboard"). `limit` 50 by default, at most 100; `after` is the previous page's `next`; `q` searches names and connect codes; `changes=false` leaves `positionChange` null and skips its query (the website). |
| `GET /v1/profiles/<id>` | | Public. A player's profile by uid or connect code (`abcd-123`, `ABCD%23123`): `{uid, displayName, connectCode, link, ranked: {rank, rating, setsPlayed, setsToPlace, wins, losses, position, rankedPlayers}, mains, country, socials: [{platform, handle, display, url}], showCountry, showMain}`; `rating`, `rank` and `position` null while placing. 404 for nobody and for a banned account. docs/design/profiles.md. |
| `GET /profile/<code>` | | Public HTML: the profile's web page (`brawlonline.net/profile/abcd-123`), the same for people, search engines and link previews (og: tags, the rank badge as the image, the tier's colour). Other spellings and the uid redirect (308) to it; unknown and banned: a `noindex` 404 page. |
| `GET /profile/profile.css`, `GET /assets/<path>` | | The profile page's own files (stylesheet, flags, rank badges, font) from `WEBSITE_DIR`, for a server with nothing in front of it (staging sets it to its checkout's `website/`). Unset in production: nginx serves the site and never sends these here. 404 without it, and for any path with `..`, a hidden name or another kind of file. |
| `PUT /v1/me/profile` | | Session. `{mains?, country?, socials?, showCountry?, showMain?}`: each field sent replaces what is stored (`docs/design/profiles.md` §7). `mains`: character keys (`common::profile::CHARACTERS`), the primary first, at most 36, no repeats; `country`: a flag-icons code or null; `socials`: `{discord\|twitter\|twitch\|youtube\|tiktok\|instagram: text}`, a username, `@username` or a link to the account, stored as its handle (blank or null removes it; a slur is refused). 400 `invalid_profile` with a message for the player; 403 `socials_locked` for a new or changed social while `admin user lock-socials` holds the account (removing one is allowed; sent unchanged, the rest still saves; `POST /v1/me/twitch/connect` is refused the same way). Answers the profile. 30 a minute per account. |
| `GET /v1/rooms` | | Session auth. Players online and the public rooms for the launcher's Home page, read from mm's status listener (`MM_STATUS_URL`) and cached 1 s: `{online, rooms: [{code, host, players, openSlots, mode, status, names, uids, countries, joinable, name}], queues: {unranked, ranked}, updatedAt, yourRoom}`; `uids` and `countries` by slot as `names` (a player's flag when they show it beside their name, else null). `yourRoom`: the caller's room (`{kind, code, host, name}`), private ones too. 503 `mm_unavailable` when mm does not answer. See `docs/rooms-protocol.md`. |
| `PUT /v1/me/room-name {kind, name}` | | Session auth. The name of the rooms the account hosts (`kind` `pplus` or `mods`, each its own; `name` null or empty: none), kept for its next rooms of that kind; mm renames the room it hosts within seconds (its account poll). Spaces are trimmed and runs of them made one; at most 32 characters, no control or invisible reordering characters (400 `invalid_room_name`). A name the slur filter flags is stored as a kind one (below); the answer `{kind, name}` is what was stored. 10 per minute, 60 per hour. |
| `GET /v1/friends` | | Session auth. `{friends, incoming, outgoing}`: the caller's friends (by name) and the friend requests to and from them (newest first), each `{uid, displayName, connectCode, country?, main?, since}` (`docs/design/friends.md`). |
| `POST /v1/friends/requests {to}` | | Session auth. Asks a player to be friends: `to` a connect code, a profile address or link, or a uid. `{status: "sent" \| "friends", player, friends, incoming, outgoing}` (`friends`: they had asked too). 404 `no_player`, 400 `invalid` (yourself), 409 `ignoring` / `friends_full` (500) / `too_many_requests` (100 waiting), 429. The other player's launcher gets `friends {change: "request"}`, unless they ignore the sender. |
| `POST /v1/friends/requests/{uid}/accept`, `.../decline`, `DELETE /v1/friends/requests/{uid}`, `DELETE /v1/friends/{uid}` | | Session auth. Accept a request (404 `no_request`), decline it (nobody is told), take back your own, end a friendship. Each answers the lists. |
| `GET /v1/me/ignores`, `PUT` / `DELETE /v1/me/ignores/{uid}`, `POST /v1/me/ignores/import {uids}` | | Session auth. The ignore list on the account, `{ignored, imported}` (at most 500). Ignoring a friend ends the friendship. `import`: the launcher's one upload of its install's list; once done it changes nothing. |
| `/v1/admin/...` | | The launcher's admin tools (2026-11-12, `crates/accounts/src/admin.rs`): Session auth with `role = 'admin'` only (401 logged out, 403 `not_admin` for anyone else). `GET players?q=` (accounts with a code: the 500 most recently seen by their sessions, or up to 100 whose name or code contains `q`; `{players: [{uid, displayName, connectCode, country?, main?, banned}]}`), `GET users/<uid>` (`{uid, displayName, connectCode, muted, nameLocked, socialsLocked, socials: [{platform, display}], banned, admin}`; `socials` as the profile shows them, Twitch the connected one), `PUT users/<uid>/muted {muted}` (`admin mute`/`unmute`), `PUT users/<uid>/banned {banned}` (a permanent `admin user ban`, or unban; muting or banning an admin account is 403 `target_admin`), `PUT users/<uid> {displayName?, connectCode?, nameLocked?, socialsLocked?, clearSocials?}` (`user rename`, `set-code`, `lock-name`/`unlock-name`, `lock-socials`/`unlock-socials`, `clear-socials` in one transaction; another account's code is 409 `code_taken`), `GET codes?code=` (who has a code: `{code, uid, displayName}`), `PUT rooms/<code>/name {name}` (an open P+ or Brawl Mods room, as `admin room rename`; 404 `unknown_room`). Each change is audit-logged with the CLI's action names and actor `launcher:<admin uid>`. An admin's public profile has `dev: true` (the launcher and the profile page show a purple `</>`). |
| `POST /v1/bug-reports {description, launcherVersion, platform}` | | The launcher's bug button (see "Bug reports"). Session auth optional: with a valid session the report carries the account, without one (or with a dead one) it is anonymous. 201 `{id, uploadToken}`. |
| `PUT /v1/sd-cards/{root}/listing` | | Session auth. An Other Games room card's listing as the body (the host's launcher, when it hosts a game with an SD card; docs/design/brawl-mods.md §6.5): stored once per root after checking that its canonical manifest hashes (BLAKE2b-256) to `root` and its file list is well formed. 201 stored, 200 already there; 400 `bad_root` / `bad_listing`; 413 over `SD_LISTING_MAX_BYTES` (64 MiB); 507 over `SD_LISTINGS_MAX_TOTAL_BYTES` (4 GiB). Listings unused for 90 days are deleted at the next upload. |
| `GET /v1/sd-cards/{root}/listing` | | Session auth. The listing (`application/octet-stream`), for a joiner's launcher to say what differs before Dolphin starts; 404 when there is none. |
| `PUT /v1/bug-reports/{id}/logs` | | The report's logs zip as the body, `X-Upload-Token: <uploadToken>`. Once per report, within an hour of it. 204; 404 wrong token, unknown, already sent or too late; 400 `not_a_zip`; 413 `too_large`; 507 `storage_full`; 503 `storage_unavailable` when the folder can't be written. |
| `GET /healthz` | | `ok` if Postgres answers. |

Rules:
- **Connect codes**: the user picks 2-4 letters (`/^[a-zA-Z]+$/`, stored uppercase). The server appends `#N`, the lowest free number from a random start in 1-999, falling back to 1000-9999 only if all 999 are taken and the code stays at most 8 characters (so a 4-letter prefix never gets 4 digits). Codes are unique and immutable (`admin user set-code` for the one approved change). Codes typed in-game are matched case- and width-insensitively, and leading zeros in the number are ignored (`ＡＢ＃００７` = `AB#7`).
- **Display names**: 1-15 characters of printable ASCII, Hiragana or Katakana, without `\` or `` ` `` (the Slippi launcher rule).
- **Slurs** (`crates/accounts/src/slur_filter.rs`, 2026-10-26; rules in the database since 2026-11-12): every display name at sign-up and rename, every code start, every room name (`PUT /v1/me/room-name`; a late replacement's audit action is `user.room-name`; `slur-scan` does not check room names) and every social media username (refused, not replaced) is checked against the rules in `name_filter_rules` that are on. Since 2026-10-31 they catch racial and ethnic slurs and the rape and pedophile words, not profanity, other sexual words or other insults (left to the admins). The rules, the prompt and its words are private: they live only in the database and are edited with `admin filter` (below); the repository has none (before 2026-11-12 the prompt was in `slur_filter.rs`, so older commits still have it). Four kinds: `ai`, a system prompt to a small LLM on DeepInfra (`DEEPINFRA_API_KEY`; `SLUR_FILTER_MODELS`, default `mistralai/Mistral-Small-3.2-24B-Instruct-2506`, chosen on prod's names on 2026-10-26; with a comma-separated list every model must say YES), which answers YES or NO; `word`, found anywhere in the folded text (lowercase; `0 1 ! | 3 4 @ 5 $ 7 + 8 9` read as `o i i i e a a s s t t b g`; everything but letters left out, so `x.Y_z 1` is `xyzi`); `regex`, case-insensitive, on the text as typed and folded; `allow`, an exact text (any case) never flagged, the fix for a false positive. A text is flagged when no `allow` rule matches and a `word` or `regex` rule matches (no model asked) or an `ai` rule gets YES. accounts reads the rules every 30 s. The model's answers are kept per prompt (`name_filter_answers`, keyed by a hash of the models and the prompt), so the same text is never asked twice with one prompt, by accounts, `filter test` or `slur-scan`. About 275 tokens a check (US$0.00002), ~0.8 s: asking about every distinct name, code start, room name and social media username on prod (~9k, 2026-11) costs about US$0.20 per new prompt and some minutes; words, regexes and allows cost nothing. A flagged text is stored as a kind name instead ("happy friend", "whimsy and love", ...) or a kind code start (`JOY`, `LOVE`, ...); the player is not told why. The request waits for the answer (5 s at most); when DeepInfra or the database fails the text is stored as typed and checked again in the background after 30 s, 2, 10 and 60 minutes, replaced only if the account still has it. Every replacement is in `audit_log` (actor `slur-filter`, `detail` `{from, to, reason: "slur"}`, `"racial slur"` before 2026-10-31; actions `user.signup_name`, `user.rename`, `user.set_code`, `user.room-name`; the immediate ones since 2026-10-28) and in the journal (`slur replaced`); `admin user slur-log` lists them. Late replacements reach the launcher and rooms within seconds, as an admin rename. With no rules on, nothing is flagged; without the key, `ai` rules are skipped. `admin user slur-scan` checks the existing accounts. The filter never locks anyone; `admin user lock-name` does, by hand.
- **Passwords**: 8-256 characters, Argon2id with m = 64 MiB, t = 3, p = 1.
- **Rate limits** (in memory, per process; `common::ratelimit` and `accounts::Limits`). Sign-up is open to everyone, so every path that sends an email is limited, and neither one client nor one kind of email can use up the email quota (Brevo's free plan: 300 a day). The client IP is the last `X-Forwarded-For` entry behind the proxy, and an IPv6 /64 counts as one address. A refusal is 429 `rate_limited` with `Retry-After`.

  | What | Key | Limit |
  |---|---|---|
  | Login | IP, and email | 5 per minute, 20 per hour (a successful login clears the email's count) |
  | Sign-up attempts, valid or not | IP | 5 per minute, 20 per hour |
  | Accounts created (each sends one verification email) | IP | 3 per hour, 10 per day. A taken email is refused (409) before this count |
  | Verification email resends and email changes | account | 1 per minute, 3 per hour, 5 per day |
  | Password-reset requests | IP | 5 per minute, 20 per hour |
  | Password-reset emails | address | 1 per minute, 3 per hour, 5 per day |
  | Verification emails (sign-ups, resends, email changes), all clients | global | 2/3 of `MAIL_DAILY_LIMIT` per 24 h (60 with 90). After that, sign-up and resend answer 429 "Too many sign-ups right now", so no account is created whose email cannot go out |
  | Password-reset emails, all clients | global | the other 1/3 (30 with 90). After that, the request still answers 202 (no account enumeration), no email is sent, and accounts logs a WARN |
  | Password change | account | 5 per minute, 20 per hour |
  | Leaderboard pages | IP | 30 per minute, 600 per hour |
  | Match history pages | account | 60 per minute |
  | Room list (`/v1/rooms`) | account | 60 per minute |
  | Room names (`/v1/me/room-name`) | account | 10 per minute, 60 per hour |
  | Friend requests (`POST /v1/friends/requests`; refused ones before the limit don't count) | account | 10 per minute, 30 per hour |
  | Rulesets published (`POST /v1/rulesets`; never deleted, so this bounds the store) | account | 10 per hour, 30 per day. Refused (invalid, unchanged) publishes don't count |
  | Ruleset lookups by code and public list pages (`GET /v1/rulesets/<code>`, `GET /v1/rulesets`, public; one count) | IP | 60 per minute, 1,000 per hour |
  | Profiles (`GET /v1/profiles/<id>` and the `/profile/<code>` page; one count) | IP | 60 per minute, 1,000 per hour |
  | Profile changes (`PUT /v1/me/profile`) | account | 30 per minute, 300 per hour |
  | Blog pages (`/blog`, `/blog/<slug>`; not their images and videos) | IP | 120 per minute, 2,000 per hour |
  | Own ruleset calls (drafts, hide, remembered ruleset, lists) | account | 120 per minute |
  | mm tickets | account | 1 per 2 s |
  | mm `hello` (online connection) | account | 10 per minute |
  | Rooms created / join attempts | account | 5 per minute and 30 per hour / 10 per minute and 60 per hour |
  | Room requests | online connection | 40 per 10 s |
  | Chat messages (`chat-send`) | account | 5 per 5 s and 30 per minute |
  | Global chat lines (`POST /v1/social/chat`) | account | 5 per 5 s and 30 per minute |
  | Chat group keys, leaves and rejoins (`chat-key`, `chat-leave`, `chat-rejoin`) | account | 10 per 10 s |
  | Chat reports | account | 5 per hour |
  | Bug reports (`POST /v1/bug-reports`) | IP | 5 per hour, 20 per day. Each can carry one zip of up to `BUG_REPORT_MAX_LOGS_BYTES` |
  | SD card listings, upload (`PUT /v1/sd-cards/<root>/listing`) | account | 30 per hour, 100 per day |
  | SD card listings, fetch (`GET /v1/sd-cards/<root>/listing`) | account | 60 per hour, 300 per day |
  | Skin catalog files (`GET /v1/skins/files/<sha256>`; docs/design/skins-sync.md) | account | 1,500 per hour, 6,000 per day |
  | Skin catalog list (`GET /v1/skins/catalog`) | account | 300 per hour |
  | Skin requests (`POST /v1/skins/requests`) | account | 20 per day |

  Worst case for one IP: 10 verification emails a day. For one inbox: 1 + 5 verification emails (one account per address) and 5 reset emails a day. The two global shares add up to `MAIL_DAILY_LIMIT`, so accounts never sends more than that per UTC day. Set it below the provider's quota, with room for `admin user reset-password --send-email` (a separate process with its own count).
- **Email**: an SMTP provider (`MAILER=smtp`), Brevo's HTTP API (`MAILER=brevo`) or Resend's (`MAILER=resend`) in production, with a daily cap per process (`MAIL_DAILY_LIMIT`, default 90, split as above). A `Mailer` trait has SMTP, Brevo, Resend, stdout, file and in-memory implementations, and `mail::from_config` is the one place that picks one: `accounts` and the admin CLI's `reset-password --send-email` build their mailer from the same settings. Tests only use the in-memory and file mailers, plus the SMTP client against a local fake server (`crates/fakesmtp`) and the Brevo and Resend clients against local fake HTTP servers.

## Email providers

`MAILER=smtp` sends through any provider's SMTP submission server with [lettre](https://lettre.rs) and rustls (no OpenSSL). Each email is a `multipart/alternative` message with the same text and HTML parts the Resend mailer sends, a `Message-ID` on the `MAIL_FROM` domain, and one connection per email.

| Setting | Default | Meaning |
|---|---|---|
| `MAILER` | `stdout` (`resend` when `RESEND_API_KEY` is set, else `brevo` when `BREVO_API_KEY` is set) | `smtp`, `brevo`, `resend`, `stdout` or `file` |
| `MAIL_FROM` | `Brawl Online <noreply@brawlonline.net>` | Sender. Its domain must be verified at the provider |
| `SMTP_HOST` | (required) | The provider's SMTP host |
| `SMTP_PORT` | 587 (465 with `SMTP_TLS=tls`) | |
| `SMTP_USERNAME`, `SMTP_PASSWORD` | unset | Both or neither. Never logged (`Debug` prints `Secret(<redacted>)`) |
| `SMTP_TLS` | `starttls` | `starttls`: plain connect, then STARTTLS, which is required (a server without it is an error; credentials never go out unencrypted). `tls`: TLS from the first byte (port 465). `none`: no encryption, refused unless `SMTP_HOST` is `localhost`, `127.0.0.1` or `::1` (local test servers only) |
| `SMTP_TIMEOUT_SECS` | 15 | Limit for one whole send, connect to QUIT |

Configuration mistakes (no host, username without password, invalid `MAIL_FROM`, `none` with a remote host) stop `accounts` at start and `admin --send-email` before it issues a token. A failed send is logged by accounts as one `ERROR` line naming the server and the provider's answer, for example `sending verification email failed: smtp smtp-relay.brevo.com:587 (starttls): permanent error (535): 5.7.8 Authentication failed`, or `... no answer within 15 s`. At start accounts logs `mail=smtp <host>:<port> tls=Starttls auth=true` (never the username or password).

`MAILER=brevo` sends through Brevo's transactional email HTTP API instead of SMTP: `POST https://api.brevo.com/v3/smtp/email` with the header `api-key: $BREVO_API_KEY` and `sender{name,email}` (from `MAIL_FROM`), `to[{email}]`, `subject`, `textContent` and `htmlContent` (the same content as the other mailers), 15 s timeout. `BREVO_API_KEY` is an API v3 key (`xkeysib-...`), not an SMTP key; Brevo can restrict a key to authorised IP addresses, in which case it only works from the production box. `BREVO_API_URL` exists for tests against a local fake. Errors read `brevo <url> returned 401 Unauthorized: {"code":"unauthorized","message":"Key not found"}`; the key is never logged.

**Switching providers** is a settings change only: set `MAILER=smtp` and the `SMTP_*` values (or, for Brevo's API, `MAILER=brevo` and `BREVO_API_KEY`), then restart accounts. Example submission servers, all STARTTLS on 587 (**verify in provider docs**; hosts, ports and login schemes change):

| Provider | `SMTP_HOST:SMTP_PORT` | Login |
|---|---|---|
| Brevo | `smtp-relay.brevo.com:587` (verify in provider docs) | the account's SMTP login and an SMTP key (Brevo's SMTP & API settings) |
| SMTP2GO | `mail.smtp2go.com:587` (verify in provider docs) | an SMTP user created in SMTP2GO |
| Mailjet | `in-v3.mailjet.com:587` (verify in provider docs) | API key as username, secret key as password |
| Postmark | `smtp.postmarkapp.com:587` (verify in provider docs) | the server API token as both username and password |

**DNS for the sending domain** (`brawlonline.net`). Every provider asks you to verify the domain and shows the exact records in its dashboard; add those, not values from here. In general:

- **SPF**: one TXT record on the domain, `v=spf1 include:<provider's SPF domain> ~all`. A domain has exactly one SPF record: when switching or adding providers, edit the existing record's `include:` list instead of adding a second record. Some providers cover SPF with a return-path (bounce) subdomain CNAME instead of an `include` on the apex; follow their dashboard.
- **DKIM**: a TXT or CNAME record at `<selector>._domainkey.brawlonline.net` with the provider's public key. Copy it exactly; the selector is provider-specific, so two providers can coexist during a switch.
- **DMARC**: a TXT record at `_dmarc.brawlonline.net`, for example `v=DMARC1; p=none; rua=mailto:<an address you read>` to start; tighten to `p=quarantine` once reports show SPF and DKIM pass.
- In Cloudflare, these records are DNS-only (TXT and CNAME records are never proxied anyway). Some providers also ask for a verification TXT or a return-path CNAME.

Until the provider shows the domain as verified, it refuses or spam-folders mail from `noreply@brawlonline.net`. Send a test (sign up, or `admin user reset-password <your account> --send-email`) and check the headers for `spf=pass`, `dkim=pass` and `dmarc=pass`.

## Matchmaking server

Byte-compatible with Slippi's client: ENet on UDP 43113, reliable JSON packets on channel 0, three channels. Tested against Slippi's own C ENet (`tools/c-enet-interop`).

- `create-ticket` → `create-ticket-resp` (with `error` on refusal), then `get-ticket-resp` with `matchId`, `isHost`, `players[{uid, displayName, connectCode, port, isLocalPlayer, ipAddress, ipAddressLan, chatMessages[16], isBot}]`, `stages`, `items`, or with `error`.
- `search.connectCode` is the byte array the game sends (Shift-JIS, usually full-width) or plain ASCII.
- **Hole punching**: `ipAddress` is the address and port the server observed, i.e. the NAT mapping of the port the client will reuse for P2P. `ipAddressLan` is the client's reported LAN address, cleaned to `a.b.c.d:port` or `""`. Clients use the LAN address when both players share an external IP (same LAN, VPN node or CGNAT), as Slippi does; `mmclient` implements that rule.
- **Host**: the player whose uid has the lowest SHA-256 is `isHost` and port 1, so the choice is deterministic.
- **Account check**: mm reads `users` from Postgres directly (play key, ban, code), on a worker task so the ENet loop never waits on the database. That is simpler than an internal HTTP call to `accounts`: no extra authenticated endpoint, one less hop, and mm needs Postgres anyway to record matches in `mm_matches`.
- **Errors, never silence**: every refusal and timeout reaches the game as an `error` string (max 120 characters):

| Situation | Message |
|---|---|
| Party | `Party isn't available yet.` |
| Mode 3 (Teams) without a starting room the player is in | `Room not found.` / `You are not in this room.` / `The room is not starting a game.` (mode 3 is a room's game ticket, `docs/rooms-protocol.md`) |
| Direct ticket waited `MM_TICKET_TTL_SECS` (10 min) | `Search timed out: <code> did not connect within 10 minutes.` (`get-ticket-resp`) |
| Unranked ticket waited `MM_TICKET_TTL_SECS` | `Search timed out: no opponent found within 10 minutes.` (`get-ticket-resp`; Slippi's client waits forever, so the server owns expiry) |
| Bad play key (or rotated by password change or ban) | `Invalid play key. Log in again in the launcher.` |
| Unknown uid / account | `Not logged in. Log in again in the launcher.` / `Account not found. Log in again in the launcher.` |
| Banned | `This account is banned from online play.` |
| No connect code yet | `Pick a connect code in the launcher first.` |
| Malformed code / own code | `Invalid connect code` / `That is your own connect code. Enter your opponent's code.` |
| Malformed packet, unknown message | `Invalid matchmaking request` / `Unknown matchmaking request. Your game may need an update.` |
| Second search from the same account | the older ticket gets `This search was replaced by a newer one from the same account.` |
| Database slow or down (4 s) | `Matchmaking is temporarily unavailable. Try again later.` |
| Client older than `MM_MIN_APP_VERSION` | `Your game is out of date. Update to <version> to play online.` |

- **Unranked queue** (mode 1; `search.connectCode` is `[]` and ignored): first come, first served. The oldest waiting ticket is paired with a later ticket that is in its region, within the ping limit, within the Unranked rating band, not the opponent it just played (until the rematch hold) and that it did not just fail to connect to; of those, the one whose pair needed the least waiting for its ping and rating gap together, then the lowest ping (ties: arrival order). The rating is a hidden Unranked Elo (`common::unranked`, players never see it): accounts moves it after every Unranked game on the game's first report (K 160 falling to 32 over the first 30 games, no minimum change), from the player's Ranked rating at their first Unranked game, and Ranked sets do not move it after that; mm reads the Ranked rating for a player without one (`unranked_ratings`, `unranked_rated_games`, migration 0028). The band is Ranked's: ±`MM_UNRANKED_BAND` (150), widened by `MM_UNRANKED_BAND_STEP` (50) for every `MM_UNRANKED_BAND_STEP_SECS` (15 s) the longer-waiting of the two has waited, and any gap is allowed once that one has waited `MM_UNRANKED_BAND_MAX_SECS` (30 s since 2026-11-04: Unranked and 2v2 need not be strict about rating; 2v2 has its own, `MM_TWOS_BAND_MAX_SECS`, 15 s; the rating gap's part of a pair's wait is at most that too), so nobody is held back long (a very large `MM_UNRANKED_BAND` turns it off). The cap (45 s) since 2026-11-03: in the band's first two days on prod the median Unranked wait went from 10 s to 25 s and the hidden 2000+ players' from 10-12 s to 74-104 s, a quarter to a third of their searches cancelled, and they were still matched 500-900 below; on the week before, simulated, the cap brings 2000+ back to about 45 s and the median to 20 s, keeping matches with an over-80% favourite at 36% (51% with no band, 26% without the cap). Since 2026-10-31 (no hard rating limit for Unranked, only a longer wait the bigger the rating difference): replaying prod's Unranked games of 2026-10-23..31, the hidden rating picked the winner of a match's first game 80% of the time against 61% for the Ranked rating, and on that week's tickets this band cut matches with an over-80% favourite from half to about a quarter, the median wait from 4 s to 20 s and the 90th percentile from 65 s to 92 s. The `unranked ticket waiting` line has the hidden `rating`, and `matched` the pair's `rating_gap`. The answer is the same `get-ticket-resp` as Direct's, with `matchId` `mode.unranked-<time>-<n>` and the Unranked stage list. Direct and Unranked tickets never meet.
- **Ranked queue** (mode 0, `connectCode: []`): like Unranked, but the oldest ticket takes the closest-rated opponent (Elo, from `ratings`) within the rating band: ±`MM_RANKED_BAND` (150), widened by `MM_RANKED_BAND_STEP` (50) for every `MM_RANKED_BAND_STEP_SECS` (10 s since 2026-11-05, 15 s before) the longer-waiting of the two has waited, with no cap, so after about 3.5 minutes anyone on the ladder (about 1,200 points from bottom to top in November 2026) is in range. `matchId` is `mode.ranked-<time>-<n>`, the stage list is the Ranked one (the counterpick list), `starters` the five stages struck for game 1 (`config/rulesets.json` `ranked.starters`, ours; Slippi's client has them built in), and every player carries `rank {rating, updateCount}`.
- **Regions**: Slippi's tickets carry no region, ping or latency field, so the server infers the region from the ticket's source address. For the friends-only start that is a small prefix table, `MM_REGIONS_FILE` (JSON `{"na": ["203.0.113.0/24", ...], "eu": [...]}`; the longest prefix wins, everything else is `other`). Without the file there is one bucket, i.e. plain FIFO. A ticket that has waited `MM_REGION_WIDEN_SECS` (30 s) takes an opponent from any region. The region goes into `mm_matches.region` (`a+b` for a cross-region match). The design's GeoIP database (DB-IP Lite) can replace the table later without touching the queue.
- **Ping limit** (Unranked and Ranked): mm estimates a pair's round trip from distance. `MM_GEOIP_FILE` is DB-IP's free "IP to City Lite" `.mmdb` (CC BY 4.0, IP geolocation by [DB-IP](https://db-ip.com)); each ticket's address gets a latitude and longitude, and the great-circle distance becomes 55 ms + 2 × distance × 1.65 / (200 km/ms) (`crates/mm/src/geo.rs`: New York-Dallas 91 ms, New York-Los Angeles 120, New York-London 147, Los Angeles-Sydney 254). The estimate is of the ping players see in the game, fitted on 2026-10-23 to 507 prod matches' speed reports (about two thirds play at or under it); until then it was 15 ms + 2 × distance × 1.4 / (200 km/ms), which matches estimated at 80-100 ms played at 146 ms (median), so a player's 100 ms limit still paired them at 130 and more. A pair above the limit waits: `MM_PING_LIMIT_MS` (100) plus `MM_PING_LIMIT_STEP_MS` (20) for every `MM_PING_LIMIT_STEP_SECS` (20) the shorter-waiting of the two has waited, up to `MM_PING_LIMIT_MAX_MS` (200) in Unranked and `MM_RANKED_PING_LIMIT_MAX_MS` (150) in Ranked however long either waits. So a 140 ms pair waits until both have searched 40 s, a 150 ms pair 60 s and a 200 ms Unranked pair 100 s (New York-London 147 ms: 60 s; London-Dallas 181: 100 s in Unranked, never in Ranked), a closer opponent who searches meanwhile is taken instead, and a pair above the cap (Unranked: Europe-US west coast, Australia-America; Ranked also Europe-Texas, Japan-Canada) is never made. Since 2026-10-29, after a Ranked set between Alberta and Tokyo estimated at 182 ms and played at 188 (Unranked keeps a higher cap; in the 3 days before, 15% of games at 170 ms or more ended before game set, against 8% under 100). From 2026-10-27 it was +20 every 10 s up to 200 in both queues (no ping limit setting any more); from 2026-10-22 each player set their own limit in the launcher ("Matchmaking Ping Limit", 100, 150 or 200 ms, default 150, the ticket's `pingLimit`), which held European players at 150 with most of North America beyond it, and mm opened completely at 40 s (+30 every 10 s) for anyone without one. Tickets from those launchers still carry `pingLimit`; mm ignores it. The shorter wait (since 2026-10-21; before, the longer): a new search no longer takes a far opponent at once because that one has searched a while (in the week before, 60% of Unranked matches at 140-180 ms were made within 2 s of one player's search). Unranked picks the lowest estimate among the allowed tickets; Ranked still the closest rating. **Ranked's "best they'll get"** (since 2026-12-10): a pair above the limit is still made, up to `MM_RANKED_BOOST_MAX_MS` (200), whatever the newer player's wait, when the one of the two who has searched longer has searched `MM_RANKED_BOOST_WAIT_SECS` (30) and fewer than `MM_RANKED_BOOST_CLOSER` (0.5) searches by someone closer to them are expected in the next `MM_RANKED_BOOST_LOOKAHEAD_SECS` (60), at the rate the game's Ranked searches came in the last hour (none for mm's first 10 minutes; a pair within the limit is taken first). The shorter wait let a newcomer pair with someone close before a far player's 40-60 s came, so Europe rarely reached North America: in the week to 2026-12-10, 69% of European P+ Ranked searches and 32% of REX ones found a match, against 91% and 65% of North American ones. The week replayed with the rule: Europe 74% to 83% in P+ and 36% to 54% in the mods, North America unchanged at 93%, 1.8% of its matches above 150 ms. A `MM_RANKED_BOOST_MAX_MS` at or under the Ranked cap turns it off; such a pair logs "ranked pair above the ping limit". A pair with no estimate (an address the database does not place: LAN, loopback, IPv6; or no database) is never held back. mm opens a new file renamed over the old one within 10 minutes (`deploy/sarahvps2/pp-geoip-update.*` downloads it monthly). The `matched` log line has the pair's `ping_ms`.
- **Rematch hold** (Unranked and Ranked): two players who were each other's last opponent (a match made within the last 30 minutes) are paired again only once both have waited `MM_REMATCH_HOLD_SECS` (60), so anyone else searching meanwhile goes first and one who searches a minute after the other still waits a minute (2026-11-09; the longer-waiting's 60 s before). Two whose last two or more matches were with each other wait until both have waited `MM_REMATCH_REPEAT_HOLD_SECS` (300) instead (bug report #273: three Ranked sets in a row with the same opponent, each after the 60 s, as nobody else searched in that minute); a match with anyone else in between starts the count over. `MM_REMATCH_HOLD_SECS=0` turns both off (the harness does). A match neither player connected in (one searched again within 12 s of it) makes nobody a last opponent: each keeps the one before. A pair matched again within the failed-connect window (60 s) is a failed P2P connect, not a rematch, and keeps its own backoff, but only when one of the two searched again within 12 s of their match (Slippi requeues 8 s after a failed connect); later searches mean they connected and played, and the rematch hold applies.
- **Failed P2P connects**: after a match, Slippi's client tries the peer for 8 s and, on failure in 1v1, requeues with a new ticket. If the same pair searches again within 60 s of being matched, mm treats the last connect as failed.
  - Direct: it waits before re-pairing them (last match + 8 s + 5 s × failures). After the third failed connect it tells both players `Could not connect to <code> after 3 tries. A firewall or strict NAT may block it.`
  - Unranked: each of the two is paired with anyone else who is searching first. The two are paired with each other again only after the same backoff, and after the third failure not at all until 60 s have passed (no error: they keep searching).
  - A pair that searches again more than 60 s after a match (they played) is paired at once, as strangers.
- A client disconnect (the CSS cancel) removes its ticket at once. Garbage and oversized packets get an error and a disconnect; the loop never panics on input.
- **Disconnects after an answer**: after `get-ticket-resp` (or a refusal) the server waits 1 s before disconnecting the client itself. Slippi's client disconnects on its own as soon as it has the answer and waits up to 3 s for that to be acknowledged before it binds its P2P port; when both sides disconnected at the same moment, the client's disconnect was sometimes never answered (2 of 16 matches with Dolphin), which cost it 3 s of the 8 s connect window. `mmclient` reports the outcome as `mmDisconnect`.

## Rooms

2-4 players meet by a 4-letter room code (no vowels), in memory in mm (`crates/mm/src/rooms.rs`; wire types in `crates/common/src/rooms.rs`). The whole protocol, the rules, the errors, the launcher endpoint and the launcher-game hand-off are in `docs/rooms-protocol.md`. In short:

- A running, logged-in game keeps an **online connection** to mm (`hello`, then `room-*` requests; mm pushes `room-state` to every member). ENet's keepalive is the heartbeat. **Players online** = accounts with such a connection.
- Rooms: slots 1-2 open and 3-4 closed at first; the host opens and closes slots and switches Teams between games (closing an occupied slot removes its player); public by default; the host passes to the earliest-joined player; a room closes when empty, and its code is free again.
- The room starts once every open slot is taken and everyone is ready: each member sends an ordinary ticket in mode 3 with the room code from its P2P port, and gets one `get-ticket-resp` listing every member (ports = slots, `isHost` = the room's host, Direct's stages). Rooms are never ranked and not recorded.
- mm publishes the count and the public rooms on `MM_STATUS_LISTEN` (default `127.0.0.1:43181`, `GET /status`, loopback only); accounts serves them as `GET /v1/rooms` from `MM_STATUS_URL` (default `http://127.0.0.1:43181/status`). The defaults match when both run on one machine, so production needs no new setting or proxy rule. `MM_ROOM_START_TIMEOUT_SECS` (15) is how long a start waits for every ticket.

## Chat

End-to-end encrypted free-text chat between the players of a room or of a Direct, Unranked or Ranked match, relayed by mm over the online connection (`docs/chat-protocol.md`, decisions in `docs/design/chat.md`). Types, crypto (Ed25519 identity keys, X25519 group keys, BLAKE2b, XChaCha20-Poly1305) and the text cleaner are in `crates/common/src/chat.rs`, the groups in `crates/mm/src/chat.rs`. mm never sees text: it checks groups, lengths and rate limits and forwards boxes.

- `hello.chatKey` registers the install's identity key; mm records each one in `chat_identity_keys` (migration `0006_chat.sql`, the 20 most recent per account).
- `chat-report` is stored in `chat_reports` with each message's signature checked against the reported account's identity keys (`verified` of `total`). `admin chat-reports` lists the unhandled ones; `admin chat-report-done <id>` marks one handled.
- `admin mute` (`users.chat_muted_at`) is a shadowban: mm checks a muted sender's `chat-send` and answers it as anyone's (errors, rate limit), then relays nothing; the game shows its own lines itself, so it looks sent. Launcher DMs (`SocialHub::dm`) and spectator chat (only the sender's own streams get the line, and it is not kept) do the same.
- mm and accounts read the accounts changed since their last look every 3 s (`common::db::changed_users`, `users.updated_at`): a ban ends the account's mm connections with `This account is banned.` (its room's set forfeited) and its social stream with `banned`; a rename reaches its room, chat group and the online list, and its launcher gets `account` to read `/v1/me` again. `pp-admin` writes only the database.
- `pp_mm` gets only what mm's chat queries need (upsert, read and prune identity keys; insert reports), granted in the migration like `0005_mm_grants.sql`.

## Ranked

Rules in `crates/common/src/ranked.rs` (unit-tested), storage and endpoints in `crates/accounts/src/ranked.rs`, the leaderboard and match history in `crates/accounts/src/leaderboard.rs` and `history.rs`, schema in `migrations/0003_ranked.sql`, `0004_leaderboard_history.sql` and `0007_room_matches.sql` (rooms' games).

- **Rating**: standard Elo on Slippi's scale. Expected score `1 / (1 + 10^((opp - own) / 400))`, new rating `own + K × (score - expected)`, score 1 for a set win and 0 for a loss, one update per set (Slippi updates per set). Everyone starts at **1400**, the middle of Slippi's range. K is the player's own: **200** for the first set, falling linearly to **32** at the tenth, then 32 (an even set is ±16). A set moves the rating at least 1 point either way (`MIN_CHANGE`), even against a far weaker or stronger opponent. A new player who wins (or loses) their first ten even sets moves about 620 points, so nobody stays at the default for long; an established opponent of a new player still moves by their own K only.
- **Sets**: best of three. Both clients report every game. A game counts when both reports agree; different winners void the set as `ERROR` (held for review, nobody rated). A game only one client reported counts on that report at once when the other player's game told mm the same winner, after `RANKED_REPORT_GRACE_SECS` (120 s) when the other player's game is not connected to mm, and at once when it had stopped running before the report (connected but frozen: `ranked_presence.stalled_since`, bug report #105); while the other's game is connected and running it waits (`docs/spectate-protocol.md` §1.1). Games count in order; a draw counts for nobody and is replayed. Two wins decide the set (`COMPLETE`).
- **Leaving**: `left` abandons the set (`ABANDONED`): the leaver loses and the other player wins, also with no game played (until 2026-10-23 such a set rated only the leaver). A `left` with `beforeStageSelect` and no game played (a search cancelled as the match was made, bug report #37) is `TERMINATED` instead, `end_reason` "left before the stage select": nobody rated, and not in the match history. `opponent_left` blames the opponent once the grace period passes without the opponent saying the same, if the opponent's game is not connected to mm (connected and running: nobody is blamed); an opponent whose game had stopped running before the report is blamed at once; both saying `opponent_left` is a broken connection (`TERMINATED`, nobody rated). A set with no report for `RANKED_STALE_SECS` (30 min) is `ORPHANED` (nobody rated).
- **Match quality** (2026-10-29, after bug report #182; Slippi's poor-performance termination since 3.6.3): a Ranked game that runs too slowly or at too high a round trip for too long is aborted by either player's Dolphin (`PeerData::QualityDebt`: every 2.5 s of the game adds a debt for its speed or its round trip, the worse; a healthy interval pays 1 back; 30 aborts, about 20 s at 52 frames a second or at a 180 ms round trip). Both games end it as a disconnect and report `match_quality`; one such report voids the set at once (`TERMINATED`, `end_reason` "match quality low"), nobody rated, also after a game someone won, unless a player had left before it (an abandon). The launcher's history says "Void: match quality low".
- **Ping check** (2026-11-05, bug report #226: RICA#237's sets at 200-250 ms were voided about 20 s into game 1, 21 of 28 in a week, mm's GeoIP estimate being 100 ms under the real round trip in South America). Before game 1's characters both Dolphins measure the round trip; at one the match quality would abort a game for (180 ms or more, the higher of the two machines') both players are asked in a popup over the CSS, "High ping: N ms / Play anyway?" (15 s, no answer: cancel). Both PLAY: the set is played and its match quality no longer counts the round trip (its speed still does). Either CANCEL (or a player left before it was decided): both games report `ping_declined`, and one such report with no game played voids the set at once (`TERMINATED`, `end_reason` "not played: high ping"), nobody rated or at fault, not in the match history. Both games then search again by themselves, each naming the other in its ticket (`search.avoid`, `after`), and mm keeps the two apart for 3 h (only the player's last opponent counts). Dolphin `Online/GameSetup.cpp` (the check), plugin `online_menu.cpp` / `match_hud.cpp` (the popup).
- **Whose end it was** (2026-10-29: a player losing a set must not get it voided by slowing their game down or pulling the cable, and is blamed only when it is known to be their fault). `common::ranked::resolve` blames a player when their own game reports the abort with cause `self` (its PC missed its own frame schedule; another game's word never blames anyone), or when mm saw trouble on only that player's own connection to mm around the abort or the "opponent left" (`ranked_net_events`, 90 s before to 10 s after the first such report: 2 s or more of it, the other player's at most a quarter): a **silence** (Ranked games send `game-alive` with `ranked` every 500 ms; one 0.6 s or more late, or a connection that timed out) or a **lag** (ENet round trip 100 ms or more above the connection's usual one for 1 s or more). A match quality report without either waits up to the grace period for the other game's own report (its cause), then voids. The blamed player loses the set (`ABANDONED`, `end_reason` "abandoned by <uid>: match quality low" or ": connection lost"), unless it came early: in the first 15 s of the set's first game or before it, or after a first game whose first 15 s had 3 bad intervals of 5 (Dolphin's `early`; then void as before). Either way `mm_matches.fault` names them, and 3 such sets in 24 h are a 1 h Ranked cooldown from the last (mm refuses the Ranked search: "Ranked cooldown: N min left"). A link that broke with trouble on neither or both connections (e.g. a lag tool aimed only at the game's port) blames nobody.
- **Desyncs** (Sarah's board, card 1012, 2026-11-29): a desync plays the game again from the state both games agreed on (`docs/game-code.md`, desync recovery), but the set's third cancels it ("Game cancelled" in both games): both report the leave `desync`, and `resolve` voids the set (`TERMINATED`, `DESYNCED` = "cancelled: desynced", nobody rated or at fault), also after a game won before it; a player who had left before it abandoned the set. A player whose sets were cancelled so against `DESYNC_OPPONENTS` (2) different opponents in `DESYNC_WINDOW` (24 h), this one included, gets a `DESYNC_COOLDOWN` (12 h) Ranked cooldown in the same transaction (`cooldowns` row, reason `desync`, `notice_pending`; not a second while one runs). mm then refuses their Ranked search with "Ranked cooldown: 12 hours.\nSubmit a bug report." (`left_in_words`: hours rounded up, under an hour minutes), and the launcher shows Sarah's popup ("You've desynced against multiple opponents in the last 24 hours. Something must be broken with your install. Put in a bug report.", a Submit bug report button, the X, the Discord icon) from `GET /v1/me/cooldown` at login and on the social stream's `account` (sent to both players when such a set settles) until a bug report is sent from it or the X is pressed (`POST /v1/me/cooldown/dismiss`).
- **Global chat** (`migrations/0052_global_chat.sql`, `accounts::global_chat`, `docs/social-protocol.md` §9): every line the launchers' global chat sent, kept a week, with `muted`, `flagged` (the name filter, `What::ChatMessage`) and `deleted_at`/`deleted_by` (an admin's `DELETE /v1/admin/chat/{id}` from the launcher, or `slur-filter`). `pp-admin chat log [PLAYER] [--limit N]` lists the newest. Filter samples may be chat lines: `pp-admin filter sample add flag|pass TEXT --what chat`. Test: `e2e/tests/global_chat.rs`.
- **Cooldowns** (`migrations/0050_cooldowns.sql`, `common::cooldown`): rows of (player, scope `ranked`, reason, note, start, end, who, popup pending). mm's account query (`common::db::MmUser::ranked_cooldown_until` / `_reason`) takes the later of a running row and the match quality's own cooldown (3 faults in 24 h, worked out from `mm_matches.fault`, reason `faults`, its own message). `pp-admin cooldown list [PLAYER] [--ended]` (running ones and the fault cooldowns; `--ended` adds those ended in the last 30 days), `cooldown add PLAYER DURATION [--note TEXT]` (no popup; mm says "Ranked cooldown: 6 hours."), `cooldown remove ID|PLAYER` (ends it now, keeps the row, clears its popup); durations as `12h`, `24h`, `5h30m`, `60s`, `2d` (`parse_duration`, largest unit first, at most 10 years), all audit-logged (`cooldown.add`, `cooldown.remove`). Tests: `common` unit tests, `mm` `a_ranked_search_in_a_cooldown_is_refused`, `e2e/tests/ranked.rs` `sets_cancelled_for_desyncs_against_two_opponents_are_a_cooldown`, `admin/tests/cooldowns.rs`.
- **Once**: the set is settled in one transaction that locks its `mm_matches` row and both `ratings` rows (in uid order), applies the changes, writes `rating_events` and closes the row, so it is rated exactly once. accounts settles after every report and sweeps open sets every `RANKED_SWEEP_SECS` (30 s) for waits that ran out.
- **Ranks** (docs/design/ranked-tiers.md, `common::ranked` `Rank`, `TierState`): seven tiers, Bronze, Silver, Gold, Emerald, Diamond, Master, Legendary, the first six in divisions 3 (lowest) to 1. Cutoffs (`RANK_FLOORS`): Bronze 2 1050, Bronze 1 1100, Silver 1150/1200/1250, Gold 1300/1350/1400, Emerald 1450/1510/1570, Diamond 1625/1750/1875, Master 2000/2085/2170, Legendary 2250. A player is **placing** (no rank) for their first 5 rated sets (`PLACEMENT_SETS`; `setsToPlace` drops by one every set). The Glicko-1 rating deviation (`ratings.rd`, 350 at the start, lowered by every rated set) is still kept but decides nothing (it decided placement until 2026-10-16). Once placed, a promotion takes the highest division the rating reaches; a demotion waits until the rating is 50 below the held division's floor (`DEMOTION_BUFFER`, 100 until 2026-10-16) and then drops one division (`rank(rating + 50)`). The settle stores `ratings.rank` (an index, 0 Bronze 3 to 18 Legendary, NULL while placing) and `rd`, and `rank_before`, `rank_after` and `rd_after` on each `rating_events` row (migration 0012). After that migration, and whenever a stored rank differs from what replaying `rating_events` under today's rules gives (a change of placement, the buffer or the cutoffs), accounts (and `admin migrate`) fills them by replaying `rating_events` in order before serving; `admin ranked recompute` does it again after a manual correction of ratings (a void, a re-rate). The leaderboard's entries and `/user/{uid}`'s `rank` add `rank`/`tier` (`{"tier": "gold", "division": 2}`, division null for Legendary; null while placing) and `setsToPlace` (0 once placed).
- The client side (Dolphin `Online/Ranked.cpp`) reports, counts the wins, ends the session after the deciding game and fetches the result for the game's CSS.
- **Unranked and Direct reports**: the same `report-game` endpoint stores their games in `game_reports` with the same checks (play key, the reporter and the winner are players, idempotent), with game indexes up to 999 since those matches are not sets. They are never settled or rated; the answer is status `ASSIGNED` and the wins counted from the reports (a game counts when its reports agree or only one exists). `report-leave` and `result` stay Ranked-only.
- **Leaderboard**: every player with at least one rated set, by rating (highest first), ties by uid. Keyset pages: `next` is an opaque cursor for the last row's exact (rating, uid), so a deep page is the same index range scan as the first (`ratings_leaderboard_idx`, migration 0004), and a page continues right after the previous one even while ratings change. `position` (1-based, strictly increasing within ties) and `total` are counted in the same snapshot as the page, so they are right on every page. `/user/{uid}` gives the same position. Banned players are not filtered out (an admin deletes or resets them).
- **Match history**: a player's matches of every mode, newest first, keyset pages on (`created_at`, `match_id`). A match is listed once it has a game report, or it is a ranked set that was settled and either changed a rating or has a leave report (an abandoned set with no game). mm records every pairing, including the ones whose P2P connect failed, so an Unranked match without reports and a ranked set that went `ORPHANED` without any report are left out. Wins per player follow `resolve` for Ranked and the agree-or-lone rule above for Unranked and Direct; the rating fields come from `rating_events` (null for Unranked, Direct, rooms and sets that did not change that player's rating). A room's game (mode 3, recorded by mm with the room's code, mode, slots and teams: `migrations/0007_room_matches.sql`) takes each player's place from the reports: the places more than half of its players' reports agree on (one report is enough; two against two is none), and a win is a first place someone else placed under. `mode=unranked` means Unranked and Direct, `mode=rooms` rooms' games. Replays are not shared.

## Builds of the game

`config/games.json` (built in; `MM_GAMES_FILE` replaces it; `mm::games`, `docs/design/pplus-mods.md` §3) lists the builds of the game that may play: Project+ first, then the mods of it that run the same online menus (Project+ Ex 1.8, Cobalt 1.34). A game names its build in `hello` and in every ticket (`game`: `<folder on its SD card>:<hash of its boot file and codesets>`, `tools/gamecode/game_key.py`). mm pairs tickets and admits to a room only within one build, refuses a mod it does not list ("This version of Cobalt can't play online here yet."), lets a mod play only its own modes (Direct, Unranked and rooms unless `modes` says otherwise), and gives it its own stage lists (`rulesets` per mode in place of `config/rulesets.json`'s, `starters` and `counterpicks` for a room's default ruleset). No `game`, or any codeset in P+'s folder, is P+: nothing changes for it. `mm_matches.game` keeps a mod's id (empty for P+), the match history and the room list carry it, and Unranked's hidden rating is moved by P+ games only. A new release of a mod is a new entry with its own `id` and hashes.

## Rulesets and stage lists

`config/rulesets.json` (built in; `MM_RULESETS_FILE` replaces it) holds the rules per mode: `direct`, `unranked` and `ranked` (Ranked is refused until it is built). Each has `stages`, `items` (bitfield, 0 = off) and `stocks`/`timeMinutes` (4 stocks, 8 minutes: the P+ competitive ruleset). mm checks the file at start-up: known mode names, ids up to 255, no duplicates.

`stages` is sent in every `get-ticket-resp` and recorded in `mm_matches.stages`, where Slippi's server puts its list. The ids are Brawl's `srStageKind` values, which the game's match setup and P+'s stage loader key on. The list is P+ v3.2's own legal list: the 15 stages its random-stage "Default" preset (`Switch00.rss`) turns on (`docs/game-code.md` section 11).

| id | stage | id | stage | id | stage |
|---|---|---|---|---|---|
| 1 (0x01) | Battlefield | 6 (0x06) | Bowser's Castle | 28 (0x1C) | Wario Land |
| 2 (0x02) | Final Destination | 9 (0x09) | Temple of Time | 31 (0x1F) | Fountain of Dreams |
| 3 (0x03) | Delfino's Secret | 12 (0x0C) | Frigate Husk | 33 (0x21) | Smashville |
| 4 (0x04) | Luigi's Mansion | 13 (0x0D) | Yoshi's Island | 35 (0x23) | Green Hill Zone |
| 5 (0x05) | Metal Cavern | 45 (0x2D) | Dream Land | 46 (0x2E) | Pokémon Stadium 2 |

How Dolphin uses it (as Slippi's client does): the host draws every random stage from it without repeats until the list is used up (Slippi's stage pool). That covers every Unranked game and Direct's game 1. Direct's loser picks games 2+ on P+'s whole stage select, and Dolphin plays that pick even when it is not in the list (Slippi does not restrict Direct). With no list, Dolphin falls back to its built-in copy of the same legal list.

## Bug reports

The launcher's bug icon (next to the profile in the header) opens a popup: the player describes what went wrong and presses Upload Logs. The launcher sends the text (`POST /v1/bug-reports`), then the same zip as Settings > Help's "Download logs" (`system.txt`, the launcher's logs, both Dolphins' logs and config files, each file's last 8 MiB) to `PUT /v1/bug-reports/{id}/logs`. The text is kept when the zip fails; the launcher then says why. Code: `crates/accounts/src/bug_reports.rs`, migration `0011_bug_reports.sql`, launcher `launcher/src-tauri/crates/accounts/src/accounts_manager.rs` (`send_bug_report`) and `renderer/app/header/bug_report/`.

- The zips are files, `bug-<id>.zip` in `BUG_REPORTS_DIR` (default `bug-reports` in the working directory; on prod `/var/lib/ppserver/bug-reports`, the unit's `StateDirectory`), not database rows, so backups stay small. Written as a `.partial` next to it and renamed; a refused upload leaves nothing.
- Limits: one zip at most `BUG_REPORT_MAX_LOGS_BYTES` (32 MiB), all zips at most `BUG_REPORTS_MAX_TOTAL_BYTES` (4 GiB; past it a zip is refused with 507 and the text is still kept), 5000 characters of text, the per-IP rate limit above.
- `admin bug list` / `bug show ID` / `bug resolve ID [--note]` / `bug reopen ID` / `bug delete ID...` / `bug clear --yes` (below). Resolving keeps the zip; delete and clear remove the rows and their zips.
- The Discord bot reads them with its `BOT_FEED_TOKEN` (404 for anyone else): `GET /v1/bot/bug-reports?after=<id>` → `{reports, lastId}` (id, time, the account's name and code, launcher version, platform, text, zip size; no email), listing only settled reports (zip in, or past the hour) and none after one that is not; `GET /v1/bot/bug-reports/{id}/logs` → the zip. The bot posts the Android phones' reports with their zips in a channel the Android app's maintainer reads (bug report #565, 2026-12-10).

## Skin catalog

Admin-curated skins every machine of a match may show (`migrations/0066_skins.sql`, `accounts::skins`, `docs/design/skins-sync.md` §5): admins upload a bundle's files (`PUT /v1/admin/skins/files/<sha256>`) and publish its manifest (`POST /v1/admin/skins/catalog`), usually from the launcher's Requests view; signed-in players list the catalog and fetch its files. Files are kept by SHA-256 in `skin_files` (a costume passes `skin_check`); the nightly backup leaves their rows out and keeps the entries and their sources.

- `admin skins list [--all]` / `skins remove ID [--reason]` / `skins restore ID`.
- `admin skins export OUT.json [--files DIR]` / `skins import IN.json [--files DIR] [--dry-run]`: the catalog (removed entries too) with its sources, and the files by hash with `--files`. Import keeps each id where it is free, skips costumes already listed and names the files the target lacks. This is how the staging catalog moves to prod.

## Blog

`brawlonline.net/blog`: posts written in the web editor (`/blog/write/`, accounts with `role = 'admin'`: `admin user role IDENT admin`) and rendered here from Markdown, plus their images and videos (`BLOG_MEDIA_DIR`, served at `/blog/media/<hash>.<ext>`). Editor API under `/v1/blog/` (Bearer session, admins only). Code: `crates/accounts/src/blog.rs`, migration `0033_blog.sql`; the editor and the website's login are static files in `website/`. Design, the one-time production steps (nginx, the unit's `StateDirectory`) and the reasons: docs/design/blog.md.

## Admin CLI

```sh
admin migrate
admin gen-secret
admin user list
admin user show IDENT                          # IDENT = uid, email or connect code
admin user reset-password IDENT [--send-email] # prints a one-time link valid 24 h, or sends it with the MAILER accounts uses
admin user ban IDENT [--days N] [--reason TEXT]  # permanent without --days; ends sessions, rotates play key; within seconds out of its room (a set forfeited), queue and chat, its game closes, its launcher logs out
admin user unban IDENT
admin user verify-email IDENT
admin user rotate-play-key IDENT
admin user rename IDENT NAME                   # the launcher's name rule; rooms, chat, the online list and the player's launcher show it within seconds
admin user set-code IDENT CODE
admin user lock-name IDENT [--reason TEXT]     # the player can no longer rename (403 rename_locked); never automatic
admin user unlock-name IDENT
admin user lock-socials IDENT [--reason TEXT]  # the player can no longer set or change their profile's socials or connect Twitch (403 socials_locked), only remove them; what they have stays
admin user unlock-socials IDENT
admin user clear-socials IDENT                 # removes every social on the profile and the Twitch connection (live list within a minute); prints them, audit detail {cleared: {platform: handle}}
admin user role IDENT user|admin               # admin may write the blog (brawlonline.net/blog/write/, docs/design/blog.md), gets the launcher's admin tools (/v1/admin/) and the Dev mark; audited
admin user slur-scan [--apply]                 # the name filter's rules that are on over every unbanned account's name and code start; --apply replaces the flagged ones
admin user slur-log [--limit 50]               # every slur replacement (filter and slur-scan), newest first: typed -> stored, the account now
admin filter list                              # the name filter's rules: id, on/off, kind (ai, word, regex, allow), text (an ai prompt's first line), note
admin filter show ID                           # one rule in full (a whole prompt)
admin filter add ai|word|regex|allow BODY|--file F|- [--note N] [--on]   # off (a draft) unless --on; audited
admin filter copy ID                           # an off copy, to change and test while ID stays live
admin filter edit ID [BODY|--file F] [--note N] [--live]   # no BODY or --file: $EDITOR (nano); a rule that is on needs --live
admin filter on IDS [--instead-of IDS]         # live within 30 s; --instead-of turns those off in the same step
admin filter off IDS / filter rm ID
admin filter test [IDS] [--instead-of IDS] [--list] [--max-asks 20000]   # what turning IDS on (and those off) changes over every name, code start, room name and social media username players have now, every text replaced before and the samples: newly flagged, no longer flagged, samples wrong; asks the model only about texts a prompt has not seen (cost printed first). No IDS: what the rules on now flag
admin filter sample add flag|pass TEXT [--what name|code|room|social] [--note N]   # a text test must flag or pass
admin filter sample list / filter sample rm ID
admin filter export > f.json / filter import f.json   # every rule and sample as JSON (backup, staging <-> prod); import skips rules already there
admin user delete IDENT --yes                  # with its sessions and email tokens; the connect code is free again at once
admin chat-reports [--limit N]                 # unhandled chat reports, newest first: who, group, reason, verified/total, the texts
admin chat-report-done ID                      # mark a chat report handled
admin mute IDENT [--reason TEXT]               # chat shadowban: room/match/spectator chat and DMs reach nobody, its own game and launcher show them as sent
admin unmute IDENT
admin bug list [--all] [--limit N]             # unresolved bug reports, newest first: id, when, who, zip size, first line
admin bug show ID                              # one report in full: launcher version, platform, the zip's path, the text
admin bug resolve ID [--note TEXT]             # off the list (the zip stays)
admin bug reopen ID
admin bug delete ID...                         # the reports and their zips, for good
admin bug clear --yes                          # every resolved report and its zip, for good
admin ranked recompute                         # every rank and placement again from rating_events (after a cutoff change or a manual correction)
admin ranked void MATCH_ID --reason TEXT [--dry-run]  # take a rated set back and re-rate every set settled since (below)
admin unranked rebuild                         # every hidden Unranked rating again from the game reports (accounts fills them once by itself, at its first start with none)
admin ruleset rename CODE NAME [--all-versions]      # the publisher's name rule; JSON and hash too (docs/rulesets-protocol.md §2.2)
admin ruleset delete CODE [--all-versions] --yes     # for good: its link, game count, remembered and recent uses
admin stats [--days 14] [--offset -5] [--game pplus]  # the queues now (in queue / in game per mode, from MM_STATUS_URL, then per game), each game's searches, and one game's estimated wait by hour of day (below)
```

`stats` reads mm's status listener (`MM_STATUS_URL`, as accounts) for the counts the launcher's Play buttons showed until 2026-11-09, and `queue_searches` (migration 0031) for the waits. mm writes a row when an Unranked, Ranked or 2v2 ticket is matched or given up (`Output::QueueSearch`); `admin` joins a player's tickets of one mode into one search when the next began within 12 s of the last's end (a failed P2P connect's requeue, a cancel and search again, a replaced ticket) or is a 2v2 group's `requeue` within 3 min. Per UTC hour (`--offset` adds a column of the hour shifted): searches a day, the median wait (the estimate) and the wait by which 3 in 4 were matched, Kaplan-Meier with the searches given up counted as still waiting when they stopped, so the hours when players give up show their real wait ("never": most gave up). Under 5 searches in an hour: `-`. Each row has its game (migration 0060: mm's id of the ticket's build and its Ranked ladder, both empty for Project+). The table is Project+'s unless `--game` names a build (`cobalt-1.34`) or a ladder (every release of a mod); a line before it lists every game's searches. accounts' `queueEta` (the launcher's ETA) is Project+'s searches alone.

`ranked void` voids a COMPLETE or ABANDONED ranked set as if it was never played (a client bug forced a player out, say). Elo depends on the order of sets, so taking a set's rating changes back also changes every later set of its players, their opponents' later sets, and so on: every `rating_events` row settled since the set is replayed without it (`common::ranked::rerate`, the rules of each set's time: no `MIN_CHANGE` before 2026-10-16 06:15:39 UTC). Then the later rows and the `ratings` rows are rewritten, the set's own rows deleted (its players get the rated set, and the win or loss, back), the set marked `TERMINATED` with `voided by admin: TEXT`, ranks and RDs recomputed, and an audit row (`ranked.void_set`) keeps every old value, all in one transaction with `ratings` locked against settles. It refuses, changing nothing, unless replaying the window unchanged reproduces every stored row and every `ratings` row exactly. A history corrected by hand needs a look first. `--dry-run` prints what would change and rolls back. On a copy of prod's ranked tables it reproduced the hand void of bug report #60 (2026-10-19) exactly: 2,405 later changes re-rated, 211 players moved, most by less than a point.

`bug` reads `BUG_REPORTS_DIR` like accounts (default `bug-reports`, relative to the working directory, which `pp-admin` sets to `/var/lib/ppserver`).

Every change is written to `audit_log`. `reset-password --send-email` reads the same mail settings as accounts (`MAILER`, `MAIL_*`, `SMTP_*`, `BREVO_*`, `RESEND_*`; `admin user reset-password --help` lists them), so with `MAILER=file` the email is appended to `MAIL_FILE` and nothing goes over the network. A bad mail setting fails before the token is issued; the audit row records `emailed` and the mailer.

## mmclient

```
mmclient search [--server HOST[:PORT]] (--user-json FILE | --uid U --play-key K) [--code CODE]
                [--mode direct|unranked|ranked|teams|party | --mode-number N] [--encoding fullwidth|ascii]
                [--port P] [--lan-ip IP] [--timeout-secs S] [--punch [--requeue N]] [--app-version V]
mmclient raw [--server HOST[:PORT]] --data 'JSON' [--wait-secs S]
mmclient online [--server HOST[:PORT]] (--user-json FILE | --uid U --play-key K) [--hold-secs S] [CHAT]
mmclient room [--server HOST[:PORT]] (--user-json FILE | --uid U --play-key K) (--create [--private] [--open 3,4] [--close N] [--teams] | --join CODE)
              [--team N] [--ready [--character N --costume N]] [--play [--back-after-secs S | --quit-after-match]] [--hold-secs S] [CHAT]
CHAT: --chat [--chat-key-file FILE] [--say TEXT]... [--stdin]
```

`online` and `room` keep an online connection open like a running game and print every message from mm as one JSON line; `--play` sends the room's game ticket when the room starts (`docs/rooms-protocol.md`, section 6). With `--chat` the game is a chat member (`docs/chat-protocol.md`; `mmclient::chat`): an identity key in `hello` (from `--chat-key-file`, 64 hex digits, made if missing; a fresh one per run otherwise), a signed group key for every group mm puts it in, and one JSON line per chat event: `mmclient-chat-group` (members and whether each can read), `mmclient-chat-msg` (`from`, `displayName`, `seq`, the decrypted, verified and cleaned `text`), `mmclient-chat-drop` (`reason`), `mmclient-chat-sent`, `mmclient-chat-error`. `--say` sends a message once someone can read it (one a second); `--stdin` reads lines: a message, `/report UID [reason]` or `/leave`. A match group needs the ticket from another process (`mmclient search`) while `online --chat` holds the connection.

`search` prints one JSON object (`status`, `error`, `localPort`, `lanAddress`, `createResponse`, `ticketResponse`, `remoteAddresses`, `p2p`) and exits 0 matched, 2 create-ticket error, 3 get-ticket error, 4 client timeout, 5 P2P failed, 1 other. `--port` and `--lan-ip` mirror Slippi's "Force Netplay Port" and "Force LAN IP". `MM_SERVER` sets the default server.

## Tests

```sh
cargo test --workspace          # starts the compose Postgres if it is not running
cargo clippy --workspace --all-targets -- -D warnings
```

Without Docker, start the portable Postgres (above) and point the tests at it, e.g. `TEST_DATABASE_URL=postgres://pp:pp-dev-password@127.0.0.1:54329/postgres`. The e2e helpers only fall back to `docker compose up` when `TEST_DATABASE_URL` is unset and nothing answers on 54329.

- Unit tests (rooms): room codes and requests (`common::rooms`), the room model (`mm::rooms`: unique codes, slots and their rules, kick, hand-over, the public list and its order, the start, tickets, start timeout and a player leaving during it, Teams splits, rate limits), the engine paths (`hello`, one online connection per account, the online count, a room game from `room-create` to `get-ticket-resp`), and that every room message and status line fits the game's line.
- Unit tests: code and name rules, Shift-JIS decoding, protocol parsing and wire shape (openmelee and Brawlback fixtures), play keys, rate limiter, Argon2, mailers (SMTP against `fakesmtp`: multipart text + HTML, auth, 535 errors without the password, timeout, STARTTLS required; Brevo and Resend against local fakes: request shape, errors without the key; stdout and file never connecting), and the ticket state machine (pairing, host choice, expiry, wrong code, bad key, bans, unsupported modes, malformed input, cancel, replacement, rate limit, DB timeout, version gate, re-pair backoff), the Unranked queue (arrival order, response fields and stage list, code ignored, never paired with Direct, expiry error, cancel, replacement, failed-connect preference and backoff, regions and widening, the ping limit and the rematch hold), the region table and the rulesets file, the ranked rules (Elo, sets, the win count of unrated matches) and the leaderboard and history cursors.
- `crates/admin/tests/send_email.rs`: runs the `admin` binary (`user reset-password --send-email`) with `MAILER=file`, `stdout`, `smtp` and `brevo` while `RESEND_API_URL`, `BREVO_API_URL` (with keys) and `SMTP_HOST` point at listeners that count connections: file and stdout never connect, smtp and brevo reach only their own fake server, `resend` without a key fails before issuing a token; and the in-process reset path with an in-memory mailer.
- `crates/e2e/tests/accounts_api.rs`: the HTTP API against Postgres (open sign-up, validation, verification, code assignment, `user.json`, reset and change password rotating the play key, bans, rate limits, the per-IP account limit with IPv6 /64s, the daily email shares).
- `crates/e2e/tests/matchmaking.rs`: Postgres + accounts + mm in process, accounts created over HTTP, two fake ENet clients: matching peer info and a real P2P connection, expiry, wrong code, bad play key, unsupported modes, malformed packets and raw UDP garbage (server keeps running and still pairs), cancel.
- `crates/e2e/tests/ranked.rs`: two players meet in the Ranked queue (each player's rank in the response), both report two games, the set is rated once (±100 for two first-timers), the rating comes back from `/user/{uid}`, the result endpoint and the next ranked ticket; leaving before a game (the one who stays wins) and after one, both leaving, disagreeing reports, forged play keys, strangers, bad winners and game indexes, an Unranked match's report accepted unrated; a lone report settled by the background sweep after the grace period.
- `crates/e2e/tests/leaderboard_history.rs`: the leaderboard in pages of 7 and 5 (positions 1..N across pages, ties by uid, players without a rated set left out), the cursor while one player jumps to the top and another drops (page 2 continues after page 1's last row with the new positions; the same cursor gives the same page), bad cursors, `/user/{uid}` positions; each row's move over the last 24 hours (`positionChange`, rebuilt from `rating_events`: a climb, players passed while idle, null for one who placed since, the same across pages); the rate limits (30 leaderboard pages a minute per IP and per IPv6 /64, `Retry-After`; 60 history pages a minute per account); Unranked and Direct reports (agreeing, lone, drawn, disagreeing, game 15, the same checks as Ranked, never rated, untouched by the sweep); the match history of Ranked (complete, abandoned with no game and won by the one who stayed, in progress then orphaned), Unranked and Direct matches with every field, the filters, pages of 2 with a newer match added between pages, matches left out (no reports, orphaned without reports, other players'), auth and bad parameters; rooms' games (`room_games_in_the_history`: a free-for-all of four with a player who left and an outvoted report, a 2v2, a 1v1 on slots 1 and 3, split reports, no reports, the Rooms and Unranked filters, never rated).
- `crates/e2e/tests/rooms.rs`: create (code format), join by code in lower case, full, not found, host-only slots, closing an occupied slot (removed, joins again once the slot is open), host hand-over when the host's game closes, the room closing with its last player; the public list over HTTP (401 logged out, the row fields, private rooms left out and joinable by code, made public, modes 1v1/FFA/Teams), the online count rising and falling with the games, 503 when mm is gone; a 3-player Teams room (one colour refused, 2v1 starts) whose three tickets get one response each with ports 1-3 and the host deciding, the room in game in the list, a player whose game closes mid-match (slot open, room joinable) and a joiner who waits, then back to waiting; `hello` with an old version or a forged play key, bad room requests answered without a disconnect.
- Unit tests (chat): `common::chat` (the test vectors, seal/open and every kind of tampering, small-order keys, signatures bound to every field, plaintext and request parsing, every rule of the text cleaner), `mm::chat` (room and match groups, keys, routing, every refusal, rate limits, report rows with forged and altered messages, `chat-rejoin` after a drop and after a restart and what ends a waiting one), the engine paths (`hello` with good and bad keys, room groups through joins, kicks, leaves and disconnects, a second game, match groups for Direct and Unranked but not a room's game, a new search ending a match group, a match group back after a reconnect and after a restart, refusals, reports), `mmclient::chat` (round trip, replays, keys that do not verify).
- `crates/e2e/tests/chat.rs`: three games in a room exchange encrypted messages, a kicked player gets nothing more (and mm refuses a box for her); a Direct match's chat group until one player searches again and the other sends `chat-leave`; a report with one genuine and one made-up message is stored as 1 of 2 verified; the send rate limit; a game without a key. `mm_grants.rs` runs the chat queries as `pp_mm`; `crates/admin/tests/chat_reports.rs` runs `admin chat-reports` and `chat-report-done`.
- `crates/e2e/tests/restart.rs`: a Ranked set, then mm stopped and a new mm started on the same database (a deploy): the new mm reads the set back from `mm_matches`, records both players offline, then the one whose game is back online, and gives that game's `spectate-offer` a role (bug report #80). `mm_grants.rs` reads the recent matches as `pp_mm` (0020).
- `crates/e2e/tests/bug_reports.rs`: a report with a session (the account kept, the text cleaned) and its zip (`bug-<id>.zip`, byte for byte, once); another token, an unknown report, a non-zip and an oversized zip refused without leaving a file; logged out and with a dead session (no account); a zip after the hour refused; the per-IP limit (5, then 429; another address has its own). `crates/admin/tests/bug_reports.rs` runs `admin bug list/show/resolve/reopen/clear/delete` with zips in a temp folder, and the audit rows.
- `crates/e2e/tests/unranked.rs`:
  - two strangers meet: response fields, the ruleset's 15 stages, a real P2P connection, and the `mm_matches` row with mode, stages and region;
  - first come, first served, and the third ticket ends with the expiry error;
  - a cancelled ticket is not paired;
  - Slippi's requeue (`mmclient` `requeue`): A's P2P connect to B fails and A requeues; while B searches again, A is paired with D and B with C;
  - two failed players alone are re-paired only after 8 s + 5 s.

Each test uses its own database `e2e_<time>_<random>`, dropped at the end. `TEST_DATABASE_URL` overrides the Postgres admin URL.

When finished: `docker compose down` (add `-v` to delete the data volume).

## Differences from docs/backend-design.md

- **Layout and names**: the workspace is `server/` (not `backend/`), the HTTP service is `accounts` (the design's `api`), and the shared crate is `common` (`core` clashes with Rust's `core`). There is no `relay` crate yet (Phase 1.5).
- **Play keys are derived, not hashed**: the design says to store only a SHA-256 of the play key, but Slippi's launcher re-fetches the key on every Play (`getUser` → `private.playKey`), so it must be retrievable. The key is `HMAC-SHA256(PLAY_KEY_SECRET, uid, version)`; the database stores only the version. A database dump still reveals no key, and rotation is a version bump.
- **Email from day 1** (user decision, 2026-10-06): verification at sign-up and self-service reset through a mail provider (Resend at first; any SMTP provider since the Resend domain slot was used up). Login is by email; no separate username. Invite codes (the friends-phase gate) were removed on 2026-10-08 (user decision: anyone can create an account); migration 0002 drops the `invites` table and `users.invite_code`.
- **Direct, Unranked, Ranked and rooms**: Party is refused with a clear error; mode 3 (Teams) tickets are rooms' game tickets. Unranked has no rating band (Slippi's Unranked MMR is hidden; ours is first come, first served). Regions come from a prefix table instead of a GeoIP database (see above).
- **Rating: Elo, not OpenSkill** (user decision, 2026-10-08): the design's OpenSkill with a scaled ordinal and Slippi's tier table is replaced by plain Elo with no tiers (see "Ranked"). Reports exist for every online game, ratings only for Ranked; no replays, no seasons, no rank tiers.
- **Not built yet**: GraphQL facade for the unmodified launcher (the JSON endpoints mirror its operations one to one), `/metrics`, build-hash/ISO allow-list on tickets (`search.game` is accepted and ignored), the reserved-code period after account deletion (only `admin user delete` deletes accounts, and their code is free again at once), website pages beyond the two email-link pages.
- **Known limit**: `rusty_enet` does not expose ENet's maximum packet size (32 MB default), so a client can make the server buffer a large reliable packet before mm rejects it (> 8 KiB is refused after reassembly). Sign-ups are open since 2026-10-08, so this needs revisiting.
