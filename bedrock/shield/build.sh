#!/usr/bin/env bash
# Builds LeafShield.jar against the staged Geyser-Velocity jar (read-only) and runs the unit harness.
# Needs the portable JDK from ~/leaf-bedrock-parity/.tools (read-only). Output: build/LeafShield.jar
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PARITY="${PARITY:-$HOME/leaf-bedrock-parity}"
JDK="$(ls -d "$PARITY"/.tools/jdk-25* | head -1)/bin"
GEYSER="$PARITY/plugins/Geyser-Velocity.jar"
VELOCITY="$(ls "$PARITY"/.tools/velocity-*.jar | head -1)"   # Geyser-Velocity borrows Guava from the proxy
OUT="$HERE/build"
rm -rf "$OUT"; mkdir -p "$OUT/classes" "$OUT/test-classes"
"$JDK/javac" --release 17 -Xlint:all,-classfile -Werror -proc:none -cp "$GEYSER" -d "$OUT/classes" \
  $(find "$HERE/src/main/java" -name '*.java')
cp "$HERE/src/main/resources/extension.yml" "$OUT/classes/"
(cd "$OUT/classes" && "$JDK/jar" --create --file "$OUT/LeafShield.jar" --date=1980-02-01T00:00:02Z .)
"$JDK/javac" --release 17 -Xlint:all,-classfile -proc:none -cp "$VELOCITY:$GEYSER:$OUT/classes" -d "$OUT/test-classes" \
  $(find "$HERE/src/test/java" -name '*.java')
unzip -tq "$OUT/LeafShield.jar"
"$JDK/java" -cp "$VELOCITY:$GEYSER:$OUT/LeafShield.jar:$OUT/test-classes" net.leafsmp.geyser.shield.ShieldHarness
sha256sum "$OUT/LeafShield.jar"
