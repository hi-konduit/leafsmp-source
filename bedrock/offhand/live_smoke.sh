#!/usr/bin/env bash
# LS-18 live boot smoke: Velocity 4.4.1 + Geyser 2.12.2 + Floodgate 2.2.5 + LeafOffhand v2.
# Isolated ports: Velocity 25596, Bedrock UDP/TCP 39196, NetherNet 39197. No backend, no players, no live server.
set -uo pipefail
R="$(cd "$(dirname "$0")" && pwd)"
S="$R/.sandbox-live"
J="$HOME/leaf-velocity-staging/jre/25/bin/java"
rm -rf "$S"; mkdir -p "$S/plugins/Geyser-Velocity/extensions" "$S/plugins/floodgate"
cp "$R/inputs/Geyser-Velocity.jar" "$R/inputs/floodgate-velocity.jar" "$S/plugins/"
cp "$R/build/LeafOffhand.jar" "$S/plugins/Geyser-Velocity/extensions/"
sed 's/^  port: 19132$/  port: 39196/; s/^  webrtc-port: 19133$/  webrtc-port: 39197/' "$R/inputs/geyser-config.yml" > "$S/plugins/Geyser-Velocity/config.yml"
cp "$R/inputs/floodgate-config.yml" "$S/plugins/floodgate/config.yml"
cd "$S"
( for _ in $(seq 1 150); do grep -q 'Run /geyser help' boot.log 2>/dev/null && break; sleep 1; done
  echo "offhand"; sleep 2; echo "offhand swap"; sleep 2; echo "offhand doublesneak on"; sleep 2; echo "offhand ds"; sleep 2; echo "offhand bogusxyz"; sleep 2; echo "geyser help"; sleep 2; echo "offhand help"; sleep 2; echo "geyser version"; sleep 3; echo end
) | timeout 200 "$J" -Xmx512M -jar "$R/inputs/velocity-4.4.1-1.jar" --port 25596 > boot.log 2>&1 &
PIPE=$!
wait $PIPE || true
fail=0
need() { if grep -q -E "$1" boot.log; then echo "PASS $2"; else echo "FAIL $2"; fail=1; fi; }
deny() { if grep -q -E "$1" boot.log; then echo "FAIL $2"; grep -E "$1" boot.log | head -3; fail=1; else echo "PASS $2"; fi; }
need 'Loaded plugin floodgate 2\.2\.5' "Floodgate 2.2.5 loaded"
need 'Enabled extension LeafOffhand' "LeafOffhand extension enabled"
need 'Run /geyser help' "Geyser started with the staged config"
need 'Java: 26\.3' "Geyser speaks Java 26.3 (protocol 777)"
need 'LeafOffhand 2\.0\.0 loaded: .*double sneak ON by default' "LeafOffhand 2.0.0 post-init, Geyser internals visible, double sneak ON"
deny 'Exception|SEVERE|Could not load|Failed to load|NoClassDefFound|ERROR' "no exceptions, errors or load failures"
deny 'This command does not exist' "/offhand registered on the proxy"
need '/offhand help: Lists all commands added by this extension' "/offhand root lists the extension's commands"
[ "$(grep -c 'Incorrect argument for command at position 8: offhand' boot.log)" -ge 1 ] && echo "PASS console is refused by the Bedrock-only subcommands (console cannot tell registered from unknown, so subcommand logic is covered by DoubleSneakHarness; a define-time failure would show as an exception above)" || { echo "FAIL console command path"; fail=1; }
echo "--- boot.log excerpt:"; grep -E -i 'offhand|Geyser version|Java:' boot.log | head -14
echo "log: $S/boot.log"
# teardown proof
sleep 1
if ss -lntup 2>/dev/null | grep -E ':(25596|39196|39197)\b'; then echo "FAIL stray listener on 25596/39196/39197"; fail=1; else echo "PASS no listener on 25596/39196/39197"; fi
if pgrep -x java -a | grep -q 'velocity-4.4.1-1.jar'; then echo "FAIL stray velocity process"; fail=1; else echo "PASS no stray velocity process"; fi
[ $fail = 0 ] && echo "SMOKE PASS" || { echo "SMOKE FAIL"; exit 1; }
