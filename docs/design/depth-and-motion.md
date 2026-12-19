# Depth and motion in the launcher

Giving the launcher depth (surfaces that read as objects in front of or behind each other) and motion (changes that
move instead of cutting). Board card, 2026-12-17. §1-§8 are the research and the first proposal; §9 is what was built
after the prototype was reviewed, and where it differs from the proposal, §9 holds.

## 1. Where the launcher is today

- **Depth.** Every surface is a flat fill. The shell (`--shell`), the page (`--page`) and raised panels (`--raised`, the
  page mixed 9 % with white) differ only in tone, by a few percent. There is no light direction, no shadow under
  panels, no edge highlight, and no difference between a list and the panel it sits in. A Play button, a game chip, a
  room row and a panel are all one solid colour on another, so nothing says which of them can be pressed or which
  matters most. The exceptions are Brawl's menu frames on the contained buttons and dialogs (border images from the
  disc) and MUI's default shadow on tooltips.
- **Motion.** 14 files in `src/renderer` have a `transition` or `@keyframes` at all, mostly a 100–150 ms background or
  opacity fade on hover. Route changes, panels opening, lists filling, rows arriving or leaving, selection moving, chips
  being picked and counts changing all happen in a single frame. MUI's popovers, menus and dialogs still play MUI's
  default Grow/Fade (about 140 places use them), so the only motion most players see is in those.
- Three files already respect `prefers-reduced-motion` (user menu, queue box, profile).

## 2. What the research says

### Depth

- **Flat UI costs attention.** NN/g's eyetracking study found that pages with weak clickability signifiers took about
  22 % longer and needed about 25 % more fixations, because people had to check more candidates before finding the
  target. NN/g blames weak signifiers, not flatness itself, and recommends "flat 2.0": mostly flat, with subtle
  shadows, highlights and layers that show what is an object and what can be pressed.
- **Elevation is a small, fixed ramp, and each level means something.** Material and Fluent both define a short set
  of levels (Material 3: surface container lowest → highest; Fluent: shadow 2 for cards and pressed buttons, 16 for
  callouts and hover cards, up to 64 for dialogs). Blur and offset grow with height, and the same level is always used
  for the same kind of thing.
- **On a dark theme, closer means lighter.** Material's dark theme makes surfaces lighter as they rise because shadows
  alone don't show on a dark page. Shadows stay dark, and the base is dark grey, not black, so they remain visible.
  The launcher's `--raised` already follows this; it only lacks the shadow and the edge light that go with it.
- **One light source.** Comeau and Ahlin: every shadow in the UI falls the same way (light from above, slightly in
  front). Layer two or three shadows (a tight dark one for contact, wider soft ones for distance) tinted toward the
  background's hue instead of one grey blur. A raised object has a lit top edge and a shadow below. A recessed one
  (an input, a well) has the shadow at its top inner edge.
- **Recessed vs raised.** A lighter fill on a darker one reads as raised; a darker fill inside a lighter one reads as
  sunk. Dense lists use a border or a well, not a shadow on every row.
- **Don't go neumorphic.** Soft UI (elements the same colour as the page, told apart only by shadows) fails WCAG
  1.4.11's 3:1 contrast for UI components and disappears for low-vision players. Depth has to add to colour and
  contrast, never replace them.
- **Apple HIG.** Materials exist to show layering and hierarchy between foreground and background; hierarchy is a
  core principle. The same idea as above, from another platform.

### Motion

- **Duration.** NN/g: most UI animation belongs in 100–500 ms. About 100 ms for simple feedback (a toggle, a checkbox),
  200–300 ms for bigger changes such as a modal opening, 400 ms only for large moves across big screens; near 500 ms
  starts to feel sluggish. Entering takes slightly longer than leaving. Too long is the more common mistake.
- **Easing.** Things entering decelerate (they arrive fast and settle); things leaving accelerate (they get out of the
  way); things moving on screen ease in and out. Material 3's curves: emphasized decelerate
  `cubic-bezier(0.05, 0.7, 0.1, 1)`, emphasized accelerate `cubic-bezier(0.3, 0, 0.8, 0.15)`. Linear only for
  progress and spinners.
- **Motion explains a change.** Material's four transition patterns map a relationship to a motion: container
  transform (this thing became that one), shared axis (next/previous, parent/child), fade through (unrelated content
  swaps: the old fades out, the new fades in scaling 92 % → 100 %), and plain fade (things that overlap).
  Willenskomer's UX in Motion principles add offset and delay (related items arrive a little apart, so the eye reads
  them as a group in order), parenting (a child moves with its parent) and value change (a number counts to its new
  value). Fluent's motion principles: functional, natural, consistent, appealing; motion should say what comes next or
  what just changed.
- **Purposeful, not decorative.** Apple HIG: add motion only where it supports the experience; gratuitous animation
  distracts or makes people uncomfortable, and motion must never be the only way information is given.
- **Reduced motion.** `prefers-reduced-motion: reduce` follows the OS setting. The standard replacement for movement is
  a short opacity fade (a drawer fades instead of sliding). Parallax, zoom and large moves are the triggers to remove;
  anything looping longer than 5 s needs a way to stop.
- **Performance.** Browsers animate `transform` and `opacity` on the compositor; anything else (`box-shadow`,
  `background`, `height`, `filter` in some engines) repaints or relayouts every frame. To animate a shadow, fade the
  opacity of a pseudo-element that carries it. Our own measurement (2026-12-17, bug #796): WebKitGTK repaints CSS
  `filter` on every scroll frame, and one 102 px `drop-shadow` in a scrolling page held Settings at about 17 fps on
  Linux.
- **Page transitions.** The View Transitions API (`document.startViewTransition`) does whole-page and shared-element
  transitions in one call. Same-document support: Chromium 111+ (WebView2), Safari 18+ (macOS WKWebView follows the
  OS's Safari), Firefox 144+. WebKitGTK depends on its version, so it must be feature-detected with a plain CSS fade
  as the fallback.
- **Game clients.** Riot built a video state machine so the League client's buttons animate on hover and click. Hover
  feedback should be immediate and the same on every button. Brawl's own menus are glossy, bevelled and lit from
  above, so depth here matches the game the launcher dresses up as.

## 3. Principles for the launcher

### Depth

1. **One light, from above.** Every raised thing has a lit top edge (1 px white at 8–12 %) and its shadow below it.
   Every recessed thing has its shadow along its top inner edge. No sideways shadows, no glow from below.
2. **Five levels, each with one meaning.** A surface's level says what it is (table in §4). Moving between levels is
   the only way something gets more or less shadow.
3. **Lists sit inside their containers.** A scrolling list (rooms, players rail, replays, match history, highlights,
   chat) is a well inside its panel: a step darker, with an inner shadow under the panel's header, so rows scroll
   underneath the edge instead of floating on the page. A soft shade at the top or bottom edge appears only when there
   is more to scroll that way.
4. **What matters pops; the rest stays down.** Each view has one hero action (Launch, the Play buttons, a room's Join
   while hovered) with the most lift, and the accent glow is kept for that one. Secondary actions are quiet (ghost or
   outlined); ambient information (counts, ETAs) is flat text. If everything is raised, nothing is.
5. **Pressable things look pressable.** Buttons sit on a visible ledge. Hover lifts them a pixel or two, press pushes
   them down and the shadow shrinks. A row or chip that does something rises on hover. Things that do nothing never
   rise.
6. **Tone first, shadow second, never only shadow.** A surface's level shows in its fill (closer = lighter, as now)
   and its shadow. Text and controls keep their WCAG contrast (4.5:1 text, 3:1 controls) whatever the shadows do.
7. **It follows the theme colour.** Highlights mix white into the surface's own colour and shadows are black plus the
   page's hue, so a red, yellow or grey theme gets the same depth. Brawl's frames keep their images; depth is added
   around them (the ledge under a framed button), never painted over them.

### Motion

1. **Motion explains a change; nothing moves for decoration.** Every animation answers where something came from,
   where it went, or what changed. No idle loops, except for something live (a live dot, searching).
2. **Fast.** Press 90 ms, hover 140 ms, small pieces (popovers, menus, toasts, a row arriving) 200 ms, a page or
   panel 280 ms, leaving at about two thirds of entering. Nothing in the UI past 400 ms.
3. **One set of curves.** Enter = decelerate, exit = accelerate, move = standard. Linear only for progress.
4. **From where it lives.** A popover or menu grows from its anchor (MUI already sets `transform-origin`), a dialog
   rises a few pixels and fades from the centre, a page rises 8–12 px and fades, a toast slides from its edge.
   Pages next to each other in the sidebar use the same motion each time (fade through); a page opened from inside
   another (a profile from a name, a replay from a list) grows from what was clicked where the engine can do it.
5. **Group, then stagger a little.** A page arrives head first, then its panels, then the first rows of its lists,
   25–30 ms apart, with no more than about 200 ms between the first thing and the last. Only the first few rows of
   a list stagger; the rest arrive with the last of them.
6. **Live data never replays the entrance.** Lists that refresh (rooms, players, spectate) animate only what changed:
   a new row fades and expands in, a gone row fades and collapses, a row that moves slides to its new place, a number
   counts to its new value. Nothing re-staggers on a poll.
7. **Selection travels.** The sidebar's selected item, tabs, segmented controls and the game chips' picks move their
   highlight from the old place to the new instead of switching it.
8. **Never in the way.** Input works during every animation, any animation can be interrupted by the next one, and
   no action waits for one (Play starts at once; the animation follows the state, not the other way round).
9. **Reduced motion is honoured.** With the OS's reduce-motion setting on, everything that moves becomes a fade of
   120 ms or less, staggers and travel go, counts jump. Live indicators stay, without pulsing.
10. **Animations can be turned off.** Settings > Appearance > Disable Animations (the `disableAnimations` setting)
   puts `data-animations-off` on the page's root: every CSS animation and transition ends at once in its end state
   (`_depth_motion.scss`), and code that animates through Web Animations or smooth scrolling asks
   `lib/motion/animations_off.ts` first and skips it. MUI's spinners and progress bars still move.

### Cost

1. **Animate `transform` and `opacity` only.** A hover that deepens a shadow fades in a second shadow on a
   pseudo-element instead of animating `box-shadow`. No `filter` or `backdrop-filter` on anything inside a scrolling
   area (bug #796). `will-change` only while something is animating.
2. **Three engines.** Every effect is checked in WebView2 (Windows), WKWebView (macOS) and WebKitGTK (Linux, the slow
   one). Settings' scroll probe in WSLg (`PPO_WEBKIT_RENDERER=no-dmabuf`, 12 px per frame) must stay at 60 fps with the
   shadows on.
3. **Shadows are static.** Big blurred shadows are fine on things that don't move or scroll (panels, the page sheet);
   rows in a scrolling list get at most a small one, and only on hover.

## 4. Tokens and levels

Proposed additions to `styles/styles.scss`, next to `--raised` and `--line`:

```css
:root {
  /* motion */
  --dur-press: 90ms;
  --dur-hover: 140ms;
  --dur-small: 200ms;   /* popovers, menus, toasts, a row */
  --dur-enter: 280ms;   /* a page or panel */
  --dur-exit: 180ms;
  --ease-standard: cubic-bezier(0.2, 0, 0, 1);
  --ease-enter: cubic-bezier(0.05, 0.7, 0.1, 1);
  --ease-exit: cubic-bezier(0.3, 0, 0.8, 0.15);

  /* depth: light from above */
  --rim: inset 0 1px 0 rgb(255 255 255 / 0.12);
  --elev-1: 0 1px 1px rgb(0 0 0 / 0.35), 0 3px 8px rgb(0 0 0 / 0.3);
  --elev-2: 0 1px 2px rgb(0 0 0 / 0.4), 0 6px 14px rgb(0 0 0 / 0.32), 0 16px 36px rgb(0 0 0 / 0.28);
  --elev-3: 0 2px 4px rgb(0 0 0 / 0.4), 0 12px 28px rgb(0 0 0 / 0.42), 0 32px 64px rgb(0 0 0 / 0.38);
  --well: inset 0 3px 8px rgb(0 0 0 / 0.4), inset 0 1px 1px rgb(0 0 0 / 0.35);
  --well-bg: color-mix(in oklab, var(--page) 82%, black);
  --glow: 0 0 0 1px color-mix(in oklab, var(--accent-primary) 55%, transparent),
    0 4px 22px color-mix(in oklab, var(--accent-primary) 70%, transparent);
}

@media (prefers-reduced-motion: reduce) {
  :root { --dur-hover: 0ms; --dur-small: 120ms; --dur-enter: 120ms; --dur-exit: 80ms; }
}
```

The values are the prototype's (§6), tuned on the default PM blue; they need a pass on a light theme colour.

| Level | Meaning | Fill | Shadow | Where |
|---|---|---|---|---|
| −1 well | content that scrolls inside a container | `--well-bg` | `--well` | rooms list, players list, replay/match/highlight lists, chat log, text inputs |
| 0 page | the background of a view | `--page`, a little lighter at the top | none | page area; the shell (sidebar, rail) one step behind it, with the page sheet casting a shadow onto them |
| 1 panel | a group of related things | `--raised`, lighter at the top | `--rim` + `--elev-2` | Play panel, Public rooms, Settings groups, profile cards |
| 2 control | something you press | its own colour + top sheen | ledge; lifts on hover, sinks on press | buttons, picked chips, a hovered row (`--elev-1`) |
| 3 overlay | floats over the page | `--raised` | `--rim` + `--elev-3` | popovers, menus, tooltips, toasts, chat windows |
| 4 modal | takes over the window | panel frame | `--elev-3` + a scrim behind | dialogs, the colour wheel, setup |

Hero emphasis (`--glow`) is not a level: one per view, on the action the view exists for.

## 5. Motion catalogue

| What happens | Motion | Time |
|---|---|---|
| Hover a button, row or chip | lift 1–2 px, shadow fades up | 140 ms, standard |
| Press | sink 1–2 px, shadow shrinks, scale 0.97–0.98 on chips | 90 ms |
| Change page (sidebar) | fade through: old fades out, new rises 8 px and fades in, then its parts stagger | 180 + 280 ms |
| Open something from inside a page (profile, replay, room) | grows from what was clicked (View Transitions where supported, else fade + scale from 96 %) | 280 ms |
| Popover / menu | scale 96 → 100 % from its anchor + fade | 200 ms in, 140 ms out |
| Dialog | scrim fades, dialog rises 12 px and fades | 280 ms in, 180 ms out |
| Toast | slides in from its edge | 200 ms |
| List first shown | first ~6 rows rise and fade, 25–30 ms apart | ≤ 200 ms spread |
| Live list changes | new row expands + fades, gone row collapses + fades, moved row slides (FLIP) | 200 ms |
| Selection moves (sidebar, tabs, segmented, chips) | the highlight slides to the new item | 200 ms, standard |
| A count or rating changes | counts to the new value | 300–600 ms by size of change |
| Expand / collapse (sidebar fold, rail fold, chat fold, settings blocks) | width/height animated with the content fading; the fold arrow turns | 200–280 ms |
| Something live (in game, searching, streaming) | slow pulse on the dot only | 2 s loop, off with reduced motion |

## 6. Prototype

Real Play page components (`PlayButtonsView`, `PublicRoomsView`, `GameChipsView` and the Play page styles) with one
style layer (`depth.tsx`) that applies the tokens above, inside the whole-window mock of the chip-scaling card
(sidebar and rail are crops of the live launcher, so they show only the page's shadow falling on them).

- `run/design/depth-motion/before.png`, `after.png`: the same page flat and with depth (level 0 sheet over the shell,
  level 1 panels with lit tops, the rooms list as a well, the picked chips raised and the others recessed, Play
  buttons on a ledge, the Launch button with the hero glow, a soft light behind the rank emblem).
- `after-popover.png`: Customize open at level 3.
- `today-motion.mp4`, `proposal-motion.mp4`, `side-by-side.mp4`: the page loading, then the same scripted pointer
  over both (Launch, the Play buttons, a press, the chips, four room rows, Customize opened and closed with Escape).
  Recorded offscreen at 60 fps.
- Kit: `run/design/depth-motion/kit` (copy to `launcher/.scratch-depth`; `npx storybook dev -c .scratch-depth -p 6191
  --ci --no-open`; stills with `cap-src`, video with `rec-src` and `SB_URL`/`OUT`). Query: `v=r1|r2`, `d=1` depth,
  `anim=1` entrance, `cursor=1` a drawn pointer.

## 7. If it's built, in this order

1. **Tokens and reduced motion.** The variables in §4, one `prefers-reduced-motion` block, and a lint (stylelint) rule
   against literal durations and easings in new CSS.
2. **Shared pieces.** Panel, well, button ledge and hovered-row styles as classes or kit components, the same way
   Settings rows all come from `settings_kit.tsx`; the MUI theme's `shadows`, `transitions` and Paper/Popover/Dialog
   overrides set from the same tokens, so the 140-odd MUI surfaces follow at once.
3. **Feedback everywhere.** Hover and press on every button, chip and clickable row (cheap, and the biggest change in
   feel).
4. **Depth on the main pages.** Play, Other Games, Spectate, Match history, Replays, Leaderboard, Settings, the rail;
   one page per commit with before/after shots on a dark, a light and a grey theme.
5. **Page transitions and entrances.** A wrapper around the routed page (fade through; View Transitions where
   available), then the stagger.
6. **Live lists and travelling selection.** FLIP for rooms/players/spectate, the sidebar highlight, tabs, counts.
7. **Check the cost** on all three engines (§3 Cost) before each push.

## 8. Open questions

- How far to go: the prototype is "flat 2.0" (subtle, functional). A bolder look closer to Brawl's menus (glossy
  gradients on every button, bevelled panels) is possible with the same levels.
- Is the OS reduce-motion setting enough, or does the launcher want its own switch in Appearance (new words to
  review)?
- Should the shell move behind the page (the page as a sheet in front of the sidebar and rail, as in the prototype),
  or stay level with it?

## Sources

- NN/g, [Flat UI Elements Attract Less Attention and Cause Uncertainty](https://www.nngroup.com/articles/flat-ui-less-attention-cause-uncertainty/); [Flat Design](https://www.nngroup.com/articles/flat-design/); [Executing UX Animations: Duration and Motion Characteristics](https://www.nngroup.com/articles/animation-duration/)
- Material: [Dark theme](https://m2.material.io/design/color/dark-theme); [Tone-based surface color in M3](https://material.io/blog/tone-based-surface-color-m3); [The motion system](https://material.io/design/motion/the-motion-system.html)
- Fluent 2: [Elevation](https://fluent2.microsoft.design/elevation); [Motion](https://fluent2.microsoft.design/motion)
- Apple HIG: [Motion](https://developer.apple.com/design/human-interface-guidelines/motion); [Design principles](https://developer.apple.com/design/human-interface-guidelines/design-principles)
- Josh W. Comeau, [Designing Beautiful Shadows in CSS](https://www.joshwcomeau.com/css/designing-shadows/); Tobias Ahlin, [Smoother & sharper shadows with layered box-shadows](https://tobiasahlin.com/blog/layered-smooth-box-shadows/)
- Issara Willenskomer, [Creating Usability with Motion: The UX in Motion Manifesto](https://uxmag.com/articles/creating-usability-with-motion-the-ux-in-motion-manifesto)
- web.dev, [Animation and motion (accessibility)](https://web.dev/learn/accessibility/motion); [How to create high-performance CSS animations](https://web.dev/articles/animations-guide)
- MDN, [prefers-reduced-motion](https://developer.mozilla.org/docs/Web/CSS/Reference/At-rules/@media/prefers-reduced-motion); Chrome, [Same-document view transitions](https://developer.chrome.com/docs/web-platform/view-transitions/same-document); [Scrollability affordance hints](https://developer.chrome.com/docs/modern-web-guidance/guides/ui-atoms/scrollability-affordance-hints)
- Neumorphism and contrast: [Axess Lab](https://axesslab.com/neumorphism/); [LogRocket](https://blog.logrocket.com/ux-design/neumorphism-ui-design)
- Riot, [Under the hood of the League Client's Hextech UI](https://technology.riotgames.com/node/57)

## 9. Built (round 2, 2026-12-18)

The prototype's review changed four things before it was built:

- **Inset, not raised.** Raised panels with drop shadows read as everything pushing forward. Containers are now
  *trays set into the page* (`--tray`, `--tray-shadow` in `styles/_depth_motion.scss`): darker than the page, their
  shadow inside the top edge, a 1 px lit lip under them. Lists sit in trays, so rows scroll under the top edge. Rows
  are flat until hovered (`--tile-hover`). Only overlays (popovers, menus) float, with `--overlay-shadow`.
- **No gradients** on any surface, and **no ledge** under the framed Play buttons (it read as an underline). Buttons
  answer with motion instead: every MUI button and icon button scales to 97 % while pressed; chips to 96 %.
- **Something of Smash.** The sidebar's product name is the logo (sidebar.tsx `Wordmark`): Brawl's title letters,
  white with a dark outline and leaning forward, on one slanted box in the theme colour across the sidebar. (Two
  tries went before it: the name restyled afresh, then the website's green plate with its own font; the theme-coloured
  box over the whole name stayed.) Page
  titles (`main h1`) lean the same way with an outline and an accent slash under their lower half; section headings
  (`main h2`) get a short accent slash before them. All from the product name and existing strings, no new words.
- **More motion.** Opening a page plays its entrance (app.tsx `PageEnter`, keyed by sidebar page; Settings too);
  Play's parts arrive top to bottom (`data-stagger`); the sidebar's current-page plate is one element that slides to
  the page opened (`useNavIndicator`); live lists use `lib/motion/use_list_motion.ts` (the Play page's public rooms
  and Other Games' rooms): the first rows stagger in, a new room drops in with a short glow in the theme colour while
  the rows under it slide down, a room that goes fades where it was while the rest slide up, a room that moves
  slides. It reads the DOM (MutationObserver and offsets), so any keyed list can take it with one ref. Spectate's
  list keeps its own scroll anchoring, so it does not use it.

Entrances use `cubic-bezier(0.22, 0.61, 0.36, 1)` over 320 ms and rise 14 px: Material's emphasized decelerate was
78 % done 50 ms in, so the entrance was hardly seen. With the OS's reduce-motion setting, nothing travels (`--rise`
0, the hook only fades) and durations drop to 120 ms.

Trays: Play's panel and public rooms list, Other Games' rooms section (head on the panel, rows in the tray) and games
list, Spectate's live games, Settings' groups and Mod Versions' cards. The queue box, the leaderboard (sticky opaque
cells) and the players rail keep their look.

## 10. Round 3 (2026-12-18): layers and colour

- **Three layers instead of trays.** The page area is now a *backdrop* (`--backdrop`, styles.scss: the page mixed
  70/30 with black, so a darker shade of the picked colour). The sidebar and players rail sit over it with a shadow onto it (`--shell-shadow`), and the
  page's containers are *cards* (`--card`, `--card-shadow`: a step lighter than the page, a lit top edge, a soft
  shadow under them): Play's queue box and the whole public rooms block (heading and list), Other Games' panels,
  Spectate's live games, Settings' groups and Mod Versions' cards. Inside the page area `--page` is the backdrop, so
  what paints itself the page's colour (sticky bars, cut-out rings) still matches what is behind it. This keeps
  round 2's flat surfaces (no gradients, no ledges); only the stacking order changed.
- **One colour.** A second accent and a backdrop turned along the colour wheel (hue shifting: light toward warm
  yellow, shade toward blue-violet) were tried and taken out the same day: everything stays in shades of the picked
  colour.
- **Folded sidebar:** a page's counts sit on its icon's corner without moving the icon (Spectate's was pushed left by
  its hidden Twitch mark), and Games has the outlined disc like the other outlined icons.

## 11. Linux: shadows without blur (bug #847, 2026-12-19)

On Linux the launcher draws with WebKitGTK, which paints on the CPU when hardware acceleration is off, when there is
no GPU it may use, or on Skia's CPU path. There a blurred `box-shadow` costs about the same whatever its blur
(`0 1px 2px` nearly as much as `0 8px 22px`), and anything that changes over a card (a hover, a room coming in)
paints the card's blurred shadow again. The pages a player on Linux found laggy (Play worst, then Other Games,
Spectate, Replays and Settings) are the ones with round 3's `--card-shadow` cards; Leaderboard and Rulesets, which
have none, were smooth.

So on Linux (`data-blur-free-shadows` on the root, set by `styles/blur_free_shadows.ts` before the first paint) the
three shadow tokens have no blur: the card keeps its lit top edge and has a 1 px and a 3 px drop under it, the
sidebars a 1, 3 and 6 px stepped spread instead of the 22 px glow, overlays a line and a short drop. Windows and macOS
keep the blurred ones. Measured with the page probe in WSLg (0.2.59, hardware acceleration off, 1280 x 750), a full
repaint each frame, frames a second:

| | Play | Other Games | Replays | Leaderboard / Rulesets |
| --- | --- | --- | --- | --- |
| blurred tokens (0.2.59) | 34 to 35.5 | 41.5 | 55.5 | 62 / 62 |
| blur-free tokens | 62 | 62 | 62 | |
| no box-shadows at all | 62 | 62 | 62 | 62 / 62 |

Turning off filters, `backdrop-filter`, animations or background images changed nothing. New shadows: keep the blur on
the tokens, so Linux gets the blur-free set, and don't give large or many elements a blurred shadow of their own.
