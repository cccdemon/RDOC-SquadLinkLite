#!/usr/bin/env bash
# Whisper lists and the command circle end to end, without a second machine:
# a Singularity server and several headless members (sg-smoke voice), each in
# its own container with its own network stack, talking over real UDP and,
# in a second pass, over the WebSocket fallback.
#
#   bash e2e/whisper.sh                         # needs the subraum-test image
#   IMG=subraum-rust-local bash e2e/whisper.sh  # any image with cargo that can build the workspace
#
# Every member goes through the client's Manager and voice core exactly as
# the app does; only the audio device is missing (60 bytes stand in for an
# Opus frame). What is checked per scenario: who heard the sender, who did
# not, how the listener was told (direct / announce / command), and who the
# sender's own voice core released keys to.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMG="${IMG:-subraum-test}"
DOCKER="${DOCKER:-docker}"
TARGET_VOL="${TARGET_VOL:-subraum-target}"
CARGO_VOL="${CARGO_VOL:-subraum-cargo}"
P="sgw$$"
NET="$P-net"
BIN="$P-bin"
WORK="$(mktemp -d)"
SECS="${SECS:-12}"
export MSYS_NO_PATHCONV=1

fail() { echo "FAIL: $*" >&2; exit 1; }
cleanup() {
  "$DOCKER" ps -aq --filter "name=$P-" | xargs -r "$DOCKER" rm -f >/dev/null 2>&1 || true
  "$DOCKER" network rm "$NET" >/dev/null 2>&1 || true
  "$DOCKER" volume rm "$BIN" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "== build (release) =="
"$DOCKER" run --rm -v "$ROOT:/work" -v "$TARGET_VOL:/target" -v "$CARGO_VOL:/usr/local/cargo/registry" -e CARGO_TARGET_DIR=/target -w /work "$IMG" \
  cargo build -q --release --locked -p subraum-singularity -p singularity-client --bin subraum-singularity --bin sg-smoke
"$DOCKER" volume create "$BIN" >/dev/null
"$DOCKER" run --rm -v "$TARGET_VOL:/target:ro" -v "$BIN:/out" "$IMG" sh -c 'cp /target/release/subraum-singularity /target/release/sg-smoke /out/'
"$DOCKER" network create "$NET" >/dev/null

# start_server <name> [extra docker args]: a fresh server; sets FP.
start_server() {
  local name="$1"; shift
  "$DOCKER" run -d --name "$P-$name" --network "$NET" --network-alias "$name" \
    -e DATA_KEY="whisper-test-$P-0123456789" -e DATA_DIR=/data -e TLS_SAN="$name" --tmpfs /data "$@" \
    -v "$BIN:/opt/sg:ro" "$IMG" /opt/sg/subraum-singularity >/dev/null
  local i
  for i in $(seq 1 40); do
    FP="$("$DOCKER" logs "$P-$name" 2>&1 | grep -oE 'TLS fingerprint \(SHA-256\): [0-9a-f]+' | sed 's/.*: //' | tail -1 || true)"
    [ -n "$FP" ] && return 0
    sleep 0.25
  done
  fail "server $name did not start: $("$DOCKER" logs "$P-$name" 2>&1 | tail -3)"
}

# sg <srv> <member> <sg-smoke args…>: one client run in its own container.
sg() {
  local srv="$1" who="$2"; shift 2
  mkdir -p "$WORK/$srv/$who"
  "$DOCKER" run --rm --network "$NET" -e SG_PASS=whisper-test-pass -v "$WORK/$srv/$who:/vault" -v "$BIN:/opt/sg:ro" "$IMG" \
    /opt/sg/sg-smoke --dir /vault "$@"
}

# populate <srv>: an owner (Anna), four members, two categories, five channels.
populate() {
  local srv="$1"
  local invite owner
  invite="$("$DOCKER" exec "$P-$srv" /opt/sg/subraum-singularity invite --max-uses 10 | tr -d '[:space:]')"
  owner="$("$DOCKER" exec "$P-$srv" /opt/sg/subraum-singularity owner-code | tr -d '[:space:]')"
  [ -n "$invite" ] && [ -n "$owner" ] || fail "no invite or owner code from $srv"
  if "$DOCKER" logs "$P-$srv" 2>&1 | grep -qF -e 'OWNER CODE' -e "$owner"; then fail "the server log contains the owner code"; fi
  local m
  for m in Anna Bert Cem Dora Emil; do
    sg "$srv" "$m" join --url "wss://$srv:8443/ws" --fp "$FP" --invite "$invite" --name "$m" >/dev/null
  done
  sg "$srv" Anna claim --code "$owner" >/dev/null
  sg "$srv" Anna create-category --name Einsatz >/dev/null
  sg "$srv" Anna create-category --name Reserve >/dev/null
  sg "$srv" Anna create-channel --category Einsatz --kind voice --name Bruecke >/dev/null
  sg "$srv" Anna create-channel --category Einsatz --kind voice --name Hangar >/dev/null
  sg "$srv" Anna create-channel --category Einsatz --kind voice --name Deck >/dev/null
  sg "$srv" Anna create-channel --category Reserve --kind voice --name Lager >/dev/null
  sg "$srv" Anna create-channel --category Reserve --kind voice --name Werft >/dev/null
}

# scene <srv> <label> <member>=<args> …: runs the members' `voice` commands
# side by side (listeners first), each for $SECS seconds, and leaves one
# JSON file per member in $OUT.
scene() {
  local srv="$1" label="$2"; shift 2
  OUT="$WORK/out/$srv-$label"; mkdir -p "$OUT"
  local pids=() spec who args
  for spec in "$@"; do
    who="${spec%%=*}"; args="${spec#*=}"
    # shellcheck disable=SC2086
    ( sg "$srv" "$who" voice --secs "$SECS" $args >"$OUT/$who.json" 2>"$OUT/$who.err" ) &
    pids+=($!)
    sleep 0.4
  done
  local pid rc=0
  for pid in "${pids[@]}"; do wait "$pid" || rc=1; done
  if [ "$rc" != 0 ]; then
    for spec in "$@"; do who="${spec%%=*}"; [ -s "$OUT/$who.err" ] && echo "$who: $(cat "$OUT/$who.err")" >&2; done
    fail "$label: a member's run failed"
  fi
}

# check <label> <python expression over r[name]>: one assertion on a scene.
check() {
  local label="$1" expr="$2"
  python3 - "$OUT" "$label" "$expr" <<'PY' || fail "$label"
import json, os, sys
out, label, expr = sys.argv[1:4]
r = {f[:-5]: json.load(open(os.path.join(out, f))) for f in os.listdir(out) if f.endswith(".json")}
heard = lambda who, frm: r[who]["heard"].get(frm, 0)
kinds = lambda who, frm: [w["kind"] for w in r[who]["whispers"] if w["from"] == frm]
released = lambda who, slot: sorted(r[who]["targets"].get(str(slot), {}).get("released", []))
# who heard nothing at all, from anyone, and was told of no whisper
deaf = lambda who: r[who]["heard"] == {} and r[who]["whispers"] == []
# everyone in `group` heard every other one of it, at least n frames
mutual = lambda group, n: all(heard(a, b) >= n for a in group for b in group if a != b)
ok = eval(expr)
print(("  ok   " if ok else "  FAIL ") + label)
if not ok:
    for name, v in sorted(r.items()):
        print("       ", name, json.dumps(v, ensure_ascii=False))
sys.exit(0 if ok else 1)
PY
}

# The scenarios, for a server on which UDP works (`udp`) or does not.
scenarios() {
  local srv="$1" udp="$2"
  local n=$(( (SECS - 6) * 50 * 8 / 10 ))   # 80 % of the frames sent in the window

  echo "-- $srv: direct whisper across channels"
  scene "$srv" direct "Bert=--channel Hangar" "Cem=--channel Hangar" "Dora=--channel Bruecke" "Anna=--channel Bruecke --send direct:Bert"
  check "the listed person hears it"                 "heard('Bert','Anna') >= $n"
  check "and is told it is a direct whisper"         "kinds('Bert','Anna') == ['direct']"
  check "its channel neighbour hears nothing"        "heard('Cem','Anna') == 0 and r['Cem']['whispers'] == []"
  check "the sender's own channel hears nothing"     "heard('Dora','Anna') == 0"
  check "the sender released keys to exactly Bert"   "released('Anna',1) == ['Bert'] and r['Anna']['targets']['1']['held'] == []"
  check "transport as expected"                      "all(v['udp'] is $udp for v in r.values())"
  check "nobody had to ask for a key"                "all(v['key_missing'] == [] for v in r.values())"

  echo "-- $srv: announcement into two channels (the owner may)"
  scene "$srv" announce "Bert=--channel Hangar" "Cem=--channel Deck" "Dora=--channel Lager" "Anna=--channel Bruecke --send announce:Hangar,Deck"
  check "both listed channels hear it"               "heard('Bert','Anna') >= $n and heard('Cem','Anna') >= $n"
  check "as an announcement"                         "kinds('Bert','Anna') == ['announce'] and kinds('Cem','Anna') == ['announce']"
  check "a channel that is not listed does not"      "heard('Dora','Anna') == 0"
  check "the sender's target is the two occupants"   "released('Anna',1) == ['Bert','Cem']"

  echo "-- $srv: a member without the right reaches persons, not channels"
  scene "$srv" noright "Anna=--channel Bruecke" "Dora=--channel Bruecke" "Bert=--channel Hangar --send announce:Bruecke"
  check "a channel list of a plain member reaches nobody"   "heard('Anna','Bert') == 0 and heard('Dora','Bert') == 0 and released('Bert',1) == []"
  scene "$srv" member-direct "Anna=--channel Bruecke" "Dora=--channel Bruecke" "Bert=--channel Hangar --send direct:Dora"
  check "a person list of a plain member works"      "heard('Dora','Bert') >= $n and heard('Anna','Bert') == 0"

  echo "-- $srv: five people, three whisper among themselves, two must hear nothing"
  scene "$srv" trio "Dora=--channel Bruecke" "Emil=--channel Hangar" \
    "Anna=--channel Bruecke --send direct:Bert,Cem" "Bert=--channel Hangar --send direct:Anna,Cem" "Cem=--channel Deck --send direct:Anna,Bert"
  check "the three hear each other"                  "mutual(['Anna','Bert','Cem'], $n)"
  check "each as a direct whisper"                   "all(kinds(a,b) == ['direct'] for a in ['Anna','Bert','Cem'] for b in ['Anna','Bert','Cem'] if a != b)"
  check "the two others hear nothing"                "deaf('Dora') and deaf('Emil')"

  echo "-- $srv: five people, two whisper, three must hear nothing"
  scene "$srv" duo "Cem=--channel Bruecke" "Dora=--channel Hangar" "Emil=--channel Deck" \
    "Anna=--channel Bruecke --send direct:Bert" "Bert=--channel Hangar --send direct:Anna"
  check "the two hear each other"                    "mutual(['Anna','Bert'], $n)"
  check "the three others hear nothing"              "deaf('Cem') and deaf('Dora') and deaf('Emil')"

  echo "-- $srv: five people in five channels, everyone whispers to everyone"
  scene "$srv" all "Anna=--channel Bruecke --send direct:Bert,Cem,Dora,Emil" "Bert=--channel Hangar --send direct:Anna,Cem,Dora,Emil" \
    "Cem=--channel Deck --send direct:Anna,Bert,Dora,Emil" "Dora=--channel Lager --send direct:Anna,Bert,Cem,Emil" \
    "Emil=--channel Werft --send direct:Anna,Bert,Cem,Dora"
  check "everyone hears all four others"             "mutual(['Anna','Bert','Cem','Dora','Emil'], $n)"
  check "everyone released keys to all four others"  "all(len(released(w,1)) == 4 for w in r)"

  echo "-- $srv: two talk in their channel, three spread over other channels whisper"
  scene "$srv" mixed "Anna=--channel Bruecke --send channel" "Bert=--channel Bruecke --send channel" \
    "Cem=--channel Hangar --send direct:Dora,Emil" "Dora=--channel Deck --send direct:Cem,Emil" "Emil=--channel Lager --send direct:Cem,Dora"
  check "the two in the channel hear each other"     "mutual(['Anna','Bert'], $n) and r['Anna']['whispers'] == [] and r['Bert']['whispers'] == []"
  check "the three spread out hear each other"       "mutual(['Cem','Dora','Emil'], $n)"
  check "the channel hears none of the whispers"     "all(heard(a,b) == 0 for a in ['Anna','Bert'] for b in ['Cem','Dora','Emil'])"
  check "the whisperers hear nothing of the channel" "all(heard(a,b) == 0 for a in ['Cem','Dora','Emil'] for b in ['Anna','Bert'])"

  echo "-- $srv: the channel itself still works next to it"
  scene "$srv" channel "Dora=--channel Bruecke" "Bert=--channel Hangar" "Anna=--channel Bruecke --send channel"
  check "the own channel hears PTT"                  "heard('Dora','Anna') >= $n and r['Dora']['whispers'] == []"
  check "another channel does not"                   "heard('Bert','Anna') == 0"

  echo "-- $srv: blocking a member's direct whisper"
  scene "$srv" block "Bert=--channel Hangar --block Anna" "Anna=--channel Bruecke --send direct:Bert"
  check "the blocked sender is not heard"            "heard('Bert','Anna') == 0 and r['Bert']['whispers'] == []"
  check "and reaches nobody"                         "released('Anna',1) == []"
  scene "$srv" block-announce "Bert=--channel Hangar" "Anna=--channel Bruecke --send announce:Hangar"
  check "an announcement still gets through"         "heard('Bert','Anna') >= $n and kinds('Bert','Anna') == ['announce']"
  scene "$srv" unblock "Bert=--channel Hangar --unblock Anna" "Anna=--channel Bruecke --send direct:Bert"
  check "allowed again, it is heard again"           "heard('Bert','Anna') >= $n"

  echo "-- $srv: command circle"
  scene "$srv" circle "Bert=--channel Hangar" "Cem=--channel Hangar" "Dora=--channel Lager" \
    "Anna=--channel Bruecke --commander true --appoint Bert,Dora --send circle"
  check "the commander of the same category hears it"  "heard('Bert','Anna') >= $n and kinds('Bert','Anna') == ['command']"
  check "a plain occupant of that channel does not"    "heard('Cem','Anna') == 0"
  check "a commander of another category does not"     "heard('Dora','Anna') == 0"
  check "the three are shown as commanders"            "r['Anna']['commander'] and r['Bert']['commander'] and r['Dora']['commander'] and not r['Cem']['commander']"
  check "the sender's circle is Bert alone"            "released('Anna',9) == ['Bert']"
  scene "$srv" circle-none "Bert=--channel Hangar" "Anna=--channel Bruecke --send circle"
  check "without the status the circle is silent"      "heard('Bert','Anna') == 0 and not r['Anna']['commander']"

  echo "-- $srv: an end-to-end channel, and a whisper out of it"
  sg "$srv" Anna set-e2e --channel Deck --on true >/dev/null
  scene "$srv" e2e-channel "Bert=--channel Deck" "Cem=--channel Hangar" "Anna=--channel Deck --send channel"
  check "the encrypted channel hears PTT"              "heard('Bert','Anna') >= $n and r['Bert']['whispers'] == []"
  check "another channel does not"                     "heard('Cem','Anna') == 0"
  scene "$srv" e2e-whisper "Bert=--channel Deck" "Cem=--channel Hangar" "Anna=--channel Deck --send direct:Cem"
  check "a whisper leaves the encrypted channel"       "heard('Cem','Anna') >= $n and kinds('Cem','Anna') == ['direct']"
  check "and the encrypted channel does not hear it"   "heard('Bert','Anna') == 0"
  sg "$srv" Anna set-e2e --channel Deck --on false >/dev/null
}

echo "== server with UDP =="
start_server sg-udp
populate sg-udp
scenarios sg-udp True

echo "== server whose voice port is unreachable (WebSocket fallback) =="
# Clients are told a port nothing listens on, so every probe is lost.
start_server sg-ws -e VOICE_PUBLIC_PORT=9
populate sg-ws
scenarios sg-ws False

echo "PASS: whisper lists, blocks and the command circle, over UDP and over the fallback"
