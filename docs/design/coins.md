# Coins: an in-launcher currency (name not chosen yet)

Status: design + mockups, 2026-12-20. "Coins" is the working name in code and in this doc; the player-facing name
isn't chosen yet. Backend pieces that don't depend on open decisions are in docs/design/coins-backend.md.

Reference: girlpound-bot's catcoin (D:\code\rust\girlpound-bot: `catcoin/` crate, `bot/src/discord/commands/catcoin.rs`).
What catcoin has: wallet per Discord user, `/catcoin balance|pay|top|drop|inv`, random "pulls" on chat messages
(1 in 500, behind a leaky-bucket spam filter, rarity tiers Common/Rare/Fluffy/Peak with coin payouts drawn from a
normal distribution per tier, a numbered collectible per pull), random "trips" that spill coins for anyone to grab,
random coin-flip duels, poker, stocks, donations. Money moves use one guarded
`UPDATE ... SET n = n - x WHERE n >= x`, so a balance can never go negative.

## 1. Ground rules

1. Never bought with real money, in any form (no packs, no "support us and get coins", no subscription bonus).
2. Never cashed out and never worth money: coins buy nothing outside Brawl Online. Selling coins or an account for
   money breaks the rules (what we do about it: Q7).
3. Nothing coins do touches matchmaking, Ranked, ratings, game rules or what the opponent's game runs. Cosmetic and
   social only.
4. The balance belongs to the Brawl Online account (uid), not to the Discord account. Discord is only the address
   the bot uses to find the account.
5. Every change is a ledger row (who, how much, why, who did it); the balance is the ledger's running total.
   Admin grants and revokes are audited like every other admin action.

## 2. Where it shows

Skins page only, for now (mockups in run/design/coin/out):

| Mockup | What it is |
|---|---|
| `skins-card.png` | Wallet card in the empty space under the fighter grid: coin, balance, linked Discord name, Pay button, last 4 changes (icon + player + amount, no words). |
| `skins-chip.png` | Balance chip at the end of the costume-number row; clicking opens a popover: balance, player search + amount + Pay, history. Takes no room until opened. |
| `skins-requests.png` | Idea: on Requests, players put coins on the skin they want added. The pile sorts the admin's Requests list. If a request is declined, everyone gets their coins back. If it's accepted, the coins are spent (a sink). |
| `discord.png` | `/coin balance`, `/coin pay`, `/coin top` (each holder's main as the bot's existing `stock_<key>` emoji), `/coin drop` + pick up, and an unlinked user getting only a "Connect account" button. Bot wording follows catcoin's. |
| `coins.png` | Six coin designs at 160/64/32/20/16 px, in a launcher chip (dark and light themes) and as a 22 px Discord emoji. |

My pick: **chip + popover** (`skins-chip.png`). It costs no room on a page that's already full, and it works the
same way when the wallet later moves to the sidebar or profile.

## 3. Coin designs (`coins.png`, kit in run/design/coin)

| | Design | Notes |
|---|---|---|
| A | Gold coin, reeded edge, Smash emblem struck in the middle | Reads as "Smash money" instantly. The emblem is Nintendo's mark (we already lean on their art everywhere, but this one would be on a Discord emoji we upload). |
| B | Gold coin with the Brawl Online Wi-Fi fan (the app icon's mark) | Entirely ours, so no IP question. Reads well down to 16 px. The bot avatar in the Discord mockup uses it. |
| C | The disc's own **Bumper** item icon (a gold Smash-emblem disc) set in a gold rim | Taken from the player's disc at run time, as the theme already does (items/42.png), so we ship no Nintendo art in the launcher. The source is only 64 px, so it gets blurry above ~64 px. A Discord emoji would mean uploading it. |
| D | Smash Ball rim: a rainbow ring in the app icon's colours around a gold face | The flashiest. It ties to the app icon, and the ring still shows at 16 px. |
| E | "Your main on your coin": the holder's stock icon toned gold | Fun on profiles and `/coin top` (everyone's coin looks different). It doesn't work as the one coin icon next to every amount. Could be a second, personal look on top of A/B/D. |
| F | Flat token: one tone, thick rim, no reeding | The small-size version of A. Whatever we pick, 14-20 px needs a flat variant like this (the shaded ones go muddy). |

There's also a silver version of A (`DESIGNS.smashSilver`) in case a second unit is ever wanted. My suggestion: **D**
as the coin (with F's flat treatment below 20 px), and **E** as a profile-only flourish.

## 4. Discord linking

- Real OAuth2 (scope `identify` only), the same flow as the Twitch connect (docs/design/twitch-live.md): Settings >
  Social "Connect account" opens the browser, Discord asks the player, the server stores the Discord id. No codes
  (girlpound's Steam link needed codes only because Steam OpenID can't reach a Discord interaction).
- The app: Sarah's existing "Brawl Online" app 1574665391597162608 (Rich Presence) can do OAuth too. It needs its
  Client Secret and the redirect URL `https://brawlonline.net/v1/discord/callback` added under OAuth2 in the Developer
  Portal. Whether the bot's application is the same app decides whether the OAuth screen and the bot show the same
  name and icon (Q2).
- One Discord per account and one account per Discord. Linking a Discord that's already on another account moves the
  link (Twitch does the same). The coins stay with the account they were on.

## 5. Edge cases

Accounts and linking
- **Alts**: anything earned per account can be farmed with alts and sent to a main with `pay`. Earning has to be
  capped per day, or tied to things alts can't fake cheaply (Ranked sets against different opponents). Pay could also
  be locked for new accounts (e.g. 7 days, or N online games).
- **Re-linking to a new account**: the Discord link moves and the coins stay behind. A player who made a second
  account "loses" their coins from the bot's point of view. We could let an admin merge balances (pp-admin).
- **Unlinking**: the balance stays on the account; the bot just can't see it until a link exists again.
- **Discord account deleted / left the server**: `/coin top` skips users who aren't members (catcoin does the same).
  The balance is untouched.
- **Banned account**: can't pay or receive, and drops ignore it. Its coins freeze; nothing is deleted (an unban gives
  them back). Muted accounts: is muted chat-only, or does it also stop pay/drops? (Q8)
- **Account deletion**: ledger rows for other players keep the counterparty as "deleted player".

Paying
- Pay to self, zero or negative amounts, amounts over a cap: refused. Catcoin had a hard-coded owner exception for
  negative pays; admins use grant/revoke instead.
- **Double-click / Discord retries**: each pay carries a key (the interaction id or a launcher-made id), so a retry
  never pays twice.
- **A pays B while B pays A**: both run in one transaction each, locking the two wallets in a fixed order, so neither
  deadlocks nor goes negative.
- **Pay by mistake**: there's no undo. Should there be a confirm step above some amount (e.g. 1,000)? (Q9)
- **Pay to a name**: the launcher picks from the player search (code tags), never free text. On Discord the target is
  a Discord user, who has to be linked; the bot says so (button only) if they aren't.

Drops / random events (if we copy catcoin's)
- **Discord rate limits and spam**: catcoin rolls on every message behind a leaky bucket (80 burst, 1 per 20 s).
  Copy that.
- **Drop nobody picks up**: refunded after 120 s (catcoin). The bot can restart mid-drop: the server must hold the
  dropped coins in escrow (ledger kind `drop_hold`), and a restart refunds them.
- **Dropper picks up their own drop**: refused (catcoin). An alt picking it up is the alt problem again.
- **Drops in launcher global chat** as well as Discord? Global chat already reaches #logs, so a drop could show in
  both places with one claim. Much more work.

Earning from play (if any)
- **Desyncs, voided sets, quits, disconnects**: only finished, non-voided games count. Ranked voids
  (project-ranked-void-procedure) must take back anything they paid out.
- **Win trading / match fixing between friends**: cap earnings per opponent pair per day. Ranked already makes it
  costly.
- **Offline, local, replays, Training**: never earn. They can't be checked.
- **Other Games / plugin games** (vBrawl, Cobalt, REX): count them the same as P+, or P+ only?

Money supply
- With only grants and pays there's no inflation to worry about. Once play earns coins every day, balances only go
  up unless something spends them (request pledges, drops that expire into nothing, cosmetic unlocks). Without
  something to spend on, the number means nothing after a month. That's fine for a toy, but say so.
- **Overflow**: balances are BIGINT with a CHECK >= 0; one move is capped (1e9).
- **Gambling**: catcoin's coin-flip duels, poker and stocks are gambling mechanics even without real money. Discord's
  rules and app-store rules (if Android/iOS ever ship) care about this, and some players are minors (Q5).

Skins tie-in
- Skins stay free: the catalog is curated, and nobody pays coins to *use* a skin, so coins never split who sees what
  online. Coins only steer *which* requests the admin looks at first.
- **Pledge on a request that gets merged with another** (same skin, other link): move the pledges to the kept one.

## 6. Questions for Sarah

1. Name: open. The code says "coins" everywhere, so any name is a string change.
2. Discord app: use the Rich Presence app (1574665391597162608) for OAuth, or the bot's own application (if it's a
   different one)? Either way we need its Client Secret in accounts.env and the redirect URL added.
3. Once Discord is linked by OAuth, does the typed Discord handle on profiles go away and show only the linked one
   (as you chose for Twitch), or both?
4. How do people earn coins? Options: (a) catcoin-style random pulls on Discord chat messages; (b) playing online,
   per finished game or Ranked set, capped per day; (c) admin grants for events/tournaments; (d) a fixed amount when
   a bug report of theirs gets fixed; (e) only (c) plus pays and drops at first. My suggestion: (e) to start, then
   (b) with a daily cap.
5. Which catcoin games come along? `pay`, `top`, `drop` are harmless. Duels/coin flips, poker and stocks are
   gambling-shaped; keep them out?
6. What can coins be spent on, beyond paying each other? Request pledges (mockup)? Cosmetics such as a profile coin
   (design E), name colour, a badge? Or nothing yet?
7. Selling coins or accounts for real money: just a rule, or does it get a ban when seen?
8. Muted accounts: can they still pay and pick up drops?
9. A confirm step on large pays (amount?), or never?
10. Coin design: A-F, or a mix (my pick: D, with F below 20 px, and E on profiles)?
11. Wallet on the Skins page: card, chip + popover (my pick), or something else?
12. Should a starting balance be given to everyone on day one (e.g. 100), or does everyone start at 0?

## 7. Not built / next

- Earning rules, spending (pledges), the launcher wallet UI, Discord drops: wait for the answers above.
- Built without needing answers: Discord OAuth connect + coin ledger + bot endpoints + pp-admin grant/revoke
  (coins-backend.md); bot `/coin balance|pay|top` (brawlonline-bot, local).
