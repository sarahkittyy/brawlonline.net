# Theme Color

Settings > Appearance > Theme Color: the player picks the launcher's colour on a colour wheel. Asked for on Sarah's board, 2026-11-11.

## Rules

- **Default.** With no colour chosen, the launcher is Project M's blue, #5463c8 (`DEFAULT_THEME_COLOR` in `styles/theme_color.ts`), with or without the disc, exactly as if a player had picked it. Its hue (OKLCH 274) is the border colour of projectmgame.com (#364086, on its #131736 page) and the M of PM's logo (#384593 at its lightest; its middle is #2a3268). Those are L 0.40 and made the tinted buttons too dark, so the default is lifted to L 0.54 with the chroma scaled along (0.117 to 0.157). The blue is the one behind the CSS, in the logo's M and on the website (2026-11-20). Until then the default was grey without the disc and P+'s own menu gradient with it (`menu2/sc_selmap.pac` bg_gradient: top #209a7a, middle #092f2a, bottom #205e84); `prepareTheme(manifest)` without a colour still builds that look, but the launcher no longer asks for it.
- **Chosen colour.** It is used with or without the disc and is kept when the disc is loaded later. Without the disc only the colours change. With the disc, the game's frames (Play buttons, dialogs) are tinted with the chosen colour instead of the gradient, and the game fonts and grid tile stay.
- **Setting.** `themeColor` is `"#rrggbb"`, or `null` for the default. Any other value counts as `null`.
- **Settings row.** The row shows a swatch of the current colour with a pencil. With no colour chosen, the swatch shows the default, PM's blue. "Reset to default" sits to its left, and only while a colour is chosen.
  - It is a row like every other setting's (`SettingRow` in `pages/settings/settings_kit.tsx`): the name and description at the left, the swatch at the right, where the switches are.
- **Picker.** The pencil takes the player to Home with a wheel in the middle of the window. Cancel is on the left under the wheel and Apply on the right.
  - The header's grey palette icon (right of the bug report icon) opens the same wheel over the page the player is on, and Cancel/Apply/Escape just close it there instead of going to Settings.
  - While a colour is chosen, a grey refresh icon left of Apply ("Reset to default" in a tooltip) saves the default look at once and closes the wheel, as Apply does.
  - The launcher shows each colour as it is picked, at most once a frame. The setting changes only on Apply.
  - A hex code field under the brightness slider (bug #645) shows the current colour and takes a typed one (`#rrggbb`, `#rgb`, with or without the `#`) as soon as it is a whole code; the wheel and slider move to it. Apply saves the typed code as it is when its lightness is in the wheel's range; outside it, the field takes the same hue on the lightest or darkest ring (`themeColorFromHex`). Moving the wheel or the slider after that goes back to the wheel's colours.
    - While the wheel moves, only the CSS follows each frame: the palette variables and the tinted frames (`--theme-<frame>-source`, which the MUI button and dialog styles read before their own image). The MUI theme (MUI's own primary/paper colours, e.g. an outlined button's border) follows 150 ms after the colour stops changing. Rebuilding it re-renders the whole launcher and adds emotion rules that are never removed, so doing it every frame made dragging lag.
    - Tinting reads each texture once and caches each tint. The wheel is redrawn at most once a frame when the brightness moves.
  - Cancel, Escape, or leaving the main page (a shortcut) restores the previous look; opened from Settings, closing it returns to Settings > Appearance.
  - The page behind is not dimmed, but it does not take clicks.

## The colour math (`styles/theme_color.ts`)

All of it is done in OKLCH (perceived lightness, chroma and hue), so every hue comes out equally readable. P+'s gradient is the model:

| P+ | OKLCH L | Theme colour |
|---|---|---|
| top #209a7a: frame tint and accent | 0.614 | the chosen colour; accents at least L 0.60 |
| middle #092f2a: page | 0.277 | L 0.277, 38 % of the colour's chroma (at most 0.05); paper L 0.245 |
| bottom #205e84: second accent, dialog frames | 0.461 | L − 0.15, 77 % chroma, **same hue**; as an accent L 0.53–0.58 |

- **Same hue for the second colour.** P+'s blue is 70° from its teal. Even a 20° turn takes red to orange and orange to khaki (screenshots, 2026-11-11), so a theme keeps to one hue.
- **The wheel.** Hue goes around the circle. The distance from the centre is the share of that hue's most sRGB chroma at the current lightness, so every point is a usable colour and the centre is grey. The brightness slider runs from L 0.40 to 0.68.
  - Above 0.68, the light labels on the tinted frames get hard to read (yellow at 0.75 was).
  - Below 0.40, the frames are too dark for their black rim.
  - With no colour chosen, the wheel starts on the default, PM's blue (L 0.54).
- **Test.** `theme_color.test.ts` checks every wheel colour (24 hues × centre/mid/rim × min/mid/max lightness) against these contrast ratios:
  - accent on the page and on paper: at least 3:1
  - second colour on the page: at least 2:1
  - light text on the second colour: at least 2.5:1
  - body text: at least 10:1

## Colours that don't follow the theme (audit, 2026-11-11)

These carry meaning and stay fixed. A chosen colour can match one of them; nothing gets harder to read, but the meaning is less distinct.

- **Online / OK green.** #74c27a (friend online dot, room "waiting", ruleset OK, counterpick stages), #8fd394, rating-up #66bb6a. These clash with green themes.
- **Error / live red.** `--red-error` rgb(203 15 5), #f28b82, #ef5350 (rating down), spectate's `--live-red` #e5534b. These clash with red themes.
- **Warning / unread amber.** #e8b45a, #f2b33d, `--room-in-game` #d9a441. Unread chat is `--unread` 217 164 65; `social.module.css` says it was picked as the opposite of a purple accent. These clash with yellow, orange and brown themes.
- **Gold highlights.** The profile and create-room glows, stars, the winner crown, hazards and best-stat cells. These also clash with yellow themes.
- **Port and team colours** (`lib/player_colors.ts`): P1 #f15959, P2 #6565fe, P3 #febe3f, P4 #4ce44c. Match history's team dots use a second palette (`TEAM_COLORS` #ef5350/#42a5f5/#66bb6a). In a red theme the replay rows' P1 pill sits next to red action icons but is still clear (tmp/theme-color/sheet-replays.png).
- **Rank tier text** and the rank emblem PNGs.
- **Codes purple** (#c9a6f2, #b98ce0) and the own chat bubble. Slippi's leftover purple borders `rgb(159 116 192 / 10–28 %)` (content blocks, the chat window, the online search box, replay rows) are decoration. These are the one group that could reasonably follow the accent instead.
- **Neutrals that stay neutral:** `--surface-gray` (#222, chat window and tabs), the footer #000, the black search boxes (spectate, highlights, replay filter), the logo text `--off-white`, and the icon greys.

The accent also stands for relative states, which is fine because each compares against the rest of the same theme: selected folder or tab, winner glow, host crown, playing highlight, done ticks.

`styles/has_border.ts` writes `var(--accent-primary)` into an SVG data URI for the disc drop zone's drag border (`iso_selection_step.tsx`). A CSS variable can't resolve there, so that border probably never drew. This is not related to theming and was not changed.
