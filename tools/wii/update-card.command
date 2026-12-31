#!/bin/bash
# Keeps a Wii SD card up to date from a folder on a Mac. Double-click it and leave the window open: put the card in,
# wait for "Ready", put it back in the Wii. It lies beside the card's folder ("Wii SD card (...)", with Project+ and
# apps in it).
#
# Brawl Online's own files are replaced when they differ; other files of the folder are only added when the card has
# none; nothing is deleted. The sign-in, the app's settings and codes changed on the card stay.
#
#   --once       one pass over a card that is in now, without ejecting it
#   --dry-run    only says what it would copy
# BO_SOURCE=<folder>, BO_CARDS=<folder the cards appear in> (tests)
set -u
here=$(cd "$(dirname "$0")" && pwd)
once=; dry=
for a in "$@"; do case $a in --once) once=1;; --dry-run) dry=1; once=1;; *) echo "unknown: $a"; exit 2;; esac; done
app=apps/brawl-wii-check
rel=Project+/pf/plugins/PPOnline.rel
ours=("$rel" "$app/boot.dol" "$app/game.bwg" "$app/game.ver" "$app/installed.bin" "$app/meta.xml" "$app/icon.png" "$app/LICENSE.txt")
cards=${BO_CARDS:-/Volumes}

say() { printf '%s  %s\n' "$(date +%H:%M:%S)" "$*"; }
note() { say "$*"; [ -n "$once" ] || osascript -e "display notification \"$1\" with title \"Wii SD card\" sound name \"Glass\"" >/dev/null 2>&1; }

source=${BO_SOURCE:-}
if [ -z "$source" ]; then
    for d in "$here"/Wii\ SD\ card*Brawl\ Online*/; do [ -f "$d$app/boot.dol" ] && source=${d%/}; done
fi
[ -n "$source" ] && [ -f "$source/$app/boot.dol" ] || { echo "No Wii SD card folder beside this file."; exit 1; }

# A folder that is being changed right now is left alone. game.bwg is the plugin behind a signed header of 84
# bytes (release.py): the app refuses a plugin that is not that one.
complete() {
    local f now; now=$(date +%s)
    for f in "${ours[@]}"; do
        [ -f "$source/$f" ] || return 1
        [ $((now - $(mtime "$source/$f"))) -ge 5 ] || return 1
    done
    tail -c +85 "$source/$app/game.bwg" | head -c "$(size "$source/$rel")" | cmp -s - "$source/$rel"
}
if stat -f %z / >/dev/null 2>&1; then size() { stat -f %z "$1"; }; mtime() { stat -f %c "$1"; }
else size() { stat -c %s "$1"; }; mtime() { stat -c %Z "$1"; }; fi

put() {     # beside the old file first, so that a card pulled out too early keeps a whole one
    mkdir -p "$card/$(dirname "$1")" && cat "$source/$1" > "$card/$1.new" && cmp -s "$source/$1" "$card/$1.new" &&
        mv -f "$card/$1.new" "$card/$1" || { rm -f "$card/$1.new"; return 1; }
}
update() {  # sets copied; 1: something could not be written
    local f list=(); copied=0
    for f in "${ours[@]}"; do cmp -s "$source/$f" "$card/$f" || list+=("$f"); done
    while IFS= read -r f; do f=${f#./}; [ -e "$card/$f" ] || case " ${ours[*]} " in *" $f "*) ;; *) list+=("$f");; esac; done < <(cd "$source" &&
        find Project+ apps private -type f ! -name '._*' ! -name .DS_Store 2>/dev/null)
    [ ${#list[@]} -gt 0 ] || return 0
    for f in "${list[@]}"; do
        copied=$((copied + 1))
        if [ -n "$dry" ]; then echo "  would copy $f"; continue; fi
        [ ${#list[@]} -gt 30 ] && [ $((copied % 100)) -ne 0 ] || echo "  $copied/${#list[@]}  $f"
        put "$f" || { echo "  could not write $f"; return 1; }
    done
    [ -n "$dry" ] || sync
}

say "Files from: $source"
[ -n "$once" ] || say "Leave this window open and put the Wii's SD card in. Close it when you are done."
seen=; told=
while :; do
    card=
    for v in "$cards"/*/; do v=${v%/}; [ -d "$v/Project+" ] && [ -d "$v/apps" ] && [ -w "$v" ] && card=$v; done
    if [ -z "$card" ]; then
        seen=
        [ -z "$once" ] || { say "No Wii SD card found."; exit 1; }
    elif ! complete; then
        [ -z "$once" ] || { say "The folder's files do not belong together, or are being changed. Try again."; exit 1; }
        [ -n "$told" ] || say "New files are arriving. Waiting."
        told=1
    else
        told=
        # Once per insertion, and again when the folder got new files while the card is in.
        now=$(cksum "$source/$rel" "$source/$app/boot.dol" "$source/$app/game.bwg")
        if [ "$card|$now" != "$seen" ]; then
            say "Card: ${card##*/}"
            if ! update; then note "Could not write to the card. Check its lock switch and space."
            elif [ -n "$once" ]; then say "$copied files${dry:+ to copy}. Done."; exit 0
            elif [ $copied -eq 0 ]; then note "Already up to date."
            elif diskutil eject "$card" >/dev/null 2>&1; then note "Ready ($copied files). Take the card out."
            else note "Ready ($copied files). Eject the card, then take it out."; fi
            [ -z "$once" ] || exit 1
            seen="$card|$now"
        fi
    fi
    sleep 2
done
