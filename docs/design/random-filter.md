# Random filter on the character select

PR #98 (2gifts), with the changes after its review (2026-12-22). `game-code/PPOnline/source/random_filter.cpp`, `online_menu.cpp` (`lockIn`, `showDraw`), `room_css.cpp` (`showMyDraw`), `filter_view.cpp` (the grid in grey), `room_bar.cpp` (`filterCounts`).

Each controller has a pool of characters its RANDOM draws from. Empty: the whole roster, as without the filter. The pools are kept until the game closes, not between sessions. It works the same offline and online, on every build's grid.

## What L does on the character select

The filter takes L only with the coin in the hand, over a tile of the grid. Every other use of L has the coin placed, another button with it, or the hand elsewhere:

| L | Coin | Whose |
|---|---|---|
| tapped or held over a character or `?` | in the hand | the random filter |
| pressed: the slot's other characters | placed | REX's and Raturdays' L-loads |
| with X or Y: the slot's other characters | either | Combo Mode's L-loads |
| held on the START that locks in (Cobalt's L-loads, vBrawl's Zero Suit Samus) | placed | `Build::shieldForm` |
| with R and D-pad Down | either | P+'s Code Menu |
| on the player box | either | P+'s slot colours |
| anywhere else, a room's host | either | Public / Private |

## The states, per controller

| State | Enters | Leaves |
|---|---|---|
| Idle | the CSS opens; any state below ends | L pressed with the coin in the hand over a tile, nothing else held: Tap |
| Tap | from Idle. That L is taken from the game's pads | L let go within 30 frames on the same tile: the pool changes, a sound, Idle. Another button (D-pad, A, B, X, Y, Z, R, START), another tile, the coin put down, a menu opened, the controller unplugged or 30 frames: Idle, no change |
| Locked | START locks in (online). No edits | the lock-in is taken back or the match ends: Idle |

The view is a state of its own beside these (`tickLook`), as it lasts longer than a tap:

| State | Enters | Leaves |
|---|---|---|
| Plain | the CSS opens; the view ends | L pressed on a tile with the coin in the hand: Shown |
| Shown | from Plain | 45 frames after L is let go, so a tap shows what it did; at once when the coin leaves the hand, a menu opens or the CSS closes |

## What is shown

- **While Shown:** every character out of the pool is grey and at half brightness; those in it and `?` stay as they are. With an empty pool nothing is grey. There is one grid for everyone, so it shows one pool: of the players holding L, the one who pressed last.
- **Always:** a disc on `?` with the number of characters in the pool, in the player's colour, for each player with a pool. Player 1's is on the tile's top left corner, 2's top right, 3's bottom left, 4's bottom right.

The grey is made from each build's own icons (`filter_view.cpp`): the same model, textures and drawing order with other TEV stages, set on one icon at a time, so no build needs art or a list of its own. Which icon a character has and where the icons are come from the game's code, which the builds with larger grids patch (REX's array of icons is elsewhere in the task, and has 242). A build that replaced that code with something else shows no grey; the count and the filter still work.

## Who sees the draw (online)

- **No pool:** the draw stays RANDOM for everyone, its player included, until the match.
- **Any pool:** the lock-in has the character drawn (`LockIn.cssChar`), so the other players see it wherever they see a pick, and the player's own panel changes from RANDOM to that character as it locks in. Every online mode does this: a pool of one character would otherwise be a pick only its player knows, while stages are struck or picked against it.
- The coin stays on `?` (`cssCoinTile`, `cssCoinHome`). The panel holds the drawn character while locked in (P+ loads its portrait a few frames later, for the character the panel has by then), and the plugin still reads it as RANDOM (`placedChar`), so a lock-in taken back shows RANDOM, and the next lock-in draws again.
- An All-Star roster draws each of its RANDOMs on its own, so its lock-in stays RANDOM.

## Not built

Saving the pools between sessions. L on `?` clears a pool.
