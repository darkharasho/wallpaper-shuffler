#!/usr/bin/env bash
# Fails if a file contains this machine's home or checkout path.
#   scripts/check-no-build-paths.sh <file>...
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
patterns=()
# Only real paths: a bare "/" or "/home" would match legitimate strings.
for p in "${HOME:-}" "$ROOT" "/home/$(id -un)" "$(realpath -m "${HOME:-/nonexistent}")"; do
  [ "${#p}" -gt 6 ] && patterns+=(-e "$p")
done
patterns+=(-e "/var/home/")
bad=0
for f in "$@"; do
  hits=$(strings -a "$f" | grep -F "${patterns[@]}" | head -5 || true)
  if [ -n "$hits" ]; then
    echo "error: $f contains a build-machine path:" >&2
    sed 's/^/  /' <<<"$hits" >&2
    bad=1
  fi
done
exit $bad
