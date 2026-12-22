#!/usr/bin/env bash
# Offline test of pull-installer.sh: a stub replaces curl and serves a fake
# release from a directory. Needs bash, sha256sum and GNU stat (Linux):
#   bash deploy/test-pull-installer.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fails=0

# The stub: the last argument is the URL, "-o <file>" the target, every other
# flag is ignored. Release metadata is generated from the files in $FIX.
cat > "$tmp/curl-stub" <<'STUB'
#!/usr/bin/env bash
out=""; url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift ;;
    -H|--retry|--retry-delay) shift ;;
    -*) ;;
    *) url="$1" ;;
  esac
  shift
done
emit() { if [ -n "$out" ]; then cat > "$out"; else cat; fi; }
case "$url" in
  */releases\?*) printf '[{"tag_name": "subraum-v9.9.9"}]\n' | emit ;;
  */releases/tags/*)
    { for f in "$FIX"/* $FIX_GHOSTS; do
        printf '"browser_download_url": "https://example.invalid/dl/%s"\n' "$(basename "$f")"
      done; } | emit ;;
  */dl/*) f="$FIX/$(basename "$url")"; [ -f "$f" ] || exit 22; emit < "$f" ;;
  *) exit 22 ;;
esac
STUB
chmod +x "$tmp/curl-stub"

# new_case <name>: a fresh fixture dir with two installers and a DEST that
# already holds a published file.
new_case() {
  name="$1"; FIX="$tmp/$name/fix"; DEST="$tmp/$name/dest"; FIX_GHOSTS=""
  mkdir -p "$FIX" "$DEST"
  printf 'old release\n' > "$DEST/sentinel.txt"
  printf 'windows installer\n' > "$FIX/subraum_9.9.9_x64-setup.exe"
  printf 'debian package\n' > "$FIX/subraum_9.9.9_amd64.deb"
}
sum() { sha256sum "$1" | cut -d' ' -f1; }
run() { FIX="$FIX" FIX_GHOSTS="$FIX_GHOSTS" DEST="$DEST" PULL_CURL="$tmp/curl-stub" PULL_RETRY_SLEEP=0 bash "$here/pull-installer.sh" >"$tmp/$name/log" 2>&1; }

expect_refused() { # the run fails and DEST is exactly as before
  if run; then echo "FAIL $name: published"; fails=$((fails+1)); return; fi
  if [ "$(ls -A "$DEST")" != "sentinel.txt" ] || [ "$(cat "$DEST/sentinel.txt")" != "old release" ]; then
    echo "FAIL $name: DEST was changed"; fails=$((fails+1)); return
  fi
  grep -q "DEST untouched" "$tmp/$name/log" || { echo "FAIL $name: no abort message: $(tail -1 "$tmp/$name/log")"; fails=$((fails+1)); return; }
  echo "ok   $name: refused ($(grep 'DEST untouched' "$tmp/$name/log" | head -1 | cut -c1-70))"
}
expect_published() {
  if ! run; then echo "FAIL $name: refused: $(tail -2 "$tmp/$name/log")"; fails=$((fails+1)); return; fi
  for f in "$@"; do
    [ -f "$DEST/$f" ] && grep -q "\"file\":\"$f\"" "$DEST/manifest.json" || { echo "FAIL $name: $f not published"; fails=$((fails+1)); return; }
  done
  [ ! -e "$DEST/sentinel.txt" ] || { echo "FAIL $name: the old content was kept"; fails=$((fails+1)); return; }
  [ ! -e "$DEST/.sums" ] || { echo "FAIL $name: work file published"; fails=$((fails+1)); return; }
  echo "ok   $name: published"
}

new_case correct
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"; } > "$FIX/SHA256SUMS-windows.txt"
{ echo "$(sum "$FIX/subraum_9.9.9_amd64.deb")  ./deb/subraum_9.9.9_amd64.deb"; } > "$FIX/SHA256SUMS-linux-amd64.txt"
expect_published subraum_9.9.9_x64-setup.exe subraum_9.9.9_amd64.deb

new_case no-checksum-files
expect_refused

new_case checksum-file-not-fetchable
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"; } > "$FIX/SHA256SUMS-windows.txt"
FIX_GHOSTS="$FIX/SHA256SUMS-linux-amd64.txt"   # listed on the release, download fails
expect_refused

new_case incomplete
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"; } > "$FIX/SHA256SUMS-windows.txt"
expect_refused

new_case swapped
{ echo "$(sum "$FIX/subraum_9.9.9_amd64.deb")  subraum_9.9.9_x64-setup.exe"
  echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_amd64.deb"; } > "$FIX/SHA256SUMS-all.txt"
expect_refused

# The old check accepted this: the hash is in the list, under another name.
new_case hash-of-another-file
cp "$FIX/subraum_9.9.9_x64-setup.exe" "$FIX/subraum_9.9.9_amd64.deb"
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"
  echo "$(printf 'the real package\n' | sha256sum | cut -d' ' -f1)  subraum_9.9.9_amd64.deb"; } > "$FIX/SHA256SUMS-all.txt"
expect_refused

new_case tampered
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"
  echo "$(sum "$FIX/subraum_9.9.9_amd64.deb")  subraum_9.9.9_amd64.deb"; } > "$FIX/SHA256SUMS-all.txt"
printf 'debian package, changed\n' > "$FIX/subraum_9.9.9_amd64.deb"
expect_refused

new_case conflicting
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"
  echo "$(sum "$FIX/subraum_9.9.9_amd64.deb")  subraum_9.9.9_amd64.deb"
  echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  ./other/subraum_9.9.9_amd64.deb"; } > "$FIX/SHA256SUMS-all.txt"
expect_refused

new_case malformed
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe")  subraum_9.9.9_x64-setup.exe"
  echo "$(sum "$FIX/subraum_9.9.9_amd64.deb")  subraum_9.9.9_amd64.deb"
  echo "<html>rate limited</html>"; } > "$FIX/SHA256SUMS-all.txt"
expect_refused

new_case empty-checksum-file
: > "$FIX/SHA256SUMS-all.txt"
expect_refused

# GitHub serves "My App (1).deb" as "My.App..1..deb"; the build wrote the
# original name into the checksum file.
new_case renamed
rm "$FIX/subraum_9.9.9_amd64.deb"
printf 'renamed package\n' > "$FIX/My.App..1..deb"
{ echo "$(sum "$FIX/subraum_9.9.9_x64-setup.exe") *subraum_9.9.9_x64-setup.exe"
  echo "$(sum "$FIX/My.App..1..deb" | tr 'a-f' 'A-F')  ./deb/My App (1).deb"; } > "$FIX/SHA256SUMS-all.txt"
expect_published subraum_9.9.9_x64-setup.exe My.App..1..deb

[ "$fails" -eq 0 ] || { echo "$fails case(s) failed"; exit 1; }
echo "pull-installer: all cases ok"
