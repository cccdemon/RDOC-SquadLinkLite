#!/bin/sh
# Entrypoint of the coturn container: renders the running config from the
# tracked template plus the secret from the environment, then starts coturn.
# The secret never lives in a tracked file or in the Docker build context,
# and not on the command line either (that would show in the process list).
#
# TURN_RENDER_ONLY=1 stops after rendering (used by test-turn-entrypoint.sh).
set -eu

template="${TURN_CONF_TEMPLATE:-/etc/coturn/turnserver.conf}"
out="${TURN_CONF_OUT:-/tmp/turnserver.conf}"

secret="${TURN_SECRET:-}"
[ -n "$secret" ] || { echo "turn: TURN_SECRET is not set" >&2; exit 1; }
case "$secret" in
  change-me*|CHANGE-ME*|REPLACE*)
    echo "turn: TURN_SECRET is still the placeholder; generate one: openssl rand -hex 32" >&2; exit 1 ;;
esac
[ "${#secret}" -ge 32 ] || { echo "turn: TURN_SECRET must be at least 32 characters" >&2; exit 1; }
case "$secret" in
  *[!A-Za-z0-9._~+/=-]*) echo "turn: TURN_SECRET may only contain A-Z a-z 0-9 . _ ~ + / = -" >&2; exit 1 ;;
esac
if grep -qE '^[[:space:]]*static-auth-secret' "$template"; then
  echo "turn: $template must not carry a static-auth-secret line" >&2; exit 1
fi

umask 077
{
  cat "$template"
  printf '\nstatic-auth-secret=%s\n' "$secret"
  if [ -n "${TURN_EXTERNAL_IP:-}" ]; then
    case "$TURN_EXTERNAL_IP" in
      *[!0-9a-fA-F.:/]*) echo "turn: TURN_EXTERNAL_IP is not an IP address" >&2; exit 1 ;;
    esac
    printf 'external-ip=%s\n' "$TURN_EXTERNAL_IP"
  fi
} > "$out"

[ "${TURN_RENDER_ONLY:-}" = 1 ] && exit 0
exec turnserver -c "$out"
