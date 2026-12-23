<!-- Generated from crates/horizon-server/src (the help text, config::TEMPLATE, api::ROUTES) by reference.rs; a test fails when this file is out of date. Update it with: HORIZON_WRITE_DOCS=1 cargo test -p horizon-server reference -->
# Server reference

Everything `horizon-server` offers a host or a tool: its commands, every `server.toml` key and the control API. How to host: [hosting.md](../hosting.md); the design: [server.md](../server.md); stability and versions: [stability.md](stability.md).

## Commands

`horizon-server help` prints:

```text
horizon-server: host a Horizon (Minecraft Java Edition 26.3) server

Usage: horizon-server [--dir DIR] <command>

  init        Set up a server here: the EULA, the world, the port, who may join (asks, or takes flags:
              --eula --world NAME --seed SEED --port N --whitelist/--no-whitelist --player NAME... --op NAME
              --offline --yes)
  run         Run the server in the foreground; type console commands, Ctrl-C stops it cleanly. It
              restarts the game if it crashes.
  start       Run the server in the background (its output goes to logs/supervisor.log)
  stop, restart
  status [--json]
              Up or not, TPS, MSPT, players, RAM and CPU
  cmd COMMAND...
              Run a console command on the running server and print what it answers
  report [SECONDS]
              Record a performance report for SECONDS (default 60): where the ticks' time goes,
              entities, chunks, network, memory; saved in reports/ (JSON and text, no player data)
  logs [-f] [-n N]
              The last N lines of the log (default 50); -f follows it
  console     Attach to the running server: its log as it happens, TPS, MSPT, players and RAM at the
              top, and a command line for console commands; Ctrl-D detaches
  mcp         An MCP server on stdin and stdout, for an AI agent to run and moderate the server
              (players, kick, ban, whitelist, logs, events, backups, settings, restart...)
  backup [NAME]
              Zip the world and the settings into backups/ (a running server saves first and stays up)
  backups [--json]
              List the backups
  restore BACKUP [--dimension ID] [--yes]
              Put a backup's world in place (the current one is kept in backups/); a running
              server restarts with it. --dimension (like minecraft:the_nether) brings back only
              that dimension and leaves the rest of the world as it is
  service install|uninstall|print [--system]
              Start the server at boot or login: a systemd unit on Linux (--system: for every user,
              with sudo), a launchd agent on macOS, a task at logon on Windows
  panel       A one-time login link for the web panel ([panel] in server.toml; 127.0.0.1:8130 by
              default)
  update [--check [--json]] [--version TAG] [--timeout SECONDS]
              Install the newest release (checked against GitHub's SHA-256), back up the world and
              restart on it; goes back by itself if the game isn't up within the timeout (300 s).
              --archive FILE --version NAME installs an archive you have
  rollback    Back to the release used before the update
  config [--json]
              The settings in server.toml
  config set KEY=VALUE... [--json]
              Change settings (for example world.difficulty=hard server.max_players=10), checked first;
              a running server takes the difficulty, default game mode and whitelist at once, the rest
              at its next start
  import FILE Write server.toml from a vanilla server.properties
  op NAME, deop NAME
  whitelist on|off|list, whitelist add|remove NAME
              Who may join (on the running server, or in the files when it is stopped)
  players [--json]
              Who is online, the operators, the whitelist and the bans
  kick NAME [REASON], ban NAME [REASON], pardon NAME, ban-ip ADDRESS|NAME [REASON], pardon-ip ADDRESS
              Moderate the running server (vanilla's commands, as from its console)

  --dir DIR   The server folder (default: the current folder)

Settings live in server.toml; the server writes server.properties from it before every start.
```

## `server.toml`

Horizon server settings (docs/server.md). The server writes them into server.properties before every start: edit this file, not that one. Unknown keys are refused. `horizon-server init` writes this file with these defaults; `horizon-server config set SECTION.KEY=VALUE` changes it.

### `[server]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `motd` | `"A Minecraft Server"` | `motd` | the line under the server's name in the server list |
| `port` | `25565` | `server-port` | the port players connect to |
| `bind` | `""` | `server-ip` | listen on every address, or only on this one (server-ip) |
| `max_players` | `20` | `max-players` | how many players can be online at once |
| `allow_end` | `true` | `allow-end` | false prevents portal entry into the End; leaving it remains allowed |
| `forwarding_mode` | `"none"` | `forwarding-mode` | "velocity" requires authenticated modern forwarding on every login |
| `forwarding_secret_file` | `""` | `forwarding-secret-file` | relative to server directory; use Velocity's forwarding.secret |
| `forwarding_secret` | `""` | `forwarding-secret` | inline alternative; set exactly one secret source in velocity mode |
| `online_mode` | `true` | `online-mode` | check players' Minecraft accounts (false: anyone joins under any name) |
| `whitelist` | `true` | `white-list` | only whitelisted players and operators can join |
| `enforce_whitelist` | `false` | `enforce-whitelist` | kick online players taken off the whitelist |
| `view_distance` | `10` | `view-distance` | chunks sent around each player |
| `simulation_distance` | `10` | `simulation-distance` | chunks around each player where mobs, crops and redstone tick |
| `max_view_distance` | `0` | `horizon-max-view-distance` | past view_distance, saved chunks only, up to this (never generated; 0: off) |
| `admin_feedback_to_ops` | `true` | `horizon-admin-feedback-to-ops` | operators see each other's commands ([name: ...], vanilla); false: only the log |

### `[world]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `name` | `"world"` | `level-name` | the world folder |
| `seed` | `""` | `level-seed` | empty: a random seed on the first start |
| `game_mode` | `"survival"` | `gamemode` | survival, creative, adventure or spectator |
| `difficulty` | `"easy"` | `difficulty` | peaceful, easy, normal or hard |
| `hardcore` | `false` | `hardcore` | one life: a player who dies becomes a spectator |

### `[anticheat]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `anti_xray` | `true` | `horizon-anti-xray` | hide ores from joined players until an open face exposes them; the world keeps them |
| `anti_xray_ores` | `""` | `horizon-anti-xray-ores` | ores to hide, comma-separated; empty: the vanilla ores (coal to diamond, nether gold and quartz, ancient debris) |
| `anti_xray_block_entities` | `true` | `horizon-anti-xray-block-entities` | hide enclosed block entity update tags |
| `anti_xray_caves` | `false` | `horizon-anti-xray-caves` | underground a player cannot see (caves, lava, geodes, mineshafts) is sent as solid rock until it is about to come into view |
| `anti_xray_canonical_states` | `true` | `horizon-anti-xray-canonical-states` | chunk-data ESP: send fixed axes and canonical ages/levels (deepslate, kelp, vines, berries, beehives) so chunk age and player activity do not show |
| `cave_reveal_margin_sections` | `1` | `horizon-cave-reveal-margin-sections` | sections of margin past the visible underground that are sent real (1 to 4; 1 = 16 blocks) |
| `anti_xray_mask_y` | `-64` | `horizon-anti-xray-mask-y` | Y-mask (superseded by anti_xray_depth; -64 = off): every section whose top is at or below this y is sent as deepslate (no block entities); -64 turns it off |
| `anti_xray_clear_y` | `16` | `horizon-anti-xray-clear-y` | a player below this y is sent the real blocks below the mask near them (stays until 2 blocks above) |
| `anti_xray_visgraph` | `false` | `horizon-anti-xray-visgraph` | section visibility graph (vanilla VisGraph idea): underground sections the player has no face-connected path to are sent as rock |
| `vis_margin` | `2` | `horizon-vis-margin` | sections always sent real around the player (1 to 4) |
| `vis_lookahead` | `3` | `horizon-vis-lookahead` | sections revealed ahead of a player moving faster than ~1 block/tick (0 to 6; 0 = off) |
| `anti_xray_hide_ores` | `true` | `horizon-anti-xray-hide-ores` | an ore, ancient debris, chest or spawner with no open face is sent as its host stone |
| `anti_xray_depth` | `true` | `horizon-anti-xray-depth` | Donut-style: chunks farther than anti_xray_depth_distance blocks are sent with everything deeper than anti_xray_depth_keep below the surface as solid rock (caves and ores vanish); resent real when you approach |
| `anti_xray_depth_distance` | `40` | `horizon-anti-xray-depth-distance` | blocks (16 to 256) from the player inside which terrain is real |
| `anti_xray_depth_keep` | `3` | `horizon-anti-xray-depth-keep` | blocks below the top solid block that stay real in far chunks |
| `anti_xray_reveal_radius` | `3` | `horizon-anti-xray-reveal-radius` | an enclosed masked ore, spawner or container this close (blocks) to a player is shown |
| `entity_cull_distance` | `48` | `horizon-entity-cull-distance` | entities farther than this (blocks, horizontal) from a player are not sent; 0 sends everything |
| `entity_cull_vertical` | `24` | `horizon-entity-cull-vertical` | and, when player and entity are both underground, farther than this vertically |
| `entity_cull_hysteresis` | `4` | `horizon-entity-cull-hysteresis` | blocks: a hidden entity must come this much inside the distance to be shown, so the edge does not flicker |
| `protect_explosions` | `true` | `horizon-protect-explosions` | explosions (TNT, creepers, crystals, beds/anchors, wither, fireballs, minecarts) do not break blocks in the protected zone |
| `protect_environment` | `true` | `horizon-protect-environment` | fire and fluids (lava, water) spreading from outside do not enter the protected zone |
| `protect_zone` | `"minecraft:overworld,-46,50,-78,14,320,-18;minecraft:overworld,-838,55,1994,-714,125,2120;minecraft:overworld,-1142,71,-2178,-1018,137,-2058;minecraft:the_nether,382,35,-337,492,110,-223;minecraft:overworld,1794,51,2306,1902,120,2416"` | `horizon-protect-zone` | `;`-separated dimension,minX,minY,minZ,maxX,maxY,maxZ (the spawn zone, the Winter, Spring, Summer and Autumn temples); "" turns zone protection off |
| `protect_buffer` | `8` | `horizon-protect-buffer` | blocks around the zone where pistons and dispensers also do nothing |
| `anti_xray_clear_radius` | `2` | `horizon-anti-xray-clear-radius` | diamond radius (|dx|+|dz| <= r chunks; 2 = 13 chunks) around such a player that are sent real; the rest are re-hidden |
| `anti_esp_entities` | `true` | `horizon-anti-esp-entities` | hide occluded non-player entities |
| `anti_esp` | `true` | `horizon-anti-esp` | no player is sent to someone who cannot see it through walls (vanilla's own hints are kept) |
| `timer` | `"setback"` | `horizon-anticheat-timer` | game-speed (timer) check |
| `phase` | `"setback"` | `horizon-anticheat-phase` | walking through blocks |
| `click_tp` | `"setback"` | `horizon-anticheat-click-tp` | teleporting to a clicked spot |
| `no_fall` | `"setback"` | `horizon-anticheat-no-fall` | claiming not to fall |
| `flight` | `"setback"` | `horizon-anticheat-flight` | flying without permission |
| `speed` | `"setback"` | `horizon-anticheat-speed` | moving faster than allowed |
| `spider` | `"setback"` | `horizon-anticheat-spider` | climbing plain walls |
| `jesus` | `"setback"` | `horizon-anticheat-jesus` | walking on water |
| `step` | `"setback"` | `horizon-anticheat-step` | stepping up too high |
| `elytra` | `"setback"` | `horizon-anticheat-elytra` | elytra speed and rockets |
| `vehicle` | `"setback"` | `horizon-anticheat-vehicle` | boat and minecart movement |
| `anti_knockback` | `"log"` | `horizon-anticheat-anti-knockback` | taking less knockback than due |

### `[anti_seed]`

Movement checks: "setback" puts the player back where they were, "log" only writes the server log, "kick" is read as "log". Bedrock players (Floodgate UUIDs or the Geyser client brand) are never set back. no_fall = "setback" uses server-derived ground state for fall damage. Secret seeds against seed crackers, for chunks generated after a switch goes on; old chunks never change.

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `hashed_seed` | `false` | `horizon-anti-seed-hashed-seed` | send a random hashed seed at login; slightly moves client biome colour blending |
| `structures` | `false` | `horizon-anti-seed-structures` | secret structure placement; an existing world's structures stop continuing into new chunks |
| `strongholds` | `false` | `horizon-anti-seed-strongholds` | secret stronghold rings; leave off on an existing world, or eyes of ender lead to new rings |
| `end_pillars` | `false` | `horizon-anti-seed-end-pillars` | secret End pillars and gateway order; ignored if the End is already generated |
| `features` | `false` | `horizon-anti-seed-features` | a secret seed per decoration feature (ores, trees, dungeons, wells) |
| `bedrock` | `false` | `horizon-anti-seed-bedrock` | secret bedrock patterns |

### `[leaf]`

Leaf SMP: spawner variety, season temples and the mace / netherite-armor limits. World-generation keys (spawner_*, temple_*) only affect chunks generated after the server starts with them.

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `spawner_variety` | `true` | `horizon-leaf-spawner-variety` | natural dungeon spawners are re-rolled with spawner_mix (mineshaft and fortress spawners stay vanilla) |
| `spawner_mix` | `"zombie=20,skeleton=20,spider=15,creeper=12,enderman=8,witch=8,slime=10,blaze=7"` | `horizon-leaf-spawner-mix` | entity=weight, comma-separated; blaze=0 for none |
| `temples` | `true` | `horizon-leaf-temples` | four season temples (spring NW, summer NE, fall SE, winter SW of the origin), coordinates in leaf-temples.txt |
| `temple_min_distance` | `1500` | `horizon-leaf-temple-min-distance` | blocks from the origin (0,0) |
| `temple_max_distance` | `4000` | `horizon-leaf-temple-max-distance` | blocks from the origin (0,0); the farthest a temple may be |
| `temple_respawn_seconds` | `60` | `horizon-leaf-temple-respawn-seconds` | guardian spawner delay; the winter boss uses five times this |
| `temple_winter_boss` | `"minecraft:warden"` | `horizon-leaf-temple-winter-boss` | or "minecraft:iron_golem" |
| `item_limits` | `true` | `horizon-leaf-item-limits` | no one can craft or smith the mace or netherite armor; found ones are removed (admin-tagged ones survive) |
| `netherite_armor` | `"delete"` | `horizon-leaf-netherite-armor` | untagged netherite armor: "delete" or "downgrade" (to diamond) |
| `admin_maces` | `1` | `horizon-leaf-admin-maces` | how many admin maces /leafadmin givemace may ever issue |
| `admin_netherite_sets` | `1` | `horizon-leaf-admin-netherite-sets` | how many admin netherite armor sets /leafadmin givenetherite may ever issue |
| `item_sweep_ticks` | `40` | `horizon-leaf-item-sweep-ticks` | how often (ticks) the sweep looks through inventories, containers, drops and frames |
| `mob_cap_per_chunk` | `200` | `horizon-leaf-mob-cap` | most despawnable mobs in one chunk (a lag guard, once a second); the newest go first. Natural-spawn caps stay vanilla |
| `persistent_mob_cap_per_chunk` | `512` | `horizon-leaf-persistent-mob-cap` | most persistent (name-tagged, placed, summoned) mobs in one chunk, counted apart so a breeze cannon keeps its breezes |
| `item_cap_per_chunk` | `200` | `horizon-leaf-item-cap` | most dropped item entities in one chunk |

### `[properties]`

Any other server.properties key, spelled as vanilla spells it, for example: spawn-protection = 16

### `[engine]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `path` | `""` |  | the game program; empty: the one installed beside horizon-server |
| `resources` | `""` |  | the prepared game files; empty: resources/ here, else the usual places |
| `restart_on_crash` | `true` |  | start the game again when it crashes |
| `low_memory` | `false` |  | true: no transparent huge pages, ~60 MB less idle for ~1 % more tick time |

### `[backups]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `every` | `"6h"` |  | automatic backups while the server runs: 30m, 6h, 1d...; "0" turns them off |
| `keep` | `12` |  | automatic backups kept (backups made by hand are never deleted) |

### `[updates]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `keep` | `1` |  | other releases kept by updates, besides the one in use and the one rollback goes to |

### `[panel]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `bind` | `"127.0.0.1:8130"` |  | the web panel: this computer only, or a tailnet address (100.x); "" turns it off |
| `allow_public` | `false` |  | true lets bind be any address; never put the panel on the open internet |

### `[api]`

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `bind` | `""` |  | the control API: "" a free port on 127.0.0.1; or a fixed one, like 127.0.0.1:8131 or a tailnet address |
| `token` | `""` |  | its token (16 characters or more); "" a new random one at every start |
| `allow_public` | `false` |  | true lets bind be any address; the token is then all that guards the server |

### `[discord]`

Post the chat, joins, leaves and deaths to a Discord channel, drawn like the in-game chat (docs/hosting.md)

| Key | Default | In `server.properties` | What it does |
| --- | --- | --- | --- |
| `webhook` | `""` |  | the channel's webhook URL (a secret: anyone with it can post there); "" off |
| `events` | `["chat", "join", "leave", "death"]` |  | what is posted; "kick" too if you like |
| `enabled` | `true` |  | false pauses it and keeps the webhook |

## Control API (`/api/v1`)

HTTP and JSON on 127.0.0.1. A running server writes its address and a random token to `.horizon/api.json`, readable only by its own user; every request sends `Authorization: Bearer <token>` and a `Host` that is that address. Errors answer `{"error": "..."}` with 400, 401, 403, 404, 405 or 409. The web panel uses the same routes with its session.

| Method | Path | Takes | Answers | What it does |
| --- | --- | --- | --- | --- |
| `GET` | `/api/v1/status` | nothing | `phase`, `version`, `pid`, `uptime_seconds`, `engine_pid`, `engine_uptime_seconds`, `crashes`, `last_crash`, `sample` (TPS, MSPT, players, RAM, CPU), `update` | How the server does |
| `GET` | `/api/v1/metrics` | `?since=T` (seconds since 1970) | `{"samples": [...]}`: one a second, the last 10 minutes | The samples taken after T, for graphs |
| `GET` | `/api/v1/logs` | `?since=N` | `{"next": N, "lines": [...]}` | The log lines after the Nth (the last 2000 are kept) |
| `GET` | `/api/v1/events` | `?since=N` (or `Last-Event-ID`), `?types=join,leave,kick,chat,chat_filtered,death,log,phase` (all by default) | with `Accept: text/event-stream`, server-sent events as they happen (`id`, `event`: the type, `data`: JSON); otherwise `{"next": N, "events": [...]}` | Log lines, the supervisor's phase, and the game's joins, leaves, kicks, chat, messages the chat filter refused (`chat_filtered`, without their text) and deaths (the last 2000 kept) |
| `POST` | `/api/v1/command` | `{"line": "<one command>"}` | the lines the command logged | Run a console command on the running game |
| `POST` | `/api/v1/stop` | nothing | `{"ok": true}` | Stop the game and the supervisor |
| `POST` | `/api/v1/restart` | nothing | `{"ok": true}` | Restart the game |
| `GET` | `/api/v1/backups` | nothing | `{"backups": [{"name", "bytes"}]}` | List the backups |
| `POST` | `/api/v1/backups` | `{"name": "..."}` (optional) | `{"name": "<file>"}` | Back up now (a running game saves first and stays up) |
| `DELETE` | `/api/v1/backups` | `?name=<file>` (the full name `backups` lists) | `{"name": "<file>"}` | Delete a backup |
| `GET` | `/api/v1/backups/download` | `?name=<file>` | the zip | Download a backup |
| `POST` | `/api/v1/restore` | `{"name": "<backup>", "dimension": "minecraft:the_nether"}` (`dimension` optional) | `{"name": "<backup>", "dimension": "<id>" or null}` | Restart the game with that backup's world, or only one dimension of it (what it replaces is kept in backups/) |
| `POST` | `/api/v1/update` | `{"tag": "...", "timeout": seconds}` (both optional) | `{"ok": true}`; `status` says how it went (`update`) | Restart on that installed release, or download the newest first; goes back if the game isn't up within the timeout |
| `GET` | `/api/v1/metrics/prometheus` | nothing | the latest sample as Prometheus text: `horizon_up`, `horizon_tps`, `horizon_mspt{stat}`, `horizon_players_online`, `horizon_memory_rss_bytes`... | Metrics for a monitoring tool to scrape |
| `GET` | `/api/v1/players` | nothing | `online` (name, uuid, address, ping_ms, position, op_level), `max_players`, `ops`, `whitelist` (`enabled`, `players`), `bans`, `ip_bans` (with reason, source, created, expires) | Who is online, and vanilla's lists |
| `POST` | `/api/v1/players/kick` | `{"name", "reason"}` (reason optional) | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Kick an online player |
| `POST` | `/api/v1/players/ban` | `{"name", "reason"}` (reason optional) | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Ban a player (kicked if online) |
| `POST` | `/api/v1/players/pardon` | `{"name"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Lift a player's ban |
| `POST` | `/api/v1/players/ban-ip` | `{"ip", "reason"}`, or `{"name"}` of an online player | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Ban an address (its players are kicked) |
| `POST` | `/api/v1/players/pardon-ip` | `{"ip"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Lift an address's ban |
| `POST` | `/api/v1/players/op` | `{"name"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Make a player an operator (op-permission-level) |
| `POST` | `/api/v1/players/deop` | `{"name"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Make a player no longer an operator |
| `POST` | `/api/v1/whitelist` | `{"enabled": bool}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Turn the whitelist on or off |
| `POST` | `/api/v1/whitelist/add` | `{"name"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Whitelist a player |
| `POST` | `/api/v1/whitelist/remove` | `{"name"}` | `{"changed": bool, "output": [...]}`: whether the list (or who is online) changed, and the console's lines | Take a player off the whitelist (kicked if enforce-whitelist) |
| `GET` | `/api/v1/config` | nothing | `{"config": {...}}`: server.toml's settings by section (`api.token` hidden) | The settings |
| `PATCH` | `/api/v1/config` | `{"changes": {"world.difficulty": "hard", ...}}` | `saved`, `applied` (taken by the running game at once), `restart` (from the next start), `running` | Change settings as `config set` does; not `engine.*`, `panel.*`, `api.*`, nor RCON, query or management keys |
| `POST` | `/api/v1/panel/login` | nothing | `{"url": "..."}` | A one-time login link for the web panel (with the token only, not from the panel) |
