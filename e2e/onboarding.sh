#!/usr/bin/env bash
# The admission of new members end to end: a Singularity server, an admin
# and two headless members (sg-smoke), each client run in its own
# container, everything through the client's Manager as the app does it.
#
#   bash e2e/onboarding.sh                         # needs the subraum-test image
#   IMG=subraum-rust-local bash e2e/onboarding.sh  # any image with cargo that can build the workspace
#
# Part 1: two self-assignable roles that open one restricted category each,
# one question, the Warcrafter / Citizen example: a member's answer decides
# what it sees, a new answer swaps it. The start channel: the first text
# channel by default, a set one for who sees it, back to the default.
# Part 2: rules. A member that joins after them waits: its snapshot is
# bare, every command outside the short list answers `pending`, and after
# its consent it reads and writes. A restart keeps rules, consents and
# settings; the proof of consent is found by fingerprint after the member
# left, and only by who may read the moderation log.
# Part 3: new rules for everyone at once (`--ask-days 0`): the member that
# was admitted before waits again and is admitted on its consent alone,
# with the roles it had.
#
# Not covered here (unit tests do): required questions, the clean-up of
# members that never consented, the deletion of the proof a year after
# leaving, a deadline in days, voice at the deadline, and the UI.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMG="${IMG:-subraum-test}"
DOCKER="${DOCKER:-docker}"
TARGET_VOL="${TARGET_VOL:-subraum-target}"
CARGO_VOL="${CARGO_VOL:-subraum-cargo}"
P="sgo$$"
NET="$P-net"
BIN="$P-bin"
DATA="$P-data"
SRV="srv"
WORK="$(mktemp -d)"
# What docker is given to mount: on Git Bash a /tmp path is not converted
# (MSYS_NO_PATHCONV), so it is handed over as a Windows path.
VOLWORK="$WORK"
command -v cygpath >/dev/null 2>&1 && VOLWORK="$(cygpath -m "$WORK")"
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
    -e DATA_KEY="onboarding-test-$P-0123456789" -e DATA_DIR=/data -e TLS_SAN="$SRV" -v "$DATA:/data" \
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
  "$DOCKER" run --rm --network "$NET" -e SG_PASS=onboarding-test-pass -v "$VOLWORK/$who:/vault" -v "$BIN:/opt/sg:ro" "$IMG" \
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

# channel_id <snapshot> <name>: the id of the channel of that name.
channel_id() { printf '%s' "$1" | sed -nE 's/.*\{"id":"([^"]+)","category_id":"[^"]+","kind":"[a-z]+","name":"'"$2"'".*/\1/p'; }

# sees <member> <channel…>: the member's snapshot lists exactly these of
# the three channels, in this order.
sees() {
  local who="$1"; shift
  local s c want got=""
  s="$(sg "$who" snapshot)" || fail "$who could not read its snapshot"
  for c in lobby raid-planung hangar; do
    grep -qF '"name":"'"$c"'"' <<<"$s" && got="$got $c"
  done
  want=" $*"
  [ "$got" = "$want" ] || fail "$who sees [$got ] instead of [$want ]"
}

# Replies other than the snapshot are printed with their keys sorted.
#
# answer_id <questions json> <title>: the id of the answer with that title.
answer_id() { printf '%s' "$1" | sed -nE 's/.*"id":"([^"]+)","roles":\[[^]]*\],"title":"'"$2"'".*/\1/p'; }

# start_of <member>: the name of the member's start channel ("null" without one).
start_of() { local s; s="$(sg "$1" snapshot)" || fail "$1 could not read its snapshot"; printf '%s' "$s" | sed -nE 's/.*"start_channel":"?([^",}]*)"?}$/\1/p'; }

# bare <snapshot json>: a waiting member's snapshot: no tree, no roles, no
# member but itself.
bare() {
  grep -qF '"pending":true' <<<"$1" || fail "the member does not wait: $1"
  grep -qF '"categories":[],"channels":[],"roles":[]' <<<"$1" || fail "a waiting member sees the tree or the roles: $1"
  [ "$(grep -o '"user_id":' <<<"$1" | wc -l | tr -d ' ')" = "1" ] || fail "a waiting member sees other members: $1"
}

echo "== server, admin and a member =="
start_server
INVITE="$("$DOCKER" exec "$P-$SRV" /opt/sg/subraum-singularity invite --max-uses 5 | tr -d '[:space:]')"
OWNER="$("$DOCKER" exec "$P-$SRV" /opt/sg/subraum-singularity owner-code | tr -d '[:space:]')"
[ -n "$INVITE" ] && [ -n "$OWNER" ] || fail "no invite or owner code"
for m in Anna Bert; do
  S="$(sg "$m" join --url "wss://$SRV:8443/ws" --fp "$FP" --invite "$INVITE" --name "$m")" || fail "$m could not join"
  grep -qF '"pending":false' <<<"$S" || fail "$m waits on a server without rules: $S"
done
ok "on a server without rules and questions nobody waits"
sg Anna claim --code "$OWNER" >/dev/null
sg Anna create-category --name Allgemein >/dev/null
sg Anna create-channel --category Allgemein --kind text --name lobby >/dev/null
sg Anna create-category --name WoW >/dev/null
sg Anna create-channel --category WoW --kind text --name raid-planung >/dev/null
sg Anna create-category --name SC >/dev/null
sg Anna create-channel --category SC --kind text --name hangar >/dev/null

echo "== part 1: roles a member may give itself =="
WAR="$(field "$(sg Anna create-role --name Warcrafter)" id)"
CIT="$(field "$(sg Anna create-role --name Citizen)" id)"
[ -n "$WAR" ] && [ -n "$CIT" ] || fail "the roles were not created"
refused forbidden Bert mark-role --role Warcrafter --on
ok "a member without the right cannot mark a role"
sg Anna mark-role --role Warcrafter --on >/dev/null || fail "Anna could not mark Warcrafter"
sg Anna mark-role --role Citizen --on >/dev/null || fail "Anna could not mark Citizen"
grep -qF '"name":"Warcrafter","perms":0,"builtin":false,"rank":0,"self_assign":true' <<<"$(sg Bert snapshot)" || fail "the mark is not in a member's snapshot"
refused invalid Anna mark-role --role moderator --on
ok "two roles are marked, a role with rights or rank is not"
sg Anna set-access --category WoW --to only --only-roles Warcrafter >/dev/null || fail "Anna could not restrict WoW"
sg Anna set-access --category SC --to only --only-roles Citizen >/dev/null || fail "Anna could not restrict SC"
sees Bert lobby
ok "the two categories are closed to who holds neither role"

cat > "$WORK/Anna/questions.json" <<EOF
[{"id":null,"title":"Was spielst du?","hint":"","multi":false,"at_join":true,"required":false,"answers":[
  {"id":null,"title":"World of Warcraft","hint":"","roles":["$WAR"]},
  {"id":null,"title":"Star Citizen","hint":"","roles":["$CIT"]}]}]
EOF
cp "$WORK/Anna/questions.json" "$WORK/Bert/questions.json"
refused forbidden Bert set-questions --file /vault/questions.json
sg Anna set-questions --file /vault/questions.json >/dev/null || fail "Anna could not save the question"
refused stale Anna set-questions --file /vault/questions.json --rev 0
ok "one question is saved by the admin, not by a member; an old revision is stale"
Q="$(sg Bert questions)" || fail "Bert could not read the questions"
A_WOW="$(answer_id "$Q" "World of Warcraft")"; A_SC="$(answer_id "$Q" "Star Citizen")"
[ -n "$A_WOW" ] && [ -n "$A_SC" ] || fail "the answers are not in the questions: $Q"
grep -qF '"chosen":[]' <<<"$Q" || fail "Bert has a choice before choosing: $Q"
grep -qE '"onboarding":\{"questions_rev":1,"has_questions":true' <<<"$(sg Bert snapshot)" || fail "the snapshot does not say there are questions"

sg Bert set-answers --answer "$A_WOW" >/dev/null || fail "Bert could not choose World of Warcraft"
sees Bert lobby raid-planung
grep -qF '"chosen":["'"$A_WOW"'"]' <<<"$(sg Bert questions)" || fail "Bert's choice is not kept"
ok "World of Warcraft gives Warcrafter, and the category opens"
sg Bert set-answers --answer "$A_SC" >/dev/null || fail "Bert could not choose Star Citizen"
sees Bert lobby hangar
ok "a new answer swaps the role: Warcraft closes, Star Citizen opens"
refused invalid Bert set-answers --answer "$A_WOW,$A_SC"
sees Bert lobby hangar
ok "two answers to a single-choice question are refused, nothing changes"
sg Bert set-answers --answer "" >/dev/null || fail "Bert could not clear his choice"
sees Bert lobby
sg Bert set-answers --answer "$A_WOW" >/dev/null
sees Bert lobby raid-planung
ok "no answer takes the role again; back to World of Warcraft"

echo "== part 1: the start channel =="
[ "$(start_of Bert)" = "lobby" ] || fail "the default start channel is not the first text channel: $(start_of Bert)"
ok "by default the start channel is the first text channel in tree order"
refused forbidden Bert set-onboarding --start lobby
sg Anna set-onboarding --start raid-planung >/dev/null || fail "Anna could not set the start channel"
[ "$(start_of Bert)" = "raid-planung" ] || fail "Bert's start channel is not the one set: $(start_of Bert)"
ok "the admin sets another start channel, a member cannot"

echo "== part 2: rules =="
printf '# Regeln\n\n1. Freundlich bleiben.\n2. Keine Werbung.\n' > "$WORK/Anna/rules.md"
sg Anna publish-rules --file /vault/rules.md >/dev/null || fail "Anna could not publish the rules"
grep -qF '"pending":false' <<<"$(sg Bert snapshot)" || fail "rules for new members made an existing member wait"
ok "rules for new members leave the existing ones alone"
S="$(sg Cem join --url "wss://$SRV:8443/ws" --fp "$FP" --invite "$INVITE" --name Cem)" || fail "Cem could not join"
bare "$S"
UC="$(field "$S" me)"
LOBBY="$(channel_id "$(sg Anna snapshot)" lobby)"
[ -n "$UC" ] && [ -n "$LOBBY" ] || fail "no id for Cem or the lobby"
ok "a member that joins after the rules waits; its snapshot is bare"
refused pending Cem say --channel "id:$LOBBY" --text 'hallo?'
refused pending Cem history --channel "id:$LOBBY"
refused pending Cem search --query hallo
refused pending Cem viewers --channel "id:$LOBBY"
ok "while it waits, writing, reading, searching and asking who sees a channel answer pending"
R="$(sg Cem rules)" || fail "Cem could not read the rules"
grep -qE '"rules":\{"at":[0-9]+,"text":"# Regeln[^"]*","version":1\}' <<<"$R" && grep -qF '"mine":[]' <<<"$R" || fail "the rules are not what was published: $R"
sg Cem questions >/dev/null || fail "a waiting member cannot read the questions"
grep -qF '"user_id":"'"$UC"'"' <<<"$(sg Anna snapshot)" && grep -qE '"name":"Cem"[^}]*"pending":true' <<<"$(sg Anna snapshot)" || fail "the admin does not see Cem waiting"
ok "a waiting member reads the rules and the questions; the admin sees it waiting"
refused stale Cem accept-rules --version 7
sg Cem accept-rules >/dev/null || fail "Cem could not consent"
S="$(sg Cem snapshot)"
grep -qF '"pending":false' <<<"$S" || fail "Cem still waits after the consent: $S"
grep -qF '"name":"lobby"' <<<"$S" || fail "Cem does not see the lobby after the consent: $S"
grep -qF '"name":"Bert"' <<<"$S" || fail "Cem does not see the other members after the consent"
M="$(sg Cem say --channel lobby --text 'hallo zusammen')" || fail "Cem could not write after the consent: $M"
grep -qF 'hallo zusammen' <<<"$(sg Bert history --channel lobby)" || fail "Bert does not read Cem's message"
grep -qE '"mine":\[\{"at":[0-9]+,"version":1\}\]' <<<"$(sg Cem rules)" || fail "Cem's consent is not listed"
ok "after the consent it is admitted: it sees the tree and the members, reads and writes"
[ "$(start_of Cem)" = "lobby" ] || fail "a member that does not see the set start channel does not get the default: $(start_of Cem)"
ok "who does not see the set start channel gets the default"

echo "== restart =="
"$DOCKER" rm -f "$P-$SRV" >/dev/null
OLD_FP="$FP"
start_server
[ "$FP" = "$OLD_FP" ] || fail "the certificate changed across the restart"
grep -qF '"pending":false' <<<"$(sg Cem snapshot)" || fail "Cem waits again after the restart"
grep -qF '"pending":false' <<<"$(sg Bert snapshot)" || fail "Bert waits after the restart"
grep -qE '"rules":\{"at":[0-9]+,"text":"[^"]*","version":1\}' <<<"$(sg Bert rules)" || fail "the rules are gone after the restart"
grep -qE '"mine":\[\{"at":[0-9]+,"version":1\}\]' <<<"$(sg Cem rules)" || fail "Cem's consent is gone after the restart"
sees Bert lobby raid-planung
[ "$(start_of Bert)" = "raid-planung" ] || fail "the start channel was not kept: $(start_of Bert)"
O="$(sg Anna onboarding)" || fail "Anna could not read the settings"
grep -qE '"versions":\[\{"at":[0-9]+,"by_name":"Anna","due_at":null,"version":1\}\]' <<<"$O" || fail "the versions are not listed: $O"
[ "$(field "$O" waiting)" = "0" ] && [ "$(field "$O" members)" = "3" ] || fail "the counts are wrong: $O"
ok "rules, consents, roles, choices and the start channel survive a restart"
sg Anna set-onboarding --start "" >/dev/null || fail "Anna could not reset the start channel"
[ "$(start_of Bert)" = "lobby" ] || fail "the start channel is not the default again: $(start_of Bert)"
grep -qF '"start_channel":null' <<<"$(sg Anna onboarding)" || fail "the stored start channel was not cleared"
ok "the start channel is set back to the default"

echo "== the proof of consent after leaving =="
C="$(sg Anna consents --user "$UC")" || fail "Anna could not read Cem's proof"
CFP="$(field "$C" fingerprint)"
[ -n "$CFP" ] && grep -qE '"consents":\[\{"at":[0-9]+,"version":1\}\]' <<<"$C" || fail "Cem's proof is not there: $C"
refused forbidden Bert consents --user "$UC"
grep -qF '"consents":[]' <<<"$(sg Bert consents --user "$(field "$(sg Bert snapshot)" me)")" || fail "Bert cannot read his own (empty) proof"
ok "the proof is read by the admin and by the member itself, not by others"
sg Cem leave >/dev/null || fail "Cem could not leave"
grep -qF '"name":"Cem"' <<<"$(sg Anna snapshot)" && fail "Cem is still a member"
C="$(sg Anna consents --fp "$CFP")" || fail "Anna could not look the fingerprint up"
grep -qE '"consents":\[\{"at":[0-9]+,"version":1\}\]' <<<"$C" || fail "the proof is gone with the member: $C"
refused forbidden Bert consents --fp "$CFP"
ok "after it left, its proof is found by its fingerprint, by the admin only"

echo "== part 3: new rules for everyone, at once =="
printf '# Regeln\n\n1. Freundlich bleiben.\n2. Keine Werbung.\n3. Neu: Kein Spam.\n' > "$WORK/Anna/rules2.md"
sg Anna publish-rules --file /vault/rules2.md --ask-days 0 >/dev/null || fail "Anna could not publish the new rules"
S="$(sg Bert snapshot)"
bare "$S"
grep -qF '"pending":false' <<<"$(sg Anna snapshot)" || fail "the owner waits for its own rules"
ok "the member admitted before waits again, the owner does not"
refused pending Bert say --channel "id:$LOBBY" --text 'x'
refused pending Bert set-onboarding --start lobby
grep -qE '"rules":\{"at":[0-9]+,"text":"[^"]*Spam[^"]*","version":2\}' <<<"$(sg Bert rules)" || fail "Bert is not shown the new version"
sg Bert accept-rules >/dev/null || fail "Bert could not consent again"
S="$(sg Bert snapshot)"
grep -qF '"pending":false' <<<"$S" || fail "Bert still waits: $S"
sees Bert lobby raid-planung
grep -qF '"chosen":["'"$A_WOW"'"]' <<<"$(sg Bert questions)" || fail "Bert's choice was lost while he waited"
sg Bert say --channel raid-planung --text 'wieder da' >/dev/null || fail "Bert could not write again"
ok "on his consent alone he is back, with his role and his choice"
grep -qE '\{"at":[0-9]+,"by_name":"Anna","due_at":[0-9]+,"version":2\}' <<<"$(sg Anna onboarding)" || fail "the new version carries no deadline: $(sg Anna onboarding)"
ok "the version records its deadline"

echo "PASS: admission of new members ($CHECKS checks)"
