# Gateway configuration contract

Do not copy live or slot configuration. Stage new, version-pinned official artifacts and freshly generated secrets.
Generate each version's default configuration in a fresh offline staging directory, then apply these settings.
Review each generated schema against the version's official documentation; do not silently ignore unknown keys.

| Process | Listener | Upstream | Authentication |
| --- | --- | --- | --- |
| ViaProxy | 0.0.0.0:25565 TCP | 127.0.0.1:25566, target 26.3 | Authenticate Java accounts at this outer boundary; use the tested frontend-auth path, never blanket offline mode |
| Velocity | 127.0.0.1:25566 TCP | Horizon 127.0.0.1:25567 | modern forwarding; offline inner listener only reachable by trusted local proxies |
| Horizon | 127.0.0.1:25567 TCP | — | offline backend, mandatory Velocity HMAC forwarding |
| Geyser Standalone | 0.0.0.0:19132 TCP/UDP; 19133 UDP | 127.0.0.1:25566 | Floodgate on Velocity, Xbox authentication enabled |

Velocity: set `online-mode = false`, `player-info-forwarding-mode = "modern"`,
`forwarding-secret-file = "forwarding.secret"`; configure `[servers]` with `horizon = "127.0.0.1:25567"`
and `try = ["horizon"]`. Set its bind to `127.0.0.1:25566`. Install Floodgate-Velocity in
`/srv/horizon/velocity/plugins/`. Configure Floodgate's `username-prefix: "."` and
`send-floodgate-data: true`. Copy its generated key.pem to Geyser's working directory.
Set Geyser's `auth-type: floodgate`, Java address/port to the inner Velocity listener, and:

```yaml
bedrock:
  address: 0.0.0.0
  port: 19132
  webrtc-port: 19133
  transport: both
```

Current Geyser versions may name the Java section `java` instead of `remote`; use the generated schema.
NetherNet also needs signaling on TCP 19132. Without HTTPS, clients may show a trust-on-first-use prompt.
Optional later HTTPS reverse proxy: TCP 443, valid DNS certificate, and corresponding signaling configuration.
No HTTPS proxy or certificate issuance is automated here.

ViaProxy must support both Java 1.21.11 frontend and the pinned Horizon 26.3 backend.
No generic YAML is provided for its version-dependent authentication switches: select a pinned release,
validate `--nogui` and its default config, and test real Java login. If the installed ViaProxy cannot
validate Java frontend accounts while forwarding to the offline Velocity listener, **do not expose it**.
The existing forwarding fixture proves protocol identity forwarding, not real account authentication.
This is an explicit deployment gate, not permission to turn authentication off.

Protect all keys and configs with mode 0600, owner horizon. Keep all processes under the same trusted
horizon account; this design does not isolate a compromised proxy from the world or forwarding keys.
Explicitly whitelist Java UUIDs and Floodgate identities after verifying their UUID and dot prefix.
Never whitelist a Bedrock name by resolving it as a Java account.

References: [Geyser setup](https://geysermc.org/wiki/geyser/setup/),
[Floodgate setup](https://geysermc.org/wiki/floodgate/setup/),
[Velocity forwarding](https://docs.papermc.io/velocity/player-information-forwarding/),
and the repository's `docs/leaf-mods/PROXY-FORWARDING.md`.
