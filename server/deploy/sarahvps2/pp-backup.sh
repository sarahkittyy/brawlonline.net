#!/bin/sh
# pg_dump of the `pp` database (custom format), checked with pg_restore --list,
# then dumps older than PP_BACKUP_KEEP_DAYS are deleted and the rest thinned to
# one per two days (all of the last day kept). Runs as postgres
# (peer auth over the local socket). Installed to /opt/ppserver/libexec/.
#
# sd_card_listings is dumped without its rows (Sarah's board, 2026-11-01: the
# backups grew by about a gig a day). Its listings are a cache of hosts' SD
# cards, about 2 MB each of chunk hashes that do not compress: 570 of a
# 600 MB dump, 30 MB without them. Hosts' launchers put a card's listing back
# the first time they host it after a restore; until then a joiner is asked
# about the card without its sizes. room_saves (Other Games lobbies' saves,
# room-lobby.md) likewise: each is needed only while its room is open.
# skin_files (the skin catalog's costume files and pictures, skins-sync.md):
# the catalog's rows keep each skin's source (GameBanana / Brawl Mart ids, the
# file and its path in the archive), from which pp-admin skins import puts the
# files back.
set -eu
dir=${PP_BACKUP_DIR:-/var/lib/ppserver/backups}
keep=${PP_BACKUP_KEEP_DAYS:-14}
stamp=$(date -u +%Y%m%dT%H%M%SZ)
tmp="$dir/.pp-$stamp.dump.partial"
out="$dir/pp-$stamp.dump"

pg_dump --format=custom --dbname=pp --exclude-table-data=sd_card_listings --exclude-table-data=room_saves --exclude-table-data=skin_files --file="$tmp"
pg_restore --list "$tmp" >/dev/null
mv "$tmp" "$out"

# -mtime +N means "more than N whole days old", so this keeps the last $keep days.
find "$dir" -maxdepth 1 -name 'pp-*.dump' -mtime +"$((keep - 1))" -print -delete
find "$dir" -maxdepth 1 -name '.pp-*.partial' -mmin +60 -delete

# Of those, one dump per two days (2026-12-04: at most one backup every 2 days
# for 2 weeks): the newest in
# each two-day window (UTC, counted from the epoch). Dumps under a day old are
# all kept, so one pp-release or a by-hand run takes before a change is still
# there for a day after the next nightly.
now=$(date +%s)
last=
for f in $(ls -1t "$dir"/pp-*.dump); do
	t=$(stat -c %Y "$f")
	if [ $((now - t)) -lt 86400 ]; then
		continue
	fi
	window=$((t / 172800))
	if [ "$window" = "$last" ]; then
		rm -f -- "$f"
		echo "thinned: $f"
	else
		last=$window
	fi
done
echo "backup ok: $out ($(stat -c %s "$out") bytes), $(find "$dir" -maxdepth 1 -name 'pp-*.dump' | wc -l) dumps kept"
