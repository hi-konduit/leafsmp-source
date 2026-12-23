#!/usr/bin/env bash
# Install the slot-17 temples layout (real POI regions) so POI waves/vault logic match the built world.
# Without an admin layout the mod uses compiled-in placeholder coordinates (Summer waves never ran).
set -euo pipefail
D="${1:-$HOME/pumpkin-e2e-17}/horizon-mods/.horizon-mod-data/leafsmp"
mkdir -p "$D"
cp "$(dirname "$0")/../../mods-local/leafsmp/layouts/slot17-temples-layout.toml" "$D/temples-layout.toml"
echo "installed -> $D/temples-layout.toml ; now run '/temples admin reload' in-game (as an op)"
