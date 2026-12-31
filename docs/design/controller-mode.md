# Controller mode

The launcher's menus moved with a controller. Off until the player turns it on with the controller button among the
sidebar's tools; nothing of it runs while it is off. From n0rth-dakota's PR #104, reworked.

While it is on, the sidebar is a bar under the page (`app/shell/page_bar.tsx`, from the PR's bottom bar): the same pages,
search, player's card and tools as the folded sidebar, from the same components, so a new page or tool is in both. The
open page has its name, the others their icon; with a controller there, LB and RB (or what it calls them) stand at the
ends of the pages. In a page column under 960 px the tools are one menu button. The bar has a line of its own and covers
nothing; the players' column and the pages stay as they are. The controller button in it brings the sidebar back.

There is also a ring around what the next press is for, and, while a controller is there, a line over the bar with what
the other buttons do. The ring goes away on a click or a key, and while what it is around is scrolled out of its
list. Names under it do not open their hover card, which would cover the rows below; A opens the profile.

| Button (Xbox / GameCube) | Does |
| --- | --- |
| Stick, D-pad | Moves to the nearest control in that direction, down from the page's last one to the bar; changes a slider |
| Right stick / C-stick | Scrolls the list the ring is in, else the page's largest; the next move goes on from what is on the screen |
| A | Clicks it (a highlight: plays it, as a double click does); takes hold of the theme's colour wheel, whose marker the stick then moves any way, faster the further it is tilted, and lets go of it |
| B | Lets go of the colour wheel; else Escape: closes the pop-up on top, else goes back, else to the bar |
| X | Right click: the row's own menu (a replay's: Launch replay, Reveal location, Delete), else its player menu |
| Y | To the players' column and back |
| LB, RB or LT, RT / L, R or Z | The page before, the page after (Z: after) |
| Start | Settings and back |

Two fingers sideways on a trackpad turn the page too (`trackpad_swipe.ts`), once a swipe, except over what scrolls
sideways itself.

Text is typed on the keyboard.

## New pages and pop-ups

They need no code for controllers, as long as:

- What can be clicked is a real `<button>`, a link or a form control, not a `<div onClick>`. (The keyboard needs that
  too.)
- What shows only under the mouse shows with the focus too (`:focus-within`), and is hidden with `opacity`,
  `visibility` or `display`, not by its colour.
- A pop-up is one of MUI's (Dialog, Menu, Select, Popover), so the moves stay inside of it and Escape closes it.
- A page opened from a row starts at its main button, with `useControllerStart` (a replay's stats page: Launch replay).
- A row with a right-click menu of its own carries `data-row-menu`; one that a click only selects and a double click
  plays carries `data-double-click`.
- A row across the page whose buttons are all at one side carries `data-controller-band` (Home's games and its Play
  buttons): up and down go to the nearest control in their direction, and would pass over it from the other side. With
  `"start"` it is entered at its first button instead of the nearest one.
- Buttons over a row that is a `<button>` come right after it, in the same parent: the moves then go into them.
- A name with a player menu carries `data-player-menu` (`UserName` does).

`tools/staging/controller_walk.py --port <port>` checks it on the real pages with a simulated controller: it names each
control no press leads to and each thing only the mouse can click.

The code: `renderer/lib/controller` (`controller_pads.ts` reads the controllers, `spatial_nav.ts` finds the next
control, `controller_nav.ts` does what a press does) and `renderer/app/controller` (the button, the ring, the hints).

## The GameCube adapter

The browser reads every controller but the GameCube adapter (WUP-028), which answers one program at a time: while the
launcher has it open, Dolphin and EmissaryRecomp can't. The launcher reads it on Windows only, in
`app/src/gamecube_adapter.rs`, by these rules:

1. It has the adapter only while controller mode is on, its window has the focus and no game it started is open.
2. It lets go before it starts any game, and waits until it has (`ppo_common::controller_gate`, taken by every start of
   Dolphin, EmissaryRecomp and Brawlback; at most 1 s). It takes the adapter back when that program has ended.
3. When another program has the adapter, the launcher leaves it alone and says so on the button. It asks again
   once a second for 3 s, then when its window gets the focus or the adapter is plugged in.

A Dolphin without a game is not a game that is open (bug report #1006). The Stop hotkey ends the game and leaves Dolphin's
own window, and Dolphin also opens without a game for its settings. Such a Dolphin has the adapter only while one of its
windows is in front. After a second behind another program it lets go and writes `adapter-let-go.json` (`{version, pid}`)
in its online folder, which it deletes when it takes the adapter back
(`MainWindow::LetGoOfAdapterWithoutGame`, `GCAdapter::SetLetGo`). The launcher looks for the file twice a second while
controller mode is on and its window is in front (`crates/dolphin/src/manager/adapter_let_go.rs`), and then counts that
Dolphin as closed, for the ordinary controllers too.

main.log has a line ("Controller mode: ...") whenever what is read changes: the adapter and how many controllers are in
it, no adapter, another program that has it, a game that is open, or how reading it failed.

What plays replays never has the adapter: replays, spectating, Multiview, videos being rendered and the live previews of
Skins and Stages. Nothing in them reads a controller, and with the adapter there a game started meanwhile had none until
they closed (bug report #1174: Play while a stage's preview ran). Dolphin leaves it alone when it follows a comm file
(`UICommon::InitControllers`), and the launcher starts EmissaryRecomp's playback with `SDL_JOYSTICK_HIDAPI_GAMECUBE=0`.
In EmissaryRecomp the adapter's controllers therefore do not open its options menu over a replay.

A game started outside of the launcher gets the adapter when its window takes the focus from the launcher's. Dolphin
tries every 500 ms. EmissaryRecomp tries every second (SDL's patch "GameCube adapter waited for"); versions before that
tried only once, when they started.

While a game is open the launcher ignores every controller, so a match does not move its menus. A replay or a render in
Dolphin counts as a game here.

Mac and Linux: ordinary controllers only. Asking whether the adapter is taken works there too (Mac: exclusive access;
Linux: the interface is busy), but was never tried with an adapter.
