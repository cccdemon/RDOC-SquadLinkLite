#!/usr/bin/env bash
# End-to-end test of the Singularity server and client core in Docker: join with
# a pinned self-signed certificate, claim ownership, build structure, restart the
# server, and check that the state survived. Then voice ("Funk"): simulated
# participants in standard and end-to-end mode, over UDP and over the WebSocket
# fallback; then whisper runs (announcement, direct whisper, command circle)
# with outsiders that must hear nothing. Also checks that a server started on the same data volume with the
# wrong DATA_KEY refuses to run.
#
#   bash e2e/singularity.sh      # from anywhere; needs Docker (Linux engine)
#   TARGET_VOL=my-volume bash e2e/singularity.sh   # another cargo target volume
#   CARGO_VOL=my-crates bash e2e/singularity.sh    # keep downloaded crates in a volume
#
# The clients are `sg-smoke` (apps/singularity-client/src/bin/sg-smoke.rs) and
# the load generator `sg-load` (src/bin/sg-load/, built in release mode). They
# are built with the subraum-test image into the shared cargo target volume rather
# than in e2e/Dockerfile, so the mesh e2e build stays untouched and the
# incremental cache is reused. Everything this script creates carries the
# per-run prefix $RUN and is removed on exit, success or failure.
set -euo pipefail
export MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*'

DOCKER="${DOCKER:-docker}"
if ! command -v "$DOCKER" >/dev/null; then
  # Docker Desktop on Windows: the CLI lives here but may be missing from PATH.
  export PATH="$PATH:/c/Program Files/Docker/Docker/resources/bin"
  DOCKER="docker.exe"
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

RUN="sg-e2e-$$"
NET="$RUN-net"
DATA="$RUN-data"      # server data volume
VAULT="$RUN-vault"    # client vault volume
SRV="$RUN-server"
SRV2="$RUN-server-wrongkey"
SERVER_IMG="subraum-singularity:e2e"
TEST_IMG="${IMG:-subraum-test}"
TARGET_VOL="${TARGET_VOL:-subraum-target}"
# Optional: a volume that keeps the downloaded crates between runs.
CARGO_MOUNT=()
if [ -n "${CARGO_VOL:-}" ]; then CARGO_MOUNT=(-v "$CARGO_VOL:/usr/local/cargo/registry"); fi
KEY_A="e2e-data-key-0123456789"
KEY_B="e2e-other-key-9876543210"
PASS="e2e-vault-passphrase"
URL="wss://sg-server:8443/ws"

cleanup() {
  "$DOCKER" rm -f "$SRV" "$SRV2" >/dev/null 2>&1 || true
  "$DOCKER" network rm "$NET" >/dev/null 2>&1 || true
  "$DOCKER" volume rm "$DATA" "$VAULT" >/dev/null 2>&1 || true
}
on_error() {
  echo "singularity e2e: FAILED" >&2
  echo "-- server log (last 30 lines) --" >&2
  "$DOCKER" logs --tail 30 "$SRV" >&2 2>&1 || true
}
trap cleanup EXIT
trap on_error ERR
cleanup

fail() { echo "FAIL: $*" >&2; on_error; trap - ERR; exit 1; }

# Wait until $1's log matches the extended regex $2, up to $3 seconds; prints the match.
wait_log() {
  local m
  for _ in $(seq 1 "$3"); do
    m=$("$DOCKER" logs "$1" 2>&1 | grep -oE "$2" | head -n1 || true)
    if [ -n "$m" ]; then printf '%s\n' "$m"; return 0; fi
    sleep 1
  done
  fail "$1 never logged /$2/ within $3 s"
}

# sg-smoke inside a throwaway container on the e2e network, with the vault volume.
sg() { sgdir /vault "$@"; }
sgdir() { local d=$1; shift; "$DOCKER" run --rm --network "$NET" -e SG_PASS="$PASS" \
  -v "$TARGET_VOL:/target:ro" -v "$VAULT:/vault" "$TEST_IMG" /target/debug/sg-smoke --dir "$d" "$@"; }
sg2() { sgdir /vault/second "$@"; }   # a second identity in its own vault dir
# sg-load (release) on the e2e network against the voice channel Brücke. The
# server's UDP voice port (8443/udp, same as TCP) is reachable container to
# container, so nothing is published.
sgload() { "$DOCKER" run --rm --network "$NET" -v "$TARGET_VOL:/target:ro" "$TEST_IMG" \
  /target/release/sg-load --url "$URL" --fp "$FP" --channel Brücke "$@"; }

echo "== build =="
"$DOCKER" build -q -t "$SERVER_IMG" -f server/singularity/Dockerfile . >/dev/null
if ! "$DOCKER" image inspect "$TEST_IMG" >/dev/null 2>&1; then
  "$DOCKER" build -q -t "$TEST_IMG" -f e2e/Dockerfile.test e2e >/dev/null
fi
"$DOCKER" run --rm -v "$ROOT:/work" -v "$TARGET_VOL:/target" ${CARGO_MOUNT[@]+"${CARGO_MOUNT[@]}"} -w /work "$TEST_IMG" \
  cargo build -q -p singularity-client --bin sg-smoke
# The load generator only measures anything meaningful in a release build.
"$DOCKER" run --rm -v "$ROOT:/work" -v "$TARGET_VOL:/target" ${CARGO_MOUNT[@]+"${CARGO_MOUNT[@]}"} -w /work "$TEST_IMG" \
  cargo build -q --release -p singularity-client --bin sg-load

echo "== server =="
"$DOCKER" network create "$NET" >/dev/null
"$DOCKER" volume create "$DATA" >/dev/null
"$DOCKER" volume create "$VAULT" >/dev/null
"$DOCKER" run -d --name "$SRV" --network "$NET" --network-alias sg-server \
  -v "$DATA:/data" -e DATA_KEY="$KEY_A" -e TLS_SAN=sg-server "$SERVER_IMG" >/dev/null
FP=$(wait_log "$SRV" 'TLS fingerprint \(SHA-256\): [0-9a-fA-F]+' 20 | sed 's/^.*: //')
[ -n "$FP" ] || fail "no fingerprint in the server log"
# The owner code comes from the subcommand only; the service log never has one.
OWNER_CODE=$("$DOCKER" exec "$SRV" subraum-singularity owner-code | tr -d '[:space:]')
[ -n "$OWNER_CODE" ] || fail "no owner code"
if "$DOCKER" logs "$SRV" 2>&1 | grep -qF -e 'OWNER CODE' -e "$OWNER_CODE"; then
  fail "the server log contains an owner code"
fi
INVITE=$("$DOCKER" exec "$SRV" subraum-singularity invite | tr -d '[:space:]')
[ -n "$INVITE" ] || fail "no invite code"

echo "== client: a self-signed server without a pin is refused =="
if out=$("$DOCKER" run --rm --network "$NET" -e SG_PASS="$PASS" -v "$TARGET_VOL:/target:ro" "$TEST_IMG" \
  /target/debug/sg-smoke --dir /tmp/nopin join --url "$URL" --invite "$INVITE" --name Nobody 2>&1); then
  fail "join without --fp unexpectedly succeeded"
fi
grep -q "untrusted certificate" <<<"$out" || fail "expected an untrusted-certificate error, got: $out"

echo "== client: join, claim, create structure =="
sg join --url "$URL" --fp "$FP" --invite "$INVITE" --name Kommandant >/dev/null
sg claim --code "$OWNER_CODE" >/dev/null
sg create-category --name Einsatz >/dev/null
sg create-channel --category Einsatz --kind voice --name Brücke >/dev/null

echo "== restart the server =="
"$DOCKER" restart "$SRV" >/dev/null
# the first start's line is still in the log: wait for the second one
for _ in $(seq 1 20); do
  [ "$("$DOCKER" logs "$SRV" 2>&1 | grep -c 'listening on')" -ge 2 ] && break
  sleep 1
done
[ "$("$DOCKER" logs "$SRV" 2>&1 | grep -c 'listening on')" -ge 2 ] || fail "server did not come back after the restart"

echo "== state survived the restart =="
SNAP=$(sg snapshot)
grep -qF '"name":"Einsatz"' <<<"$SNAP" || fail "category Einsatz missing"
grep -qF '"kind":"voice","name":"Brücke"' <<<"$SNAP" || fail "voice channel Brücke missing"
grep -qE '"roles":\[[^]]*"owner"' <<<"$SNAP" || fail "no member holds the owner role"
STATUS=$(sg status)
echo "$STATUS"
grep -qF '"members":1,' <<<"$STATUS" || fail "expected exactly one member"
grep -qF '"has_owner":true' <<<"$STATUS" || fail "status reports no owner"
grep -qF '"saved":true' <<<"$STATUS" || fail "identity not saved in the vault"

echo "== a second member joins and leaves; the sole owner cannot leave =="
INVITE2=$("$DOCKER" exec "$SRV" subraum-singularity invite | tr -d '[:space:]')
[ -n "$INVITE2" ] || fail "no second invite code"
sg2 join --url "$URL" --fp "$FP" --invite "$INVITE2" --name Gast >/dev/null
STATUS=$(sg status)
grep -qF '"members":2,' <<<"$STATUS" || fail "expected two members after the second join: $STATUS"
LEFT=$(sg2 leave)
grep -qF '"left":"' <<<"$LEFT" || fail "leave printed no confirmation: $LEFT"
STATUS=$(sg status)
grep -qF '"members":1,' <<<"$STATUS" || fail "expected one member after the guest left: $STATUS"
if sg leave >/dev/null 2>&1; then fail "the sole owner was allowed to leave"; fi
STATUS=$(sg status)
grep -qF '"members":1,' <<<"$STATUS" || fail "the owner is gone after a refused leave: $STATUS"
grep -qF '"has_owner":true' <<<"$STATUS" || fail "owner role lost after a refused leave: $STATUS"

echo "== voice: 4 participants over UDP, standard mode =="
# 4 here, 2 + 2 for the self-check, 2 + 2 for the WebSocket fallback (standard
# and end-to-end mode).
VINVITE=$("$DOCKER" exec "$SRV" subraum-singularity invite --max-uses 12 | tr -d '[:space:]')
[ -n "$VINVITE" ] || fail "no voice invite code"
OUT=$(sgload --invite "$VINVITE" --count 4 --secs 6 --require-udp) || fail "sg-load (standard, UDP) failed: $OUT"
echo "$OUT"
grep -qF '"udp":4,' <<<"$OUT" || fail "expected all 4 participants on UDP: $OUT"
grep -qF '"e2e":false,' <<<"$OUT" || fail "expected a standard-mode channel: $OUT"
echo "PASS: voice over UDP, standard mode"

echo "== voice: self-check, an impossible threshold must fail =="
# The same parameters first pass at the normal threshold, so the failure below
# can only come from the threshold, not from a broken run.
SELF=(--invite "$VINVITE" --count 2 --secs 2 --settle-secs 1)
OUT=$(sgload "${SELF[@]}") || fail "the self-check run fails even at the normal threshold: $OUT"
grep -qF '"joined":2,' <<<"$OUT" || fail "the self-check run did not join: $OUT"
if grep -qE '"delivery_min":0(\.0)?,' <<<"$OUT"; then fail "the self-check run delivered nothing: $OUT"; fi
if OUT=$(sgload "${SELF[@]}" --min-delivery 101); then
  fail "sg-load passed with --min-delivery 101: the voice checks cannot fail ($OUT)"
else
  CODE=$?
fi
[ "$CODE" = "1" ] || fail "sg-load with --min-delivery 101 exited $CODE, expected 1: $OUT"
grep -qF '"joined":2,' <<<"$OUT" || fail "the self-check run did not join: $OUT"
echo "PASS: an impossible delivery threshold is reported as a failure"

echo "== voice: WebSocket fallback without UDP, standard mode =="
OUT=$(sgload --invite "$VINVITE" --count 2 --secs 6 --no-udp) || fail "sg-load (standard, no UDP) failed: $OUT"
echo "$OUT"
grep -qF '"udp":0,' <<<"$OUT" || fail "expected no participant on UDP: $OUT"
grep -qF '"e2e":false,' <<<"$OUT" || fail "expected a standard-mode channel: $OUT"
echo "PASS: voice over the WebSocket fallback, standard mode"

echo "== voice: end-to-end mode =="
E2E=$(sg set-e2e --channel Brücke --on true)
grep -qE '"name":"Brücke","position":[0-9]+,"e2e":true' <<<"$E2E" || fail "set-e2e did not switch the channel: $E2E"
VINVITE2=$("$DOCKER" exec "$SRV" subraum-singularity invite --max-uses 4 | tr -d '[:space:]')
[ -n "$VINVITE2" ] || fail "no second voice invite code"
OUT=$(sgload --invite "$VINVITE2" --count 4 --secs 6 --require-udp) || fail "sg-load (end-to-end, UDP) failed: $OUT"
echo "$OUT"
grep -qF '"e2e":true,' <<<"$OUT" || fail "the sessions did not run end-to-end: $OUT"
grep -qF '"udp":4,' <<<"$OUT" || fail "expected all 4 participants on UDP: $OUT"
echo "PASS: voice over UDP, end-to-end mode"

echo "== voice: WebSocket fallback without UDP, end-to-end mode =="
OUT=$(sgload --invite "$VINVITE" --count 2 --secs 6 --no-udp) || fail "sg-load (end-to-end, no UDP) failed: $OUT"
echo "$OUT"
grep -qF '"udp":0,' <<<"$OUT" || fail "expected no participant on UDP: $OUT"
grep -qF '"e2e":true,' <<<"$OUT" || fail "the fallback sessions did not run end-to-end: $OUT"
echo "PASS: voice over the WebSocket fallback, end-to-end mode"

echo "== voice: the snapshot shows the end-to-end channel =="
SNAP=$(sg snapshot)
grep -qE '"name":"Brücke","position":[0-9]+,"e2e":true' <<<"$SNAP" || fail "snapshot does not show Brücke as end-to-end: $SNAP"
STATUS=$(sg status)
grep -qF '{"e2e":true,"name":"Brücke"}' <<<"$STATUS" || fail "status does not show Brücke as end-to-end: $STATUS"
echo "PASS: snapshot and status show the end-to-end channel"

echo "== whisper: announcement, direct whisper and command circle =="
# One sender (participant 1), measured at every recipient. Each run fails
# unless the sender's own client released its keys to exactly the expected
# recipients (target_ok) and nobody else played a frame (stray_frames): two
# outsiders sit in a channel of another category that no target names.
sg create-channel --category Einsatz --kind voice --name Hangar >/dev/null
sg create-category --name Reserve >/dev/null
sg create-channel --category Reserve --kind voice --name Lager >/dev/null
sgwhisper() { "$DOCKER" run --rm --network "$NET" -v "$TARGET_VOL:/target:ro" "$TEST_IMG" \
  /target/release/sg-load --url "$URL" --fp "$FP" --channels Brücke,Hangar \
  --outsiders 2 --outsider-channel Lager --count 4 --secs 6 "$@"; }
# A fresh invite (6 uses) and, where the sender needs rights, a fresh
# one-time owner code per run.
winvite() { "$DOCKER" exec "$SRV" subraum-singularity invite --max-uses 6 | tr -d '[:space:]'; }
wowner() { "$DOCKER" exec "$SRV" subraum-singularity owner-code | tr -d '[:space:]'; }
wcheck() { # <what> <recipients> <udp participants> <output>
  grep -qF '"target_ok":true' <<<"$4" || fail "$1: the sender's client did not release exactly the expected recipients: $4"
  grep -qF '"stray_frames":0' <<<"$4" || fail "$1: somebody outside the target played a frame: $4"
  grep -qF "\"recipients\":$2," <<<"$4" || fail "$1: expected $2 recipients: $4"
  grep -qF "\"udp\":$3," <<<"$4" || fail "$1: expected $3 participants on UDP: $4"
  echo "PASS: $1"
}
OUT=$(sgwhisper --whisper announce --invite "$(winvite)" --owner-code "$(wowner)" --require-udp) || fail "announcement (UDP) failed: $OUT"
echo "$OUT"; wcheck "announcement into two channels over UDP" 3 6 "$OUT"
OUT=$(sgwhisper --whisper announce --invite "$(winvite)" --owner-code "$(wowner)" --no-udp) || fail "announcement (no UDP) failed: $OUT"
echo "$OUT"; wcheck "announcement over the WebSocket fallback" 3 0 "$OUT"
OUT=$(sgwhisper --whisper direct --invite "$(winvite)" --require-udp) || fail "direct whisper (UDP) failed: $OUT"
echo "$OUT"; wcheck "direct whisper over UDP" 3 6 "$OUT"
OUT=$(sgwhisper --whisper direct --invite "$(winvite)" --no-udp) || fail "direct whisper (no UDP) failed: $OUT"
echo "$OUT"; wcheck "direct whisper over the WebSocket fallback" 3 0 "$OUT"
OUT=$(sgwhisper --whisper circle --invite "$(winvite)" --owner-code "$(wowner)" --require-udp) || fail "command circle failed: $OUT"
echo "$OUT"; wcheck "command circle of two commanders" 1 6 "$OUT"
# The whisper checks can fail: the same direct run with an impossible threshold.
if OUT=$(sgwhisper --whisper direct --invite "$(winvite)" --min-delivery 101); then
  fail "a whisper run passed with --min-delivery 101: its checks cannot fail ($OUT)"
else
  CODE=$?
fi
[ "$CODE" = "1" ] || fail "the whisper run with --min-delivery 101 exited $CODE, expected 1: $OUT"
grep -qF '"target_ok":true' <<<"$OUT" || fail "the failing whisper run did not even reach its recipients: $OUT"
echo "PASS: an impossible threshold fails a whisper run"

echo "== wrong DATA_KEY refuses to start =="
"$DOCKER" stop "$SRV" >/dev/null
"$DOCKER" run -d --name "$SRV2" --network "$NET" -v "$DATA:/data" \
  -e DATA_KEY="$KEY_B" -e TLS_SAN=sg-server "$SERVER_IMG" >/dev/null
CODE=$("$DOCKER" wait "$SRV2")
[ "$CODE" != "0" ] || fail "server with the wrong DATA_KEY exited 0"
"$DOCKER" logs "$SRV2" 2>&1 | grep -q "DATA_KEY" || fail "wrong-key log does not mention DATA_KEY"

echo "singularity e2e: OK"
