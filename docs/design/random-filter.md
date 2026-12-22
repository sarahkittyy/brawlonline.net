# Random filter on the character select

PR #98 (2gifts), with the changes after its review (2026-12-22). `game-code/PPOnline/source/random_filter.cpp`, `online_menu.cpp` (`lockIn`, `showDraw`), `room_css.cpp` (`showMyDraw`).

Each controller has a pool of characters its RANDOM draws from. Empty: the whole roster, as without the filter. The pools are kept until the game closes.

## What L does on the character select

The filter takes L only with the coin in the hand, over a tile of the grid. Every other use of L has the coin placed, another button with it, or the hand elsewhere:

| L | Coin | Whose |
|---|---|---|
| tapped over a character or `?` | in the hand | the random filter |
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

An L held past the 30 frames does nothing today; it is free for showing the pool.

## Who sees the draw (online)

- **No pool:** the draw stays RANDOM for everyone, its player included, until the match.
- **Any pool:** the lock-in has the character drawn (`LockIn.cssChar`), so the other players see it wherever they see a pick, and the player's own panel changes from RANDOM to that character as it locks in. Every online mode does this: a pool of one character would otherwise be a pick only its player knows, while stages are struck or picked against it.
- The coin stays on `?` (`cssCoinTile`, `cssCoinHome`). The panel holds the drawn character while locked in (P+ loads its portrait a few frames later, for the character the panel has by then), and the plugin still reads it as RANDOM (`placedChar`), so a lock-in taken back shows RANDOM, and the next lock-in draws again.
- An All-Star roster draws each of its RANDOMs on its own, so its lock-in stays RANDOM.

## Not built

How the pool is shown, and whether it is saved between sessions (then with a way to reset it).
