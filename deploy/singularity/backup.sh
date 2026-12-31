#!/usr/bin/env bash
# Daily backup of a Singularity server's data volume, kept for KEEP_DAYS days.
# The privacy page of subraum.cc promises that deleted data leaves the backups
# of the public test server within 7 days, so the clean-up covers EVERY data
# backup in DEST, the ones taken by hand before a rollout included.
#
# The server is stopped for the copy (the database runs in WAL mode, see
# README "Sicherung") and started again whatever happens in between.
set -euo pipefail

STACK="${STACK:-/opt/singularity}"
VOLUME="${VOLUME:-singularity_singularity-data}"
DEST="${DEST:-/root/backups}"
KEEP_DAYS="${KEEP_DAYS:-7}"

umask 077
mkdir -p "$DEST"
exec 9>"$DEST/.lock"
flock -n 9 || { echo "another backup is running" >&2; exit 1; }

# Clean up first and always: a failing copy must not keep old data alive.
# A day's margin: the timer runs once a day, so what would pass the limit
# before the next run goes now.
limit=$(( (KEEP_DAYS - 1) * 24 * 60 ))
find "$DEST" -mindepth 1 -maxdepth 1 -type f \( -name 'singularity-data-*.tgz' -o -name '.part-*' \) -mmin "+$limit" -print -delete
# Folders from a rollout by hand: before-<what>-<date>/ with the data inside.
find "$DEST" -mindepth 1 -maxdepth 1 -type d -name 'before-*' -mmin "+$limit" -print -exec rm -rf {} +

data="$(docker volume inspect "$VOLUME" -f '{{.Mountpoint}}')"
name="singularity-data-$(date -u +%Y%m%d-%H%M%S).tgz"
part="$DEST/.part-$name"

cd "$STACK"
trap 'rm -f "$part"; docker compose start singularity' EXIT
docker compose stop singularity
test -s "$data/singularity.db"
tar czf "$part" -C "$data" .
tar tzf "$part" ./singularity.db >/dev/null
mv "$part" "$DEST/$name"
echo "saved $DEST/$name ($(stat -c%s "$DEST/$name") bytes)"
