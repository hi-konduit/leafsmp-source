#!/bin/sh
# Rebuild the code graph (no model calls, ~1.5 min, ~1 GB) and the compact map docs/leaf-mods/CODEMAP.md.
# Needs graphify in ~/tools/graphify-venv (uv venv; uv pip install graphifyy). Never run `graphify install`.
set -eu
REPO=$(cd "$(dirname "$0")/../.." && pwd)
SRC="$HOME/tools/horizon-graph-src"
mkdir -p "$SRC"
rsync -a --delete --prune-empty-dirs --include='*/' --include='*.rs' --include='Cargo.toml' --include='*.wit' \
  --exclude='graphify-out' --exclude='*' --exclude='target/' -- "$REPO/crates" "$REPO/mods-local" "$REPO/xtask" "$SRC/"
cd "$SRC"
systemd-run --user --unit="graphify-$(date +%s)" -q --wait -p MemoryMax=3G -p MemorySwapMax=0 \
  --working-directory="$SRC" nice -n 19 "$HOME/tools/graphify-venv/bin/graphify" update .
python3 "$REPO/tools/leaf/build_codemap.py" "$SRC/graphify-out/graph.json" "$REPO/docs/leaf-mods/CODEMAP.md" \
  "$(git -C "$REPO" rev-parse --short HEAD)"
