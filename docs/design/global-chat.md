# Global chat (launcher)

_2026-12-02, design pass from Sarah's board: where a global chat could go on the main menu. Mockups only, nothing is built. The shots use the real Online panel, chat box, player menu and stock icons; the sidebar and Home page are a crop of the built launcher. They are in `run/design/global-chat/` (git-ignored), and the mock source is in `run/design/global-chat/kit`._

## 1. Where it goes

**A (CHOSEN 2026-12-02, open by default): the bottom of the players rail, under the Online / Friends list.** The rail is on every page (it's the shell's right column, `app/shell/players_rail.tsx`), so the chat is always in view while the player browses rooms, replays or settings, and it costs the page no width.

| Shot | What it shows |
| --- | --- |
| `a1.png` | Open. The rail is split: the list on top (about 9 rows in the 711 px window), the chat under it (318 px). |
| `a2.png` | Folded to its 36 px header with the unread count in the Friends tab's amber badge. The list gets its full height back. |
| `a5.png` | Dragged taller. The line between the list and the chat is a drag handle; the height is remembered on this computer. |
| `a6.png` | At 1150 px, the narrowest window where the rail is still open. |
| `a7.png` | Below 1150 px the rail folds itself. The folded strip gets a chat-bubble button under the friends button, with the unread count; a click opens the rail. |
| `a3.png` | An admin hovering a line: a red trash button on the line (tooltip "Delete"). |
| `a4.png` | A name clicked: the player's own menu, the same one a right click opens in the Online list. An admin's menu has Mute / Rename / Ban User under the line. |

How it works:

- **A line** is the author's main as a stock icon (the Online list's `MainSlot`, including an admin-set custom icon, or the accent dot when they have no main), their name in bold, then the text. Long lines wrap under the icon, Twitch style, which keeps it dense at 272 px. The player's own name is in the accent colour. Hovering the name shows the player's hover card (the one names show elsewhere, `docs/design/profiles.md` §8); hovering the text shows when it was sent (the clock, with the day before it on a line from an earlier day) (board card, 2026-12-09; before, the whole line had a plain title with the clock).
- **A name is clickable**, as the card asks. A click opens the player menu (Message, View Profile, Invite to game, Add friend, Ignore user, and the admin items for Sarah). It's a menu rather than a DM so a stray click in a busy chat doesn't open a tab. A right click does the same.
- **Ignored players' lines are not shown at all.** This differs from DMs, which use the spoiler box. In a room-wide chat, a "Click to show" box for every line would be noise.
- **The box** is the chat window's own input with the placeholder "Message". Enter sends.
- **Fold**: the chat starts open. The arrow in the header folds it to its title bar, the same pattern as the in-game chat (`docs/design/chat.md`, the fold to the top). The fold is remembered. Unread lines count only while the chat is folded or the rail is folded.
- **Height**: 45% of the rail by default. The chat is at least 120 px tall, and the list keeps at least 3 rows.

**B (the alternative): a pinned "Chat" tab in the chat bar,** beside the messages button at the bottom left (`b1.png` open, `b2.png` closed with unread). Its window is the DM window's size and opens over the page. It takes no space when closed, but the chat is hidden behind a click, so it never feels alive. A global chat works when people see it moving, which is why A is better.

Not proposed: a third tab in the rail header. The DM-history round already showed the header can't fit one beside Friends' icons, and it would hide the Online list while chatting.

## 2. Moderation

**Server.** The hub's part lives in the social hub (`accounts/src/social.rs`), the endpoints in `accounts/src/global_chat.rs`. Like spectator chat, it's plaintext, not end-to-end encrypted. Lines go out on the launcher's existing social stream as `chat` / `chat-delete` events, and posting is `POST /v1/social/chat`. The protocol is in `docs/social-protocol.md` §9.

- **Who can post.** Only a launcher with its social stream open can post. The stream already requires online play to be set up (a verified email and a connect code) and refuses banned accounts. Text is cleaned and capped as DMs are (`common::chat::clean_text`, 100 characters), with the DMs' rate limits (5 per 5 s, 30 per minute). No slow mode was built.
- **Muted** (`chat_muted_at`: the launcher's Mute or `pp-admin mute`) is a shadow mute, as in spectator chat. The author sees their own line and nobody else does.
- **History.** New launchers get the last 50 lines on connect. Scrolling up reads older ones 50 at a time (`GET /v1/social/chat?before=`). A page is asked for once the view is two screens (at least 800 px) from the top, so it is in before the view gets there; Chromium's scroll anchoring keeps what is in view in place as it goes in (the code moves the view itself only at the very top, where Chromium doesn't), and a line's row is drawn again only when that line changed, not on every social update (bug report #611). WebKit (Linux and macOS) runs a wheel's smooth scroll to where it set out for whatever the page does meanwhile, so there older lines are drawn, and a view that got to the bottom goes to the newest line, only once the scroll has ended (bug report #963); for the newest line at most half a second after the wheel's last turn, since in a busy chat each new line's own scroll events kept the scroll from ever ending (board card 2498). Lines are stored in `global_chat_lines` for **a week** (not endless history), with muted, flagged and deleted marks. `pp-admin chat log` lists them.

**Automatic slur filter.** This uses the name filter (`accounts/src/slur_filter.rs`) with a new `What::ChatMessage` ("chat message"):

1. The word, regex and allow rules run first. They're instant.
2. Then the AI rule. The line waits for the model, for at most 1.5 s (it may wait on the filter as long as that is fast). Meanwhile the author's launcher already shows it, dimmed, so the author sees at once that it was sent. If the model fails or takes longer, the line goes out. If the late answer flags it, it's deleted for everyone.
3. A flagged line is **removed, the author's copy too**. The server answers 422 `filtered` and the launcher drops it without a message. The line is kept as `flagged`, with an audit_log row (actor `slur-filter`, reason `slur`), so `pp-admin user slur-log` lists it. The author is **never** muted automatically.
4. The scope is the same as for names: racial slurs and the rape/pedo words, not general profanity. **The current prompt and word rules were tuned for names.** A word rule matches anywhere in the folded text (spaces dropped), so across a whole sentence it can match across word boundaries. Check them on chat sentences before relying on them: `pp-admin filter sample add flag|pass TEXT --what chat`, then `pp-admin filter test`. A separate chat rule may be needed. Chat lines rarely repeat, so the answer cache won't save much. At about US$0.20 per 9k texts, 1000 lines a day costs about 2 cents.

**Admin delete (Sarah).** On an admin account, every sent line shows a red trash button on hover. It calls `DELETE /v1/admin/chat/<id>`, and the line disappears for everyone, with no placeholder. The row keeps the text, with `deleted_by` set to `launcher:<uid>`, and the audit action is `chat.delete`. The player menu's Mute, Rename and Ban work from a chat name. Deleting from pp-admin wasn't built: only the launcher's delete tells the launchers.

**Discord log (2026-12-03): every global chat line goes to #logs.** The brawlonline-bot reads `GET /v1/bot/chat?after=<id>&deletedSince=<time>` every 5 s with `BOT_FEED_TOKEN` (404 without it) and posts each line in #logs: the muted and filtered lines too, marked, and each later deletion with who made it (the admin's name, or the filter). A line is in the feed once it is 2 s old, so the bot's id cursor never skips a line whose insert committed late.

**Simpler log, deletes from Discord, `/lookup` (2026-12-04): a simpler log, deleting a line's message there deletes it in the launchers, and moderator commands.** Each line is now its own message, `**name**: text` (Discord shows the time), marked *(muted)* or *(filtered)*. A line deleted elsewhere (an admin's launcher, the filter answering late) is struck through in its message with who deleted it, instead of a second line. A moderator deleting a line's message in #logs deletes the line for everyone: the bot finds who did it in the audit log and calls `DELETE /v1/admin/chat/{id}` for them. The bot's key now also opens the admin endpoints (`/v1/admin/players`, `users/{uid}` and its `muted`/`banned`, `chat/{id}`, and the new `users/{uid}/chat?limit=`, a player's last lines with their marks) when it names the Discord moderator in `X-Moderator`; the audit actor is `discord:<username>`. `/lookup user:` (Discord's Timeout Members permission) autocompletes names and connect codes and answers only the moderator: name, code, Muted / Banned / Name locked / Socials locked, their socials, their last 10 lines, and the buttons Mute, Ban, Rename, Lock name, Clear socials, Lock socials. Each is a toggle (Mute becomes Unmute), Ban and Clear socials ask for a second click, and Rename opens a form with the name and connect code. Room renames stay launcher-only.

## 3. Sarah's answers (2026-12-02)

1. A, the bottom of the rail, open by default.
2. A name click opens the player menu, not a DM. The player's own name opens nothing.
3. The line waits for the filter, as long as it's fast (1.5 s at most). The author sees it at once.
4. A flagged line is removed, the author's copy included. Nobody is muted automatically.
5. Links aren't clickable.
6. No Report option. _Changed 2026-12-04 (players can report global chat and launcher DM lines into the board's chat reports, from the right-click menu rather than a button): the player menu opened on a line's name or text has **Report message**, see `docs/social-protocol.md` §10._
7. History is kept a week. Scrolling up loads older lines. While the view is scrolled up, "Back to bottom" shows, and the view follows new lines only while it is at the bottom. Only the player moving it up ends that (wheel or trackpad, scrollbar, keys, controller): a view that leaves the bottom any other way still follows, and goes back once the scroll has ended. Before, any scroll that left the bottom ended it, and a smooth scroll ending where the bottom had been, or macOS moving the view by itself, was enough.

New strings for review: "Chat" (the section title, and the folded rail button's tooltip) and "Delete" (the admin tooltip). "Back to bottom" is hers. The fold arrow reuses "Minimize".

## 4. Built (2026-12-02)

Shots of the real components in the window: `run/design/global-chat/built-1-open.png`, `built-2-admin-hover.png`, `built-3-folded.png` (2 unread), `built-4-few-lines.png`, `built-5-rail-folded.png`, `built-6-scrolled-up.png`.

- Launcher: `components/social/global_chat.tsx` (+ `.module.css`, `.test.tsx`) under `OnlinePlayers` in `app/shell/players_rail.tsx`, shown once the social stream is set up. The folded rail has a chat button with the unread count. `lib/social/global_chat_seen.ts` holds the unread count. The height is a share of the rail, dragged on the line above the chat (`GLOBAL_CHAT_HEIGHT`), and the fold is remembered (`GLOBAL_CHAT_FOLDED`).
- It needs a server deploy (migration 0052) and a launcher release. An old launcher ignores the new events and welcome fields; a new launcher on an old server shows an empty chat whose sends fail.
