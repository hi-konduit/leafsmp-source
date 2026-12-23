#!/usr/bin/env bash
# LS-18: builds LeafOffhand v2.0.0 against the staged Geyser-Velocity jar, then runs both harnesses.
# Read-only inputs: JDK 25 and the Velocity jar from ~/leaf-bedrock-parity/.tools. Output: build/LeafOffhand.jar
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
JDK="$(ls -d "$HOME"/leaf-bedrock-parity/.tools/jdk-25*/bin | head -1)"
GEYSER="$HERE/inputs/Geyser-Velocity.jar"
EMOTE="$HERE/inputs/EmoteOffhand.jar"
VELOCITY="$HERE/inputs/velocity-4.4.1-1.jar"
OUT="$HERE/build"
rm -rf "$OUT"; mkdir -p "$OUT/classes" "$OUT/test-classes"
"$JDK/javac" --release 17 -Xlint:all,-classfile -Werror -proc:none -cp "$GEYSER" -d "$OUT/classes" \
  $(find "$HERE/src/main/java" -name '*.java')
cp "$HERE/src/main/resources/extension.yml" "$OUT/classes/"
(cd "$OUT/classes" && "$JDK/jar" --create --file "$OUT/LeafOffhand.jar" --date=1980-02-01T00:00:02Z .)
"$JDK/javac" --release 17 -proc:none -cp "$GEYSER:$EMOTE:$OUT/classes" -d "$OUT/test-classes" \
  $(find "$HERE/src/test/java" -name '*.java')
unzip -tq "$OUT/LeafOffhand.jar"
CP="$VELOCITY:$GEYSER:$EMOTE:$OUT/LeafOffhand.jar:$OUT/test-classes"
"$JDK/java" -cp "$CP" net.leafsmp.geyser.offhand.EventBusHarness
"$JDK/java" -cp "$CP" net.leafsmp.geyser.offhand.DoubleSneakHarness
sha256sum "$OUT/LeafOffhand.jar"
