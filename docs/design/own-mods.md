# Mods on our own server

Skins that an admin puts on our server, listed on the launcher's Skins page beside GameBanana's. For mods GameBanana's rules keep out. Only admin accounts can put one up; players can't.

## 1. What a player sees

- Ours come first in Install, before GameBanana's first page, in the order of the sort that is picked. A search, a fighter or an age leaves out the ones that don't fit, as for the others.
- On a card and on a mod's page, the product's name (the sidebar's logo, tiny, on two lines) is where GameBanana's likes are. The sites' icons beside the fighter are a switch each: the list is of the sites that are on, of all of them while none is, and All turns them off. The choice is kept over restarts (`source_picker.tsx`; another site is one more line there).
- We count downloads. Nobody can like them and views aren't counted, so those two sorts order ours by downloads. All of ours count as Featured.
- Mature ones are behind Hide mature (on at first), as GameBanana's are. One without the Verified mark is left out while Verified is on.
- The link Copy gives is `/?mod=bo<number>`.

## 2. What an admin does

The Admin box has a list, Skins: + adds one, and each has a button for Verified, Mature, Hidden, Edit and Delete (which asks first). The same buttons are on the mod's own page.

The form takes the mod's file as it is (`.zip`, `.rar`, `.7z`, `.pac`, `.pcs`, up to 64 MB) and runs the launcher's own checks on it before anything goes up: how many costumes it has, how many of them play offline only, how many can't be used. A file without one usable costume is refused. The fighter and the name come from the file and can be changed. Pictures go up as they are picked (PNG, JPEG, GIF, WebP, up to 4 MB, 12 a mod).

The check is the admin's launcher's. The server only checks what a file is, its size and that the numbers make sense: it trusts an admin.

## 3. How it is kept

- `own_mods` has a row a mod, `own_mod_files` a row a file (`migrations/0080_own_mods.sql`). Files are in `MODS_DIR`, named by their content's hash. One that no mod has goes a day after it was put there.
- All files together may take `MODS_MAX_TOTAL_BYTES` (5 GiB); past it uploads are refused. They are not in the database backups.
- `GET /v1/mods` is the whole list; launchers sort and filter it themselves and keep it for a minute.
- A mod's id in the launcher is `bo<number>`, so that an id alone says where it is from. An installed skin remembers the link it came from (`/v1/mods/<number>/<file>`), a source launchers from before this can read.
- Every change is in `audit_log` as `mod.<what>`.

Moving the files to a bucket later changes only where the two public file addresses are answered from.

## 4. Adding one without the launcher

Check the file with the launcher's code, on any machine with the Project+ card and an extracted disc:

    cd launcher/src-tauri
    cargo run --release -p ppo-check-mods -- --file mario.zip --card <Project+ card> --disc <extracted disc>

It prints one line of JSON. On the production server the daily checker's own binary does the same with its own card and disc, once it is a build that knows `--file`: `/opt/pp-check-mods/check-mods --file mario.zip --game /var/lib/pp-check-mods/game`. Then, on the server:

    pp-admin mods add mario.zip --name "Blue Mario" --author ann --picture front.png --check '<that line>'
    pp-admin mods set 12 --hidden true
    pp-admin mods delete 12 --yes

`--check` is refused for a file of another size.

## 5. Once on production, before the first upload

1. The unit: `StateDirectory` has `ppserver/mods` now (`server/deploy/sarahvps2/pp-accounts.service`), then `systemctl daemon-reload` and a restart of `pp-accounts`. Without it uploads fail, and nothing else does.
2. nginx: the location `= /v1/admin/mods/files` of `nginx-brawl-online.conf`, added to the live site by hand before the accounts location, `nginx -t`, reload. Without it a file over 64 KB is refused (413).

Both can go in before or after the deploy.
