#!/usr/bin/env bash
# Run a lane's test-server command (m4_checks.py, drive_e2e.py, server.sh ...) under a machine-wide lock, so only
# ONE lane test server runs at a time, at low CPU priority, and only with enough free memory.
#   ~/horizon-leaf/tools/leaf/test.sh <command...>
set -euo pipefail
LOCK=$HOME/.leaf-test.lock
exec 9>"$LOCK"
echo "[test.sh] waiting for the test-server lock ..." >&2
flock 9
while :; do
  avail=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)
  [ "$avail" -ge 3500 ] && break
  echo "[test.sh] only ${avail} MB free, waiting ..." >&2; sleep 30
done
exec nice -n 15 ionice -c3 "$@"
