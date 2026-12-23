#!/usr/bin/env bash
# Boots Velocity 4.4.1 + Geyser 2.12.2 + Floodgate 2.2.5 + LeafOffhand + LeafShield in a throwaway sandbox,
# all bound to 127.0.0.1 on 25597 (Java TCP, Bedrock RakNet UDP + signaling TCP) and 25598 (NetherNet UDP).
# Runs console commands, checks the log, then stops Velocity by its exact PID. Nothing live is touched.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PARITY="${PARITY:-$HOME/leaf-bedrock-parity}"
S="$HERE/sandbox"
JAVA="$(ls -d "$PARITY"/.tools/jdk-25*/bin | head -1)/java"
VEL="$(ls "$PARITY"/.tools/velocity-*.jar | head -1)"
PORT=25597
if ss -lntu 2>/dev/null | grep -qE ":($PORT|25598)\b"; then echo "port $PORT/25598 already in use, abort"; exit 2; fi
rm -rf "$S"; mkdir -p "$S/plugins/Geyser-Velocity/extensions" "$S/plugins/floodgate"
cp "$PARITY/plugins/Geyser-Velocity.jar" "$PARITY/plugins/floodgate-velocity.jar" "$S/plugins/"
cp "$PARITY/plugins/extensions/LeafOffhand.jar" "$HERE/build/LeafShield.jar" "$S/plugins/Geyser-Velocity/extensions/"
sed -e 's/^  port: 19132$/  port: 25597/' -e 's/^  webrtc-port: 19133$/  webrtc-port: 25598/' \
    -e 's/^  address: 0\.0\.0\.0$/  address: 127.0.0.1/' "$PARITY/geyser-config.yml" > "$S/plugins/Geyser-Velocity/config.yml"
cp "$PARITY/floodgate-config.yml" "$S/plugins/floodgate/config.yml"
cp "$PARITY/.tools/sandbox-velocity/velocity.toml" "$S/velocity.toml"
cp "$PARITY/.tools/sandbox-velocity/forwarding.secret" "$S/forwarding.secret" 2>/dev/null || echo -n "ls19-sandbox" > "$S/forwarding.secret"
sed -i "s#^bind = .*#bind = \"127.0.0.1:$PORT\"#" "$S/velocity.toml"
cd "$S"
mkfifo in.fifo
nohup "$JAVA" -Xmx512M -jar "$VEL" < in.fifo > boot.log 2>&1 &
PID=$!
echo "$PID" > velocity.pid
exec 3> in.fifo   # keep the FIFO open so Velocity's console stays alive
cleanup() { kill -0 "$PID" 2>/dev/null && { echo end >&3 2>/dev/null || true; sleep 4; kill -0 "$PID" 2>/dev/null && kill "$PID"; }; exec 3>&- || true; }
trap cleanup EXIT
for _ in $(seq 1 150); do grep -q 'Run /geyser help\|Started Geyser' boot.log 2>/dev/null && break; kill -0 "$PID" 2>/dev/null || break; sleep 1; done
sleep 3
echo "leafshield status" >&3; sleep 2; echo "leafshield debug" >&3; sleep 2; echo "leafshield" >&3; sleep 2; echo "offhand" >&3; sleep 2; echo "geyser version" >&3; sleep 3
ss -lntu 2>/dev/null | grep -E ":($PORT|25598)\b" > ports.txt || true
echo end >&3; for _ in $(seq 1 20); do kill -0 "$PID" 2>/dev/null || break; sleep 1; done
if kill -0 "$PID" 2>/dev/null; then kill "$PID"; sleep 2; fi
fail=0
need() { if grep -q -E "$1" boot.log; then echo "PASS $2"; else echo "FAIL $2"; fail=1; fi; }
deny() { if grep -q -E "$1" boot.log; then echo "FAIL $2"; grep -E "$1" boot.log | head -5; fail=1; else echo "PASS $2"; fi; }
need 'Loaded plugin floodgate 2\.2\.5' "Floodgate 2.2.5 loaded"
need 'Enabled extension LeafShield' "LeafShield extension enabled"
need 'Enabled extension LeafOffhand' "LeafOffhand extension enabled alongside it"
need 'LeafShield loaded: interact = raise offhand shield' "LeafShield post-init ran"
need 'LeafOffhand loaded' "LeafOffhand post-init ran"
need 'Java: 26\.3' "Geyser 2.12.2 speaks Java 26.3"
need 'LeafShield enabled=true hold-timeout-ms=400' "/leafshield status works"
need 'LeafShield debug=true' "/leafshield debug toggles"
deny 'Exception|SEVERE|Could not load|Failed to load|ERROR' "no exceptions, SEVERE or ERROR lines"
deny 'This command does not exist' "commands registered"
[ -f plugins/Geyser-Velocity/extensions/leafshield/config.properties ] && echo "PASS config.properties written" || { echo "FAIL config.properties missing"; fail=1; }
if kill -0 "$PID" 2>/dev/null; then echo "FAIL pid $PID still alive"; fail=1; else echo "PASS pid $PID gone"; fi
if ss -lntu 2>/dev/null | grep -qE ":($PORT|25598)\b"; then echo "FAIL ports still bound"; fail=1; else echo "PASS ports 25597/25598 free"; fi
echo "--- ports while running:"; cat ports.txt
echo "log: $S/boot.log   pid: $PID"
[ $fail = 0 ] && echo "SMOKE PASS" || { echo "SMOKE FAIL"; exit 1; }
