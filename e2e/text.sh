#!/usr/bin/env bash
# Text channels and the chat of a voice channel end to end: a Singularity
# server and three headless members (sg-smoke), each client run in its own
# container. Members write, read, edit and delete through the client's
# Manager exactly as the app does; the server is restarted in between and
# has to come back with the whole history.
#
#   bash e2e/text.sh                         # needs the subraum-test image
#   IMG=subraum-rust-local bash e2e/text.sh  # any image with cargo that can build the workspace
#
# Not covered here (unit tests do): rights other than the defaults, the send
# rate, paging of long histories, and everything the UI does with a message.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMG="${IMG:-subraum-test}"
DOCKER="${DOCKER:-docker}"
TARGET_VOL="${TARGET_VOL:-subraum-target}"
CARGO_VOL="${CARGO_VOL:-subraum-cargo}"
P="sgt$$"
NET="$P-net"
BIN="$P-bin"
DATA="$P-data"
SRV="srv"
WORK="$(mktemp -d)"
CHECKS=0
export MSYS_NO_PATHCONV=1

fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { CHECKS=$((CHECKS + 1)); echo "  ok   $*"; }
cleanup() {
  "$DOCKER" ps -aq --filter "name=$P-" | xargs -r "$DOCKER" rm -f >/dev/null 2>&1 || true
  "$DOCKER" network rm "$NET" >/dev/null 2>&1 || true
  "$DOCKER" volume rm "$BIN" "$DATA" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "== build (release) =="
"$DOCKER" run --rm -v "$ROOT:/work" -v "$TARGET_VOL:/target" -v "$CARGO_VOL:/usr/local/cargo/registry" -e CARGO_TARGET_DIR=/target -w /work "$IMG" \
  cargo build -q --release --locked -p subraum-singularity -p singularity-client --bin subraum-singularity --bin sg-smoke
"$DOCKER" volume create "$BIN" >/dev/null
"$DOCKER" volume create "$DATA" >/dev/null
"$DOCKER" run --rm -v "$TARGET_VOL:/target:ro" -v "$BIN:/out" "$IMG" sh -c 'cp /target/release/subraum-singularity /target/release/sg-smoke /out/'
"$DOCKER" network create "$NET" >/dev/null

# start_server: the server on the data volume (kept across restarts); sets FP.
start_server() {
  "$DOCKER" run -d --name "$P-$SRV" --network "$NET" --network-alias "$SRV" \
    -e DATA_KEY="text-test-$P-0123456789" -e DATA_DIR=/data -e TLS_SAN="$SRV" -v "$DATA:/data" \
    -v "$BIN:/opt/sg:ro" "$IMG" /opt/sg/subraum-singularity >/dev/null
  local i
  for i in $(seq 1 40); do
    FP="$("$DOCKER" logs "$P-$SRV" 2>&1 | grep -oE 'TLS fingerprint \(SHA-256\): [0-9a-f]+' | sed 's/.*: //' | tail -1 || true)"
    [ -n "$FP" ] && return 0
    sleep 0.25
  done
  fail "the server did not start: $("$DOCKER" logs "$P-$SRV" 2>&1 | tail -3)"
}

# sg <member> <sg-smoke args…>: one client run in its own container.
sg() {
  local who="$1"; shift
  mkdir -p "$WORK/$who"
  "$DOCKER" run --rm --network "$NET" -e SG_PASS=text-test-pass -v "$WORK/$who:/vault" -v "$BIN:/opt/sg:ro" "$IMG" \
    /opt/sg/sg-smoke --dir /vault "$@"
}

# field <json> <name>: the value of a string or number field of a flat object.
field() { printf '%s' "$1" | sed -nE "s/.*\"$2\":\"?([^\",}]*)\"?[,}].*/\1/p" | head -n1; }

echo "== server and members =="
start_server
INVITE="$("$DOCKER" exec "$P-$SRV" /opt/sg/subraum-singularity invite --max-uses 5 | tr -d '[:space:]')"
OWNER="$("$DOCKER" exec "$P-$SRV" /opt/sg/subraum-singularity owner-code | tr -d '[:space:]')"
[ -n "$INVITE" ] && [ -n "$OWNER" ] || fail "no invite or owner code"
for m in Anna Bert Cem; do
  sg "$m" join --url "wss://$SRV:8443/ws" --fp "$FP" --invite "$INVITE" --name "$m" >/dev/null
done
sg Anna claim --code "$OWNER" >/dev/null
sg Anna create-category --name Einsatz >/dev/null
sg Anna create-channel --category Einsatz --kind text --name Log >/dev/null
sg Anna create-channel --category Einsatz --kind voice --name Bruecke >/dev/null
sg Anna create-channel --category Einsatz --kind forum --name Archiv >/dev/null

echo "== a member writes, the others read =="
M1="$(sg Bert say --channel Log --text '  Lage ruhig  ')" || fail "Bert could not write: $M1"
[ "$(field "$M1" seq)" = "1" ] || fail "the first message is not number 1: $M1"
[ "$(field "$M1" text)" = "Lage ruhig" ] || fail "the text was not trimmed: $M1"
ID1="$(field "$M1" id)"; [ -n "$ID1" ] || fail "no id: $M1"
ok "a member without any special role writes into a text channel"
M2="$(sg Anna say --channel Log --text 'verstanden')" || fail "Anna could not write"
[ "$(field "$M2" seq)" = "2" ] || fail "the second message is not number 2: $M2"
H="$(sg Cem history --channel Log)" || fail "Cem could not read"
grep -qF '"text":"Lage ruhig"' <<<"$H" && grep -qF '"text":"verstanden"' <<<"$H" || fail "the history misses a message: $H"
grep -qF '"more":false' <<<"$H" || fail "a short history reports more: $H"
[ "$(grep -o '"seq":' <<<"$H" | wc -l | tr -d ' ')" = "2" ] || fail "expected two messages: $H"
ok "another member reads both, in order"

echo "== a reply names the message it answers =="
ID2="$(field "$M2" id)"
R1="$(sg Cem say --channel Log --text 'ich auch' --reply "$ID2")" || fail "Cem could not answer a message: $R1"
grep -qE '"reply":\{"id":"'"$ID2"'","seq":2,"author":"[^"]+","excerpt":"verstanden"\}' <<<"$R1" || fail "the answer does not carry what it answers: $R1"
H="$(sg Bert history --channel Log)"
grep -qE '"text":"ich auch","reply":\{"id":"'"$ID2"'"' <<<"$H" || fail "the history lost the reply: $H"
if OUT="$(sg Cem say --channel Log --text 'x' --reply nope 2>&1)"; then fail "a reply to a message that does not exist was taken: $OUT"; fi
ok "an answer carries the id, the author and the beginning of the answered message"

echo "== search =="
S="$(sg Cem search --query 'VERSTANDEN')" || fail "Cem could not search: $S"
grep -qF '"text":"verstanden"' <<<"$S" || fail "the search did not find the message: $S"
grep -qF 'Lage ruhig' <<<"$S" && fail "the search returned a message without the word: $S"
S="$(sg Cem search --query 'verstanden' --channel Bruecke)" || fail "Cem could not search one channel"
grep -qF '"messages":[]' <<<"$S" || fail "the search in another channel found something: $S"
ok "search finds text without regard to case, in all channels or one"

echo "== a file goes from one member to another =="
# 300 KiB of random bytes behind a PNG signature, written into Bert's vault dir.
mkdir -p "$WORK/Bert" "$WORK/Cem"
{ printf '\x89PNG\r\n\x1a\n'; head -c 307200 /dev/urandom; } > "$WORK/Bert/bild.png"
F1="$(sg Bert say --channel Log --text 'siehe Bild' --file /vault/bild.png)" || fail "Bert could not send a file: $F1"
FID="$(printf '%s' "$F1" | sed -nE 's/.*"files":\[\{"id":"([^"]+)".*/\1/p')"
[ -n "$FID" ] || fail "the message carries no file: $F1"
grep -qE '"files":\[\{"id":"[^"]+","name":"bild.png","size":307208,"image":"image/png"\}\]' <<<"$F1" || fail "name, size or type of the file are wrong: $F1"
sg Cem fetch --channel Log --file "$FID" --out /vault/geholt.png >/dev/null || fail "Cem could not fetch the file"
cmp -s "$WORK/Bert/bild.png" "$WORK/Cem/geholt.png" || fail "the fetched file differs from the sent one"
ok "a file arrives byte for byte, recognised as a picture by its content"
STORED="$("$DOCKER" exec "$P-$SRV" sh -c "head -c 8 /data/files/$FID | od -An -tx1 | tr -d ' \n'")"
[ -n "$STORED" ] && [ "$STORED" != "89504e470d0a1a0a" ] || fail "the file lies unsealed on the server's disk ($STORED)"
ok "on the server's disk the file is sealed"
sg Bert unsay --channel Log --id "$(printf '%s' "$F1" | sed -nE 's/.*"origin":"[^"]+","id":"([^"]+)".*/\1/p')" >/dev/null || fail "Bert could not delete the message with the file"
if OUT="$(sg Cem fetch --channel Log --file "$FID" --out /vault/weg.png 2>&1)"; then fail "the file of a deleted message was still served: $OUT"; fi
for _ in $(seq 1 20); do "$DOCKER" exec "$P-$SRV" test -e "/data/files/$FID" || break; sleep 0.5; done
"$DOCKER" exec "$P-$SRV" test -e "/data/files/$FID" && fail "the file of a deleted message is still on the server's disk"
ok "deleting the message removes the file from the server"

echo "== hostile text is stored as written =="
EVIL='<script>alert(1)</script> [x](javascript:alert(1)) **fett**'
M3="$(sg Cem say --channel Log --text "$EVIL")" || fail "Cem could not write"
H="$(sg Anna history --channel Log --limit 1)"
grep -qF '<script>alert(1)</script> [x](javascript:alert(1)) **fett**' <<<"$H" || fail "the text came back changed: $H"
grep -qF '"more":true' <<<"$H" || fail "a page of one out of five does not report more: $H"
ok "the server neither interprets nor rewrites message text"

echo "== the chat of a voice channel =="
V1="$(sg Cem say --channel Bruecke --text 'wer kommt in den Funk?')" || fail "Cem could not write into the voice channel's chat"
[ "$(field "$V1" seq)" = "1" ] || fail "the chat does not count on its own: $V1"
H="$(sg Bert history --channel Bruecke)"
grep -qF 'wer kommt in den Funk?' <<<"$H" || fail "Bert does not see the chat: $H"
grep -qF 'Lage ruhig' <<<"$H" && fail "the chat shows the text channel's messages: $H"
ok "a voice channel has a history of its own, without anyone in voice"
if OUT="$(sg Bert say --channel Archiv --text 'x' 2>&1)"; then fail "a forum channel took a message: $OUT"; fi
ok "a forum channel takes no messages"

echo "== edit and delete =="
if OUT="$(sg Cem edit --channel Log --id "$ID1" --text 'gefälscht' 2>&1)"; then fail "Cem edited Bert's message: $OUT"; fi
grep -qF 'forbidden' <<<"$OUT" || fail "expected forbidden, got: $OUT"
ok "nobody edits another member's message"
sg Bert edit --channel Log --id "$ID1" --text 'Lage unruhig' >/dev/null || fail "Bert could not edit his own message"
H="$(sg Cem history --channel Log)"
grep -qF '"text":"Lage unruhig"' <<<"$H" || fail "the edit is not in the history: $H"
grep -qF 'Lage ruhig' <<<"$H" && fail "the old text is still in the history: $H"
grep -qE '"edited_at":[0-9]+' <<<"$H" || fail "the edit is not marked: $H"
ok "the author edits; the history shows the new text and that it was edited"
if OUT="$(sg Cem unsay --channel Log --id "$ID1" 2>&1)"; then fail "Cem deleted Bert's message: $OUT"; fi
ok "nobody deletes another member's message"
sg Anna unsay --channel Log --id "$ID1" >/dev/null || fail "the owner could not delete a member's message"
H="$(sg Bert history --channel Log)"
grep -qF 'Lage unruhig' <<<"$H" && fail "the deleted text is still served: $H"
grep -qE '"text":"ich auch","reply":\{"id":"'"$ID2"'","seq":2,"author":"[^"]+","excerpt":"verstanden"\}' <<<"$H" || fail "the answer lost its quote: $H"
grep -qE '"seq":1,[^}]*"text":null' <<<"$H" || fail "the deleted message is not an empty entry at number 1: $H"
ok "the owner deletes it; the text is gone, the entry stays"

echo "== restart =="
"$DOCKER" rm -f "$P-$SRV" >/dev/null
OLD_FP="$FP"
start_server
[ "$FP" = "$OLD_FP" ] || fail "the certificate changed across the restart"
H="$(sg Cem history --channel Log)" || fail "Cem could not read after the restart"
grep -qF '"text":"verstanden"' <<<"$H" && grep -qF '<script>alert(1)</script>' <<<"$H" || fail "the history did not survive: $H"
grep -qF 'Lage unruhig' <<<"$H" && fail "the deleted text came back after the restart: $H"
M4="$(sg Bert say --channel Log --text 'wieder da')"
[ "$(field "$M4" seq)" = "6" ] || fail "the sequence did not go on at 6: $M4"
H="$(sg Anna history --channel Bruecke)"
grep -qF 'wer kommt in den Funk?' <<<"$H" || fail "the voice channel's chat did not survive: $H"
ok "history, deletion and numbering survive a server restart"

echo "PASS: text channels and the voice-channel chat ($CHECKS checks)"
