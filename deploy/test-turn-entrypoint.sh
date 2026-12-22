#!/bin/sh
# Offline test of turn-entrypoint.sh: no Docker, no coturn.
#   sh deploy/test-turn-entrypoint.sh
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
good="0123456789abcdef0123456789abcdef"
fail() { echo "FAIL: $1" >&2; exit 1; }

render() { # render <secret> [external-ip] -> exit status; output in $tmp/out
  rm -f "$tmp/out"
  TURN_RENDER_ONLY=1 TURN_CONF_TEMPLATE="${TEMPLATE:-$here/turnserver.conf}" TURN_CONF_OUT="$tmp/out" \
    TURN_SECRET="$1" TURN_EXTERNAL_IP="${2:-}" sh "$here/turn-entrypoint.sh" 2>"$tmp/err"
}

render "$good" || fail "a good secret is refused: $(cat "$tmp/err")"
[ "$(grep -c '^static-auth-secret=' "$tmp/out")" = 1 ] || fail "not exactly one secret line"
grep -qx "static-auth-secret=$good" "$tmp/out" || fail "the secret is not in the rendered config"
grep -q '^use-auth-secret' "$tmp/out" || fail "the template is not in the rendered config"
grep -q '^external-ip' "$tmp/out" && fail "external-ip without TURN_EXTERNAL_IP"
case "$(ls -l "$tmp/out")" in -rw-------*) ;; *) fail "the rendered config is readable by others" ;; esac

render "$good" 203.0.113.7 || fail "an external ip is refused"
grep -qx 'external-ip=203.0.113.7' "$tmp/out" || fail "external-ip missing"
render "$good" 'x; rm -rf /' && fail "a bogus external ip is accepted"

for bad in "" "change-me-turn-shared-secret-min-32-chars" "REPLACE_WITH_TURN_SECRET_0123456789abcdef" "tooshort" "$(printf 'has space 0123456789abcdef0123456789')"; do
  if render "$bad"; then fail "accepted: '$bad'"; fi
  [ -e "$tmp/out" ] && fail "a config was written for: '$bad'"
done

# A template that carries a secret itself is refused.
printf 'realm=x\nstatic-auth-secret=leftover\n' > "$tmp/tmpl"
if TEMPLATE="$tmp/tmpl" render "$good"; then fail "a template with a secret is accepted"; fi

# The tracked template holds no secret and no placeholder for one.
grep -qE '^[[:space:]]*static-auth-secret' "$here/turnserver.conf" && fail "turnserver.conf carries a secret line"
echo "turn-entrypoint: ok"
