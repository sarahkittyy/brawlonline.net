# Tournaments in the launcher (design and first build)

_2026-11-18, revised 2027-01-01. The launcher's pages for tournaments: familiar to people who know other bracket sites, in the launcher's own look. What the server does is `tournaments.md`; this is the launcher's side of its §11. It is a closed beta (`tournaments.md` §12.1): the page is there for the accounts on the beta's lists._

## 1. Research: the rules this follows

Read 2026-11-18 (one research agent, 26 fetches). The most liked rule sets for coding agents that fight generic AI-made design, and what start.gg does:

| Source | Stars (about) | What it is |
|---|---|---|
| anthropics/skills `frontend-design` | 197k (whole repo) | Anthropic's skill: the looks that read as AI-made |
| nextlevelbuilder/ui-ux-pro-max-skill | 151k | A checklist (read: its README only) |
| Leonxlnx/taste-skill | 118k | Landing pages mostly; its rules for copy carry over |
| pbakaus/impeccable | 113k | The only one with a mode for app screens ("Operate") |
| Nutlope/hallmark | 57k | Numbered "slop gates", interaction and states |
| ibelick/ui-skills `baseline-ui` | 11k | A MUST / NEVER list |
| Dammyjay93/interface-design | 6k | Product UI: dashboards and tools |
| vercel-labs/web-interface-guidelines, raunofreiberg/interfaces | 1k, 2k | Engineering correctness: focus, hit targets, states, motion |
| Linear, "How we redesigned the Linear UI" | | Alignment, less colour in the chrome |
| start.gg's help pages | | Reporting, online play, moderation |

Not verified: Refactoring UI (summaries only), Challonge (only "mark a match underway"), parry.gg (nothing found). The launcher's redesign read four of the same guides (`launcher-redesign.md` §1); its eleven rules stand and are not repeated here.

**What marks a screen as generated**, and so what these pages do not have: a card inside a card; content chopped into identical rounded cards of icon, heading and text; a coloured bar down one side of a rounded box; a 1 px border with a wide soft shadow, or a coloured glow; a small label over a heading; uppercase letter-spaced labels and table heads; a monospace face as a "technical" costume; middle-dot strings of facts; an arrow glued to a button's text; a dot before a label as decoration; a big number in a tile; a sparkline or a ring standing in for content; emoji as icons; the same hover lift on every box; a fade and slide on everything; a modal for something that needs neither an interruption nor protected focus; **invented copy** (explanations, made-up numbers, "seamless"); and the browser's own scrollbars, selection and focus rings left as they came.

**The rules taken, each with what it decides here:**

| # | Rule | Here |
|---|---|---|
| 1 | The existing system's tokens and parts before any new one; never two systems on one surface (ui-skills, interface-design) | `--page`, `--shell`, `--raised`, `--line`, `--line-soft`, `--text-dim`, `--accent-primary`; the rail's rows (`MainSlot`, `PlayerName`, the player menu), the chat bar's windows, the leaderboard's segmented buttons, MUI's icons. No new colour but two states' (rule 6) |
| 2 | In a tool, expression is type, palette, density and one signature move; layout and controls stay the ones people know (impeccable Operate) | The bracket is start.gg's: rounds left to right, winners over losers, the grand final at the right, two-row sets. The signature move stays Brawl's frame, on the one main action only (redesign rule 2) |
| 3 | One focal element a view (interface-design, hallmark) | On a tournament: the player's own state with its one button. The framed button appears nowhere else on the page |
| 4 | Hierarchy from weight and dimness before size; four levels of text (interface-design) | Sizes 12 / 13 / 15 / 18 / 28 only (the redesign's scale). A set's winner is bright, its loser `--text-dim`: no size change |
| 5 | Depth by small steps of lightness and thin lines, never shadows, on a dark theme (interface-design, impeccable) | A set is a `--raised` box with a `--line-soft` edge; the page has no panels around panels. The only shadow is the chat windows' own |
| 6 | Grey builds the structure; colour is for state, action and identity; never colour alone (interface-design, ui-ux-pro-max) | A set's state is an icon and a colour: playing (the accent, the live dot the Spectate list has), called (amber, the Friends tab's request colour), held (a pause), a dispute or objection (the error red, a flag). Everything else is grey |
| 7 | `tabular-nums` for scores, seeds, clocks and counts (Vercel, Rauno) | Everywhere a digit can change |
| 8 | Nothing changes weight or border width on hover or selection: it moves the layout (Rauno, hallmark) | Hover and selection change colour and background only |
| 9 | Dense rows cut names with an ellipsis; test short, usual and very long names (ui-skills, Vercel) | The seeded names run from 2 to 15 characters, and teams of two |
| 10 | Empty, sparse, dense, loading and error for every view; an empty view has one next action (Vercel) | The list's three parts, a bracket before the start (the entrants, seeded), an event of two and of 64 |
| 11 | Every control has hover, focus-visible, active and disabled; disabled is opacity, the cursor and the attribute (hallmark) | A button is disabled only during its own request |
| 12 | Loading keeps the label and the width (Vercel) | A button in a request keeps its text and dims |
| 13 | Destructive or irreversible: confirm, or offer undo. A toggle applies at once (ui-skills, Rauno) | Confirmed: delete, cancel, start (it drops who did not check in), DQ, reset with later sets, forfeit. At once, because their opposite is one click away: hold / release, stop / start the clocks, call again, check in, pin, featured |
| 14 | An error shows by the action that caused it and says what to do (ui-skills) | The server's own sentence under the control that sent the request; a toast only for what has no place on screen |
| 15 | Success shows as the result itself, not a toast (hallmark, Rauno) | The view is read again and changes; no "Saved" |
| 16 | No animation on what happens often; at most 200 ms, ease-out, transform and opacity; looping animation stops off screen; reduced motion honoured (Rauno, ui-skills) | One looping animation: the glow of the player's own called set, off under `prefers-reduced-motion` |
| 17 | Hit areas of 24 px at least on a desktop (Vercel; the 40-44 px of others is for touch) | Icon buttons are 26 px, rows 28 px |
| 18 | Every flow works from the keyboard; icon-only buttons have a name (Vercel) | Sets, rows and tabs are buttons; Esc closes the set's panel |
| 19 | Long lists are windowed (Vercel; the launcher's redesign, round 6) | Entrant rows and bracket sets are `content-visibility: auto` with their size given, so only what shows is laid out |
| 20 | Words are the product's own nouns; a control names its act; no explaining text (impeccable, hallmark; the launcher's own rule) | §6 lists every new string |

**What start.gg's users expect**, kept: a set has four states (not started, called, in progress, complete), told apart by colour; the player's own match is shown outside the bracket, on the tournament's front, with the clock; a click on a set opens it, for a player with their own actions (check in, report, confirm), for an admin with report, chat and moderate; a quick report is a winner, a score (3-0, 2-1) or a DQ, and each game's detail is optional; an admin's list of sets puts the ones asking for a moderator on top, in red; resetting needs a confirm. From memory, not verified this time: sets named in the losers' bracket by where their players come from, and hovering a player lighting their whole path.

Where the sources disagree: caps labels and dot-joined facts are banned by hallmark and left to the existing system by impeccable; the launcher already banned caps (redesign rule 6) and uses a dot between a name and a code nowhere, so neither is used. Motion: ui-skills says none unless asked, impeccable one authored moment; the called set's glow is that one.

## 2. Where it lives

- **The sidebar's trophy** is a page now, **Tournaments**, where the trophy was (last of the pages, gold as it was). It no longer opens `TOURNAMENTS_URL` in the browser. A dot on it says one of the player's sets is called.
- **`/main/tournaments`**: the list. **`/main/tournaments/<code>`**: one tournament; `?event=<n>&tab=<bracket|entrants|results|details|staff>` are in the address, so Back and a link land where they should.
- **The player's called set shows on every page**, in the sidebar over the queue box (the queue box's own look): the tournament, the opponent, the clock, and the framed Play. That is "tell a called player wherever they are" (`tournaments.md` §4.2) for the launcher. It has no Play, and does not glow, while their game is in the set's room; it shows the set's score, and "Disputed" when the set waits for a TO's ruling.
- **The players rail** on a tournament's page is the tournament's (decision 32): two tabs in the rail's own tab look, **Feed** and **People**. Off a tournament's page the rail is Online / Friends as ever.
- **The chat bar** gains two pinned tabs on a tournament's page, left of the DMs: the tournament's chat (a `#`) and the player's thread with the staff (an `@` in the accent, "Staff chat" on hover: decision 24). Staff open a player's thread from the Staff tab's list or the player's menu; each is one more `@` tab. A set's chat (a speech bubble and who else is in it) is opened from the set's panel, and has its tab as soon as something in it waits. "Ask TOs" is there for those who entered, and for whoever wrote to the staff before. Each tab has the count of its lines not read, one window is open at a time, beside an open set's panel rather than over it, and its empty box says whom it goes to ("Message Onyx"). The global chat is not in the rail of a tournament's page.
- **The chat bar on every other page** has a tab for each tournament where something waits for the player (`tournaments.md` §17): a trophy, its name and the count of all of it. A click opens the tournament, on the event it is in, where the counts are on the chats, the set in the bracket and the Staff tab. The tab is gone once the tournament was opened or its ✕ clicked, and comes back with the next line, dispute, objection or absent player. A new line and an absent player sound like a DM.

## 3. The pages

### 3.1 The list

A table, not cards: bordered, with a column header, everything aligned. Three parts in the server's order (decision 11), each under a plain heading, each in a bordered panel with a header row, and each left out when empty: the player's own, the featured ones, everyone else's. Columns: the phase (icon and word), Name, Owner (white, a button: the owner's profile; the list's `owner`, the staff member with that level), Game (what its events play, a main game with its picture from Home; under 860 px, or when its events play several, the pictures alone; an Other Games game has a disc), Entrants (each event as its icon, one person or two, with entries / cap), Starts. Under 690 px of page the start gives way, under 520 the owner. An event of theirs says beside it what they owe or how it ended for them: Called, Check in, their place, DQ, Missed check-in. Create is the page's one button, top right; it asks for a name only (the server's defaults do the rest) and opens the draft on its Details.

Tournaments held elsewhere that are promoted (`tournaments.md` §12.3) are rows under Featured, after ours: the name, the site in the platforms' plate ("start.gg", or the link's own host) with the open-outside arrow, and the day, or first and last day, under Starts. The phase and entrants stay empty, the name has the owner's column too, and the row opens the link in the browser. Under 690 px the day takes the entrants' place, since it is what the row is for; under 520 the plate is its arrow alone. No new words.

### 3.2 A tournament

```
‹  Catfight 3  ● Running                                              🔗
   toa · Sat 21 Nov 19:00
 [✓ Singles 14] [👥 Doubles 6] [👤 Crews 3] ...                         the events: tabs, as many lines as they take
 Double elimination · Bo3, Bo5 top 8 · 14/64 │ ✓ Entered                Leave   the event shown: facts, then the player's place and acts
 Bracket   Entrants   Results   Details              Preview   Seeds   Staff ②
 ───────
 (the tab)
```

- **The head**: back, the name (cut with an ellipsis), the phase, and a link button that copies the tournament's address on the website (`<website>/t/<code>`; the page itself is not built). Under it the owner (a button: their profile) and the start.
- **The events** are a row of tabs when there are two or more, each with its entry count and a green check when the player is entered in it (otherwise its icon); with many events the row wraps.
- **The event's line**: its facts, then the player's place in that event and what they do about it, on one line (two when narrow). One event's line at a time, the one shown. Its states and their one action: not entered ("Not entered", Enter; doubles: Enter, and the people who asked them, each with accept and decline); entered before the start ("Entered", Check in when check-in is open; Leave is a quiet text button at the right); waiting for a set (the sets it waits for, each a link into the bracket); called (Play, with the clock; the line becomes a lit box); held (a pause and no button); being played (Play, to come back into the room; none while their game is in it); a game to confirm; and over: "You were disqualified.", their place and "You're out.", or, for the winner, "You won!" in gold with a trophy. A player the start took out has the reason there, though they have no entry any more.
- **The game** is the first of the event's facts, for every event, Project+ included.
- **Checking in** (2026-12-30): while check-in is open and the player has not, the strip is amber, "Not checked in" stands where "Entered" was, with "You're out at the start if you don't.", and the event's tab has a warning in place of its check; "Entered" with the check comes back as "Checked in".
- **A player who can't play the event** is told on the line under the strip before they enter, while they are entered and at check-in (`game_needed.tsx`, `lib/tournaments/game_ready.ts`), with the way to get it: no Brawl disc (the launcher's own disc dialog), a main game that is not installed (Install), an Other Games game they don't have (the Other Games page).
- **Doubles**: a player without a partner has "Find a partner" on the strip, with "You're out at the start without one." Its dialog searches any player, not only those entered, lists who asked them (accept, decline) and whom they asked (Cancel).
- **Leave** asks first. Once the event runs it is still there for a player with sets left, and its confirm says "You'll be disqualified." (`tournaments.md` §22).
- **Logged out**: "Log in to enter" in the strip's place, which opens the login popup over the event.
- **The tabs**: what everyone sees at the left (Bracket, Entrants, Results, Details); what only staff see at the right (Preview, Seeds, Staff), so it reads as a different kind of thing. **Bracket is not there until there is one to show**: after the start, or before it once staff published it.
- **Bracket**: §4.
- **Entrants**: seed (once the bracket is published or started; staff always), the main's stock icon, name (a button: the profile) and code, checked in (a check), out (struck through), the place once there is one. Doubles: a team is one row of two columns, its first player in the game's red and its second in its blue; under the teams, **the players without a partner** (decision 53), each with Ask (the player's own event entry is made if needed), and for a player who was asked, Accept. Staff see, always (not only under the mouse), each player's own tools right after their name (check in, substitute, remove), DQ / put back for the side at the row's end; while check-in is open each player has a check or an empty circle, and those who have not checked in a "Check in" button; and for unpaired players Pair: the one clicked becomes Cancel and the others' Pair buttons get a gold lit outline until the second is clicked. A substitute is picked with the launcher's player search.
- **Seeds** (admins, before the start; a row needs `-webkit-user-drag: element` to be dragged at all, the app turns dragging off for every element): the whole entries in the order the start would seed them (seeds set by hand first, then by rating: the server's order). Drag a row, use its arrows, or click its number and type one; every change sends the whole order (`PUT .../seeds`), so the order on screen is the order kept, and entrants who come later go after it by rating without moving anyone. "Reset seeds" goes back to rating only. As start.gg: seeding is by rank until changed, and changes are by position.
- **Preview** (staff, before the start): the bracket those seeds give (`preview` in the view: every set waiting), and the "Publish bracket" switch (`settings.bracketPublished`). Published, everyone gets the Bracket tab with that same preview before the start; at the start the real bracket takes its place (as start.gg: a bracket is seen once published, or when the event starts).
- **The next step** (admins, before the start; `next_step.tsx`): a line over the tabs, on every tab, with the one thing that moves the event shown forward: Publish, then Open check-in, then Start (with "6/8 checked in" and Close check-in). Every one asks first (`confirm.tsx`: the question, what it does, and a button with the act's own name instead of CONFIRM). Start's question counts who plays and lists by name who will be taken out, and why (not checked in, no partner); with fewer than two entries that would play, it says so and cannot be pressed. With settings not yet saved, Start opens the save question first, so it never runs on other settings than those on screen.
- **Results**: the placings once there are any, then every finished set, newest first, each opening its games.
- **Details**: the description, the settings as a two-column list of facts, the staff. For admins the same page edits in place: name, description, start, listed; the settings of the event chosen above (not every event's); add and delete an event; staff; and at its end Cancel tournament, or Delete for a draft or one that is over or cancelled. What is typed and not saved is kept through a change of tab or event (`lib/tournaments/drafts.ts`: only the fields changed, over what the server has), with a dot on Details and on the event it is in, and "Unsaved changes" with Discard and Save. A number field takes what is typed and is red with its range ("2–1024") while it is outside it. An admin account also has Featured. A setting with something to say has an (i) at its top right corner, and hovering anywhere on the field shows the sentence (`field_tip.tsx`; the sentences are in §6), but not over its open dropdown's options, and not when the focus comes back to it. Game has a disc button "Manage Other Games" and Ruleset a button "Find Rulesets"; both leave for that page, asking first when the page has changes (Unsaved changes: Cancel / Discard / Save). "Finals from" is a choice of placings (Off, Top 2 ... Top 32) beside "Finals best of". The absence switch reads what happens either way ("Absent players forfeit the set" / "Staff decide what happens to absent players"). Staff: "Add staff member" is the launcher's player search, as the list's last row where a member's icon and name are (the new member is a mod); each member's level is a choice with Owner above Admin for the owner ("Make NAME the owner of this tournament?"), and a trash can removes them.
- **Staff** (staff only): what needs a TO, most urgent first (disputes, objections, absent players, rooms that cannot connect, altered rules), then the players' threads, the latest first.

### 3.3 A set's panel

A click on any set (bracket, feed, results, the event line's links) opens one panel over the page's right side; Esc or a click outside closes it. Not a modal: the bracket stays live behind it.

It is a **line score**, chosen of four mockups for being clear at a glance and familiar from other bracket sites (2026-11-19):

```
K  Winners quarterfinal  Bo3                         ✕
┌──────────────────────────────────────────────────┐
│                               1    2    3         │   a row per side, a column per game
│ 15 [M] Tundra         4:12   [✓]  [ ]   ·     1   │   the winner of each game ticked
│  7 [F] Rook                   ·   [✓]   ·     1   │   the set's score at the right
└──────────────────────────────────────────────────┘
 ● Game 3                              [ Save 1–1 ]     the state; for staff, the button that saves
 [ Play ]                                              what a player of the set does
 ⚑ Game 2 quit                              🕒 1:38
 Rook's report                              Rook won
 [ Confirm ]  [ Dispute ]
 ...
 [Chat] [@ Ask TOs] [Object]                           the foot: the player's (Chat: the staff's too), then the staff's
 ──────────────────────────────────────────────────
 [Hold] [Call again] [Stop clock] [Watch]
 Forfeit                    [Tundra] [Rook] [Both]
```

- **The scoreboard** (everyone): seed, stock icon and name (a button: the profile), the clock or "Absent" while called, a column per game of the set's length, and the score. A game's winner has a lit cell: the character's stock icon when the room knew it, a tick otherwise. A longer set has narrower columns. When the server knows the score but not the order of the games (staff corrected a finished set's score), the cells stay empty and the score alone tells.
- **The state** in words with its icon (Called, Game N, Held for the stream, Disputed, Objection, Done), tags (Clock stopped, Can't connect, Altered Ruleset), and Watch when its game is on the Spectate list. A finished set's stages are listed under it, by game.
- **Its players**: no Play here (it is on their strip, the sidebar and the call's card). A game the room did not count because it was quit (decision 22): "Report a quit game", there only once a game was quit, opens "Game N quit" with one button per side ("NAME won"); the report shows as an outlined tick in the scoreboard and as "NAME's report: NAME won" with the confirm clock, and the other player gets Confirm (they agree, it counts at once) and Dispute (asked first: it holds the set and calls the staff). At the foot: Ask TOs (the `@` thread, with the set named) and Object while the time for it runs.
- **A player of an Other Games set** ticks who won each game in the same scoreboard and presses "Report 2–1" (`result`, asked first), which is there once a side has the games.
- A set both sides forfeited (`how: "both-forfeit"`) shows "Forfeit" for both, everywhere a set's score shows (`sideForfeited`; the website too). "DQ" is only for a side that is out of the event. The staff's **Both** is `forfeit-both` and then `disqualify` for each side: the server sends one of the two on by a coin's toss, who would play on as a winner while the other played on in the losers' bracket, so both are out of the bracket; staff put one back from Entrants. DQ in Entrants is the whole bracket's: every set the entry is in or reaches is forfeited (checked against the server).
- **Staff** enter games in the scoreboard itself: every cell is a box. The next game's box in a side's row gives it to that side, the other side's box of a game changes its winner, and the last game's own box takes it back; boxes past the next game are dim. The moment the boxes differ from what the set has, the state line gets the button that saves, named for what it does: "Save 1–1" (`score` with the games in order), "Final result 2–1" (the same act, once a side has the games; asked first), and Cancel. At the foot, tiles (an icon over its name): Hold / Release, Call again, Stop clock / Start clock, Watch (or "Watch when it starts", decision 56; while the launcher waits for the set's next game the tile is lit, turns a wheel and reads "Waiting…", and a click stops waiting), Dismiss (a report, a dispute, an objection); then Forfeit with a button per side and Both, each asked first.
- **Staff, a disputed set** (`set_staff.tsx`): the first and biggest thing is "Who won game N?" with a button per side; Forfeit is a small row at the end.
- **Two TOs on one set**: an act is sent with what the panel showed (`seen`); when somebody else changed the set in between, nothing is done and the panel says "NAME just changed this set." and shows it as it is now. The last act on a set, its TO and the time are in the staff's half of the panel, with the tag "Own set" when they play in it. A TO who plays has "Ask TOs" as any player (the other staff see the thread), unless they are the only one.
- **An absent player who is in a set of another event** of the same tournament has "In game: EVENT" beside their name for the staff (the panel, the Staff tab). Both clocks run on.
- **Staff, a finished set**: "Correct score" turns the scoreboard's cells into boxes (the same winner corrects the games, `report`; another winner or fewer games than a whole set takes later sets back); "Change winner" turns the score round (`report`, asked first). "Played after it" lists the finished sets its players went on to (letter, round, result; each opens that set), computed from the bracket's sources, and the reset button names what it resets: "Reset K", "Reset K, M and Q" (`reset` with `withLater` when there are any; asked first). Every act that takes later sets back says so in its question ("Change winner: Reset A, I and P?").
- The arithmetic of the table is `lib/tournaments/line_score.ts` (what a click does, which act a draft is, the sets played after one), tested by itself. The panel's own styles are `set_panel.module.css`; its frame and head are in the shared `tournaments.module.css`.

### 3.4 The rail: Feed and People

- **Feed** (decisions 27, 36), in named parts by what the viewer cares about, and differently for staff. A player: **Your sets** (the one they are called to; the next one; their last three) and **Other sets** (being played, then finished, newest first, at most 30; someone else's set that is only called is not listed). Staff: Your sets, **Needs a TO** (the Staff tab's list), **Being played**, **Called**, **Finished**. An empty part is left out. A row is two short lines: round and state; the two sides and the score. A click opens the set's panel.
- **People** (decision 32): the staff by level under plain headings as Discord shows roles (no heading for a level nobody has; none at all on a tournament whose staff are all banned), then the entrants of the event shown, by seed. Rows are the Online tab's rows: stock icon, name, code, flag; a click messages, a right click is the player's menu.
- Folded, the rail keeps its arrow and shows the player's own set as one glowing button.

### 3.5 Finding a player

Looking somebody up is a search icon in the head beside Copy link, or Ctrl+F (`find_player.tsx`, `lib/tournaments/find_player.ts`). It takes no room until it is asked for.

- **The list** opens under the icon with everyone entered in any of the tournament's events, by name, a player once: stock icon, name, code, and at the right where they are now in the event shown (the round they play or wait for with its state, their placing, DQ). Somebody who is not in that event shows as they stand in their first one, with its name. Typing narrows it: a name it starts, a word in a name (a team's tag stands before many), a code, then anywhere in either, or their name on start.gg or parry.gg; case and accents do not matter. Up, Down and Enter pick too.
- **A pick opens the player's panel** (`player_panel.tsx`), where a set's panel opens: for each of their events, the one shown first, their seed, placing of how many, partner; the set they are in or play next as a card (edged as in the bracket, Watch beside it); then their finished sets, the newest first, their own score first. A set opens its own panel over this one, and closing that comes back. The name opens their profile, a partner's their panel.
- **The bracket behind it** shows their way through: their sets and the lines between them in the accent, the rest dimmed, and the set they are in (or were last in) scrolled into the part the panel leaves free, once.
- The player is in the address (`player=`: a uid, or `~EVENT-ENTRY` for a linked event's entrant without an account), so a reload keeps them. Another tab closes the panel; another event does too, unless they are in it.

## 4. The bracket

- Rounds are columns, left to right; the winners' bracket over the losers'; the grand final and its second set at the right of the winners'; a third-place set under the final. Each column's head: the round's name as start.gg has it (Winners round 1 ... Winners semifinal, Winners final, Losers round N, Losers final, Grand final) and its best-of.
- A set is two rows of 24 px: seed, stock icon, name (a team: both names), games won. An unplayed side says where its player comes from (Winner of / Loser of, with that set's letter). Each set has a letter (A, B, ... AA) as on start.gg.
- States (rule 6): waiting is dim; called has an amber edge; playing has the accent's edge and the live dot; held shows a pause; a dispute or an objection a red flag; stopped clocks a clock with a slash; done has the winner bright and the loser dim, a forfeit as "DQ" in the loser's score.
- Hovering a side lights every set that entry is in or was in. The player's own sets always carry the accent's outline.
- Lines join a set to the set its winner goes to. Sets a bye skipped are not drawn (the server does not make them).
- The bracket scrolls both ways and drags to pan; "find me" scrolls to the player's next set. No zoom in this build.
- Before the start the tab shows the entrants in seed order where the bracket will be.

## 4.1 Events of Other Games (built 2026-11-19)

`tournaments.md` §19 and decision 73: an event can play any Other Games game (REX, Cobalt, Minus, vanilla Brawl) instead of P+. Its sets are played in Other Games rooms their players open, mm follows only who is in the room, and a player reports the set's score. In the launcher:

- **Picking the game** (Details, an event's editor): a Game select: Home's own games in Home's order, by the names and pictures there (`lib/games/use_games`, from the server's games table), then the TO's own under the heading Other Games. Brawl's disc alone is left out of those while Brawl is one of Home's games. An Other Games game fills `settings.game` (the game as its rooms name it, and the codes it has on, `mods.eventGame`), takes the ruleset box away and lets the lengths be any odd number up to 9. The game shows as the Other Games page shows a room's: its Brawl / Disc chip, its SD card chip and its purple Codes chip with the names on hover.
- **Where an entrant stands**: the same chips on the player's strip, before and during the event, coloured from their own games as a room's are (`matchRoom`): the disc chip green when they have a game on the event's disc and red when not (they cannot play, and nothing can send a disc), the card chip green for the event's card and amber for another (fine: the host's card is the room's). The tooltips are the room list's own.
- **Play** on a called set goes to the Other Games page, which hosts or joins: nobody has opened the room yet (`you.set.room` null) and the player's own game of the event's disc opens it under the set's key (`--mods-room` gets `"tournament": "<code>/<event>/<set>"` and the event's codes, not the game's own; an event of the plain disc is hosted with the disc alone, as such a room is joined); or it has a code and is joined as any room by code, the SD card's question included. Both can press at once: the second host is told "This set's room is open. Join it." and the page reads the view again and joins. A player without a game on the disc gets the page's own "no game" popup. Play stays while the set is held (a hold changes nothing in the room).
- **The set's panel**: a door icon beside each side that is in the room, the other's clock, "Not the event's SD card" when the room's card is not the event's, and in place of reporting a quit game two steppers and Report for the whole set's score (confirmed first: it is the result at once). Object as for any set. No Watch.
- **Staff**: Join on a set whose room is open (`live.room`), which takes them to the Other Games page and into the room as a third player. No "Watch when it starts".
- **In the room** (the Other Games page's room panel): while it is a set's, the host's public switch, slot, remove and move controls and the name's pencil are not shown (mm answers "Disabled in a set."); they are back once the set has its result.
- The codes come from the tournament's server and run in the host's game, so the main process checks each line as a code typed in is, and the list against a room's limits, before Dolphin gets them (`eventCodes`).

## 4.2 Server changes made on this branch (to carry to `tournaments`)

- `settings.bracketPublished` (left out of the JSON when false), and `preview` on an event before its start for staff, or for everyone once published: `{sets, order}`, the bracket the current order gives, every set waiting, `order` the entry ids by seed.
- The view's entries come in the order the start seeds them (`seed`, then rating, then entry time).
- The list's rows have `owner {uid, displayName, connectCode}` (the staff member with that level; `by` stays).
- Notices on the social stream of what happens to a player, each with the tournament's `name`: `entered`, `removed` (by staff, by a substitution, or by the start when the entry did not check in or is not whole), `disqualified`, `reinstated`, `check-in`, `started`, `cancelled` (event 0); `partner` and `teamed` gain `fromName`, and a pair staff make tells both. Who did it is not told.
- Test: `the_bracket_before_the_start_and_what_a_player_is_told` (e2e `tournaments`).
- For the website's page (§8): `GET /v1/tournaments/<code>/preview` (the link preview's HTML: `preview`, `preview_description`, `preview_page`, with unit tests), `GET /t/<code>` and its two files on a server without nginx (`site_page`), and the nginx rules for `/t/` in both files of `deploy/sarahvps2`.

## 4.3 Window sizes (2026-11-19, board card 684)

The window is never under 980 x 450 CSS px (Interface Size scales the window, not the page). With the sidebar and the players rail open the page is then 492 px wide, 436 px inside its padding; the rail folds by itself under 1150 px unless the player opened it. The pages are made for that width up to a 2560 px screen:

- **The page is a size container** (`.page`: `container: tpage`). What changes with its width is in one block at the end of `tournaments.module.css` ("window sizes"): `@container tpage (max-width: 520px)` for the narrow page, `@media (height <= 560px)` for a short window. A new part gets its narrow rule there, not a fixed width.
- **Names are cut with "...", never squeezed away.** What sits beside a name and matters less gives way first: a player's code (`flex-shrink` 1000), the staff's hover tools (no room at all in a narrow page until the row is pointed at). In a team, a name of 8 characters or fewer beside a longer one keeps its width and the longer one is cut (`EntryLabel`).
- **What is side by side goes under when it does not fit.** The player's strip takes a line under the event's facts, then a second row of its own ("vs" stays with the opponent); the tabs go on to a second line; in a narrow page a team's two players, a result's round and its sides, and a staff row's why and who are one under the other; a row's buttons go under its player. A set's panel always shows a team's players one under the other (372 px has no room for two names and a line score).
- **The name of the tournament** is 28 px on one line, 18 px on up to two lines in a narrow page, 18 px on one line in a short window (where the head is 30 px lower, for the bracket).
- **A wide window**: the entrants, results, staff and seeds lists keep to 960 px; the bracket and the forms were already bounded.
- **The corner's cards** scroll, newest at the bottom, when they are taller than the window.
- The bracket does not shrink: it scrolls and drags, as on start.gg. A set's panel covers most of a narrow page's bracket, which stays live behind it.

How it was checked: `run/scratch/tres/audit.py` (a local script) walks 31 views at each size over the DevTools protocol, takes a screenshot of each and lists text cut without an ellipsis, boxes cut by a parent, overlapping neighbours and names under 12 px wide; run with the seeder's names and with 16-character names and 64-character tournament and event names.

## 5. What reaches the launcher, and when

- `GET /v1/tournaments/<code>` is read when the page opens, after every act, on every `{"type": "tournament"}` event for that code, and every 5 s while the page shows a running event (the clocks and other people's sets change without an event to this viewer). The view's `now` corrects the computer's clock for deadlines.
- Nothing is asked on a timer (`tournaments.md` §16.1). The list and a tournament are read when their page opens and again when the server says they changed; a page that is open says so with `POST /v1/tournaments/watch`.
- The player's own tournaments (the list's first part) are read once when the launcher connects and on every notice about them, for the sidebar's called set and the trophy's dot (a called set, or a check-in that waits for them).
- **The beta's popup** (`components/tournament_beta/beta_popup.tsx`): one for whoever clicks a tournament and is not in the beta, one for staff who put in a player who is not. **The beta's list** (`beta_list.tsx`) is in the Admin window, folded up, with a search and a button that adds a player. Each row has a trophy, lit for a TO, that makes them one or no longer one (they stay in the beta), and an X that takes them out of the beta altogether.
- **The corner's cards**: what happens to the player is a card in the invites' stack, bottom right, with the invite's sound, until they act on it or close it (`lib/tournaments/notifications.ts`, `tournament_notifications.tsx`). Each has the tournament's name, one line, "View tournament" and an X: called to a set (Play); a player wants to team (Accept, Decline); a partner accepted, a TO made the team, or the partner left; a TO entered them, took them out, disqualified them, put them back in; the start took them out, and why; check-in is open (Check in, for every event of the tournament that waits for them) or opens within the hour; they are on the staff now; they are out, with their place; they won (in gold); the event started (not beside a call's card); the tournament was cancelled; and for staff a dispute or an objection. A card that asks for something goes when that is done or no longer there to do; a newer card about where the player stands in an event takes the older one's place. At most three show at once, a called set's always.
- **They come from where the player stands** (2026-12-30, `lib/tournaments/news.ts`), read from the list, not from having been online when it happened; a called set's from its read; started, cancelled, disputed and objected from the social stream's notices. What is told once stays told over restarts (`TOURNAMENT_TOLD` in localStorage, per account) once it is closed; a check-in and a partner's request come back with each start while they still hold.
- **The sound** is the invite's, played by the launcher itself, so it is heard over an open game and with the launcher in the background; cards that come together sound once.
- **A called set is told each time its players are asked to play it** (`calledAt`): called, called again, let go from a hold. Not of one they are already playing. On the event's own page the strip says it instead.
- **No card says what is already said:** on the event's own page the cards about where the player stands, and a set's result, are left out (and count as told once the page has the focus); the result of the set that put them out or won it for them is not beside "You're out." or "You won!"; the same of two events of one tournament is one card with both names.
- A called set that is held for the stream has a card without Play that says "Held for the stream" (a held P+ set has nothing to play yet); one that waits for a TO's ruling says "Disputed".
- **The clocks** run while the launcher is quiet for an open game (`lib/launcher_quiet.ts` slows the rest): it may be on a second screen (`lib/tournaments/clock.ts`).
- **Chat**: a player's thread with the staff starts with one dim line, "Talk directly to the TOs here with any questions or issues.", which scrolls away with the lines; the Staff tab says "No direct chat rooms. Players who need help may message you here." while nobody wrote. Each tab is as wide as its name and its count of lines not read (the last line read is kept per chat in localStorage); a window opens at the first line not read, under a thin line. The player's thread with the staff is "Ask TOs". Staff pin and delete lines in the tournament's room only (moderation); a thread's lines have no buttons. Lines come as they are written, over the social stream, to everyone who has the tournament's page open (without a stream the tabs are read again every 20 s), and the Staff tab counts the threads with a line not read.

## 6. New strings

Kept to names and acts. Everything else on these pages is data, an icon, a number, or a string the launcher already had ("Tournaments", "Play", "Watch", "Join", "Leave", "Create", "Cancel", "Delete", "Edit", "Close", "Name", "Ruleset", "Message", "Accept", "Decline", "Search", "Copy link", "Game N", "Loading…", "Retry").

All of them are in `launcher/src/renderer/pages/tournaments/tournaments.messages.ts`, under "New, for review":

- The list: Your tournaments, Featured, All tournaments, No tournaments yet., Create a tournament, Link only.
- Phases: Draft, Registration, Check-in, Running, Complete, Cancelled.
- Tabs: Bracket, Entrants, Results, Details, Staff; the rail's Feed, People.
- The bracket: Winners round N, Winners quarterfinal / semifinal / final, Losers round N, Losers quarterfinal / semifinal / final, Grand final, Grand final reset, Round N, Quarterfinal, Semifinal, Final, Third place, BoN, Winner of X, Loser of X, Seed, Find me, DQ.
- A set's states: Called, Held for the stream, Disputed, Objection, Absent, Clock stopped, Can't connect, Altered Ruleset (the room's own name for it), Waiting for, Game N reported.
- A player's acts: Enter, Entered, Not entered, Check in, Checked in, Ask, Asked, Partner, No partner, "wants to team", Object, Ask TOs (decision 24), Link copied, and places (1st, 2nd, ...). A quit game: "Report a quit game", "Game N quit", "NAME's report", "NAME won", Dispute (Confirm is the launcher's own).
- Staff's acts: Report, "Save 1–1", Final result, Correct score, Change winner, Forfeit, Forfeit both, Both, Dismiss, "Reset K" / "Reset K, M and Q", Played after it, Hold, Release, Call again, Stop clock, Start clock, Watch when it starts, Put back, Substitute, Pair, Publish, Publish bracket, Reset seeds, Open check-in, Start, Cancel tournament, Featured, Listed, Owner, Admin, Mod, "Make NAME the owner of this tournament?", Add staff member, Add event, Find Rulesets, Manage Other Games.
- Tabs added: Seeds, Preview. The feed's parts: Your sets, Other sets, Needs a TO, Being played, Finished.
- Settings: Description, Starts, Format, Double elimination, Single elimination, Grand final reset, Third place set, Singles, Doubles, Best of, Finals best of, Finals from, Top N, Off, Entrant cap, Absence time, "Absent players forfeit the set", "Staff decide what happens to absent players", Confirm time, Time to object, "N min" / "N s".
- What a setting does, on its (i):
  - Absence time: "Time to wait after a set is called before a player is considered absent."
  - Confirm time: "Time to wait before a game one player reported counts without the other's answer."
  - Time to object: "Time after a set ends in which its players can object to the result."
  - Finals from: "Sets are the finals length from this placing on."
  - Entrant cap: "Most entries the event takes."
  - Listed: "Shown in the Tournaments list. When off, it opens by its link only."
  - Grand final reset: "If the losers' side wins the grand final, a second set decides it."
  - Third place set: "The semifinals' losers play for third place."
  - Publish bracket: "Everyone sees the bracket before the event starts."
- The corner's cards: View tournament, "NAME is your partner.", "A TO entered you.", "A TO removed you.", "You missed check-in and were removed.", "NAME missed check-in. Your team was removed.", "You had no partner and were removed.", "NAME is no longer your partner.", "A TO made you the owner." (an admin, a mod), "You're out.", "You won!", "Check-in opens soon.", "You were disqualified.", "You were put back in.", "Check-in is open.", "EVENT started." (and Called, Disputed, Objection, Cancelled, "wants to team", Play, Accept, Decline, Check in from above).
- Entering: "Find a partner", "You're out at the start without one.", "You're out at the start if you don't.", "You'll be disqualified.", "Log in to enter". The server's: "You have no sets left in this event."
- Finding a player: nothing new ("Search players" is Spectate's).
- A confirmation is the act's own words with a question mark ("Start: Singles?").
- Other Games events: In the room, Not the event's SD card. Everything else there is the Other Games page's own (Game, Join, In game, Codes (N), the chips and their tooltips) or the server's as it comes ("This set's room is open. Join it.", "Use the tournament's codes.", both the server session's and waiting for review too).

## 4.4 Linked events (built 2026-11-19; docs/design/tournaments.md 7.3)

An event played from start.gg or parry.gg (`event.platform`) looks like any other, with what the platform owns kept there:

- **Its line**: beside the facts, the platform's plate (it opens the event there) and, when the platform cannot be reached, its alert line ("Can't reach start.gg right now."); its staff read any other problem with the link the same way (no token, no key, the bot, no such event). The count has no cap: the platform's.
- **Entrants**: the platform's, each with the account it is matched to; one nobody is matched to yet shows by its name there with the red broken chain (`PlatformEntrant`), in the entrants, the bracket, the strip and the set panel.
- **The player's strip**: Enter on start.gg enters them there through the server (the TO's token); not linked, the server's "Link start.gg first." shows beside it, under the Link button of the platform line. On parry.gg Enter opens the event's page (↗), and Leave on either opens it.
- **The staff**: no Seeds or Preview tab (seeded there); Start on start.gg opens its admin page (↗, decision 74), on parry.gg it starts the bracket from here; Details has "Played from: <event>" to pick which event there it follows (picked by itself when each side has one); the Staff tab lists, with the tournament's alerts, what is wrong with each event's link and every write the platform refused (its set and the platform's own words, with Open), all counted in the tab's badge.
- **A set held while the platform did not answer** reads "Can't reach start.gg right now." in the strip, where a stream hold reads its own.
- Screenshots: `run/design/linked-brackets/` (not in git).

## 7. Not built

- (Fixed 2026-11-19: the staff's `report` sends `games`, so a corrected finished set keeps its games in order and its ticks.)
- A registration close time (start.gg has one before the start): the server has no such setting; entries are taken until the start.
- start.gg's link beside the copy-link button, in the launcher and on the website's page: the view does not carry it yet.

- A linked event's facts say the event's own settings here (its format, best-of), not the platform's: a start.gg bracket's format and per-round lengths show in the bracket only.
- Adding an entrant without a start.gg account, making the tournament or an event, fees and sign-up questions: the platform's plate opens the tournament there; no button names each of them.
- An Other Games set with a real game in it: the launcher's side is built and its pieces tested, but no set's room has been hosted from it (it needs a Dolphin built from `tournaments` e47905933 on).
- Tournament sets in the match history carry their tournament (`room.tournament`); the Replays page shows it over the set and has them as a list (`match-history-and-replays.md` §8, Tournament sets).
- Watch and "watch when it starts" read `/v1/live`. A set's games are always on it only when its players' Dolphin is built from a commit that has tournaments; with an older one a set is listed only when its players show their games.
- Linking start.gg (`/v1/me/links`), built on the server since: no page uses it.
- Home's glow for live featured tournaments.
- Zoom in the bracket, a stream queue's order, announcements other than pinned chat lines.

## 8. The website's page, `/t/<code>` (built 2026-11-19)

One of four mockups (A). `tournaments.md` decisions 13 and 34: the bracket as it stands, for anyone, with no login, no controls and no chat.

**How it is made**, as the ruleset page `/r/<code>` is:

- `website/t/index.html`, `tournament.css`, `tournament.js`: a static page. The script reads the code from the address and the tournament from `GET /v1/tournaments/<code>` (no session), and draws everything as text, never as HTML (names are typed by players and TOs). nginx serves `index.html` for every `/t/<code>` (`deploy/sarahvps2/*.conf`); on a server without nginx (staging) accounts serves it itself (`GET /t/<code>`, `tournaments::site_page`, from `WEBSITE_DIR`), so the launcher's copy-link works there too.
- **Link previews** (Discord and the like run no script): nginx sends them to `GET /v1/tournaments/<code>/preview`, a few lines of HTML from accounts with the name as the title and one line as the description: "Registration. Starts Sat, Nov 21, 19:00 UTC. Singles 12/64, Doubles 10/16.", "Running. Singles 16/32, Double elimination.", "Complete. Singles: 1st Rook, 2nd Onyx, 3rd Io.", "Cancelled." (UTC: a preview has no reader's time zone; no round or score: a link is read once, when it is posted). The site's icon as a small image; `noindex` for a link-only tournament; 404 for a draft or an unknown code (they then get the static page).
- The bracket's layout, the set letters and the round names are the launcher's rules copied into the script (a static page shares no code with the launcher); `launcher/src/renderer/lib/tournaments/website_page.test.ts` runs the script's arithmetic and holds it to the launcher's.

**What shows** (top to bottom, the launcher's words throughout):

- The wordmark (home), then the head: the name, the featured star, the phase; "Owner NAME" (their profile) and the start in the visitor's own time zone; at the right Copy link (the address with the event and tab shown) and the one green button, **Open in Brawl Online** (**Enter in Brawl Online** while the event shown takes entries, but for a parry.gg one, which is entered there), with "Don't have the launcher? Download Brawl Online." under it, which lights up when nothing took the link (as on `/r`).
- The events as tabs when there are two or more (they wrap), then the shown event's facts on one line: the game (a main game's name from `GET /v1/games`), the format, "Bo3, Bo5 top 8", entries / cap, the ruleset (a link to `/r/<code>`).
- While it runs: **Being played** (round, both sides, games won, "Game N", Watch) and **Called** (with "Held for the stream") as two bordered tables side by side. When complete: the first eight placings in one bordered row.
- Tabs: Bracket (once there is one: started, or published before the start), Entrants, Results (once a set finished or someone is placed), Details.
- **Bracket**: rounds as columns with their names and BoN, winners over losers, the grand final and its reset at the right; a set is its letter and two rows (seed, name or both names of a team, games; DQ for a forfeit; "Winner of J" for a side not known). Called: a gold edge; being played: a green edge, and its letter cell is the Watch link; held: dashed; done: a check.
- **Entrants**: before the start Name and Connect code (and a check once checked in; seeds only when the bracket is published); after it Seed, Name, Connect code and the place or DQ; a doubles event Seed, Name, Partner. **Results**: every placing, then Finished, newest first; a finished set whose games are known opens to them (who won each, the stage). **Details**: description, start, format, lengths, cap, ruleset, the staff by level.
- A spectator's five states are all a set shows: nothing of clocks, absence, disputes, objections or reports (a disputed set shows as being played). No stock icons: the site has none.

**Links**: `brawlonline://tournament/<code>?event=<n>` (the green button) and the same with `&set=<id>&watch=1` (Watch); the launcher reads both (`common/brawl_link.ts`): it opens the tournament on that event with that set's panel, and with `watch=1` watches the set's game if it is on the Spectate list, or waits for it ("Watch when it starts"). Names go to `/profile/<slug>`, the ruleset to `/r/<code>`. **On a phone there is no launcher**: the button, its line and every Watch are left out.

**Narrow**: the two tables stack, a row's two sides go under one another, the entrants are one column, the head's buttons go under the name, the tabs stay at the top while the page scrolls, and the bracket keeps its shape and scrolls sideways.

**Staying current**: read again every 15 s while an event is in check-in or running, every 60 s during registration, not at all when complete or cancelled or while the tab is hidden (once when it shows again). When the server cannot be reached the last view stays with "Can't reach the server right now." under the head, and it tries again after 30 s, then every 60 s. The shown event and tab, an opened set and the bracket's sideways position stay.

**New strings**: "Open in Brawl Online"; "Loading the tournament..."; "No tournament has the code CODE."; "That isn't a tournament code. Codes are 6 letters, like brawlonline.net/t/CTFGHT."; "This page needs JavaScript to show the tournament."; and the preview's joins ("Starts ... UTC", "Singles: 1st Rook, 2nd Onyx, 3rd Io"). Everything else is the launcher's or the site's ("Can't reach the server right now.", "Too many requests. Try again in a minute.", "Don't have the launcher? Download Brawl Online.", "Wii/GCN games with rollback netcode. Download Brawl Online").

**While tournaments are hidden** (the closed beta, `tournaments.md` §12.1) this page is public all the same: anyone with the address sees the bracket, and a link preview names it. "Open in Brawl Online" opens the tournament for those in the beta; anyone else's launcher says it is a private beta.

**Not there yet**: the start.gg button (the view has no link to give it); the ruleset's name (the page shows its code; the view has only that); (fixed 2026-11-19: the view without a session is built at most once per 5 s and shared, only a read that builds it counts against the IP's 120 a minute, every such read counts against 600 a minute / 10,000 an hour, and `If-None-Match` gets a `304`). **Deploying** it needs the two nginx files of `deploy/sarahvps2` put in place and nginx reloaded (the website's files go out with the site, the endpoint with accounts): until then `/t/<code>` on prod is a 404.

