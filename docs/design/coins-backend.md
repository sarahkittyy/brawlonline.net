# Coins backend

The server side of a launcher balance (2026-12-20). "Coins" is only the internal name, in tables, routes and code;
the name players see is not chosen yet, and nothing here shows one. Coins are never bought for real money and never
paid out. Players will use them through the Discord bot (balance, pay, top) and the launcher, so a Brawl Online
account is tied to a Discord account through Discord's own sign-in, never a typed username. The design, art and
open questions are in `docs/design/coins.md`; this file is what the server does.

Not decided yet, so not built: how players earn coins (only an admin grants them), what they buy, the launcher's
screens, and the bot's commands (the endpoints below are what the bot calls).

## Discord connect

Built like Twitch's connect (`docs/design/twitch-live.md`, `crates/accounts/src/discord_link.rs`): OAuth2's
authorization code flow with the `identify` scope only.

- `POST /v1/me/discord/connect` (session) answers `{url}`: `https://discord.com/oauth2/authorize` with the client
  id, `redirect_uri=<PUBLIC_BASE_URL>/v1/discord/callback`, `response_type=code`, `scope=identify`,
  `prompt=consent` and a random `state` that names the account (kept in memory 15 minutes, used once). 503
  `discord_off` without the keys; 403 `socials_locked` while `pp-admin user lock-socials` holds the account (as
  Twitch); the profile edit rate limit.
- `GET /v1/discord/callback?code&state`: a plain page, "You're connected!" or "Not connected.". accounts trades the
  code at `https://discord.com/api/oauth2/token` (form, client id and secret), reads `GET /api/users/@me`, revokes
  the token (`/api/oauth2/token/revoke`) and keeps only the user's id, username, display name (`global_name`) and
  avatar hash.
- `GET /v1/me/discord` (session): `{available, linked: {id, username, globalName, avatar} | null}`.
- `DELETE /v1/me/discord` (session): disconnects. The balance stays with the Brawl Online account.

Table `discord_links` (migration 0067): `uid` (primary key), `discord_id` (the snowflake as text, unique),
`username`, `global_name`, `avatar`, `linked_at`. One Discord account per Brawl Online account and one Brawl Online
account per Discord account: connecting a Discord account that another account had moves it (that account loses
it), as Twitch's does. Coins never move with it.

Profiles show the connected Discord account. A username typed before Discord could be connected
(`profiles.discord`) is still shown until its player connects, with "(unverified)" in the logo's
tooltip (`unverified: true` in the profile's `socials`); connecting empties it, so disconnecting leaves no
Discord on the profile. (Twitch differs: a typed handle is never shown.) `pp-admin user clear-socials` removes the
connection with the rest, as Twitch's.

Launcher: the profile's edit mode has a Discord row in place of its text box, the same as Twitch's (Connect account,
or the connected username and Disconnect; `components/profile/profile_view.tsx`), and Settings > Social > Discord has a Discord row while the server can connect (`available`): Connect
account, or the connected username and Disconnect, as Twitch's row and with its words (no new text). Connecting
opens the address in the browser and reads `GET /v1/me/discord` every 3 s for up to 5 minutes until the account
shows (`renderer/lib/discord/use_discord_link.ts`, `pages/settings/social_settings/discord_connection.tsx`; IPC
`accounts_discordLink`, `accounts_discordConnect`, `accounts_discordDisconnect`).

A staging server with `STAGING_FAKE_STATE` and no keys connects without Discord: the typed Discord username (or the
name) becomes the account, id `staging-<uid>`.

Config: `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET` (off while either is unset), `DISCORD_AUTH_URL` (default
`https://discord.com/oauth2`) and `DISCORD_API_URL` (default `https://discord.com/api`) for tests' stand-ins.

## Ledger

Migration 0068, `crates/accounts/src/coins.rs`.

- `coin_balances(uid primary key, balance bigint CHECK (balance >= 0), updated_at)`: one row per account that ever
  had a move.
- `coin_ledger(id bigserial, uid, delta bigint <> 0, balance_after bigint >= 0, kind, counterparty uid NULL, note
  NULL, actor, idem_key NULL, created_at)`. `kind` is `grant` / `pay_in` (delta above 0) or `revoke` / `pay_out`
  (below 0), checked. A payment is two rows, the payer's `pay_out` and the recipient's `pay_in`, each naming the
  other as `counterparty`. `note` is an admin's note on a grant or revoke. `actor` is `launcher:<uid>`,
  `discord:<discord id>` (the bot's payer) or `admin-cli:<user>`. `idem_key` is a payment's key, on the `pay_out`
  row only, unique per payer.
- Append-only: a trigger refuses every UPDATE and DELETE of `coin_ledger` except the ones an account's deletion
  makes (its own rows go, ON DELETE CASCADE; other players' rows keep the move with `counterparty` NULL, ON DELETE
  SET NULL). Every balance equals the sum of its ledger rows.

Guards, all in one transaction per move:

- A balance only goes down through `UPDATE coin_balances SET balance = balance - n WHERE uid = $1 AND balance >= n`
  (catcoin's guard); no row means too little (409 `insufficient_funds`). It only goes up while it stays within
  bigint (409 `too_much`).
- A payment locks both balance rows in uid order before anything else, so A paying B while B pays A wait for each
  other instead of deadlocking, and retries of one key wait for the first.
- One move is 1 to 1,000,000,000 (400 `invalid_amount`). Paying yourself: 400 `self_pay`. A banned payer: 403
  `banned`; a banned recipient: 403 `recipient_banned`. A banned account's balance stays as it is (an unban gives it
  back) and it leaves the top list. Muted accounts can pay (open question in coins.md).
- Idempotency: a payment's key (1-100 printable ASCII: the Discord interaction id, the launcher's request id) pays
  once per payer. A retry with the same key, recipient and amount answers the first payment with `repeated: true`;
  the same key for a different payment is 409 `key_reused`.

Endpoints:

| Route | Auth | What |
|---|---|---|
| `GET /v1/me/coins` | session | `{balance, history}`: the latest 50 moves, newest first, each `{id, delta, balanceAfter, kind, counterparty: {uid, displayName, connectCode} \| null, at}`. Admins' notes and actors are not in it. |
| `POST /v1/me/coins/pay {to, amount, key}` | session | Pays the player with connect code `to` (404 `no_player`). `{id, amount, balance (the payer's after), repeated, to: {uid, displayName, connectCode}}`. 10 a minute and 100 an hour per account (429). |
| `GET /v1/bot/coins/{discordId}` | bot | `{uid, displayName, connectCode, discordId, balance, banned}`; 404 `not_linked` when that Discord user connected no account. |
| `POST /v1/bot/coins/pay {fromDiscord, toDiscord \| toCode, amount, key}` | bot | The payer's connected account pays a connected Discord user or a connect code (exactly one; 400 `invalid` otherwise). 404 `not_linked` for either side by Discord. Answer as the launcher's, `to` with its `discordId` when it has one. Actor `discord:<fromDiscord>`. Not rate limited (Discord limits commands). |
| `GET /v1/bot/coins/top?limit=10` | bot | `{players: [{rank, uid, displayName, connectCode, discordId, balance}]}`: accounts with a connected Discord account and a balance above 0, not banned, largest first; `limit` 1-50. |

Bot auth is the existing `BOT_FEED_TOKEN` (`Authorization: Bearer`), as `/v1/bot/chat`: anyone else gets 404. No
`X-Moderator`: these act for the Discord user named in the body, and the bot answers only to that user's own
interaction.

`pp-admin coins grant <ident> <amount> [note]`, `pp-admin coins revoke <ident> <amount> [note]` (refused below
zero) and `pp-admin coins show <ident> [--limit 20]` (balance, connected Discord, ledger rows with notes and
actors). Grants and revokes are audit-logged as `coins.grant` / `coins.revoke` with actor `admin-cli:<user>`,
target the uid and `{ledger_id, amount, balance_after, note}`. Nothing else adds coins: no earning rules yet.

## On production

1. Discord Developer Portal, the existing "Brawl Online" application (1574665391597162608, the one Rich Presence
   uses), OAuth2: copy the Client Secret (reset it if it was never shown) and add the redirect
   `https://brawlonline.net/v1/discord/callback` (prod's `PUBLIC_BASE_URL` followed by `/v1/discord/callback`).
2. `/etc/ppserver/accounts.env`: `DISCORD_CLIENT_ID=1574665391597162608` and `DISCORD_CLIENT_SECRET=...`, then
   `systemctl restart pp-accounts`.
3. The migrations (0067, 0068) run at accounts' start as usual. mm reads neither table, so no grants.
4. The bot uses its existing `BOT_FEED_TOKEN`; nothing new to set for the coin endpoints.
