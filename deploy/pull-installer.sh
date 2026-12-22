#!/usr/bin/env bash
# Mirror the newest published release (all platforms) from GitHub Releases into
# the public download folder served by Caddy at subraum.cc/download,
# and emit a manifest.json the signaling server renders on /get.
# Public repo → no auth/token needed. Run by a systemd timer on LXC 103.
set -euo pipefail

REPO="cccdemon/RDOC-SquadLinkLite"
# DEST, PULL_CURL and PULL_RETRY_SLEEP exist for deploy/test-pull-installer.sh;
# production runs with the defaults.
DEST="${DEST:-/opt/RDOC-Suite/downloads/subraum}"
API="https://api.github.com/repos/${REPO}"
# Robust against transient GitHub/CDN 5xx right after a release is published.
RETRY="--retry 6 --retry-delay 4 --retry-all-errors"
CURL="${PULL_CURL:-curl -fsSL $RETRY -H Accept:application/vnd.github+json}"

mkdir -p "$DEST"

# 1) Newest release by SEMVER. The REST order (created_at) is unreliable for
#    force-pushed tags and /latest excludes prereleases (ours are all
#    prereleases), so list a page and pick the highest version ourselves.
tags="$($CURL "${API}/releases?per_page=30" \
  | grep -oE '"tag_name": *"[^"]+"' | cut -d'"' -f4 || true)"
TAG="$(printf '%s\n' "$tags" | sort -V | tail -1 || true)"
[ -n "$TAG" ] || { echo "no releases yet"; exit 0; }
echo "newest release: $TAG"

# 2) All asset URLs for THAT release only (no cross-release version mixing).
#    Retry: tauri-action creates the release a moment before the upload finishes.
urls=""
for attempt in 1 2 3 4 5 6 7 8; do
  urls="$($CURL "${API}/releases/tags/${TAG}" \
    | grep -oE '"browser_download_url": *"[^"]+"' | cut -d'"' -f4 || true)"
  printf '%s\n' "$urls" | grep -qiE '\.(exe|msi|deb|rpm|AppImage|apk)$' && break
  echo "no installer asset yet (attempt $attempt) — waiting"
  sleep "${PULL_RETRY_SLEEP:-10}"
done
[ -n "$urls" ] || { echo "no assets on $TAG"; exit 0; }

# 3) Stage in a temp dir; only swap into DEST if everything verifies. A tampered
#    asset aborts the whole run → the public folder is never half-updated.
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

# Pull every SHA256SUMS-*.txt published with the release into one lookup
# table "<hex>\t<asset name>". FAIL CLOSED: a release without checksum files,
# a checksum file that cannot be fetched, or a line that is not a checksum
# aborts the run before DEST is touched. (Before, a failed download silently
# switched the check off.)
abort() { echo "$* — aborting, DEST untouched" >&2; exit 1; }

# The name GitHub serves an asset under: the base name, with every character
# outside [A-Za-z0-9._-] replaced by a dot. The checksum files list build
# paths ("./deb/subraum_0.4.0_amd64.deb"); both sides go through this one
# function, so a renamed asset still finds exactly its own entry.
asset_name() { basename "$1" | sed 's/[^A-Za-z0-9._-]/./g'; }

sums="$STAGE/.sums"
: > "$sums"
sum_urls="$(printf '%s\n' "$urls" | grep -iE '/SHA256SUMS[^/]*\.txt$' || true)"
[ -n "$sum_urls" ] || abort "release $TAG publishes no SHA256SUMS file"
for su in $sum_urls; do
  $CURL "$su" > "$STAGE/.sum.part" || abort "could not fetch $(basename "$su")"
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    [ -n "$line" ] || continue
    if [[ "$line" =~ ^([0-9a-fA-F]{64})[[:space:]]+\*?(.+)$ ]]; then
      printf '%s\t%s\n' "$(printf '%s' "${BASH_REMATCH[1]}" | tr 'A-F' 'a-f')" "$(asset_name "${BASH_REMATCH[2]}")" >> "$sums"
    else
      abort "malformed line in $(basename "$su")"
    fi
  done < "$STAGE/.sum.part"
done
rm -f "$STAGE/.sum.part"
[ -s "$sums" ] || abort "the SHA256SUMS files of $TAG are empty"

# version digits for the manifest, e.g. subraum-v0.1.25 → 0.1.25
VERSION="$(printf '%s' "$TAG" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1 || true)"

# (platform, arch) for an asset filename. Echoes "platform arch".
classify() {
  local f; f="$(printf '%s' "$1" | tr 'A-Z' 'a-z')"
  case "$f" in
    *setup.exe|*.exe) echo "windows x64" ;;
    *.msi)            echo "windows x64" ;;
    *arm64*.deb|*aarch64*.deb)         echo "linux arm64" ;;
    *.deb)                             echo "linux amd64" ;;
    *aarch64*.rpm|*arm64*.rpm)         echo "linux arm64" ;;
    *.rpm)                             echo "linux amd64" ;;
    *aarch64*.appimage|*arm64*.appimage) echo "linux arm64" ;;
    *.appimage)                        echo "linux amd64" ;;
    *aarch64*.apk|*arm64*.apk)  echo "android arm64" ;;
    *armv7*.apk|*armeabi*.apk)  echo "android armv7" ;;
    *x86_64*.apk|*x86*.apk)     echo "android x86_64" ;;
    *.apk)                      echo "android universal" ;;
    *.flatpak)                  echo "linux flatpak" ;;
    *aarch64*.dmg|*arm64*.dmg)  echo "macos arm64" ;;
    *.dmg)                      echo "macos intel" ;;
    *.streamdeckplugin)         echo "streamdeck universal" ;;
    *) echo "other -" ;;
  esac
}

entries=""  # accumulated manifest JSON objects

process_asset() {
  local url fname expected actual size pa platform arch
  url="$1"; fname="$(basename "$url")"
  $CURL -o "$STAGE/$fname" "$url" || abort "could not fetch $fname"

  # Verify against the release's SHA256SUMS: the entry FOR THIS FILE must
  # carry this hash. A hash that is merely somewhere in the list is not
  # enough (it may belong to another artifact), and a file without an entry
  # is not published.
  actual="$(sha256sum "$STAGE/$fname" | cut -d' ' -f1)"
  expected="$(awk -F'\t' -v n="$(asset_name "$fname")" '$2 == n { print $1 }' "$sums" | sort -u)"
  [ -n "$expected" ] || abort "no checksum published for $fname"
  [ "$(printf '%s\n' "$expected" | wc -l)" -eq 1 ] || abort "conflicting checksums published for $fname"
  [ "$expected" = "$actual" ] || abort "CHECKSUM MISMATCH for $fname (got $actual, published $expected)"
  echo "verified $fname sha256=$actual"

  printf '%s' "$actual" > "$STAGE/$fname.sha256"
  size="$(stat -c%s "$STAGE/$fname")"
  pa="$(classify "$fname")"; platform="${pa% *}"; arch="${pa#* }"
  entries="${entries:+$entries,}$(printf '{"platform":"%s","arch":"%s","file":"%s","size":%s,"sha256":"%s"}' \
    "$platform" "$arch" "$fname" "$size" "$actual")"
}

# Mirror every installable artifact (skip the SHA256SUMS txt + signatures).
# flatpak/dmg/streamDeckPlugin included: the /get page advertises them, so the
# mirror has to carry them — GitHub-only assets never reach the site.
for url in $(printf '%s\n' "$urls" | grep -iE '\.(exe|msi|deb|rpm|AppImage|apk|flatpak|dmg|streamDeckPlugin)$'); do
  process_asset "$url"
done
[ -n "$entries" ] || { echo "no installable assets on $TAG"; exit 0; }

# manifest.json the server reads to render /get.
printf '{"version":"%s","tag":"%s","generated":"%s","artifacts":[%s]}\n' \
  "$VERSION" "$TAG" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$entries" > "$STAGE/manifest.json"

# Nothing here needs rescuing any more: logo, social card and the app
# screenshots are all compiled into the server binary and served from /assets,
# so this directory holds release artifacts and manifest.json only. That is
# deliberate — anything else put here is erased by the swap below.
rm -f "$STAGE/.sums"

# 4) Atomic-ish publish: replace DEST contents with the verified staging set.
if command -v rsync >/dev/null 2>&1; then
  rsync -a --delete "$STAGE"/ "$DEST"/
else
  find "$DEST" -mindepth 1 -delete
  cp -a "$STAGE"/. "$DEST"/
fi
echo "published $(printf '%s' "$entries" | grep -o '"file"' | wc -l) artifact(s) from $TAG to $DEST"
