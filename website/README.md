# brawlonline.net

The landing page for Brawl Online. It is a static site with no build step, no analytics, no cookies and no external requests (a Content-Security-Policy meta tag in `index.html` enforces `'self'` only). The page shows a logo with the tagline "rollback netplay for the wii" under its bottom right corner, two lines on what it plays (`.lede`: P+ in lobbies or ranked, and every Wii game), six short feature lines (`.features`), one download button for the visitor's OS ("Download for Windows", with the version and size under it), a smaller, dark "Play on your Wii" button to `/wii/`, a tiny "download for other operating systems" toggle, and a dim looping gameplay video behind them. The logo and the button sit on green menu-button frames in the style of Project M's menus. The Ranked leaderboard sits in the top right corner on wide screens and is a second page under the first on phones (below). "FAQ" and "Credits" buttons at the top left open `<dialog>`s (a third, "Blog", goes to `/blog`) (`#faq` and `#credits` in `index.html`; `/#faq` and `/#credits` open them too, and without JavaScript they show through `:target`); the FAQ ends with the same Credits button. The Credits list the Brawlback contributors and what else the project is built on, the same names as the repository README's Credits and the launcher's Settings > Credits. Discord and GitHub icons sit at the bottom right. Keep all text short.

| File | What it is |
| --- | --- |
| `index.html` | The page. Icons are inline SVG. |
| `style.css` | All styles, including the menu-button frame (`.plate`). `--video-opacity` sets how dim the video is; the `--pm-*` variables set the frame colours. |
| `script.js` | The download links (`DOWNLOADS` at the top), OS detection, video start, the FAQ and Credits dialogs and the Ranked leaderboard. |
| `assets/fonts/` | The wordmark font (Barlow Condensed Black Italic, OFL) and its licence. |
| `assets/bg.webm`, `assets/bg.mp4`, `assets/bg-poster.jpg` | Background video and its still frame, on the home page and `/wii/`. |
| `r/index.html`, `r/ruleset.js`, `r/games.js`, `r/ruleset.css` | The ruleset page, `brawlonline.net/r/<code>` (below). |
| `t/index.html`, `t/tournament.js`, `t/tournament.css` | A tournament's page, `brawlonline.net/t/<code>` (below). |
| `wii/` | `brawlonline.net/wii`: the steps to an SD card for a real Wii (docs/wii.md), each with its download: Project+ from its own release page, then ours. A visitor can log in (`auth/auth.js`) to get them logged in already: `account.js` puts the account's file into the zip in the browser. `PPlus-Wii-Less-Lag.zip` (Project+'s `RSBE01.GCT` with less input lag) is written by `tools/wii/lag_codes.py --write`. `signin/` is where the code a Wii shows is entered. |
| `blog/blog.css`, `blog/write/` | The blog's style (accounts renders `/blog` and `/blog/<slug>`) and its editor, `/blog/write/` (below). |
| `auth/auth.js`, `auth/auth.css`, `login/` | The website's login (`/login/`, not linked from the home page) and the session every logged-in page shares (below). |
| `link/` | `brawlonline.net/link`: connects a start.gg account to a Brawl Online account, and shows both before it does (docs/design/tournaments.md §6.5, §21). Linking from the launcher ends here too. |
| `t/` | `brawlonline.net/t/<code>`: a tournament's bracket as it stands, for anyone (docs/design/tournaments-ui.md §8). |
| `profile/profile.css` | The style of the player profile pages, `brawlonline.net/profile/<code>`, which accounts renders (below). |
| `assets/flags/` | Every country flag a profile can show (flag-icons 7.6.0, MIT; `LICENSES.txt` §4), the same SVGs the launcher bundles. |
| `robots.txt`, `sitemap.xml` | For search engines (below). |
| `LICENSES.txt` | Credits for the font, the icons and (later) the video. Deploy it with the site. |

Without the video files the page is plain dark and still looks right.

Preview locally:

```sh
cd website
python -m http.server 8765    # then open http://localhost:8765
```

## The logo and the menu-button frames

The logo is a two-line wordmark: "BRAWL" at the top left and "ONLINE" offset to the bottom right, in white with a heavy dark outline, on a green menu-button frame. The download button uses the same frame. Both frames are one CSS rule, `.plate::before` in `style.css`: a slanted (`skewX`) rounded plate with a dark outer rim, a thin light-green inner border, a green top-to-bottom gradient face, a glossy upper half, a lit top edge and a shaded bottom edge, plus a faint outer hairline so the dark rim reads on the dark page. It is sized in `em`, so it scales with the element's font size (`.logo.plate` and `.dl.plate`). The colours are the `--pm-*` variables at the top of `style.css`.

**This is a hand-built CSS recreation.** No game textures, screenshots or AI-generated graphics are in it or anywhere on the site; the frame was drawn from scratch by matching these references by eye:

- **Shape, rim and bevel:** Brawl's own menu textures as extracted by the launcher from the user's disc and SD card (`launcher/.asset-cache/survey/`, not part of the site): `MenCmn00` (the common menu button plate: rounded, thick black rim, bevelled face, in `frames_sd.png` / `mm_cand.png`) for the rim and bevel, and `MenMainFrMul01` / the `mm_disc_a.png` main-menu panels (rounded panels with a slanted side) for the slant. These textures are greyscale masks that the game tints at run time, so they give the shape only.
- **Colour:** Project M's green menu colour scheme (PM 3.6 main menu). No reference image of it was stored with the project; the greens were picked by eye to that scheme and are easy to retune in the `--pm-*` variables.
- **Lettering:** the white, heavily outlined mode labels on the P+ menus (`VERSUS`, `SOLO`, `CLASSIC` in `frames_sd.png`). Barlow Condensed **Black (900) Italic** is the closest free match: the menu labels are black-weight and condensed, and the italic leans the same way as the frame and the Smash series' logos.

### Swapping the logo for an image

To use a drawn logo instead of the wordmark:

1. Put the file at `assets/logo.svg` (or `assets/logo.png`; a PNG should be about 1200 px wide for sharp phones).
2. In `index.html`, inside `<h1 class="logo plate">`, delete the `<span class="wordmark">` line and uncomment the `<img>` line under it (change the extension if it is a PNG). Remove `plate` from the `<h1>`'s class if the image brings its own frame.

`style.css` already sizes `.logo img` (at most 560 px wide and 30% of the screen height). If nothing else uses the font any more, also delete the `<link rel="preload">` for it in `index.html`, the `@font-face` and `.wordmark` rules in `style.css`, `assets/fonts/`, and section 1 of `LICENSES.txt`.

No AI-generated graphics: the logo has to be made by a person, and it must not reuse Nintendo's or Project M/P+'s actual textures.

## Swapping the background video

Put the clip in `assets/` as `bg.webm` (VP9) and `bg.mp4` (H.264) and a still as `bg-poster.jpg`. It plays muted and looped behind a dark page at `opacity: 0.16`, so it can be low resolution and low bitrate. Aim for 10 to 20 seconds that loop cleanly and about 1 to 3 MB per file. With ffmpeg:

```sh
# Source: src.mp4; trim with -ss/-t as needed. Audio is dropped.
ffmpeg -i src.mp4 -an -vf "scale=-2:540,fps=30" -c:v libvpx-vp9 -b:v 0 -crf 42 -row-mt 1 assets/bg.webm
ffmpeg -i src.mp4 -an -vf "scale=-2:540,fps=30" -c:v libx264 -crf 30 -preset slow -pix_fmt yuv420p -movflags +faststart assets/bg.mp4
ffmpeg -i assets/bg.mp4 -frames:v 1 -q:v 5 assets/bg-poster.jpg
```

Then record the footage's source, author and licence in `LICENSES.txt` section 3 and in the credits comment in `index.html`. If the licence requires *visible* attribution (for example CC BY), add the smallest possible credit to the page (a single line of the `.more` size under the toggle is enough) and tell the user, since the page otherwise has no text.

Behaviour: the video starts from `script.js` only when the visitor does not ask for reduced motion (`prefers-reduced-motion: reduce`) and has not turned on data saving; otherwise the poster frame shows. `preload="none"` means nothing is fetched until it plays. To make it brighter or dimmer, change `--video-opacity` in `style.css` (0.12 to 0.2 keeps it in the background).

## Setting the download links

Edit `DOWNLOADS` at the top of `script.js`:

```js
const DOWNLOADS = {
  windows: "/downloads/BrawlOnline-Setup.exe",
  macos: "/downloads/BrawlOnline.dmg",
  linux: "/downloads/BrawlOnline.AppImage",
  "linux-arm64": "/downloads/BrawlOnline-arm64.AppImage",
};
```

These are placeholders: there are no builds yet. Also update the `href`s in the `<ul id="other">` list in `index.html`, which are the fallback for visitors without JavaScript.

The script picks the visitor's OS (Windows, macOS, Linux, Linux on arm64; the Steam Deck counts as Linux) and puts that OS's icon and link on the button. An arm64 Linux machine is told apart by "aarch64" in Firefox's user agent and `navigator.platform`, and in Chromium (whose user agent says x86_64 on every Linux) by `navigator.userAgentData.getHighEntropyValues(["architecture"])`, asked only on Linux. It then reads that OS's update feed (`/updates/launcher/latest.yml`, `latest-mac.yml`, `latest-linux.yml`, `latest-linux-arm64.yml`; `FEEDS` in `script.js`), points the button at the installer the feed names and writes the version and size under it (the Windows feed gives no size, so the script asks the server with a HEAD request). On Linux the button keeps the stable `/downloads/BrawlOnline.AppImage` (`BrawlOnline-arm64.AppImage`), the same file: the launcher's updater renames an AppImage whose name holds a version to the new version's name at every update, which broke start menu entries and Steam shortcuts to it. This needs `connect-src 'self'` in the CSP. If the feed can't be read, the button keeps the stable `/downloads/` link and the line stays empty. Phones, tablets (iPad included), ChromeOS and anything unrecognised get a neutral download icon that opens the list of all four. `window.BrawlOnline.detectOS({ ua, platform, touchPoints, uaData, arch })` is exposed for testing the detection with any user agent.

The launcher's own update feed (electron-builder's `generic` provider layout) is `https://brawlonline.net/updates/launcher` (`launcher/src/common/product.ts`). The download links can point at the installers there once releases are published, or at a stable copy under `/downloads/`.

## The Ranked leaderboard

`setupLeaderboard()` in `script.js` fills `#top10` (the id kept for old `/#top10` links) with the whole P+ Ranked leaderboard from `GET /v1/ranked/leaderboard` (accounts, same origin, so `connect-src 'self'` covers it): each player's position, rank badge, name (a link to their profile), connect code and rating (one decimal, as the launcher shows it; no win/loss record). Everything from the server goes in as text. Until the first page has loaded, and for good if it can't be read or nobody is rated yet, the section and its hint stay `hidden` and the page looks as it did without it.

The card looks as the old top 10 did: the title ("BrawlOnline P+ Ranked"), the number of ranked players, and the table, ten rows tall (`.top-scroll`'s `max-height`, `--top-row` and `--top-thead` per layout). The rows scroll inside it under a header that stays put. Rank badges (`assets/ranks/`, 19 PNGs) load only as their rows come into view (`watchBadge`, an IntersectionObserver a few rows ahead), so the lower tiers' emblems are never fetched for a visitor who doesn't scroll to them; the first page's top ten rows get theirs before the card shows (at most 1.5 s), so it doesn't come up with empty badges. Until its image is in, a badge is the emblems' silhouette in its tier's colour, and the image fades in over it. The scroll bar is drawn by the script (`.top-bar`, always visible, draggable, a press on the track scrolls a screenful), because Windows 11 and macOS hide the browsers' own bars until something scrolls; the wheel, touch and keys scroll the list itself.

A magnifier at the card's top right opens a search box over the title (the launcher's "Search by name or code"). It keeps the players whose name or connect code holds the text (the server's `q`, case-insensitive), each with their position on the whole leaderboard, and pages the same way. The close button, Escape, or leaving the box empty closes it and shows the whole leaderboard again where it was. A search that finds no one shows the launcher's "No ranked player matches ...".

How it keeps the cost down (the constants at the top of the section in `script.js`):

- **Nothing it doesn't show.** Every request has `changes=false`: the card shows no 24-hour moves, so the server skips the query that works them out (`positionChange` comes back null).
- **Pages on demand.** The first page is 30 rows (enough to fill the card and scroll); the next 50 are asked for only when the list is scrolled within 400 px of its end, one request at a time. The server's pages are keyset pages (`next` is the cursor for `after`), so a deep page costs the database what the first does.
- **A request budget.** Every request takes a token from a bucket of 10 that refills one every 3 s, so the page alone never sends more than 30 in a minute, the server's limit per IP (`LEADERBOARD_IP_WINDOWS`: 30 a minute, 600 an hour, searches included, shared with the launcher's leaderboard on the same connection). Without a token, the list waits (a spinner under the rows).
- **Searches wait for typing to pause.** 300 ms after the last key, and at most one a second, as the launcher's search box. A search's rows are kept for a minute (the last ten searches), so typing it again or clearing the box asks for nothing; the whole leaderboard's rows are kept for as long as the page is open.
- **429 is obeyed.** A "Too many requests" answer holds every request for its `Retry-After` and shows the server's message under the rows until then.
- **Failures are not retried in a loop.** A failed page is asked for again only on a scroll at least 10 s later.

The server side needed nothing new: the endpoint, its search, cursors and limits are the launcher's (`server/crates/accounts/src/leaderboard.rs`, `server/README.md` "Leaderboard").

Where it goes depends on the window (`style.css`, "Ranked leaderboard"):

- **Wide screens** (at least 1180 x 560): a small panel fixed in the top right corner. Its width is what is left of the right half beside the centre column (about 640 px wide), up to 330 px, and its text scales with the window, so it never covers the logo, the lines or the button. The connect codes are left out there.
- **Phones, narrow and short windows:** a second full-screen page under the first, with `scroll-snap-type: y mandatory` between the two. A "P+ leaderboard" hint with a nudging chevron at the bottom of the first page links down to it, and a "Back up" chevron at the top of the second links back. The list's scroll stays inside the card (`overscroll-behavior: contain`), so flicking to its end doesn't snap back to the first page. The FAQ link and the corner icons stay on the first page (`position: absolute` there). Under 480 px the connect codes are left out.

## Search engines and link previews

`index.html`'s `<head>` has what search engines and link previews read; keep its pieces in step when the pitch changes:

- `<title>` and `<meta name="description">`: the search result's title (about 60 characters before Google cuts it) and snippet (about 160). The `og:` tags say the same for link previews (Discord and the like), with the logo `assets/icon-512.png` as a small icon (`twitter:card` `summary`; `summary_large_image` would put a big picture under the text).
- `<link rel="canonical">`: `https://brawlonline.net/`, so `/index.html` and `/?anything` count as the same page.
- A JSON-LD block (`application/ld+json`): the site's name (Google shows it above the result instead of the domain), the project's GitHub and Discord, and the app (free, Windows / macOS / Linux). It is data, not a script, so the CSP doesn't block it.

`robots.txt` keeps crawlers out of the update feed, the build assets and the account email-link pages, and names `sitemap.xml`, which lists the one page meant for search results (`/`). Cloudflare's managed robots.txt puts its content signals above our file. The ruleset pages (`/r/<code>`) are `noindex`: every code, real or not, gets the same page.

Google Search Console (and Bing Webmaster Tools) is where to see what is indexed and submit the sitemap; the domain is verified with a DNS TXT record in Cloudflare.

## Links that open the launcher (`/?join=`, `/?watch=`, `/?mod=`)

`launcherLink` in `script.js` hands these addresses of the home page on as `brawlonline://` links: `/?join=<room code>` and `/?watch=<stream>` (a Discord activity's buttons) and `/?mod=<GameBanana id>` or `/?mod=bo<number>`, one on our own server (the link the launcher's Skins page copies). Without the launcher the visitor is on the download page. Anything else after the `?` is ignored.

## The ruleset page (`/r/<code>`)

A published ruleset's share link (`docs/rulesets-protocol.md` §4). nginx serves `r/index.html` for every `/r/<code>` (`location /r/` in `server/deploy/sarahvps2/brawl-online.conf`; `handle /r/*` in the Caddyfile). Link previews (Discordbot and the like, by `User-Agent`) get the accounts page `GET /v1/rulesets/<code>/preview` instead, titled "<name> v<version> by <publisher>" with no description, since they don't run the script. `r/ruleset.js` reads the code from the address (also `/r/?<code>` and `/r/#<code>`, for a plain static server), fetches `GET /v1/rulesets/<code>` from the accounts API (same origin, so `connect-src 'self'` covers it) and shows the name, version, publisher, a "newer version" link, the set format, every rule and the stage lists. Everything from the server goes in as text, never HTML. **Create room with this ruleset** opens `brawlonline://room/create?ruleset=<code>`, which the launcher registers; if the page keeps focus after the click (nothing took the link), the "Don't have the launcher? Download" line is highlighted. Stage names, items, Special words and which rules a game has are each game's own, from `r/games.js`, written from the launcher's tables (`launcher/src/common/website_games.test.ts` fails when it is out of step; update it with `npx vitest --run website_games -u` in `launcher/`). For a ruleset of a mod the page also reads `GET /v1/games` for the game's name, the release whose tables it uses and whether its stages take the hazard switch.

Preview it with the accounts API behind the same origin (a plain `python -m http.server` has no `/v1/`): open `/r/?<code>` against any server that proxies `/v1/` to accounts.

## The tournament page (`/t/<code>`)

A tournament as anyone sees it (`docs/design/tournaments-ui.md` §8): its head, what is being played, and the bracket, entrants, results and details of the event shown; no login, no controls, no chat. Made as the ruleset page is: nginx serves `t/index.html` for every `/t/<code>` (`location /t/` in `server/deploy/sarahvps2/brawl-online.conf`; `handle /t/*` in the Caddyfile), and link previews get the accounts page `GET /v1/tournaments/<code>/preview` (the name, and one line of the phase). `t/tournament.js` reads the code from the address (also `/t/?code=<code>` and `/t/#<code>`), fetches `GET /v1/tournaments/<code>` from the accounts API and reads it again by itself (every 15 s while an event runs, every 60 s before, not when it is over or the tab is hidden). Everything from the server goes in as text, never HTML. **Open in Brawl Online** opens `brawlonline://tournament/<code>?event=<n>` and a set's **Watch** the same with `&set=<id>&watch=1`; neither shows on a phone. The bracket's layout, the round names and the stage names are copies of the launcher's (`launcher/src/renderer/lib/tournaments/bracket_layout.ts`, `launcher/src/common/stages.ts`); the launcher's test `website_page.test.ts` runs the script's arithmetic against them. `/t/` pages are `noindex`, as `/r/` pages are.

The staging server has no nginx: accounts serves the page itself there (`/t/<code>`), so it can be looked at with `python tools/staging/staging.py server up` and any tournament's code.

## Player profiles (`/profile/<code>`)

`brawlonline.net/profile/sond-810` is `SOND#810`'s profile (docs/design/profiles.md). accounts renders the whole page (`server/crates/accounts/src/profile.rs`), the same HTML for people, search engines and link previews, so nginx sends `/profile/<code>` to accounts; the page's one stylesheet, `profile/profile.css`, is a static file here, and it uses `assets/ranks/` for the badge and the wordmark font. No scripts. The pages are indexable (not in the sitemap; the Ranked leaderboard links each name to its page, which is how crawlers find them). The badge is the link preview's image (without a rank, `assets/placing-badge.png`: the emblems' outline, dotted) and the tier's colour its side bar.

## The blog (`/blog`) and the website's login

The posts live in the accounts database; accounts renders `/blog` (the latest post up top, older ones below) and `/blog/<slug>`, and serves the uploaded images and videos at `/blog/media/`. `blog/blog.css` is their style. The editor, `/blog/write/`, is a static page here: Markdown on the left, the page as it will look on the right, images and videos pasted, dropped or uploaded. Only accounts with the `admin` role (`pp-admin user role <email> admin`) can use it. It logs in through `/login/`, the website's own login with the launcher's accounts; `auth/auth.js` keeps that session for any page that needs one (a later `/admin/` too). How to write a post, the Markdown rules, the login's API and the one-time production steps (nginx, the unit): docs/design/blog.md.

## Deploying

Copy the folder's contents (everything except `README.md`) to the web root that serves `https://brawlonline.net`. On the production box (`sarahvps2`, nginx) that is `/var/www/brawlonline`; the nginx site and its notes are in `server/deploy/`. nginx proxies only the accounts paths (`/v1/`, `/user/`, `/verify-email`, `/reset-password`, `/healthz`) and serves everything else from the web root, so `/downloads/` and `/updates/` live there too.

```sh
rsync -av --delete --exclude README.md \
  --exclude downloads/ --exclude updates/ \
  website/ debian@sarahvps2:/var/www/brawlonline/
```

Keep the excludes: without them `--delete` would remove the published installers and the update feed. The server needs MIME types for `.webm`, `.mp4` and `.woff2` (nginx's default `mime.types` has them).
