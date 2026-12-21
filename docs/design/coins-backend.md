# Coins backend

The server side of a launcher balance (2026-12-20). "Coins" is only the internal name, in tables, routes and code;
the name players see is not chosen yet, and nothing here shows one. Coins are never bought for real money and never
paid out. Players will use them through the Discord bot (balance, pay, top) and the launcher, so a Brawl Online
account is tied to a Discord account through Discord's own sign-in, never a typed username.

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

The profile's typed Discord username (`profiles.discord`) and how profiles show Discord are unchanged: a
connection neither fills nor replaces it. (For Twitch the profile shows only the connected account; whether
Discord does the same is open.) `pp-admin user clear-socials` does not remove a Discord connection.

A staging server with `STAGING_FAKE_STATE` and no keys connects without Discord: the typed Discord username (or the
name) becomes the account, id `staging-<uid>`.

Config: `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET` (off while either is unset), `DISCORD_AUTH_URL` (default
`https://discord.com/oauth2`) and `DISCORD_API_URL` (default `https://discord.com/api`) for tests' stand-ins.

## On production

1. Discord Developer Portal, the existing "Brawl Online" application (1574665391597162608, the one Rich Presence
   uses), OAuth2: copy the Client Secret (reset it if it was never shown) and add the redirect
   `https://brawlonline.net/v1/discord/callback` (prod's `PUBLIC_BASE_URL` followed by `/v1/discord/callback`).
2. `/etc/ppserver/accounts.env`: `DISCORD_CLIENT_ID=1574665391597162608` and `DISCORD_CLIENT_SECRET=...`, then
   `systemctl restart pp-accounts`.
3. The migrations run at accounts' start as usual.
