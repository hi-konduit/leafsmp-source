#!/usr/bin/env bash
# Machine-wide serialized cargo for Leaf lanes. Only one cargo runs at a time (flock), in a
# systemd service with MemoryMax=3G, CPUQuota=200%, -j 2, one target dir per worktree (~/leaf-target-<branch>) to save disk.
#
#   tools/leaf/build.sh engine            build horizon-client + horizon-server (fast, mods) and copy
#                                         them to ~/leaf-bins/<branch>-<sha>/ (printed on the last line)
#   tools/leaf/build.sh mod <mod-dir>     build a server mod; copies the .hmod next to the engine bins
#   tools/leaf/build.sh cargo <args...>   any cargo command, e.g. `cargo test --profile fast -p horizon-client --lib`
#
# Run from inside your worktree. Output goes to the terminal and ~/horizon-leaf/target/logs/.
set -euo pipefail
ROOT=$(git rev-parse --show-toplevel)
BRANCH=$(git -C "$ROOT" rev-parse --abbrev-ref HEAD)
SHA=$(git -C "$ROOT" rev-parse --short=8 HEAD)
DIRTY=$(git -C "$ROOT" status --porcelain --untracked-files=no | grep -q . && echo -dirty || true)
OUT=${LEAF_BIN_DIR:-$HOME/leaf-bins/$BRANCH-$SHA$DIRTY}
# Cargo keys workspace crates by workspace-relative path, so worktrees must not share a target dir (another
# worktree's stale artifact gets reused). Main checkout: its own target; lanes: ~/leaf-target-<branch>.
if [ "$ROOT" = "$HOME/horizon-leaf" ]; then DEF=$HOME/horizon-leaf/target; else DEF=$HOME/leaf-target-$BRANCH; fi
TARGET=${LEAF_TARGET:-$DEF}
LOCK=$HOME/.leaf-build.lock
D=$HOME/horizon-leaf/.local/build-deps/root
mkdir -p "$TARGET/logs" "$OUT"
LOG=$TARGET/logs/$(date +%Y%m%dT%H%M%S)-$BRANCH-$1.log

mode=$1; shift
case $mode in
  engine) CMD=(cargo build --profile fast -j 2 -p horizon-client -p horizon-server --no-default-features --features mods "$@") ;;
  mod)    MODDIR=$(realpath "$1"); shift; MODCLEAN=1
          [ -x "$TARGET/fast/cargo-horizon-mod" ] || { echo "build cargo-horizon-mod first: build.sh cargo build --profile fast -j 2 -p cargo-horizon-mod" >&2; exit 2; }
          CMD=(bash -c "cd '$MODDIR' && '$TARGET/fast/cargo-horizon-mod' build $*") ;;
  cargo)  [ "${1:-}" = cargo ] && shift; CMD=(cargo "$@") ;;
  *) sed -n 2,11p "$0"; exit 2 ;;
esac

echo "[build.sh] waiting for lock ($LOCK) ..." >&2
exec 9>"$LOCK"
flock 9
[ -z "${MODCLEAN:-}" ] || rm -rf "$TARGET/horizon-mod"
echo "[build.sh] lock held; $BRANCH@$SHA$DIRTY: ${CMD[*]}" >&2
UNIT=leaf-build-$(date +%s)-$$
set +e
systemd-run --user --wait --pipe --quiet --collect --unit "$UNIT" \
  -p MemoryMax=3G -p MemorySwapMax=1G -p CPUQuota=200% -p CPUWeight=20 -p Nice=19 -p IOWeight=20 \
  --working-directory="$ROOT" \
  --setenv=CARGO_TARGET_DIR="$TARGET" --setenv=CARGO_BUILD_JOBS=2 \
  --setenv=PATH="$PATH" --setenv=HOME="$HOME" \
  --setenv=PKG_CONFIG_PATH="$D/usr/lib/x86_64-linux-gnu/pkgconfig:$D/usr/share/pkgconfig" \
  --setenv=LIBRARY_PATH="$D/usr/lib/x86_64-linux-gnu" --setenv=LD_LIBRARY_PATH="$D/usr/lib/x86_64-linux-gnu" \
  --setenv=CPATH="$D/usr/include" \
  "${CMD[@]}" 2>&1 | tee "$LOG"
rc=${PIPESTATUS[0]}
set -e
[ $rc -eq 0 ] || { echo "[build.sh] FAILED rc=$rc, log $LOG" >&2; exit $rc; }
case $mode in
  engine) cp -f "$TARGET/fast/horizon-client" "$TARGET/fast/horizon-server" "$OUT/" ;;
  mod)    cp -f "$TARGET"/horizon-mod/*.hmod "$OUT/" ;;
esac
echo "[build.sh] ok, log $LOG" >&2
[ $mode = cargo ] || echo "$OUT"
