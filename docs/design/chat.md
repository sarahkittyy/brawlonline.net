# Chat: free-text chat with the other players (design)

_2026-10-10. The user's decisions from two question rounds; the wire format is `docs/chat-protocol.md`. Replaces the options draft `chat-ideas.md` (its option B, with the transport changed: rooms keep no peer-to-peer link between games)._

## 1. Decisions

| # | Topic | Decision |
|---|---|---|
| 1 | Where | **Dolphin draws it with ImGui** (its OSD layer), over the game. Not the launcher, not the game's own UI. |
| 2 | Who | **Everyone you are playing with**: a room's members, or the other player of a Direct, Unranked or Ranked match. On for everyone by default, strangers included. |
| 3 | Transport | **mm relays end-to-end encrypted messages** over each game's online connection (`hello`, `docs/rooms-protocol.md` §2). Rooms have no peer-to-peer link between games, so the same path serves matches too. mm never sees the text. |
| 4 | Group crypto | **Pairwise, one copy per recipient**: each player makes a fresh X25519 key pair per room or match; each pair of players derives its own key; a message is encrypted once per other member (at most 3 copies). Joins and kicks need no rekeying. |
| 5 | Signatures | **Each install has an Ed25519 identity key** (registered with the server through `hello`). Every message and every group key is signed inside the encryption, so a report carries proof the server can check, and reports can't be made up. The server still can't read chat. |
| 6 | Library | **Monocypher** 4 (one C file, audited, public domain/BSD) with its optional Ed25519 file, in Dolphin's Externals. The server and `mmclient` use the RustCrypto crates for the same primitives. |
| 7 | During a match | **Shown by default; players can type mid-match.** The title bar's arrow **folds the window to its title bar at the very top of the screen, right of the FPS box** (in the corner when the FPS box is off), like a taskbar entry: "Chat (T)", the chat key's name, and "Chat (T) - 2 unread" while other players' messages wait. The arrow again opens it where it was put. The fold is saved and the same in rooms, menus and matches; a new player starts open. The chat key on a folded window opens it until the box lets go of the keyboard (Esc, Enter on an empty box, a click outside), then it folds again. No close button. This replaced the "Show during matches" option (2026-10-23: few players found it in the launcher, and most played with the big box open); a player who had turned it off starts folded. |
| 8 | Placement | **In the side bar** when the game is 4:3 in a wider window, **else the top-left** of the game. The window is **draggable, resizable and foldable** (decision 7), and remembers where it was put. Text about standard ImGui's size (13 px at 720 lines, growing gently with the window and the screen's DPI scale); the default window a few lines of a few words, covering little of the game. Options > Increase / Decrease font size scales the text from 70% to 200%, saved across games (user request 2026-10-20). |
| 9 | Typing | The rebindable hotkey **"Activate NetPlay Chat" (default T)** opens the box. While it has focus, **only keyboard and mouse input is blocked** from the game; GameCube adapters and controllers keep playing. **The box keeps focus after a message is sent**, so several can go in a row; Enter on an empty box, Esc, or a click outside the window gives the game its keyboard back. Right click on the box: Cut / Copy / Paste / Select all; Ctrl+Backspace and Ctrl+W delete the word before the cursor (user request 2026-10-10). |
| 10 | Ignore | **Click (left or right) a name: Ignore user / Unignore user / Report.** An ignored player's messages are not shown at all, those already in the window and new ones (until 2026-12-30 each was a dark box that a click revealed, as the launcher's DMs still have); unignoring brings them back. Kept by account (not by name), across matches and rooms, **shared with the launcher** (ignoring in one ignores in the other), and since 2026-11-14 stored on the account so it crosses computers (`docs/design/friends.md` §3). When everyone else in the chat is ignored (the opponent of a 1v1, every other player of a room) the window collapses, and a group that starts that way starts collapsed; unignoring leaves it to the player to open it again (user request 2026-10-10). |
| 11 | Font | **Noto Sans + Noto Sans JP** (SIL OFL), shipped in `Sys/Resources`, so kana and kanji in names and messages render on every platform. |
| 12 | Copying | **The lines are text the mouse selects**: drag over them (past the top or bottom scrolls), double click a word, triple click a line; Ctrl+C (Cmd+C on macOS) or a right click's **Copy** copies it, one line per message as `name: text`. Without a selection, Copy copies the line right-clicked. Names keep their clicks, and the space under the last line still moves the window (board card, 2026-12-09). |

## 2. Threat model

| Who | Can | Can't |
|---|---|---|
| Someone on the network path | See that chat happens, its size and timing | Read it, change it, inject messages (all are authenticated) |
| Another player | Send text (cleaned, size- and rate-limited), be ignored or reported | Crash or corrupt the game (every byte is checked), spoof another player's name (names come from mm), replay old messages, fake a report about someone else |
| A compromised mm | Hand out its own keys and read what is sent afterwards, drop or delay messages | Read past chat, forge a message that verifies against an existing identity key |

The play key travels in `hello` unencrypted, like Slippi's tickets; that is out of this design's scope (noted for later).

## 3. What the receiver does with hostile input

In this order, each step dropping the message if it fails (counted per reason):

1. Size first: packets over mm's 8 KiB are refused by both sides; JSON is checked for depth and number overflow (`Gprb::PeerData::JsonSafeToParse`) before picojson sees it.
2. The group is the current one; the sender is a current member whose group key verified against their identity key.
3. Hex of bounded length, decrypt and authenticate (XChaCha20-Poly1305, key bound to the group and both key pairs, sender and recipient in the associated data).
4. Version byte, sequence number higher than any seen from that sender in this group (no replays), signature valid.
5. The text cleaner (`docs/chat-protocol.md` §5): valid UTF-8; control, bidi, zero-width, tag, variation-selector and private-use characters removed; whitespace runs collapsed; at most 2 combining marks in a row; at most 100 code points and 300 bytes.
6. Per-sender rate limit (on top of mm's), then the line goes into a history of at most 100.

Drawing uses `ImGui::TextUnformatted` only (never a printf-style call with peer text), and logs pass peer text only as `fmt` arguments. Nothing is ever interpreted: no markup, no links. Fonts have a fixed set of glyphs, so no text can grow the font atlas past them.

## 4. Lifetime

- **Rooms:** one group per room, for as long as the player is in it. Joins and leaves show as grey lines.
- **Matches:** one group per match, from the moment mm pairs the players. Dolphin shows it once the peer-to-peer session is up (a failed connect requeues and the next ticket ends the group). It ends when either player searches again, joins a room, leaves the online CSS, or quits. A dropped connection to mm (the network, or mm restarting for an update) does not end it: the game asks for the group back once it is online again (`chat-rejoin`), and mm makes it again from both players' requests when it no longer has it (bug report #80, 2026-10-22).
- A new group starts with an empty history. Nothing is stored on disk except the ignore list and the identity key.

## 5. Not in scope

- Quick chat (Slippi's D-pad messages): built 2026-11-26 on top of this chat, `docs/design/quick-chat.md`.
- Friends lists. (The launcher has its own DMs with everyone online since 2026-10-10: `docs/social-protocol.md`. They share this chat's identity key and ignore list, and since 2026-11-27 keep a history on disk, §8 there; this chat still keeps none.)
- Moderation UI: reports are stored and listed by `admin chat-reports`.
