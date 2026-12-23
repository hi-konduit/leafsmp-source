# M6: seasonal EC2 hosting, plan and offline implementation

Prepared 2026-10-25. **No deployment.** All files in this change live under `deploy/aws/`.
No AWS or Discord API calls, credentials, live servers, live folders, or slots are needed for local tests.
Do not run the installation or registration scripts on this workstation.

## Architecture and instance choice

Use one On-Demand Linux **t4g.medium**, 2 vCPU / 4 GiB, in **us-west-1** (Hawaii player).
Estimated $0.0400/hour is the cheapest candidate among t4g.medium, t3a.medium (~$0.0446/hour),
and t3.medium (~$0.0496/hour). Recheck all current offerings and AZ availability before purchase.
Avoid Spot interruption during saves and avoid multi-year reservations for a 2–3 month season.
Set CPU credits to **standard**, not unlimited: exhausted credits throttle instead of adding surprise charges.
Profile tick times, RAM and credits under the actual player load; 4 GiB across Rust and Java is a constraint.
The gateway heaps total 960 MiB; leave native memory and roughly 2+ GiB for Horizon and the OS.

The public Discord interactions endpoint is a Python 3.12 Lambda Function URL. It verifies Ed25519 over
raw timestamp + request bytes, rejects timestamps outside five minutes, handles PING, and routes guild-only
`/start`, `/status`, and admin-role-only `/stop`. Only Lambda's execution role calls EC2.
No always-on instance or polling bot is required. Lambda is independent of the stopped game instance.
Configure a public Function URL with auth NONE, no CORS, invoke mode BUFFERED; signature verification is
mandatory. A public endpoint can incur abuse costs despite signature rejection; cap reserved concurrency
at 2, set a 3-second timeout and 128 MiB, and set billing alerts. Cloud timeouts are reported as uncertain;
check status before retrying. Start/stop are idempotent in valid states; transition errors are caught.

Traffic:

- Java 1.21.11: ViaProxy public TCP 25565 → Velocity loopback TCP 25566 → Horizon loopback TCP 25567.
- Bedrock: Geyser Standalone with RakNet UDP 19132 and NetherNet UDP 19133 + signaling TCP 19132
  → Floodgate on Velocity → Horizon. Set `transport: both` and Floodgate `username-prefix: "."`.
- Velocity is necessary for this repository's authenticated modern forwarding implementation.
  Direct Geyser or ViaProxy → Horizon cannot preserve the required Floodgate identity securely.
  Follow [the gateway contract](instance/gateways.md); all real-account login tests remain a release gate.

A root gp3 volume of 8 GiB holds OS/runtime/binaries; a **separate 20 GiB encrypted gp3 EBS volume** mounted
at `/srv/horizon` holds the fresh world, resources, configuration and keys. Keep both in one AZ.
Disable DeleteOnTermination on the data volume, enable termination protection and IMDSv2, and set
**instance-initiated shutdown behavior = stop**. An OS poweroff must never terminate the instance.
Use a public subnet with Internet Gateway, not a billed NAT gateway or load balancer.

## ARM build feasibility and limits

The repository publishes `horizon-server-linux-x86_64`, not Linux aarch64. Do not run that binary on Graviton.
Source inspection: `horizon-client --no-default-features` drops ALSA/cpal and udev/gilrs, and `--features mods`
adds Wasmtime 36.0.18 / Cranelift 0.123.18. Wasmtime documents Linux aarch64 support;
wgpu/Vulkan, winit/X11/Wayland, rustls and the native zstd toolchain also have ARM implementations.
There is no observed x86-only dependency requirement in these selected manifests, but that is **not an ARM build proof**.
The graphics crates are still linked even in the dedicated engine; retain their Linux build dependencies.

Build natively on a separate, disposable aarch64 builder with enough RAM (not the game world's disk):

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config cmake clang libclang-dev \
  libssl-dev libx11-dev libxkbcommon-dev libwayland-dev libvulkan-dev
cargo build --locked --release -p horizon-client --bin horizon-client --no-default-features --features mods
cargo build --locked --release -p horizon-server
```

Use the repository's Rust toolchain (minimum workspace/compiler requirements, not the Ubuntu default).
The prepared resources come from the user's legally owned Minecraft 26.3 files, prepared separately with JDK 25.
Copy `horizon-client` as `/opt/horizon/horizon-engine`; verify `file` reports aarch64 and `ldd` finds every library.
Run fresh-world smoke, Wasm-mod load, Java and both Bedrock transports, save/reopen, and snapshot restore tests.
These steps were **not run** here. Wasmtime's platform support does not prove the full application works.
If ARM fails, choose t3a.medium if available (cheaper x86 fallback), otherwise t3.medium, with matching x86 artifacts.
Do not silently deploy a t4g with x86 releases. Recheck credit usage with builder hours included.

## Estimated 2026 us-west-1 costs — recheck before provisioning

USD, Linux On-Demand, 30 days = 720 hours, one play session/day, plus **15 minutes of empty time/day**.
Boot time and extra sessions add runtime. No free compute assumption. Credits must cover the selected services;
verify expiry and eligibility in the user's billing console. No AWS pricing API was called.
The EC2 assumptions are consistent with [this regional estimate](https://aws-pricing.com/us-west-1.html).
Official rates must be rechecked by the operator at [EC2 pricing](https://aws.amazon.com/ec2/pricing/on-demand/),
[EBS pricing](https://aws.amazon.com/ebs/pricing/) and [VPC pricing](https://aws.amazon.com/vpc/pricing/).

Budget assumptions:

- t4g.medium: $0.0400/hour; t3a.medium $0.0446; t3.medium $0.0496.
- gp3: $0.096/GiB-month × (8 root + 20 data) = **$2.688/month**, including stopped days.
  Use included baseline IOPS/throughput; no extra provisioning.
- Elastic/public IPv4: $0.005/address-hour, **both running and stopped** = **$3.60/month**.
- EBS standard snapshots: estimate $0.05/GiB-month; budget 20 GiB of unique retained blocks = **$1/month**.
  Incremental snapshots can grow beyond this with churn; retention count does not cap stored bytes.
- Internet egress: budget aggregate 0.5 GiB per play hour, $0.09/GiB after an assumed shared
  100 GiB/month free allowance. This allowance belongs to the account, not this server.
- Lambda + bounded CloudWatch logs: reserve **$0.50/month**; actual low usage may be less.
  DNS uses an existing domain/provider at no added cost; a new Route 53 zone/domain costs extra.

| Play/day | Billed instance h/month | Compute | EBS | IPv4 (stopped share) | Snapshots | Egress GiB / cost | Lambda/logs | Total/month | $77.77 lasts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2 h | 67.5 | $2.70 | $2.69 | $3.60 ($3.26) | $1.00 | 30 / $0 | $0.50 | **$10.49** | **7.41 months / 222 days** |
| 4 h | 127.5 | $5.10 | $2.69 | $3.60 ($2.96) | $1.00 | 60 / $0 | $0.50 | **$12.89** | **6.03 months / 181 days** |
| 8 h | 247.5 | $9.90 | $2.69 | $3.60 ($2.36) | $1.00 | 120 / $1.80 | $0.50 | **$19.49** | **3.99 months / 120 days** |

Formula: `monthly = rate * (play_hours + 0.25) * 30 + 2.688 + 3.60 + 1 + 0.50
+ max(0, play_hours * 30 * 0.5 - remaining_free_GiB) * 0.09`.
At zero free egress remaining, totals become $13.19 / $18.29 / $28.49, lasting 5.90 / 4.25 / 2.73 months.
At the base assumptions, t3a adds $0.31 / $0.59 / $1.14 monthly; t3 adds $0.65 / $1.22 / $2.38.
Two months cost $20.98 / $25.78 / $38.98; three cost $31.47 / $38.67 / $58.47.
At 8 h/day without the free egress allowance, three months cost ~$85.47, exceeding the credit.
Taxes, build time, boot time, restarts, more players, backups above 20 GiB, a new domain and credit expiry
can shorten runway. Set alerts at $25/$50/$65; alerts do not impose a hard spending cap.
Stopping compute does not stop EBS, snapshots or IPv4 charges. At season end, export/verify the world,
then explicitly remove unneeded resources and release the Elastic IP.

## IP and security group

Choose one Elastic IP attached to the instance and a stable DNS A record such as `play.example.net`.
No DNS changes are needed on each start. Do not proxy Minecraft through an HTTP-only DNS CDN.
Alternative: release public IPv4 while stopped and update dynamic DNS on every boot with a scoped DNS token;
this saves the stopped IPv4 share above, but clients can cache stale records. It is not implemented here.

Inbound IPv4, preferably restricted to known player CIDRs where feasible:

- TCP 25565: ViaProxy Java frontend.
- UDP 19132: Bedrock RakNet.
- TCP 19132: NetherNet signaling/discovery.
- UDP 19133: NetherNet WebRTC when `transport: both`.
- TCP 22: only the administrator's fixed `/32`; use a dedicated SSH key.
- No public 25566/25567, control API/socket ports, query/RCON, or web panel. No IPv6 until equivalent rules exist.

Outbound: DNS to VPC resolver, NTP to time service, HTTPS for account validation/updates and the signaling
requirements of the pinned Geyser version. Begin with standard all-outbound for commissioning, document the
observed endpoints, then narrow egress; WebRTC/STUN may require outbound UDP. No inbound HTTP Lambda rule
belongs on this EC2 group. The Function URL is managed by Lambda. Optional HTTPS signaling requires an
explicit TCP 443 rule and certificate setup, excluded from the minimal configuration.

## Instance setup (future operator actions only)

1. Provision the new instance, volumes, EIP and security group through the AWS console using the account's
   existing provisioning administrator. Never repurpose any live server or slot. Use Ubuntu 24.04 ARM64,
   standard CPU credits, encrypted volumes, and shutdown behavior stop. No instance AWS keys or role are needed.
2. Format only the verified **new blank** data device, mount it at `/srv/horizon`, and add its UUID to fstab.
   Ensure mount failure blocks services (`RequiresMountsFor` is in each game unit). Never format by a guessed NVMe name.
3. Stage pinned and checksum-verified engine and Java 25 gateway artifacts in `/opt/horizon/`:
   `horizon-engine`, `velocity.jar`, `viaproxy.jar`, `geyser.jar`. Install the matched architecture's runtime libraries.
   Record versions/checksums and test the jar CLI arguments; setup intentionally downloads nothing.
4. Copy newly prepared resources to `/srv/horizon/resources/`, copy `instance/server.properties.example`
   to `/srv/horizon/server.properties`, and create `eula.txt` with `eula=true` only after accepting the EULA.
   Do not copy an existing world: `world/` is generated fresh on first launch.
5. Generate a new modern forwarding secret and configure the gateway files, key permissions, Xbox and Java
   authentication, and UUID whitelist as specified in `instance/gateways.md`.
6. Copy this `instance/` directory to the new instance and run `sudo bash setup.sh --new-ec2-instance` there.
   This installs units but neither enables nor starts anything. Keep READY absent until config review passes.
7. On the new instance only, create `/etc/horizon/READY`, start the four services for acceptance testing,
   and validate login, forwarding rejection, dot prefix, both transports, reconnect and save/reopen.
   Then enable `horizon velocity viaproxy geyser` and `horizon-idle.timer` with systemctl enable --now.
   READY is a manual gate, not automated proof of compatibility or authentication.

`horizon.service` runs a small wrapper around the dedicated engine rather than `horizon-server`'s supervisor.
The latter has a hard-coded 120-second stop kill. The wrapper sends console `stop` once, waits indefinitely
for engine exit, and never sends SIGKILL. Units use infinite stop timeouts; the Horizon unit signals only the wrapper.
No auto-restart hides an engine crash. Review journal and disk usage; investigate crashes manually.

Idle polling uses Horizon's authenticated loopback engine control endpoint (`auth`, `server-status`).
It polls every minute; 15 minutes of continuous valid zero-player readings triggers shutdown, typically
15–16 minutes after the last player leaves. Unknown status, auth failure or malformed data resets the clock.
It closes proxy admission, rechecks players, stops Horizon, verifies successful engine exit, then powers off.
A late player cancels shutdown and reopens proxies. Failed or hung saves keep the instance running.
A systemctl stop failure also leaves it running; inspect/restart gateways after resolving the failure.
The timer uses `/run` and monotonic time, so reboot cannot reuse an old idle period.

**Boundary:** local idle shutdown never requests poweroff before clean engine exit. `/stop` calls ordinary
EC2 StopInstances, which initiates OS shutdown; its guarantees are weaker because AWS ultimately controls
hardware stop deadlines. No Force or SkipOsShutdown is used. Do not use forced EC2 stops or termination during
saves. Disk errors, engine bugs, host failure and EC2 forced deadlines cannot be made lossless by these scripts.
Validate engine save-error exit behavior and long saves on a fresh test world before enabling automation.
For the strongest manual save assurance, use the guest's graceful path before pressing Stop in AWS.

## Backups and recovery

Keep at least daily and pre-change EBS data-volume snapshots; take them **after a clean game stop** for
application consistency. At the end of a session, wait for EC2 stopped, snapshot the data volume via the
console, tag `Project=horizon-season` and a UTC date, and wait for snapshot completed. No live-volume snapshots
are presented as consistent backups. Root can be rebuilt from pinned artifacts; snapshot it before OS upgrades.
Keep seven daily plus two weekly restore points, monitor unique stored blocks and adjust the $1 reserve.
Snapshots contain forwarding/Floodgate keys and world identities: keep private, encrypted, never public.

Restore drill: create a new encrypted volume from a completed snapshot in the instance's AZ, stop the instance,
attach the restored volume, update fstab UUID, boot with READY disabled, verify owner/mode and fresh resource paths,
then start Horizon privately and check world/player inventories. Only reopen gateways after verifying the result.
Retain the old volume until the restored copy passes. Snapshot retention and restore actions use the existing
provisioning administrator; neither bot nor runtime operator policy grants storage deletion or snapshot access.
No snapshot job was deployed; daily operation is an explicit user task until separately automated and approved.

## IAM, Discord and secret handoff (future user actions)

1. Through the existing AWS administrator, create an IAM user `horizon-season-operator`, enable MFA for console
   access, and attach [operator-policy.json](operator-policy.json), replacing ACCOUNT_ID and INSTANCE_ID.
   It grants only start/stop of that one instance plus regional DescribeInstances (AWS requires Resource `*`
   for DescribeInstances). This is a **runtime operator**, not a provisioning administrator; use the existing
   admin for initial infrastructure, IAM and snapshot management. Do not attach AdministratorAccess to it.
   Prefer console access or temporary credentials; create an access key only if a later authorized workflow needs one.
2. Create the `horizon-discord` Lambda execution role with [lambda-trust.json](lambda-trust.json) and
   [lambda-policy.json](lambda-policy.json), with placeholders replaced. Precreate its CloudWatch log group,
   retention 7 days. The policy deliberately does not grant CreateLogGroup, arbitrary EC2, PassRole or IAM access.
   Use this role in Lambda; never put IAM user access keys into Lambda environment variables.
3. Create a Discord application and bot in the developer portal. Record its application ID and public key,
   guild ID and exact admin role ID. Invite with `applications.commands` (bot scope only if required by the
   selected install flow), without Administrator permission. No privileged gateway intents are required.
4. At a later, explicitly authorized deployment step, hand the bot token and any necessary temporary AWS
   credentials to the agent through **T3 `request_secret`**, never chat, logs, committed files or screenshots.
   Public key and IDs are configuration, not secrets. A `secretRef` is single-use: consume it in the supported
   downstream tool; do not print it or substitute it into shell history. This task requests no secrets.
5. Package `lambda-discord/app.py` plus PyNaCl and its small native dependencies for Python 3.12 Linux and
   the selected Lambda architecture. Example offline package preparation on a matching Linux environment:

   ```sh
   python3 -m pip install --only-binary=:all: --platform manylinux2014_aarch64 \
     --implementation cp --python-version 3.12 --target build -r requirements.txt
   cp app.py build/
   (cd build && zip -r ../function.zip .)
   ```

   These commands are for future operator use, not run by this task. boto3/botocore are in the managed runtime.
   Pin resolved wheel versions and hashes before release. Use `app.handler`. Set environment:
   `DISCORD_PUBLIC_KEY`, `DISCORD_GUILD_ID`, `DISCORD_ADMIN_ROLE_ID`, `INSTANCE_ID`.
   The function uses us-west-1 explicitly. Synchronize time for signature freshness.
6. Create the Function URL with auth NONE. Add resource permissions for both `lambda:InvokeFunctionUrl`
   (condition `lambda:FunctionUrlAuthType = NONE`) and `lambda:InvokeFunction`
   (condition `lambda:InvokedViaFunctionUrl = true`) to principal `*`, scoped to this function only.
   Never make another Lambda endpoint public by reusing a wildcard function ARN.
   Set the URL as the application's Interactions Endpoint URL; Discord's signed PING must succeed.
7. Run `lambda-discord/register.py` only after authorization with the bot token injected privately as
   `DISCORD_BOT_TOKEN`, plus `DISCORD_APPLICATION_ID` and `DISCORD_GUILD_ID`.
   It bulk-replaces this application's guild command set with start/stop/status. Keep this app dedicated.
   `/stop` registers with default_member_permissions `0`; explicitly allow the selected admin role in
   Discord Server Settings → Integrations → command permissions. Runtime independently checks that role ID,
   even for a Discord administrator. Remove any unintended command permissions. No DMs are accepted.
8. Verify unauthorized signatures return 401, PING succeeds, commands acknowledge within Discord's three
   seconds, wrong guilds/roles cannot stop, and real start/stop/status work. The handler uses short SDK
   timeouts and no retries; Lambda cold starts and EC2 latency still need real validation. It does not send
   a deferred follow-up notification. `/status` reports EC2 state, not Minecraft readiness.

A five-minute freshness check limits replay lifetime; no durable replay cache is included. Repeated authentic
start/stop commands can repeat EC2 requests, but target only the fixed instance. No user-supplied instance IDs,
region, address or IAM policy are accepted. The registration token is not required by the runtime handler.

## Local verification and remaining work

See [TESTING.md](TESTING.md) for the exact commands and results from this change. Local unit tests never import
an active AWS client or contact Discord. They use generated test signing keys, mock EC2 and mock systemctl.
No deployment, IAM changes, real registration, account login, ARM compilation, EBS formatting or game launch
was performed. Real credentials and the explicit acceptance gates above are required before production use.

Sources reviewed: repository `docs/hosting.md`, `docs/leaf-mods/PROXY-FORWARDING.md`, `horizon-client` and
`horizon-mods` Cargo manifests, release workflow, and server engine/supervisor/control implementation;
[Wasmtime platform support](https://docs.wasmtime.dev/stability-platform-support.html),
[Geyser setup](https://geysermc.org/wiki/geyser/setup/), and
[Floodgate setup](https://geysermc.org/wiki/floodgate/setup/). Public documentation was read; no AWS or Discord
service API was called. All prices remain estimates for user verification.
