# Global chat (launcher)

_2026-12-02, design pass from Sarah's board ("where could we put a global chat on the main menu??? ... maybe like, in the bottom right of the online people list??"). Mockups only, nothing is built. The shots use the real Online panel, chat box, player menu and stock icons; the sidebar and Home page are a crop of the built launcher. They are in `run/design/global-chat/` (git-ignored), and the mock source is in `run/design/global-chat/kit`._

## 1. Where it goes

**A (CHOSEN 2026-12-02, Sarah: "i like it in the bottom right, uncollapsed by default"): the bottom of the players rail, under the Online / Friends list.** The rail is on every page (it's the shell's right column, `app/shell/players_rail.tsx`), so the chat is always in view while the player browses rooms, replays or settings, and it costs the page no width.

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

- **A line** is the author's main as a stock icon (the Online list's `MainSlot`, including an admin-set custom icon, or the accent dot when they have no main), their name in bold, then the text. Long lines wrap under the icon, Twitch style, which keeps it dense at 272 px. The player's own name is in the accent colour. Hovering a line shows its time.
- **A name is clickable**, as the card asks. A click opens the player menu (Message, View Profile, Invite to game, Add friend, Ignore user, and the admin items for Sarah). It's a menu rather than a DM so a stray click in a busy chat doesn't open a tab. A right click does the same.
- **Ignored players' lines are not shown at all.** This differs from DMs, which use the spoiler box. In a room-wide chat, a "Click to show" box for every line would be noise.
- **The box** is the chat window's own input with the placeholder "Message". Enter sends.
- **Fold**: the chat starts open (Sarah: "uncollapsed by default"). The arrow in the header folds it to its title bar, the same pattern as the in-game chat (`docs/design/chat.md`, the fold to the top). The fold is remembered. Unread lines count only while the chat is folded or the rail is folded.
- **Height**: 45% of the rail by default. The chat is at least 120 px tall, and the list keeps at least 3 rows.

**B (the alternative): a pinned "Chat" tab in the chat bar,** beside the messages button at the bottom left (`b1.png` open, `b2.png` closed with unread). Its window is the DM window's size and opens over the page. It takes no space when closed, but the chat is hidden behind a click, so it never feels alive. A global chat works when people see it moving, which is why A is better.

Not proposed: a third tab in the rail header. The DM-history round already showed the header can't fit one beside Friends' icons, and it would hide the Online list while chatting.

## 2. Moderation

**Server.** A `global_chat` hub in accounts, built like spectator chat (`accounts/src/live.rs`): plaintext, not end-to-end encrypted. Lines go out on the launcher's existing social stream (`docs/social-protocol.md` §3) as `chat` / `chat_delete` events. Posting is `POST /v1/chat`.

- **Who can post.** The social stream already requires online play to be set up (a verified email and a connect code) and refuses banned accounts. Text is cleaned and capped the way spectator chat does it (`common::chat::clean_text`, 100 characters). Rate limits use the same windows (5 per 5 s, 30 per minute), and slow mode turns on when many people are chatting.
- **Muted** (`chat_muted_at`, the launcher's Mute or `pp-admin mute`) is a shadow mute, as in spectator chat: the author sees their own line and nobody else does.
- **History.** New launchers get the last 50 lines on connect. Lines are stored in a `global_chat_lines` table (uid, text, time, deleted_at, flagged) so deletions and filter hits can be audited. Keep them for 30 days.

**Automatic slur filter.** Use the name filter (`accounts/src/slur_filter.rs`) with a new `What::ChatMessage` ("chat message"):

1. The word, regex and allow rules run first. They're instant.
2. Then the AI rule. The line is held until the model answers, for at most about 1.5 s; Mistral-Small usually answers well under that. If the model fails or times out, the line goes out anyway and is checked afterwards. If the late check flags it, it's deleted exactly like an admin delete.
3. A flagged line is shadowed, like a muted author's: the author sees it, nobody else does. It gets an audit_log row (actor `slur-filter`), so `pp-admin user slur-log` lists it. The author is **never** muted or locked automatically, matching the rule for names.
4. Scope stays the same as for names: racial slurs and the rape/pedo words, not general profanity. The current prompt is tuned for names, though. Before it runs on chat, test it on sample sentences (`pp-admin filter test`), probably with a separate AI rule for chat. Chat lines rarely repeat, so the answer cache won't save much; at about US$0.20 per 9k texts, 1000 lines a day costs about 2 cents.

**Admin delete (Sarah).** On an admin account, every line shows a trash button on hover (`a3.png`). It calls `DELETE /v1/admin/chat/<id>` (`require_admin`, `admin.rs`), and the server sends `chat_delete` so the line disappears for everyone, with no placeholder. The row keeps the text with `deleted_at` set, and the audit action is `chat.delete` with actor `launcher:<uid>`. The player menu's Mute and Ban already work from a chat name (`a4.png`). A `pp-admin chat log|delete` mirrors this for the terminal.

## 3. Questions for Sarah

1. ~~A (rail bottom) or B (chat-bar tab)?~~ A, open by default (2026-12-02).
2. Should a name click open the player menu (proposed), or a DM like a click in the Online list?
3. For the AI check: hold the line about 1.5 s until it's checked (proposed), or show it at once and delete it if flagged?
4. A flagged line: shadow it (proposed), or refuse it with a message to the author?
5. Should links be clickable? Proposed: no, plain text only, against phishing.
6. A Report item on lines, like spectator chat's? Proposed: not at first, since you delete directly.

New strings for review: "Chat" (the section title) and "Delete" (the admin tooltip; the word already exists in other pages' messages). The fold arrow reuses "Minimize".
