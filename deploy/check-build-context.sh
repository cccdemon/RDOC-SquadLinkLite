#!/bin/sh
# Proves that operating data never enters the Docker build context of the
# server images (both build with the repository root as context and
# `COPY . .`). Plants marker files where secrets live in a deployment and
# builds a throwaway image that fails if any of them was sent.
#
#   sh deploy/check-build-context.sh
#   CHECK_IMAGE=python:3.13.15 sh deploy/check-build-context.sh   # any local image with sh+grep
#
# Needs Docker, no network if CHECK_IMAGE is present locally.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
image="${CHECK_IMAGE:-debian:12-slim}"
docker="${DOCKER:-docker}"
# Assembled here so this script itself does not contain the marker.
marker="CTXCHECK-""OPERATING-""SECRET"
work="$root/deploy/ctxcheck.local"
df="$work/Dockerfile"
log="$work/build.log"
planted=""

cleanup() {
  # Only what this run created.
  for f in $planted; do rm -f "$f"; done
  rmdir "$root/deploy/certs" 2>/dev/null || true
  rm -rf "$work"
  "$docker" image rm -f subraum-ctxcheck >/dev/null 2>&1 || true
}
trap cleanup EXIT

plant() { # plant <path relative to the repo root>
  f="$root/$1"
  [ -e "$f" ] && { echo "refusing to overwrite existing $1" >&2; exit 2; }
  mkdir -p "$(dirname "$f")"
  printf '%s\n' "$marker" > "$f"
  planted="$planted $f"
}

build() { # build -> 0: no marker in the build stage, 1: a marker got in
  printf 'FROM %s\nCOPY . /ctx\nRUN if grep -rl "%s" /ctx; then echo "CTXCHECK-""LEAK"; exit 1; fi\n' "$image" "$marker" > "$df"
  if "$docker" build --no-cache --progress=plain -t subraum-ctxcheck -f "$df" "$root" >"$log" 2>&1; then
    return 0
  fi
  if grep -q "CTXCHECK-LEAK" "$log"; then
    grep -E "^#[0-9]+ [0-9.]+ /ctx/" "$log" | sed 's/^#[0-9]* [0-9.]* /  leaked: /' >&2
    return 1
  fi
  tail -5 "$log" >&2
  echo "ERROR: the check image could not be built (see above); nothing was proven" >&2
  exit 2
}

mkdir -p "$work"
plant deploy/certs/ctxcheck-key.pem
plant deploy/ctxcheck.key
plant deploy/ctxcheck/.env
plant deploy/singularity/.env.ctxcheck
plant deploy/turnserver.conf.local
plant server/init/ctxcheck-cert.pem

if ! build; then
  echo "FAIL: operating data reached the build context (.dockerignore is missing a rule)" >&2
  exit 1
fi

# Control: a marker in an ordinary file must be found, or the check proves nothing.
plant deploy/ctxcheck-control.txt
if build 2>/dev/null; then
  echo "FAIL: the control marker was not detected; the check itself is broken" >&2
  exit 1
fi
echo "build context: ok (no operating data is sent, control detected)"
