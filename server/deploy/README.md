# Production deployment notes

**Production now runs on `sarahvps2` (user decision, 2026-10-07), with nginx instead of Caddy and Postgres 17. The files used are in `sarahvps2/`; the box's operations notes are kept outside the repository.** The rest of this page is the original generic plan.

These files follow the plan in `docs/backend-design.md` section 2.1: one OVH dedicated Debian box, Postgres 16 from Debian packages, Caddy for TLS, systemd units, nightly backups off the box. No containers in production; `docker-compose.yml` is only for development and tests.

The product is called Brawl Online (`PRODUCT_NAME` in `crates/common`: email subjects and bodies, page titles; `MAIL_FROM` sets the sender name). The domain is `brawlonline.net` (user, 2026-10-07): the apex serves the website (`website/` in the repository) and the HTTP API (`/v1`, plus the email-link pages), and `mm.brawlonline.net` is UDP matchmaking on 43113. The launcher's update feed is `https://brawlonline.net/updates/launcher`, a folder in the web root. The hostnames are set in the Caddyfile (or the nginx site), `PUBLIC_BASE_URL`, the launcher's `src/common/product.ts` and Dolphin's `[Online] MatchmakingHost` and `AccountsUrl` defaults (`Core/Config/OnlineSettings.cpp`).

The original plan kept these services off the existing VPSes (`sarahvps`, `sarahvps2`). The user later chose `sarahvps2` for production.

## Files

| File | Goes to |
|---|---|
| `systemd/pp-accounts.service` | `/etc/systemd/system/` |
| `systemd/pp-mm.service` | `/etc/systemd/system/` |
| `systemd/pp-backup.service`, `pp-backup.timer` | `/etc/systemd/system/` |
| `caddy/Caddyfile` | `/etc/caddy/Caddyfile` |
| `env/accounts.env.example` | `/etc/ppserver/accounts.env` (0640 root) |
| `env/mm.env.example` | `/etc/ppserver/mm.env` (0640 root) |
| `env/backup.env.example` | `/etc/ppserver/backup.env` (0600 root) |
| release binaries `accounts`, `mm`, `admin` | `/opt/ppserver/bin/` |

`PLAY_KEY_SECRET` must be identical in `accounts.env` and `mm.env`. Generate it once with `admin gen-secret`. Changing it invalidates every play key; launchers fetch new keys on their next Play, and running games need a relaunch.

## Bug reports' logs zips

Accounts writes them to `BUG_REPORTS_DIR` (default `bug-reports` in its working directory; `server/README.md`, "Bug reports"). Two things outside the binaries, which a release does not install:

- the unit's state directory (`StateDirectory=ppserver/bug-reports` in `sarahvps2/pp-accounts.service`, `pp-accounts/bug-reports` in `systemd/`), which creates the folder and keeps it writable under `ProtectSystem=strict`; install the unit, `systemctl daemon-reload`, restart accounts;
- the proxy letting the upload through: nginx's `^/v1/bug-reports/<id>/logs$` location with `client_max_body_size 40m` (`sarahvps2/nginx-brawl-online.conf`; every other path keeps 64k), then `nginx -t` and a reload.

Until both are in place, reports still arrive (the text is a small JSON body) and their zips fail with 413 or 503; the launcher tells the player the report was sent without its logs.

## The daily check of GameBanana's mods

`pp-check-mods` (docs/design/skins-library.md §4.2). A push installs only the program; once by hand (Debian 13):

```sh
sudo useradd --system --no-create-home --shell /usr/sbin/nologin ppcheck
sudo install -m 0755 pp-release pp-check-mods-publish /usr/local/sbin/
sudo install -m 0644 pp-check-mods.service pp-check-mods.timer /etc/systemd/system/
sudo install -d -o ppcheck -g ppcheck /var/lib/pp-check-mods /var/lib/pp-check-mods/game
# The Brawl disc's fighter/*/Fit*NN.pac as /var/lib/pp-check-mods/game/disc/files/fighter/... (readable, root's)
sudo systemctl daemon-reload && sudo systemctl enable --now pp-check-mods.timer
```

The Project+ card is fetched by the first run. Off: `sudo systemctl disable --now pp-check-mods.timer`; the list then stays as it is.

## SD card listings

Other Games room hosts upload their card's listing (a few MB) to `PUT /v1/sd-cards/<root>/listing`. nginx needs its own location for it: `^/v1/sd-cards/<64 hex>/listing$` with `client_max_body_size 72m` (accounts' `SD_LISTING_MAX_BYTES` is 64 MiB), streamed, 300 s timeouts (`sarahvps2/nginx-brawl-online.conf`). Without it every upload gets nginx's 413 and joiners are asked about a different card without its size or files (bug #86: missing in production until 2026-10-22).

## Steps (Debian 12/13)

```sh
# Packages
apt install postgresql caddy restic

# Database and roles. accounts owns the schema and runs migrations;
# mm only reads users and records matches.
sudo -u postgres psql <<'SQL'
CREATE ROLE pp_accounts LOGIN PASSWORD 'CHANGE_ME';
CREATE ROLE pp_mm LOGIN PASSWORD 'CHANGE_ME';
CREATE DATABASE pp OWNER pp_accounts;
SQL
# pp_mm's privileges come from migration 0005_mm_grants.sql, applied when
# pp-accounts starts (it grants only if pp_mm exists, so create the role first).
# A migration that adds something mm reads or writes must grant it there too;
# the e2e test mm_grants runs mm's queries as pp_mm.

# Binaries (built with `cargo build --release` on the same Debian release, or in CI)
install -d /opt/ppserver/bin /etc/ppserver
install -m 0755 target/release/{accounts,mm,admin} /opt/ppserver/bin/
# Config: copy the env examples, fill in secrets, chmod as in the table above.

systemctl daemon-reload
systemctl enable --now pp-accounts pp-mm caddy pp-backup.timer
```

Firewall (nftables or OVH's network firewall): allow TCP 22, 80, 443 and **UDP 43113**. Nothing else needs to be public; Postgres listens on localhost only (Debian's default).

## Cloudflare DNS

- `mm.brawlonline.net`: an A record, **DNS only (grey cloud)**. Cloudflare's proxy does not carry arbitrary UDP, and the mm server must see each player's real address and port: that observed address is what the peer hole-punches to.
- `brawlonline.net` (and `www.brawlonline.net`, which redirects to it): start with **DNS only** too. Caddy then gets its certificate directly and sees real client IPs, which the rate limits use (`TRUST_PROXY_HEADERS=true` reads Caddy's `X-Forwarded-For`).
  If you later turn the orange cloud on: set SSL mode to Full (strict), add Cloudflare's ranges to Caddy's `trusted_proxies` so `X-Forwarded-For` carries the real client IP, and make sure the ACME HTTP challenge still reaches Caddy (or use a Cloudflare Origin certificate).
- Email: add the SPF, DKIM and DMARC records your mail provider (an SMTP provider or Resend) shows for `brawlonline.net` when you verify the sending domain (`../README.md`, "Email providers"). Until the domain is verified, the provider refuses or spam-folders mail from `noreply@brawlonline.net`.

## Backups

`pp-backup.timer` runs nightly at about 04:15 UTC:

1. `pg_dump --format=custom` of the `pp` database to `/var/backups/ppserver/` (14 days kept locally);
2. `restic backup` of that folder plus `/etc/ppserver` (the secrets: the restic repository is encrypted) to an off-box repository, for example OVH Object Storage;
3. `restic forget --prune` keeping 14 daily, 8 weekly and 12 monthly snapshots.

Initialise the repository once with `restic init` (using `backup.env`). Keep the restic password somewhere other than the box, or the backup is useless when the box is lost.

**Restore drill** (do it once before friends rely on the service, then every few months):

```sh
restic snapshots --tag ppserver
restic restore latest --tag ppserver --target /tmp/restore
createdb -U postgres pp_restore
pg_restore -U postgres -d pp_restore /tmp/restore/var/backups/ppserver/pp-*.dump
psql -U postgres -d pp_restore -c 'select count(*) from users'
```

At friends scale a nightly dump is enough. Add WAL archiving (for point-in-time recovery) once ranked results exist and losing a day of them matters.

## Monitoring

- `journalctl -u pp-accounts -u pp-mm`. mm logs a `mm stats` line (connections, waiting tickets) every minute.
- `GET https://brawlonline.net/healthz` returns `ok` when the service can reach Postgres; point a free external uptime check at it.
- The Prometheus `/metrics` endpoints from the design are not built yet (Phase 5).
