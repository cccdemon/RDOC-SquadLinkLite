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
# A private channel is part of it: one member sees it, another does not, and
# the one that does not gets nothing of it (snapshot, history, search, file).
#
# Protocol 13 is part of it too: reactions (also taken away by a moderator),
# the counters of unread mentions (by name, by role, of everyone), the limit
# on mentions of roles and everyone, and who sees a restricted channel. The
# member without access to the private channel must learn nothing of any of
# these: no event while it is connected (`sg-smoke watch`), no counter, and
# `not-found` word for word as for a channel that does not exist.
#
# Not covered here (unit tests do): rights other than the defaults, the send
# rate, paging of long histories, visibility by role and in voice, the limit
# of six role or everyone mentions a minute (only the three at once), the
# line a removed reaction writes to the moderation log, and everything the
# UI does with a message.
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

# refused <code> <member> <sg-smoke args…>: the run must fail with that
# error code; what it said is left in OUT.
refused() {
  local code="$1"; shift
  if OUT="$(sg "$@" 2>&1)"; then fail "expected $code, but it was taken: $* -> $OUT"; fi
  grep -qF "$code" <<<"$OUT" || fail "expected $code for: $* -> $OUT"
}

# msg_of <page json> <message id>: that message's fields from behind its id
# up to its reactions (the id of a quoted message is followed by "seq");
# nothing if the page does not hold it.
msg_of() { printf '%s' "$1" | sed -nE 's/.*"id":"'"$2"'","channel_id"//p' | sed -E 's/"mentions":.*//'; }

# reactions_of <member> <channel> <message id>: the reactions of a message
# as that member's history has them, e.g. [{"emoji":"x","users":["id"]}].
reactions_of() { msg_of "$(sg "$1" history --channel "$2")" "$3" | sed -nE 's/.*"reactions":(\[.*\]),$/\1/p'; }

# unread <member> <channel id>: that member's unread mentions there as
# "direct/broad" from the snapshot of a fresh login; "none" without a count.
unread() {
  local m; m="$(sg "$1" mentions)" || fail "$1 could not read its mentions"
  m="$(printf '%s' "$m" | sed -nE 's/.*\{"broad":([0-9]+),"channel":[^{}]*,"channel_id":"'"$2"'","direct":([0-9]+)\}.*/\2\/\1/p')"
  printf '%s' "${m:-none}"
}

# users_of <viewers json>: the ids of the answer, sorted, on one line.
users_of() { printf '%s' "$1" | sed -nE 's/.*"users":\[([^]]*)\].*/\1/p' | tr ',' '\n' | sort | tr '\n' ' '; }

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

echo "== a private channel =="
# Created with its access: only Bert sees it (and Anna, who manages channels).
sg Anna create-channel --category Einsatz --kind text --name Stab --only-users Bert >/dev/null || fail "Anna could not create the private channel"
SNAP="$(sg Anna snapshot)"
STAB="$(printf '%s' "$SNAP" | sed -nE 's/.*\{"id":"([^"]+)","category_id":"[^"]+","kind":"text","name":"Stab","position":[0-9]+,"e2e":false,"restricted":true\}.*/\1/p')"
[ -n "$STAB" ] || fail "the owner's snapshot does not show the channel with its lock: $SNAP"
grep -qF '"name":"Log","position":0,"e2e":false,"restricted":false' <<<"$SNAP" || fail "an open channel is marked as restricted: $SNAP"
A="$(sg Anna get-access --channel Stab)" || fail "Anna could not read the access"
grep -qE '"access":\{"kind":"only","roles":\[\],"users":\["[^"]+"\]\}' <<<"$A" || fail "the access is not the one asked for: $A"
ok "a channel is created with its access and carries a lock"
{ printf '\x89PNG\r\n\x1a\n'; head -c 4096 /dev/urandom; } > "$WORK/Bert/plan.png"
P1="$(sg Bert say --channel Stab --text 'streng vertraulich' --file /vault/plan.png)" || fail "Bert could not write into the private channel: $P1"
PFID="$(printf '%s' "$P1" | sed -nE 's/.*"files":\[\{"id":"([^"]+)".*/\1/p')"
[ -n "$PFID" ] || fail "the private message carries no file: $P1"
grep -qF 'streng vertraulich' <<<"$(sg Bert history --channel Stab)" || fail "Bert does not read the private channel"
ok "the member it is for writes and reads in it"
SNAP="$(sg Cem snapshot)"
grep -qF "$STAB" <<<"$SNAP" && fail "the snapshot of a member without access names the channel: $SNAP"
grep -qF '"name":"Stab"' <<<"$SNAP" && fail "the snapshot of a member without access shows the channel's name"
grep -qF '"name":"Log"' <<<"$SNAP" || fail "Cem lost the open channel: $SNAP"
if OUT="$(sg Cem history --channel Stab 2>&1)"; then fail "Cem read the private channel by name: $OUT"; fi
ok "the snapshot of a member without access does not list it"
# By its id, past the snapshot: the server answers as for a channel that does not exist.
NOPE="00000000-0000-4000-8000-000000000000"
for CH in "$STAB" "$NOPE"; do
  if OUT="$(sg Cem history --channel "id:$CH" 2>&1)"; then fail "Cem read the history of $CH: $OUT"; fi
  grep -qF 'not-found' <<<"$OUT" || fail "history of $CH: expected not-found, got: $OUT"
  if OUT="$(sg Cem search --query 'vertraulich' --channel "id:$CH" 2>&1)"; then fail "Cem searched $CH: $OUT"; fi
  grep -qF 'not-found' <<<"$OUT" || fail "search in $CH: expected not-found, got: $OUT"
  if OUT="$(sg Cem fetch --channel "id:$CH" --file "$PFID" --out /vault/plan.png 2>&1)"; then fail "Cem fetched a file of $CH: $OUT"; fi
  grep -qF 'not-found' <<<"$OUT" || fail "file of $CH: expected not-found, got: $OUT"
  if OUT="$(sg Cem say --channel "id:$CH" --text 'x' 2>&1)"; then fail "Cem wrote into $CH: $OUT"; fi
  grep -qF 'not-found' <<<"$OUT" || fail "writing into $CH: expected not-found, got: $OUT"
done
[ -e "$WORK/Cem/plan.png" ] && fail "a file of the private channel reached Cem"
ok "history, search, file and writing are refused like for a channel that does not exist"
S="$(sg Cem search --query 'vertraulich')" || fail "Cem could not search"
grep -qF '"messages":[]' <<<"$S" || fail "the search over all channels found the private message: $S"
S="$(sg Bert search --query 'vertraulich')"
grep -qF 'streng vertraulich' <<<"$S" || fail "Bert does not find his own private message: $S"
ok "the search over all channels leaves it out for who does not see it"
if OUT="$(sg Cem get-access --channel Log 2>&1)"; then fail "Cem read an access list: $OUT"; fi
grep -qF 'forbidden' <<<"$OUT" || fail "expected forbidden, got: $OUT"
ok "who sees what is told only to who manages channels"
# Access given: everything is there. Access taken: everything is gone again.
sg Anna set-access --channel Stab --to only --only-users Bert,Cem >/dev/null || fail "Anna could not change the access"
H="$(sg Cem history --channel Stab)" || fail "Cem cannot read after being given access"
grep -qF 'streng vertraulich' <<<"$H" || fail "the history is not there after access was given: $H"
sg Cem fetch --channel Stab --file "$PFID" --out /vault/plan.png >/dev/null || fail "Cem could not fetch the file after being given access"
cmp -s "$WORK/Bert/plan.png" "$WORK/Cem/plan.png" || fail "the fetched private file differs"
ok "given access, the member sees the channel, its history and its file"
sg Anna set-access --channel Stab --to only --only-users Bert >/dev/null || fail "Anna could not take the access back"
grep -qF "$STAB" <<<"$(sg Cem snapshot)" && fail "the channel is still in Cem's snapshot after the access was taken"
if OUT="$(sg Cem history --channel "id:$STAB" 2>&1)"; then fail "Cem still reads after the access was taken: $OUT"; fi
grep -qF 'not-found' <<<"$OUT" || fail "expected not-found, got: $OUT"
ok "with the access taken, the channel is gone for that member again"

echo "== reactions =="
IDR="$(field "$R1" id)"; [ -n "$IDR" ] || fail "no id: $R1"
uid() { printf '%s' "$SNAP" | sed -nE 's/.*\{"user_id":"([^"]+)","name":"'"$1"'".*/\1/p'; }
SNAP="$(sg Anna snapshot)"
UA="$(uid Anna)"; UB="$(uid Bert)"; UC="$(uid Cem)"
[ -n "$UA" ] && [ -n "$UB" ] && [ -n "$UC" ] || fail "the snapshot does not name the three members: $SNAP"
sg Anna react --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "Anna could not react"
R="$(reactions_of Bert Log "$IDR")"
[ "$R" = '[{"emoji":"👍","users":["'"$UA"'"]}]' ] || fail "Bert does not see Anna's reaction: $R"
ok "a reaction is in another member's history, with who reacted"
sg Anna react --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "the same reaction a second time was refused"
sg Bert react --channel Log --id "$IDR" --emoji '🎉' >/dev/null || fail "Bert could not react"
sg Cem react --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "Cem could not react"
R="$(reactions_of Cem Log "$IDR")"
[ "$R" = '[{"emoji":"👍","users":["'"$UA"'","'"$UC"'"]},{"emoji":"🎉","users":["'"$UB"'"]}]' ] || fail "emoji or members are out of order, or one counts twice: $R"
ok "emoji stand in the order they were first used, members in the order they reacted"
sg Anna unreact --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "Anna could not take her reaction back"
R="$(reactions_of Bert Log "$IDR")"
# The emoji whose first member left now counts from the member that is
# left, who reacted after the other emoji was used (see the plan, Task 2).
[ "$R" = '[{"emoji":"🎉","users":["'"$UB"'"]},{"emoji":"👍","users":["'"$UC"'"]}]' ] || fail "after Anna took hers back: $R"
sg Anna unreact --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "taking back what is not there was refused"
refused not-found Anna react --channel Log --id "$NOPE" --emoji '👍'
ok "a member takes its reaction back; the others stay"

echo "== a moderator removes reactions =="
sg Anna set-roles --member Bert --roles moderator >/dev/null || fail "Anna could not make Bert a moderator"
sg Anna react --channel Log --id "$IDR" --emoji '👍' >/dev/null
refused forbidden Cem react-remove --channel Log --id "$IDR" --emoji '👍'
[ "$(reactions_of Cem Log "$IDR")" = '[{"emoji":"🎉","users":["'"$UB"'"]},{"emoji":"👍","users":["'"$UC"'","'"$UA"'"]}]' ] || fail "a refused removal changed something"
ok "a member without the right removes nobody's reaction"
sg Bert react-remove --channel Log --id "$IDR" --emoji '👍' >/dev/null || fail "the moderator could not remove a member's reaction"
R="$(reactions_of Cem Log "$IDR")"
[ "$R" = '[{"emoji":"🎉","users":["'"$UB"'"]},{"emoji":"👍","users":["'"$UA"'"]}]' ] || fail "expected Cem's reaction gone and the owner's kept: $R"
ok "a moderator removes the reaction of a member below it; the owner's stays"
refused forbidden Bert react-remove --channel Log --id "$IDR" --emoji '👍'
[ "$(reactions_of Cem Log "$IDR")" = "$R" ] || fail "the refused removal changed something"
ok "the right alone is not enough: not against a member of a higher rank"
sg Anna react-remove --channel Log --id "$IDR" --emoji '🎉' >/dev/null || fail "the owner could not remove the moderator's reaction"
[ "$(reactions_of Bert Log "$IDR")" = '[{"emoji":"👍","users":["'"$UA"'"]}]' ] || fail "the moderator's reaction is still there"
sg Bert react --channel Log --id "$IDR" --emoji '🎉' >/dev/null
KEPT='[{"emoji":"👍","users":["'"$UA"'"]},{"emoji":"🎉","users":["'"$UB"'"]}]'
[ "$(reactions_of Cem Log "$IDR")" = "$KEPT" ] || fail "the reactions kept for the restart are not as expected"

echo "== a deleted message loses its reactions =="
V2="$(sg Cem say --channel Bruecke --text 'kurz')" || fail "Cem could not write"
IDV2="$(field "$V2" id)"
sg Bert react --channel Bruecke --id "$IDV2" --emoji '🔥' >/dev/null || fail "Bert could not react in the voice channel's chat"
[ "$(reactions_of Anna Bruecke "$IDV2")" = '[{"emoji":"🔥","users":["'"$UB"'"]}]' ] || fail "the reaction in the chat is missing"
sg Cem unsay --channel Bruecke --id "$IDV2" >/dev/null || fail "Cem could not delete his message"
H="$(sg Anna history --channel Bruecke)"
grep -qF '"text":null' <<<"$(msg_of "$H" "$IDV2")" || fail "the message is not deleted: $H"
[ "$(reactions_of Anna Bruecke "$IDV2")" = '[]' ] || fail "the deleted message kept its reactions: $H"
refused not-found Bert react --channel Bruecke --id "$IDV2" --emoji '🔥'
ok "deleting a message removes its reactions, and it takes no new one"

echo "== mentions =="
sg Anna create-channel --category Einsatz --kind text --name Rundruf >/dev/null || fail "Anna could not create a channel"
RUF="$(sg Anna snapshot | sed -nE 's/.*\{"id":"([^"]+)","category_id":"[^"]+","kind":"text","name":"Rundruf".*/\1/p')"
[ -n "$RUF" ] || fail "no id for the new channel"
N1="$(sg Bert say --channel Rundruf --text "<@$UA> bitte melden")" || fail "Bert could not write"
grep -qF '"mentions":{"everyone":false,"roles":[]}' <<<"$N1" || fail "a mention by name was counted as one of a role: $N1"
[ "$(unread Anna "$RUF")" = "1/0" ] || fail "Anna's counter is not 1 direct: $(unread Anna "$RUF")"
[ "$(unread Cem "$RUF")" = "none" ] || fail "a member that was not mentioned has a counter: $(unread Cem "$RUF")"
[ "$(unread Bert "$RUF")" = "none" ] || fail "the author has a counter: $(unread Bert "$RUF")"
ok "a mention by name counts for the mentioned member and for nobody else"
N2="$(sg Anna say --channel Rundruf --text 'Lage an <@&moderator>')" || fail "Anna could not write"
grep -qF '"mentions":{"everyone":false,"roles":["moderator"]}' <<<"$N2" || fail "the role mention was not honoured: $N2"
[ "$(unread Bert "$RUF")" = "0/1" ] || fail "the holder of the role has no broad mention: $(unread Bert "$RUF")"
[ "$(unread Cem "$RUF")" = "none" ] || fail "a member without the role was counted: $(unread Cem "$RUF")"
ok "a mention of a role counts as broad for its holders only"
N3="$(sg Anna say --channel Rundruf --text '<@everyone> Appell')" || fail "Anna could not write"
grep -qF '"mentions":{"everyone":true,"roles":[]}' <<<"$N3" || fail "the everyone mention was not honoured: $N3"
[ "$(unread Bert "$RUF")" = "0/2" ] && [ "$(unread Cem "$RUF")" = "0/1" ] || fail "everyone did not reach both: Bert $(unread Bert "$RUF"), Cem $(unread Cem "$RUF")"
[ "$(unread Anna "$RUF")" = "1/0" ] || fail "the author of an everyone mention was counted: $(unread Anna "$RUF")"
ok "a mention of everyone counts as broad for every reader but the author"
N4="$(sg Cem say --channel Rundruf --text 'Hinweis')" || fail "Cem could not write"
sg Cem edit --channel Rundruf --id "$(field "$N4" id)" --text "<@$UA> <@&moderator> <@everyone> Hinweis" >/dev/null || fail "Cem could not edit"
H="$(sg Cem history --channel Rundruf)"
grep -qF '<@everyone> Hinweis","reply":null,"files":[],"previews":[],"gif":null,"reactions":[],"mentions":{"everyone":false,"roles":[]}' <<<"$H" || fail "the edited message carries honoured mentions: $H"
[ "$(unread Anna "$RUF")" = "1/0" ] && [ "$(unread Bert "$RUF")" = "0/2" ] || fail "an edit added a mention: Anna $(unread Anna "$RUF"), Bert $(unread Bert "$RUF")"
ok "an edit never adds a mention, by name, by role or of everyone"

echo "== the limit on mentions of everyone =="
# At most three within ten seconds are honoured (BROAD_BURST in ws.rs). If
# the four runs took longer than that the first try proves nothing: the
# minute is waited out and they are sent once more. AB and BB are the broad
# mentions Anna and Bert must hold afterwards (0 and 2 before).
AB=3; BB=5
for TRY in 1 2; do
  T0="$(date +%s)"; HON=""; SEQS=""
  for n in 1 2 3 4; do
    L="$(sg Cem say --channel Rundruf --text "<@everyone> Durchsage $TRY.$n")" || fail "Cem could not write: $L"
    SEQS="$SEQS$(field "$L" seq),"
    if grep -qF '"mentions":{"everyone":true,"roles":[]}' <<<"$L"; then HON="${HON}y"; else HON="${HON}n"; fi
  done
  TOOK=$(( $(date +%s) - T0 ))
  [ "${HON%?}" = "yyy" ] || fail "the first three mentions of everyone were not all honoured ($HON)"
  [ "$HON" = "yyyn" ] && break
  [ "$TOOK" -ge 9 ] && [ "$TRY" = 1 ] || fail "four mentions of everyone within $TOOK s were all honoured"
  echo "  (the four runs took $TOOK s, too long for the ten seconds; once more in a minute)"
  AB=7; BB=9
  sleep 61
done
LAST="${SEQS%,}"; LAST="${LAST##*,}"
grep -qF "\"seq\":$LAST," <<<"$(sg Bert history --channel Rundruf)" || fail "the message whose mention was not honoured is not in the history"
ok "the fourth mention of everyone within ten seconds is stored but not honoured"
[ "$(unread Anna "$RUF")" = "1/$AB" ] && [ "$(unread Bert "$RUF")" = "0/$BB" ] || fail "the counters did not rise by exactly the honoured ones: Anna $(unread Anna "$RUF"), Bert $(unread Bert "$RUF")"
[ "$(unread Cem "$RUF")" = "0/1" ] || fail "the sender's own counter moved: $(unread Cem "$RUF")"
ok "a mention that is not honoured raises nobody's counter"
BB=$((BB - 1))
LEFT="$(sg Bert mentions-read --channel Rundruf --upto 2)" || fail "Bert could not report the channel read: $LEFT"
[ "$(field "$LEFT" direct)/$(field "$LEFT" broad)" = "0/$BB" ] || fail "reading up to the role mention did not take exactly that one: $LEFT"
[ "$(unread Bert "$RUF")" = "0/$BB" ] || fail "the next login does not show what is left: $(unread Bert "$RUF")"
ok "reporting a channel read up to a message clears the mentions up to it"

echo "== the private channel keeps reactions, mentions and viewers to itself =="
PID1="$(printf '%s' "$P1" | sed -nE 's/.*"origin":"[^"]+","id":"([^"]+)".*/\1/p')"
IDV1="$(field "$V1" id)"
# Cem stays connected and writes down everything the server sends him.
sg Cem watch --secs 30 >"$WORK/watch.json" 2>"$WORK/watch.err" &
WATCH=$!
sleep 6
sg Bert react --channel Stab --id "$PID1" --emoji '🔥' >/dev/null || fail "Bert could not react in the private channel"
PM="$(sg Bert say --channel Stab --text "<@$UC> <@everyone> Lage?")" || fail "Bert could not write into the private channel"
grep -qF '"mentions":{"everyone":true,"roles":[]}' <<<"$PM" || fail "the everyone mention in the private channel was not honoured: $PM"
sg Bert unreact --channel Stab --id "$PID1" --emoji '🔥' >/dev/null
sg Bert react --channel Stab --id "$PID1" --emoji '🔥' >/dev/null
# Something Cem may see, last: it shows that he was listening all along.
sg Bert react --channel Bruecke --id "$IDV1" --emoji '✅' >/dev/null || fail "Bert could not react in the chat"
wait "$WATCH" || fail "Cem's watch failed: $(cat "$WORK/watch.err")"
W="$(cat "$WORK/watch.json")"
grep -qF "\"emoji\":\"✅\",\"id\":\"$IDV1\",\"on\":true,\"t\":\"msg_reaction\",\"user_id\":\"$UB\"" <<<"$W" || fail "Cem's watch missed the reaction he may see (was it listening?): $W"
[ "$(grep -o '"t":"msg_reaction"' <<<"$W" | wc -l | tr -d ' ')" = "1" ] || fail "Cem got more than the one reaction he may see: $W"
grep -qF "$STAB" <<<"$W" && fail "an event names the private channel to a member without access: $W"
grep -qF "$PID1" <<<"$W" && fail "an event names a message of the private channel: $W"
grep -qE '"t":"(mentioned|mentions_changed|msg_posted|msg_changed|viewers_changed)"' <<<"$W" && fail "Cem was told of something in the private channel: $W"
ok "while connected, the member without access gets no event of a reaction or a mention there"
[ "$(unread Anna "$STAB")" = "0/1" ] || fail "everyone in the private channel did not reach who sees it: $(unread Anna "$STAB")"
M="$(sg Cem mentions)"
grep -qF "$STAB" <<<"$M" && fail "Cem has a counter for the private channel: $M"
[ "$(unread Cem "$RUF")" = "0/1" ] || fail "the mention in the private channel moved another counter of Cem: $M"
grep -qF "$PID1" <<<"$(sg Cem history --channel Log)$(sg Cem history --channel Bruecke)" && fail "a history of Cem names the private message"
ok "a mention by name and of everyone in the private channel leaves his counters alone"
for CH in "$STAB" "$NOPE"; do
  ANS=""
  refused not-found Cem react --channel "id:$CH" --id "$PID1" --emoji '🔥'; ANS="$ANS|$OUT"
  refused not-found Cem unreact --channel "id:$CH" --id "$PID1" --emoji '🔥'; ANS="$ANS|$OUT"
  refused not-found Cem react-remove --channel "id:$CH" --id "$PID1" --emoji '🔥'; ANS="$ANS|$OUT"
  refused not-found Cem mentions-read --channel "id:$CH" --upto 99; ANS="$ANS|$OUT"
  refused not-found Cem viewers --channel "id:$CH"; ANS="$ANS|$OUT"
  [ "$CH" = "$STAB" ] && HIDDEN="$ANS"
done
[ "$HIDDEN" = "$ANS" ] || fail "the private channel answers differently from one that does not exist: $HIDDEN / $ANS"
[ "$(reactions_of Bert Stab "$PID1")" = '[{"emoji":"🔥","users":["'"$UB"'"]}]' ] || fail "a refused command changed the reactions in the private channel"
ok "reacting, removing, reading mentions and asking for viewers answer word for word as for an unknown channel"

echo "== who sees a restricted channel =="
BOTH="$(printf '%s\n' "\"$UA\"" "\"$UB\"" | sort | tr '\n' ' ')"
for m in Anna Bert; do
  VW="$(sg "$m" viewers --channel Stab)" || fail "$m could not ask who sees the channel: $VW"
  grep -qF "\"channel_id\":\"$STAB\"" <<<"$VW" || fail "the answer names another channel: $VW"
  [ "$(users_of "$VW")" = "$BOTH" ] || fail "$m is told other viewers than Anna and Bert: $VW"
done
ok "who sees the private channel is told exactly who else does"
ALL="$(printf '%s\n' "\"$UA\"" "\"$UB\"" "\"$UC\"" | sort | tr '\n' ' ')"
VW="$(sg Cem viewers --channel Log)" || fail "Cem could not ask who sees an open channel"
[ "$(users_of "$VW")" = "$ALL" ] || fail "an open channel is not seen by all three: $VW"
sg Anna set-access --channel Stab --to only --only-users Bert,Cem >/dev/null || fail "Anna could not change the access"
VW="$(sg Cem viewers --channel Stab)" || fail "Cem cannot ask after being given access: $VW"
[ "$(users_of "$VW")" = "$ALL" ] || fail "the viewers do not include the member that was added: $VW"
# What was said while he did not see the channel never counts for him.
grep -qF "$STAB" <<<"$(sg Cem mentions)" && fail "given access, Cem has a counter for a mention from before"
[ "$(reactions_of Cem Stab "$PID1")" = '[{"emoji":"🔥","users":["'"$UB"'"]}]' ] || fail "given access, Cem does not see the reaction"
sg Anna set-access --channel Stab --to only --only-users Bert >/dev/null || fail "Anna could not take the access back"
refused not-found Cem viewers --channel "id:$STAB"
[ "$(users_of "$(sg Bert viewers --channel Stab)")" = "$BOTH" ] || fail "the viewers still include the member that was taken off"
ok "the answer follows the access; a mention from before the access never counts"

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
grep -qF "$STAB" <<<"$(sg Cem snapshot)" && fail "the private channel is in Cem's snapshot after the restart"
if OUT="$(sg Cem history --channel "id:$STAB" 2>&1)"; then fail "Cem reads the private channel after the restart: $OUT"; fi
grep -qF 'streng vertraulich' <<<"$(sg Bert history --channel Stab)" || fail "Bert lost the private channel across the restart"
ok "the private channel is as private after a restart"
[ "$(reactions_of Cem Log "$IDR")" = "$KEPT" ] || fail "the reactions did not survive the restart: $(reactions_of Cem Log "$IDR")"
[ "$(reactions_of Anna Bruecke "$IDV2")" = '[]' ] || fail "the reactions of a deleted message came back"
[ "$(reactions_of Bert Stab "$PID1")" = '[{"emoji":"🔥","users":["'"$UB"'"]}]' ] || fail "the reaction in the private channel did not survive"
ok "reactions survive a server restart, in order"
[ "$(unread Anna "$RUF")" = "1/$AB" ] && [ "$(unread Bert "$RUF")" = "0/$BB" ] && [ "$(unread Cem "$RUF")" = "0/1" ] || fail "the counters changed across the restart: Anna $(unread Anna "$RUF"), Bert $(unread Bert "$RUF"), Cem $(unread Cem "$RUF")"
[ "$(unread Anna "$STAB")" = "0/1" ] || fail "the counter of the private channel changed across the restart"
grep -qF "$STAB" <<<"$(sg Cem mentions)" && fail "Cem has a counter for the private channel after the restart"
ok "the counters of unread mentions survive a server restart"
LEFT="$(sg Anna mentions-read --channel Rundruf --upto 1)" || fail "Anna could not report the channel read"
[ "$(field "$LEFT" direct)/$(field "$LEFT" broad)" = "0/$AB" ] || fail "reading the first message did not clear the mention by name: $LEFT"
LEFT="$(sg Anna mentions-read --channel Rundruf --upto 99)"
[ "$(field "$LEFT" direct)/$(field "$LEFT" broad)" = "0/0" ] && [ "$(unread Anna "$RUF")" = "none" ] || fail "the channel read to its end still has a counter: $LEFT"
[ "$(unread Bert "$RUF")" = "0/$BB" ] || fail "Anna reading moved Bert's counter"
ok "read to its end, a channel has no counter left; other members keep theirs"
refused not-found Cem viewers --channel "id:$STAB"
refused not-found Cem react --channel "id:$STAB" --id "$PID1" --emoji '🔥'
refused not-found Cem mentions-read --channel "id:$STAB" --upto 99
ok "the private channel's reactions, mentions and viewers are as closed after a restart"

echo "PASS: text channels, the voice-channel chat, reactions, mentions and viewers ($CHECKS checks)"
