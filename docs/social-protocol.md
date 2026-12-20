# Social: players online, direct messages, invites (launcher)

_2026-10-10. The launcher's player list, its end-to-end encrypted DMs and its game invites. Server: `server/crates/accounts/src/social.rs`. Launcher: `launcher/src-tauri/crates/social/` (connection, keys, state), `launcher/src/renderer/components/social/` and `pages/home/overview/online_players/` (UI). The in-game chat it shares keys and the ignore list with is `docs/chat-protocol.md`._

## 1. What the player sees

- **Online list** under the rating on Home: everyone whose launcher is open and logged in (with online play set up), in a random order (each player gets a random place in your list when they come online and keeps it until they leave, so a name starting with "_" or "1" doesn't put anyone at the top), each name followed by its connect code in a lighter grey and an envelope invite button on the right. Hovering a row highlights it like a public room's row. A left click opens a chat tab; a right click opens the player's menu: **Message**, **Invite to game**, **Ignore user** / **Unignore user**.
- **Chat tabs** along the bottom of the window (a 32 px bar the pages leave room for), from the bottom left to the right, shrinking to fit. A tab's header holds the name, the tag, the invite button (right-aligned) and a close button; clicking it opens or closes the chat window, which draws over the page above it. A tab with unread messages pulses amber. The same right-click menu works on a tab's header. In the box, Enter sends and keeps the focus; Ctrl+Backspace and Ctrl+W delete the word before the caret; Esc closes the window.
- **Invites** pop up in the bottom right: "bob invited you to their room. Join?" (or "to a Direct 1v1") with **Yes** (green), **No** (grey) and an X (dismiss without answering). Shown for 110 s (the server keeps an invite answerable for 120 s).
- **Sounds** (the player's own disc, `src/brawl_assets/catalog.ts`): a message plays Fox's shine unless its chat window is open and the launcher has focus; an invite plays the star KO twinkle. The bell left of the settings gear turns both off ("Toggle Notification Sounds", setting `notificationSounds`).
- **Ignore**: an ignored player's messages are kept but shown as dark spoiler boxes (a click shows one), open no tab, mark nothing unread and play no sound; their invites are dropped. The list is the game's (`<User>/Online/chat-hidden.json`), so ignoring in the launcher ignores in game and the other way round. Since 2026-11-14 it is kept on the account too (`docs/design/friends.md` §3): the launcher uploads the file once per account and writes the account's list to it.
- **Tabs remembered** (2026-11-28): the chat tabs up when the launcher closed come back at its next start, per account, in their order and each open or minimized as it was (localStorage `chatTabs:<uid>`, `renderer/lib/social/saved_tabs.ts`). A tab keeps the player as last seen, so someone offline still has a name.
- **History** (2026-11-27, §8): a chat window opens on the last lines of the conversation from earlier launches too, and scrolling up reads older ones in.
- **Messages list** (2026-11-30: a message icon pinned at the bottom left, where the chat tabs are): the chat bar's first tab, always there, is a chat-bubble button with the unread count (ignored players' lines never count) on its corner; the conversation tabs follow it. It opens, over the page where a chat window opens and over the chat windows, the list of every conversation kept on disk (§8) and this launch's, the newest first: the player's main (the friends glyph on it for a friend, a green dot on its corner while online), name and code, the newest line (the player's own after a reply arrow; an ignored player's as a dark box) and how long ago, and the unread count. A click opens that chat, offline players' too (their history reads in; the box stays shut, "Offline. Messages can't be sent until they're back."), and closes the list; a right click is the player's menu. The magnifier filters it by name or code; the minus, Esc or the button again closes it (`components/social/messages_list.tsx`). New strings for Sarah's review: "Messages" (the button's hover text) and "Search messages".
- **Ignored Users** (2026-11-30): Settings > Social, after Quick Chat: "Ignored Users" (her words), the count and a chevron; folded at every visit, a click opens the list: each player's main, name, code, flag and **Unignore user** (`pages/settings/social_settings/ignored_users.tsx`). Named by `GET /v1/me/ignores`'s `players` (§7).
- **Friends** (2026-11-14, `docs/design/friends.md`): the panel's Friends tab, friend requests, the friend pill in a chat window's title, and Add friend / Remove friend in the player's menu (§7).

## 2. Keys

The launcher uses the install's chat identity key, `<User>/Online/chat-identity.key` in the netplay Dolphin's User folder (`docs/chat-protocol.md` §1): whoever needs it first creates it (a temporary file hard-linked into place, so nobody reads half a file), the other reads it. Each stream makes a fresh X25519 **session key** `kx` and signs it with the identity key under the group id `dm-<own uid>`:

`kxSig = Ed25519.sign(identity, "brawlonline-chat-kx-v1" ‖ 0 ‖ "dm-<uid>" ‖ 0 ‖ kx)`

A conversation between uids `a` and `b` is the group `dm-<lo>-<hi>` (the two uids in byte order, 76 characters). Pair keys, message signatures, plaintexts, associated data and boxes are exactly `docs/chat-protocol.md` §4's with that group id, so the same code and test vectors cover both. `seq` starts at 1 per conversation and stream; a receiver keeps the highest `seq` per sender and sender session key and drops anything not above it.

## 3. The stream

`GET /v1/social/stream`, session auth (`Authorization: Bearer`), headers `X-Chat-Key` (identity key, 64 hex), `X-Chat-Kx` (64 hex), `X-Chat-Kx-Sig` (128 hex), and `X-Social-Resume: 1` on a launcher's reconnect (below). Refused with 403 `online_required` before online play is set up (a verified email and a connect code, not banned), 400 `invalid_keys` for a malformed or weak identity key or a `kxSig` that doesn't verify, 429 after 10 connects a minute or 60 an hour, 503 `social_full` beyond 5000 launchers. accounts records the identity key in `chat_identity_keys`, like mm does for games.

The answer is server-sent events: one JSON object per `data:` line, a `: ping` comment every 15 s (nginx's 30 s read timeout and Cloudflare's 100 s pass idle streams; `X-Accel-Buffering: no` makes nginx pass events on at once). A launcher that hears nothing for 45 s reconnects. Each launcher has a queue of 256 events; one that stops reading is dropped (its stream ends) and everyone gets its `offline`. One stream per account: a new one replaces the old, which gets `replaced` and ends.

**Resumes** (2026-12-18, bug report #835: a Mac asleep with its launcher open reconnected every time macOS woke it for a moment, about every 16 minutes, and each reconnect took chat from the PC in use, which stopped with "You're signed in on another launcher."). A launcher's first stream after it starts or logs in takes over as above. Every later one (its own stream was lost, or another launcher took it) carries `X-Social-Resume: 1`. When a launcher with another identity key holds the account's stream, a resume doesn't replace it at once. That launcher gets `check {id}` and answers with `POST /v1/social/alive {id}`. The resume is refused with 409 `elsewhere` and `Retry-After`: 10 s while the answer may still come, 60 s once it came (an answer counts for 60 s). If 10 s pass without one, the next resume replaces the silent stream (asleep, or gone without closing) as before. A `check` unanswered for 60 s is sent again. A resume from the same identity key (the launcher's own stream, which the server has not seen end yet) replaces it at once. Refusals don't count toward the connect limit. A launcher that was replaced or refused shows "You're signed in on another launcher." and asks again after `Retry-After` (60 s without one), so chat comes back by itself once the other launcher closes. It only does this with a server whose `welcome` has `resume: true`; with an older server, `replaced` stops it for good as before.

| Event | Fields |
|---|---|
| `welcome` | `resume` (true: the server holds resumes, above), `you` (uid), `online` (members, by name, the receiver left out), `room` (the receiver's room or null), `modsRoom` (the receiver's Other Games room or null; absent from an older server), `queue` (the receiver's search or match or null; absent from an older server), `chat` (the global chat's last 50 lines, oldest first, §9), `self` (the receiver as a member: their own chat lines show so at once). Always first. |
| `online` | `member`: a player came online, or came back with a new session key. |
| `offline` | `uid` |
| `dm` | `from`, `kx` (the sender's session key the box was sealed with), `box` (hex) |
| `invite` | `from`, `kind`: `room` with `room`, `mods` with `room` (an Other Games room), or `direct` with `connectCode` (the inviter's). A launcher drops a kind it doesn't know. |
| `invite-answer` | `by`, `kind`, `accept`, `connectCode` (the invitee's) |
| `room` | `room`: the receiver's room changed (joined, left, slots, status) or null |
| `mods-room` | `room`: the receiver's Other Games room changed (joined, left, seats) or null |
| `queue` | `queue`: the receiver's own search or match changed (the sidebar's queue box, `docs/design/launcher-redesign.md` §7), or null: neither |
| `replaced` | another launcher took over the account |
| `check` | `id`: another launcher of the account asked to resume; answer with `POST /v1/social/alive {id}` to keep the stream |
| `account` | an admin renamed the account (`pp-admin user rename`): read `/v1/me` again; the others got its `online` again with the new name |
| `rating` | a Ranked set the receiver played settled and changed their rating (won, lost or abandoned; not void): read the rank again (`/user/{uid}`, a mod's with `?game=`). Sent as the set settles, by a report or the sweeper. Home's rank card, the header and the profile update without a restart (bug report #884; `rating_sync.tsx`) |
| `banned` | the account was banned (`pp-admin user ban`): the stream ends and its session is gone; the others get its `offline` |
| `friends` | `change`: `request` (`player` asked the receiver to be friends), `accepted` (`player` accepted the receiver's request) or `changed` (a friend or a request is gone); read `GET /v1/friends` again (§7) |
| `chat` | `line`: a global chat line (§9), to everyone, its author too |
| `chat-delete` | `id`: a global chat line is gone (an admin deleted it, or the name filter flagged it late) |
| `rooms` | `full` or `patch`: the room list feed (§3.5), only after the launcher asked for it |
| `live` | `full` or `patch`: the live games feed (§3.5), only after the launcher asked for it |

A member is `{uid, displayName, connectCode, idKey, kx, kxSig}`. A room is `{code, players, openSlots, mode, status, joinable}` (`status` `waiting`, `starting` or `in-game`; `joinable`: an open slot is empty). An Other Games room is `{code, game, players, open, joinable}` (`game`: the host's name for the room's game; `open`: its open seats).

Rooms live in mm. mm's status snapshot (`GET /status` on its local listener) carries `members`, every room player's room by uid, public and private rooms alike, and `mod_members` with `mod_room_index` for Other Games rooms. accounts reads it at most once a second, only while launchers are connected, to send `room` and `mods-room` events and to check invites; `GET /v1/rooms` never includes it.

A queue is one of:

- `{"state": "searching", "mode", "since", "partner"?}`: the player's game has an Unranked, Ranked or 2v2 ticket waiting (`mode` `unranked`, `ranked` or `twos`). `since` (RFC 3339) is when that ticket came: a new ticket (a requeue after a failed connect, a search started again) starts it again. `partner`: in 2v2, the party's other player.
- `{"state": "playing", "mode", "opponents", "game", "wins", "liveId"?}`: the player is in a Direct, Unranked, Ranked or 2v2 match (`mode` `direct`, `unranked`, `ranked` or `twos`), from the pairing until a player of it searches again, goes to a room or their game leaves the online CSS (the match's chat group has under two players), or its stream saw the set end (a Ranked set won, a disconnect). `opponents`: the other side; in 2v2 the other team of the latest game streamed, before one those not queued with the player (a pair stays on one team), or all three others when all four searched alone. `game`: the latest game number streamed (1 before one); `wins`: games won in the set so far, the player's side first (`[0, 0]` for a set that isn't streamed). `liveId`: its `GET /v1/live` id, when it is listed there.

A player in a queue is `{uid, displayName, connectCode}` with `country` and `main` as the player's own launcher lists them (none while it is offline). Only players whose games are online with a chat key are in a match's chat group, so a match shows only once both players' games run a current build. mm's snapshot carries the searches (`searching`: uid, mode, since, partner, game (`pplus` for Project+), held (for a launcher search's partner)) and the matches (`matched`: mode, players with their wins, team and pair, game, liveId) as internal lists, like `members`: accounts sends each launcher its own player's and never serves them.

### 3.5 Feeds: the room list and the live games

Built 2026-12-12, the evening prod's API went down for 50 minutes (accounts ran out of open files at ~480 online). Before then every launcher read `GET /v1/rooms` every 4 s and Spectate read `GET /v1/live` every 3 s, and the sidebar's Spectate count read it every 20 s. Both lists grow with the players online, so the traffic grew with their square: at ~540 online, `/v1/rooms` averaged 129 KB and `/v1/live` 138 KB, about 20 GB an hour. (`/v1/rooms` carried the live games too, unread; it no longer does, and accounts gzips JSON answers of 1 KB or more.)

A launcher asks with `POST /v1/social/feeds {rooms?, live?}` (§4) after each `welcome`: the feeds last as long as the stream. accounts reads mm's snapshot every second while launchers are connected (as for `room`) and sends each launcher with a feed on:

- `{"type": "rooms" | "live", "full": {...}}`: the whole list, when the feed was turned on and then every 60 s, whatever changed, so a copy that went wrong is right again within a minute.
- `{"type": ..., "patch": {...}}`: what changed since the last event, only when something did. Each top-level field that changed holds its new value, `null` when gone. A keyed list (`rooms` and `modRooms` by `code`, `games` by `id`) holds `{"remove": [keys], "update": [items], "insert": [{"at", "item"}], "order": [keys]}` (each only when not empty), or `{"all": [...]}` for the whole list: drop `remove`, replace each `update` item in place by its key, then either put every item in `order`'s order (it lists them all, inserted ones too; it comes only when kept items moved among themselves) or insert each `insert` item at its index `at` of the new list, lowest first. `updatedAt` comes only with `full`.

The `rooms` list is `GET /v1/rooms`' answer with `liveGames` (the count of `GET /v1/live?builds=1`'s games, for the sidebar) and, as each launcher's own part, `friendRooms` (the friends-only rooms it may see, which go before `rooms`) and `yourRoom`. The `live` list is `GET /v1/live?builds=1`'s answer, `{games}`.

The launcher (`launcher/src/social/feeds.ts`, `renderer/lib/social/feeds.ts`) keeps the room list feed on while its stream is, and the live games feed on while Spectate or the Friends tab is shown and the launcher isn't quiet beside a game. Its lists go to the renderer at most every 2 s, into the queries that polled them, which stop polling while their feed comes: each whole once, then only what changed since the last send (`diffFeed`, the server's own patch form), and nothing when nothing did, so the minute's `full` reaches the page only when it differs (until 2026-12-15 the whole list went every 2 s, about 120 KB at 500 online). The renderer applies them to its own copy and asks for the whole list again (`setFeeds` of a feed that is on) when it has none. Without a stream (online play not set up), before the first `full`, or from an older server (404), the lists are polled as before. An older launcher never asks and gets no feed events.

## 4. Requests

All session auth, JSON bodies.

| Request | Answer | Refusals |
|---|---|---|
| `POST /v1/social/dm {to, box}` | 204 | 409 `not_connected` (no stream), 404 `offline`, 400 `invalid` (a box outside 114..512 bytes, not hex, a bad uid, oneself), 429 over 5 in 5 s or 30 a minute |
| `POST /v1/social/invite {to}` | 200 `{kind}` | 409 `not_connected`, 404 `offline`, 409 `room_full` (in a room with no empty open slot), 409 `already_in_room`, 429 over one to the same player per 5 s, 10 a minute or 60 an hour, 503 `mm_unavailable` |
| `POST /v1/social/invite/answer {from, accept}` | 204 | 404 `no_invite` (none pending from that player, or older than 120 s), 409 `not_connected` |
| `POST /v1/social/chat {text}` | 200 `{line}` | 409 `not_connected`, 400 `invalid` (nothing left once cleaned), 422 `filtered` (the name filter flagged it: the launcher drops the line it showed), 429 over 5 in 5 s or 30 a minute |
| `GET /v1/social/chat?before=<id>&limit=` | 200 `{lines, more}` | 401 |
| `DELETE /v1/admin/chat/{id}` | 204 | 403 `not_admin`, 404 `not_found` |
| `POST /v1/social/chat/{id}/report {reason?}` | 204 | 404 `not_found` (not kept, or only its author saw it), 400 `invalid` (one's own line), 429 over 5 reports an hour |
| `POST /v1/social/dm/report {from, reason?, messages}` | 204 | 400 `invalid` (oneself, a bad uid, a malformed message list), 429 over 5 reports an hour |
| `POST /v1/social/alive {id}` | 204 (an `id` that isn't the stream's open `check` changes nothing) | 401 |
| `POST /v1/social/feeds {rooms?, live?}` | 204 | 409 `not_connected`, 429 over 30 changes a minute or 300 an hour (§3.5) |

An invite from a player in a room is to that room (`kind: room`); from a player in an Other Games room, to that room (`kind: mods`, 2026-12-04, bug report #470; `room_full` and `already_in_room` as for a room); from a player in neither, to a **Direct 1v1** (`kind: direct`). The envelope says "Invite to <the room's game>" then.

## 5. Joining

The launcher hands the game a code the way clicking a public room does (`docs/rooms-protocol.md` §5, `join-room.json`): a running game gets it at once, else the launcher leaves it for the game and starts it like Play.

- **Room invite, accepted:** the invitee's game joins the room by its code. The inviter is told ("bob is joining your room."). Before answering, accounts tells mm (`POST /room-invite`, `docs/rooms-protocol.md`), which lets the invitee into the room when it is invite only (`docs/design/rooms.md` §1.5).
- **Other Games invite, accepted:** the invitee's launcher opens Other Games and joins the room by its code, as a code typed there (`docs/design/brawl-mods.md`): the player's game of the room's, the SD card and host's-game questions, the "no game" popup; a catalog game the player does not have (or has a release behind) downloads first, as the room list's Join does.
- **Direct invite, accepted:** both games get a Direct request (`{"kind": "direct", "connectCode": …}`) naming the other player's code: the invitee's from the invite, the inviter's from `invite-answer`. Each goes to Direct 1v1's character select with the code filled in and searches it on START, so mm pairs them as an ordinary Direct match.
- **No / declined:** the inviter gets a toast. The X answers nothing.

## 6. Hostile input

Everything from the server is checked before it is used: uids by pattern, names through the chat cleaner (32 code points), connect codes by pattern, keys by length, rooms field by field, at most 5000 members, 64 KiB per event (4 MiB for `welcome`). A DM is used only if it comes from a listed player with the session key that player was listed with, whose `kxSig` verifies against their identity key (checked on first use), opens with the pair key, has a `seq` above the last one from that key and a valid signature, and its text survives the cleaner (`docs/chat-protocol.md` §5). Invites must come from a listed player; a Direct invite's code must be that player's own. The renderer only ever gets cleaned text and draws it as text.

Besides the identity key and the ignore list (with its per-account copy, `chat-hidden-synced-<uid>.json`), the only thing on disk is the DM history (§8, with each conversation's `player.json`), which is read back through the same checks as a received line's text (the chat cleaner) and is never more than text in the window.

## 7. Friends

The lists and the requests live in accounts (`docs/design/friends.md` §2): `GET /v1/friends` `{friends, incoming, outgoing}`, `POST /v1/friends/requests {to}`, `POST /v1/friends/requests/{uid}/accept` and `/decline`, `DELETE /v1/friends/requests/{uid}`, `DELETE /v1/friends/{uid}`; the ignore list in `GET /v1/me/ignores`, `PUT` / `DELETE /v1/me/ignores/{uid}` and `POST /v1/me/ignores/import` (each answers `{ignored, imported}`; since 2026-11-30 the GET adds `players`, the ignored accounts as the lists show them (name, code, flag, main, badges; banned ones too), the most recently ignored first, with `since` the time they were ignored). An ignored uid the answer doesn't name (a change the account doesn't have yet, an older server) is named as the launcher knows the player, else by `GET /v1/profiles/<uid>` (at most 10 per read). The launcher reads the lists after `welcome` and again on every `friends` event; a `request` also pops up (until answered or closed) and an `accepted` is a toast. Nobody is told of a decline, and a request from a player the receiver ignores sends no event. Every person in the lists is checked like a listed player (uid, cleaned name, code), and the lists are capped at 2,000 each.

## 8. History

_2026-11-27: a local cache of chat messages, so players see their past history with people; limited in size (oldest messages cleared first), and a chat with a long history opens without lag, reading chunks from disk while scrolling up._

- **What:** every DM line, sent or received (an ignored player's too: the window shows them as spoilers, as it does live), is appended to the launcher's own folder, `<userData>/chat-history/<own uid>/<their uid>/<n>.jsonl`: one JSON object per line (`{"i": id, "o": 1 when sent, "t": text, "a": unix ms}`, a received line also with its signature for a report, §10), `n` an eight-digit chunk number. A chunk is closed at 64 KiB (several hundred lines), so reading never touches more than a chunk or two, however long the history is. Plain text on the player's own disk, kept by own account so two accounts on one PC don't see each other's; nothing goes to the server. In-game chat (`docs/design/chat.md`) is not kept.
- **Size:** all accounts' history together is at most 32 MiB and 4,096 chunk files (`launcher/src-tauri/crates/social/src/chat_history.rs`). Over either, the chunk whose newest line is the oldest is deleted (its folder too once empty), so the oldest messages go first, a chunk at a time. The sizes are read from the folder at the first write of a launch.
- **Who:** each conversation's folder also holds `player.json`, the other player as last seen (the listed player: name, code, flag, main, badges), rewritten when that changes and deleted with the folder's last chunk, so the messages list (§1) can name a player who is offline. It is read back through the same checks as a listed player's. A conversation from before it (or whose file is gone) is named by the player as the launcher knows them now, else by `GET /v1/profiles/<uid>` (at most 10 per list read; a found one is saved).
- **Listing:** `social_conversations` answers every conversation of the account, the one with the newest line first (at most 200): the player and the newest line. Only each conversation's newest chunk is read (which one is known from the folder scan without reading), so the list costs one chunk per conversation.
- **Reading:** `social_history {uid, before}` answers a page of up to 50 lines, oldest first, and the cursor of the next older page (`<chunk>:<line>`, null at the start). The first page (`before` null) leaves out the lines the conversation already has this launch, so the window never shows one twice. Reads and writes go one at a time, in order, so a page sees every line appended before it. A line that doesn't parse or whose text doesn't survive the chat cleaner is skipped; a chunk over 256 KiB isn't read.
- **The window** (`chat_dock.tsx`, `useHistory`) asks for the first page when it opens, and for the next whenever the view is within 200 px of its top (and again while a page doesn't fill it), keeping the view on the same lines as a page goes in above them. A new line scrolls to the bottom only when the view was at the bottom or the line is the player's own, so reading back isn't interrupted. Lines this launch drops from the conversation (it keeps 200) stay in an open window.

## 9. Global chat

_2026-12-02, Sarah's board; design and her calls in `docs/design/global-chat.md`. Server: `accounts/src/global_chat.rs` (the hub's part in `social.rs`), `migrations/0052_global_chat.sql`. Launcher: `social_client.rs` (`send_global`, `load_older_global`, `delete_global`), `renderer/components/social/global_chat.tsx` under the online list in `app/shell/players_rail.tsx`._

One chat for every launcher, under the online list. **Not end-to-end encrypted**: accounts reads every line, as for spectator chat. A line is `{id, uid, displayName, connectCode, country?, main?, mainIcon?, mainIconLabel?, badges?, text, at}` (the author as the online list shows them; `at` RFC 3339). The text is cleaned as a DM's is (`common::chat::clean_text`, 100 code points); the launcher shows it as plain text, links included (not clickable).

- **Sending**: the launcher shows the player's line at once (dimmed), sends `POST /v1/social/chat`, and puts the server's line in its place (from the answer or from the `chat` event, whichever comes first; the event's copy replaces the first pending line with the same text). A refused line goes again, with the server's reason as a toast; a `filtered` one goes without a word.
- **The name filter** (`slur_filter`, `What::ChatMessage`, key `chat`) checks every line before anyone sees it, for at most 1.5 s. Flagged: stored as `flagged`, audit `chat.filtered` (actor `slur-filter`, reason `slur`: `pp-admin user slur-log` lists it), 422. No answer in time (or a failure): the line goes out; if the late answer flags it, it is deleted for everyone (`chat-delete`). Nobody is ever muted for it.
- **Muted** accounts (`chat_muted_at`) are shadow-muted: their line goes to their own stream only and is not kept for `welcome`.
- **Admin delete**: `DELETE /v1/admin/chat/{id}` marks the row deleted (by `launcher:<uid>`), audit `chat.delete`, and sends `chat-delete` to everyone.
- **History**: the hub keeps the last 50 lines (read back from `global_chat_lines` at a restart); scrolling up reads `GET /v1/social/chat?before=` 50 at a time (deleted, filtered, muted and banned players' lines left out). `global_chat_lines` keeps a week (no endless history); `pp-admin chat log [PLAYER] [--limit N]` lists it with what was deleted, filtered or muted. The launcher keeps at most 1000 lines.

## 10. Reports

_2026-12-04: players report global chat lines and DMs (where admins have the trash can), to the board's Chat reports; not as a button, but as "Report message" on a right click of a name or a message._

**Report message** is in the player menu when it is opened on a global chat line (its name or its text) or in a DM (a line of theirs, the chat window's title, the chat tab, the messages list's row); never on the player's own lines. A click reports and says "Reported <name>." (the game chat's words). Both kinds land in `chat_reports` like the game's `chat-report`, so `pp-admin chat-reports` lists them and the agent board's Chat reports column gets a card for each. Five reports an hour per account, the two kinds together.

- **Global chat** (`POST /v1/social/chat/{id}/report`, `group_id` `global-chat`): accounts stores the line and up to 20 lines before it that everyone saw, from its own table, as "name (code): text", all counted verified (as spectator chat's reports).
- **DMs** (`POST /v1/social/dm/report`): `messages` is the `chat-report` list (`docs/chat-protocol.md` §3, `{seq, text, sig}`, at most 20, the text as signed) of the reported player's lines up to the one right-clicked (from a name: all of theirs the window or the conversation has). Accounts names the group itself (`dm-<lo>-<hi>` of reporter and `from`), so only lines of the reporter's own conversation can verify, and checks each signature against `from`'s identity keys (`chat_identity_keys`, which the stream records). For this the launcher keeps each received line's `seq` and signature with it, in memory and in the history file (§8: `"q"`, `"s"`, and `"r"`, the signed text, when the cleaner changed it). Lines saved before 2026-12-04 have none and are left out; a report with no lines is still stored.
