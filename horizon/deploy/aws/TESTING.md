# M6 local verification — 2026-10-25

All commands ran from `~/horizon-leaf`. No AWS or Discord service API calls, credentials,
installation, game processes, live servers, live folders, slots, or pushes were used.
Public Geyser/Wasmtime documentation and search results were read for design verification.

## Passed

```sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s deploy/aws/lambda-discord -v
# 5 tests passed
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s deploy/aws/instance -v
# 7 tests passed
bash -n deploy/aws/instance/setup.sh
git diff --check
```

Additional offline checks parsed every deployment Python file with `ast.parse`, every IAM JSON file
with `json.loads`, and service structure with `configparser`. All passed.

Bot coverage: generated ephemeral Ed25519 test keys; valid, tampered, wrong-key, expired, missing and malformed
signatures; raw and base64 Function URL requests; PING; guild restriction; authorized/unauthorized stop;
start/status EC2 arguments; generic ephemeral error without leaking cloud details; command registration metadata.
EC2 uses mocks only; registration's HTTP function was never called.

Instance coverage: continuous empty time resets; missing player count and invalid monotonic state fail closed;
899/900-second threshold; gateways close before engine stop; engine stop precedes poweroff; nonzero engine exit
or failed systemd result prevents poweroff; late-player/status-failure paths reopen gateways; repeated stop signals
send exactly one console stop and never call child kill/terminate. systemctl and engine processes use mocks only.

## Unavailable or incomplete

- `shellcheck` is not installed. Bash syntax validation passed; ShellCheck remains a future check.
- `systemd-analyze verify deploy/aws/instance/*.service deploy/aws/instance/*.timer` exited 1:
  `geyser.service: Command /usr/bin/java is not executable: No such file or directory`
  (same error for velocity and viaproxy). No other unit diagnostics were emitted.
  This workstation lacks Java at the target instance path; full systemd validation remains incomplete.
- The repository's contributor duplicate-PR check could not run: `gh: command not found`.
  No PR was created; no push occurred.
- No Rust/player-facing code changed, so game parity/build tests were not run.

## Still required before deployment

- Confirm 2026 us-west-1 rates, actual cheapest available 2-vCPU/4-GiB type, credit expiry/service eligibility,
  free egress remaining, snapshot growth, CPU-credit behavior and load-dependent spend.
- Perform native Linux aarch64 build/link/mod tests or select and budget the x86 fallback.
- Pin/checksum artifacts, validate Java 25/jar arguments and generated gateway schemas, real Mojang/Xbox
  authentication, forwarding identity/UUID whitelist and dot prefix, Java 1.21.11 and both Bedrock transports.
- Validate actual engine save-error exit behavior, saves longer than 120 seconds, fresh-world reopen,
  real player counts, startup failure, disconnect races, gateway restart and failed-save recovery.
- On a new instance, verify EBS mount ordering, unit startup/shutdown, no forced kills, OS poweroff means stop,
  actual StopInstances shutdown deadlines, EIP persistence, security groups and snapshot restore.
- Build Lambda-compatible PyNaCl wheels; validate import, IAM policies/resource permissions, signed PING,
  cold starts/three-second acknowledgments, command role permissions, real EC2 transitions and failure behavior.
- Register commands and run all real cloud/Discord checks only after explicit deployment authorization,
  with secrets handed over through T3 request_secret. This task requests no credentials.

The package is an offline implementation and operator plan. These tests do not establish cloud readiness,
lossless EC2 forced shutdown, proxy authentication, ARM compatibility, or cost guarantees.
