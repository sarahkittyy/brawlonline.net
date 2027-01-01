# Tournaments: the whole experience, walked as a player and as a TO

Walked 2026-12-30. Nothing was fixed or redesigned: this is a list of what a
regular person runs into. Suggested fixes are suggestions; any new wording needs review first.

**Fixed since** (2026-12-30, the TO's controls; `tournaments-ui.md` 3.2 and 3.3): 1.8, 1.9, 1.10, and 17, 21, 22, 23, 24, 25 (what
a TO who plays can do) and 27 of part 2; and "Absent" of a player who is in a set of another event now says so to the TOs.

Fixed too (the same day, what a player is told; `tournaments-ui.md` 5): 1.4, 1.11, and 7, 9, 11, 12, 13, 18, 19, the partner who leaves
(5), new staff (25) and the substitute's reason (28) of part 2; 1, 2 and 6 of part 3; 4 of part 4.

And the set's own room (the same day; `tournaments.md` 5): 1.1, 1.2, 1.7, the "nothing opened" half of 1.6, 5 of part 3, and
of part 2: 15 (the launcher tells the players) and 10 (from the second game on, a set being played says so). Four more came out
of playing real sets: a quit game could be reported only once its players had left each other, absence clocks ran during every
game after a set's first, the bracket gave every game the first one's characters, and a game being played when matchmaking
crashed was not counted.

**How it was walked.** The real launcher, up to ten at once logged in as different people, on a separate staging stage
with made-up tournaments; the website pages in a browser; and real games in this branch's own Dolphin. Results marked
**[screen]** were seen happening. **[code]** means read in the code only. Screenshots are in the main checkout's
`run/design/tournaments-ux-review/` (not in git), named by their first number, for example `211`.

**What worked with real games.** Three sets were opened from Play. One set was played whole (Bo5, 3-0) and reached the
bracket by itself; a grand final was played whole through a TO's correction, a crash and a rejoin (3-1), and ended the
event. No desyncs.

---

## 1. Would break or stall a real tournament

### 1.1 After a set, both players are left in a room that no longer counts [screen]
- **Who, when:** both players, the moment any set ends. Worst when the same two meet again (winners final, then grand final).
- **What they see:** the game goes back to the character select in the same room, now with "P+ default" rules and "READY TO
  FIGHT!". The next set is already called in the launcher and its clock is running. The game does not mention it.
- **What happens:** both press START and play. The room starts a new Bo5, shows its score and stars, and none of it reaches
  the bracket. The real grand final stays 0-0 and both players run towards "Absent". Pressing Play for the real set is
  refused: "Finish your current game first." The bracket even shows the eye on the grand final, because the launcher finds
  the game by its two players, so a TO who watches sees the wrong game and thinks all is well.
- **Reproduced:** on purpose once (one full game played, not counted), and by accident once more while testing something else.
- **Suggested fix:** when a set ends, close its room or lock it, and say in the game what is next. If the same two are in
  the next set, take them straight to its room.
- **Shots:** 210, 215, 216, 217wrong, 221, 223.

### 1.2 A player can win games, and whole sets, by saying so [screen]
- **Who, when:** a player whose opponent is not looking at the set.
- **What happens:** "Report a quit game", then "I won", works before any game was played, even if the opponent never
  answered the call. After the confirm time (60 s) it counts by itself. Three times over takes a Bo5 in about three minutes.
  It is stored as a played 0-3.
- **What the victim sees:** nothing, unless they have that set open. No card, no sound, no change in the sidebar. Their called box
  then disappears. The TO gets no notice either.
- **Suggested fix:** accept a claim only for a game the room saw start. Tell the opponent with a card, wherever they are. Do not let
  a claim confirm itself while the opponent has not answered the call.
- **Shots:** 60-65, 81-85.

### 1.3 Nobody tells a TO that they are needed [screen]
- **Who, when:** a TO on any other page, or playing.
- **What happens:** an absence, and a player's "Ask TOs" message, give no card, no sound and no dot. They show only as a number on the
  Staff tab of that one tournament's page. "Staff decide" is the default for absences, so a set with an absent player stands still
  until somebody happens to look. Disputes and objections do reach a TO elsewhere (71, 88).
- **Suggested fix:** the same card for absences and for messages to the TOs; a dot on Tournaments for staff.
- **Shots:** 43, 49-51, 53, 75-77.

### 1.4 Missing check-in is silent [screen]
- **Who, when:** an entered player whose launcher was closed when check-in opened.
- **What they see:** on opening the launcher: no card, no dot. The list says "Check-in" for everyone, not "you need to check in". If the
  event starts first, it vanishes from "Your tournaments" and its page shows nothing about them.
- **If they were online** they get a card that says only "You were removed.", with no reason. Before check-in opens, nothing
  says there will be one, or that missing it takes you out.
- **Suggested fix:** decide the card from where the player stands, not only from the moment it happened, and give the reason when removed.
- **Shots:** 05, 22, 32, 125-128, 189.

### 1.5 The game never says it is a tournament set, or that a clock is running [screen]
- **What they see:** a room code, "Waiting on: Quartz, Thistle", "Tournament Ruleset", "Best of 5". No tournament, no round, no clock, no
  "press START". The clock that can cost them the set is only in the launcher, behind the game.
- A player called while in any other game (a leftover room, a friend's room, a Ranked game) sees nothing in the game. With 60-second
  auto-forfeits, two players sitting in the game lost their set by forfeit with no word on their screen (257-262).
- Not tried in a Ranked game itself; the leftover room is the same case for the launcher and the game.
- **Suggested fix:** the round and the clock in the room's header, and one line in any game when a set is called.
- **Shots:** 193, 195set-a-ready, 258.

### 1.6 Play can do nothing, and still count as an answer [screen]
- **No room yet, or matchmaking down:** 8 seconds of nothing, then the button is back. No message (160, 161). Same with the
  whole server down (163).
- **No disc set up:** Play answers the call and restarts the clock, though no game can open. The player first learns that a disc
  is missing when their set is called (45, 46). In an event for another mod, they first learn it then too: "You don't have any game
  matching this hash!" (141).
- **Suggested fix:** say why nothing opened; answer only once the game is opening; check disc and game when entering or checking in.

### 1.7 A crash of the matchmaking server in the middle of a set [screen]
- **When:** matchmaking is killed. (Corrected 2026-12-30: this said "which every deploy does". A deploy stops it normally, and then
  it saves its rooms and puts them back, the sets' too: `a_tournaments_set_goes_on_after_mm_restarts`. The walk had killed it hard.)
- **What they see:** "Room not found." in red over "READY TO FIGHT!". The score is kept and a new room is made, but only the launcher knows.
  The first Play is refused with "Finish your current game first." although no game is running.
- **If they pressed START first**, the room-code keypad opens. Play then joins the set underneath it: both players look at a keypad and
  "Room not found." for about a minute while the timers strike stages for them, and then a match starts.
- **Suggested fix:** the game rejoins the set's new room by itself.
- **Shots:** 274, 276-278, 287.

### 1.8 Settling a dispute: the obvious buttons are the wrong ones [screen]
- **What the TO sees:** red Forfeit [Player] [Player] [Both], and Dismiss. Forfeit ends the whole set. The right act for one disputed game is to click an unlabelled
  small square in the score grid and then "Save 1-0".
- **Suggested fix:** for a disputed game, offer "who won game N" with the two names, above everything else.
- **Shots:** 72, 78, 79.

### 1.9 Settings that are not what the TO typed [screen]
- **Number fields** correct every keystroke: typing 16 in Entrant cap gives 26, typing 120 in Absence time gives 3020 (14).
- **Unsaved changes vanish** without a word when the tab is changed.
- **Start ignores unsaved changes.** Absence time typed as 90, then Start: the event runs with 300, and the box still says 90 (185-187).
- **All events' settings are on one long page**, whichever event is chosen, each with its own Save and Start. With several events the first Start on the
  page is easily the wrong event's (187).

### 1.10 Steps that cannot be taken back, asked too lightly [screen]
- **Delete** is offered on a running tournament. One "Delete: ...?" removes everything (the server allows it [code]). Nobody who entered is told [code]. Shot 307.
- **Open check-in** happens on one click and cannot be closed again. **Start** asks only "Start: Singles?" and does not say that players who are not checked in,
  or have no partner, will be taken out (18, 30, 186).
- **Publish** does not say that it cannot be undone (15, 16).

### 1.11 A disqualified player is told to keep waiting for their next set [screen]
- Their page says "Winners final vs Winner of B", then "Losers final vs ...", until the event ends and it says "DQ".
- Shots: 98, 99, 103.

---

## 2. Would confuse a regular person

### Entering and waiting
1. **Not logged in:** no Enter button and no hint that logging in is what's missing (04, 21, 135).
2. **The website** never says that entering is done in the launcher (152, 153).
3. **Which game it is** (Project+, vBrawl, a mod) is not on the list. A vanilla Brawl event looks like a P+ one (01, 02).
4. **"Entered" during check-in** next to a separate "Check in", with nothing saying you are taken out without it (22). Someone who enters during check-in gets no card.
5. **Doubles:** Enter enters you alone and then says "Entered" and "No partner". Only people who already entered alone can be asked, and nothing says that
   unpaired players are taken out at the start (110-112). A partner leaving is not told to the other, whose old card still says they are partners (115, 116).
6. **Leave** has no confirm before the start. After the start there is no way to drop out at all, and nothing says to ask a TO.
7. **Several events in one tournament** gave four identical "Check-in is open." cards in one case; the event's name is easy to miss.

### Being called and playing
8. **The clock is a bare number.** Nothing says what it counts, or what happens at zero (35, 47, 48). "Absent" is not explained to the player it is about.
9. **While playing the set,** the launcher still shows "Called" with Play, in the card and the sidebar. Pressing it says "Finish your current game first." (197, 200).
10. **Between two games** of a set everybody else sees "Called" again, with a new clock (205).
11. **"Call again" reaches nobody:** no new card, and the player's sidebar stays at 0:00 for up to 30 seconds (57).
12. **A set released from hold gives no card** to a player who closed the first one (171, 175, 177).
13. **A disputed set tells its players "Held for the stream"** (73).
14. **After a disagreement** both players see two claims, not that a TO was called, and cannot take theirs back (69, 70).
15. **A TO's change is never told to the players:** a corrected score, a ruling, a reset (80, 94, 95). In the game, the character lock and the score line just go away.
    After a correction to 1-1 the game still showed one star against none, until the next game began (235).
16. **A forfeit during a game** does not reach the game: the players play on in a set that is over, while their next one is called (286, 291).
17. **"DQ" means two things.** Losing one set by forfeit shows as "DQ", the same as being out of the tournament (292).
18. **The clock can stop.** With the game open and the launcher not focused, its clocks are paused to save power, so on a second screen the
    absence clock is frozen or wrong. Seen once: 6:24 left on a five-minute clock [screen, cause in code].

### Finishing
19. **Winning shows "1st"** in small text, and nothing else. No card, for anyone, that the event is over (101, 102, 253).
20. **A week later** the results are fine to read (201), but a player's own replays and match history do not say which tournament a set was from (204).
    The Spectate page calls a tournament set "Room" (199).

### Running it
21. **The TO's next step** (open check-in, Start) is at the bottom of a long settings page (13, 25).
22. **Nobody can see who has checked in.** People who have not look the same as before; no "3 of 5"; the buttons appear only under the mouse (25, 183, 233).
23. **Start with too few checked in** is refused with "An event needs two entries to start.", although several are entered (19).
24. **Two TOs on the same set** both succeed and the last one wins, with no word to either. One refusal is a raw "the set is not being played".
25. **Staff who play** can rule on and forfeit their own sets, and their "Ask TOs" button does nothing (92, 93). New staff are not told they were added (91).
26. **A TO's page can be about 20 seconds behind** before the event runs.
27. **Cancel's popup** asks "Cancel tournament?" with the buttons CANCEL and CONFIRM (120). Cancel is still offered on a finished tournament (104).
28. **Declining a partner request** is not told to the one who asked [code]. A player replaced by a substitute gets only "You were removed." [code].
29. **With the server down** an open tournament page shows no sign that it is old (162).

### start.gg and parry.gg
30. An event that is not connected yet shows 0 of 64 beside the people who did sign up (130).
31. The start.gg and parry.gg chains, red and broken, stand over the list for everybody, also those who will never need them (02).
32. On parry.gg, that linking is needed is only in a tooltip.

---

## 3. Clutter to remove

1. **The same Play button four times** for one set: page strip, feed, sidebar and card. Five with the set open (35, 211).
2. **"Singles started."** card beside the call card that says the same thing better (188, 257).
3. **Three chats on one screen** (everyone, this tournament, Ask TOs), two of them open boxes that say "Message" (73). The last two also show for people who did not enter (05).
4. **Everyone twice** on a start.gg event's entrants, and its start.gg button twice (132, 136).
5. **"Report a quit game"** before the first game.
6. **Up to four cards** over the chat and the bracket (139, 141).
7. **Seed numbers and "Bo3, Bo5 top 8"** for players, also in a four-player event where every set is Bo5.
8. **LEAVE, FFA, the lock and the seat** in the room's header during a tournament set (193).

## 4. Polish

1. The Staff tab with nothing in it is headed "Ask TOs" (28, 37).
2. The first Play of a fresh install took about 25 seconds before the game opened (the disc is checked); only a toast shows it.
3. "How do you want to play?" popped up over the launcher right after a set, with the next one called (212).
4. Cards are kept in memory only, six at most: a restart loses all but the called set's.
5. The start time passing changes nothing on the page.
6. A set's page link opened by someone logged out works well (205). Keep.

---

## 5. Decisions already made that felt odd in practice

Not holes. Listed because the walk showed how they feel.

- **Two events at once** (decision 50): a player busy in one is "Absent" in the other. The TO cannot tell this from someone who left (207).
- **Both absent, one goes on by a coin's toss** (decision 20): an auto-forfeit event where nobody ever played finished with a champion (263).
- **Forfeit [Both]** takes both players out of the event, while forfeiting one ends only that set. The popup does say "DQ" (301, 302).
- **A crash loses the game** (decision 61): it counts at once and works well. The crashed player is not told that is why (241-243).

## 6. Worked well

Called card and sidebar when the launcher is open, also when opened late. Rejoining after a crash, with "Set paused: Thistle left" in the other's game. Moving from an idle leftover
room to the right one with Play. The dispute and objection cards to TOs. The reset button that names every set it undoes. Cancelling, and telling the entrants. The website pages,
also on a phone. Pages recover by themselves when the server is back.

---

## 7. What was covered

| State | Player | Helper / TO / owner | Not entered / logged out |
|---|---|---|---|
| Draft | - | screen | screen (does not exist for them) |
| Registration, not entered / entered | screen | screen | screen |
| Doubles: alone, asked, paired, partner left | screen | code | screen |
| Check-in: open, done, missed (open and closed launcher) | screen | screen | screen |
| Set waiting, called, called elsewhere, absent | screen | screen | screen |
| Set held, released | screen | screen | - |
| Set being played, between games | screen (real games) | screen | screen |
| Crash, rejoin, matchmaking restart, server down | screen (real games) | screen | - |
| Claimed, disputed, ruled, objected | screen | screen | - |
| Corrected, forfeited (one, both, by clock) | screen | screen | - |
| Set reset | code | popup only | - |
| Disqualified, put back | screen / code | screen | - |
| Substituted | code | code | - |
| Out, placed, won | screen | screen | screen |
| Cancelled | screen | screen | screen (website) |
| Deleted | code | popup only | - |
| start.gg / parry.gg event | screen (stand-in) | screen (stand-in) | screen |
| Event for another mod | screen, up to Play | code | screen |

**Not tested**
- The real start.gg and parry.gg. Only the real ones can show: the sign-in page and its refusals, a token running out, their request limits, how fast a result appears there, and
  a real entrant list with odd names.
- A doubles set in the game. A set of another mod in the game. EmissaryRecomp, Mac, Linux, phones, Wii.
- Being called during a Ranked game itself, and two players who cannot connect to each other.
- More than ten people at once, or a real network: every game was on one PC.
- Settings > Connections was hidden in the build that was walked. It was fixed during the walk; not walked again. The promoted tournaments were not walked either.
- The website while only testers see tournaments [code: it shows nothing to anyone else].
