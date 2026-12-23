//! `server.toml`, the one file an owner edits (docs/server.md, section 4).
//!
//! It has typed sections for what owners change and `[properties]` for any other vanilla key. Before every
//! start the supervisor writes them into `server.properties`, which the game reads exactly as vanilla's
//! server does; what the game changes there itself (`/whitelist on`) is copied back afterwards.

use horizon_server_files::{
    java_properties::{Properties, date_string, now_millis},
    properties::{DIFFICULTIES, GAME_MODES, ServerProperties, SystemEntropy},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub const FILE: &str = "server.toml";
pub const PROPERTIES: &str = "server.properties";

/// What `init` writes: every typed setting, with vanilla 26.3's defaults and what it means.
pub const TEMPLATE: &str = r##"# Horizon server settings (docs/server.md). The server writes them into server.properties before
# every start: edit this file, not that one.

[server]
motd = "A Minecraft Server"  # the line under the server's name in the server list
port = 25565                 # the port players connect to
bind = ""                    # listen on every address, or only on this one (server-ip)
max_players = 20             # how many players can be online at once
allow_end = true            # false prevents portal entry into the End; leaving it remains allowed
forwarding_mode = "none"    # "velocity" requires authenticated modern forwarding on every login
forwarding_secret_file = "" # relative to server directory; use Velocity's forwarding.secret
forwarding_secret = ""      # inline alternative; set exactly one secret source in velocity mode
online_mode = true           # check players' Minecraft accounts (false: anyone joins under any name)
whitelist = true             # only whitelisted players and operators can join
enforce_whitelist = false    # kick online players taken off the whitelist
view_distance = 10           # chunks sent around each player
simulation_distance = 10     # chunks around each player where mobs, crops and redstone tick
max_view_distance = 0        # past view_distance, saved chunks only, up to this (never generated; 0: off)
admin_feedback_to_ops = true # operators see each other's commands ([name: ...], vanilla); false: only the log

[world]
name = "world"               # the world folder
seed = ""                    # empty: a random seed on the first start
game_mode = "survival"       # survival, creative, adventure or spectator
difficulty = "easy"          # peaceful, easy, normal or hard
hardcore = false             # one life: a player who dies becomes a spectator

[anticheat]
# Movement checks: "setback" puts the player back where they were, "log" only writes the
# server log, "kick" is read as "log". Bedrock players (Floodgate UUIDs or the Geyser client
# brand) are never set back. no_fall = "setback" uses server-derived ground state for fall damage.
anti_xray = true             # hide ores from joined players until an open face exposes them; the world keeps them
anti_xray_ores = ""          # ores to hide, comma-separated; empty: the vanilla ores (coal to diamond, nether gold and quartz, ancient debris)
anti_xray_block_entities = true # hide enclosed block entity update tags
anti_xray_caves = false      # underground a player cannot see (caves, lava, geodes, mineshafts) is sent as solid rock until it is about to come into view
anti_xray_canonical_states = true # chunk-data ESP: send fixed axes and canonical ages/levels (deepslate, kelp, vines, berries, beehives) so chunk age and player activity do not show
cave_reveal_margin_sections = 1 # sections of margin past the visible underground that are sent real (1 to 4; 1 = 16 blocks)
anti_xray_mask_y = -64       # Y-mask (superseded by anti_xray_depth; -64 = off): every section whose top is at or below this y is sent as deepslate (no block entities); -64 turns it off
anti_xray_clear_y = 16       # a player below this y is sent the real blocks below the mask near them (stays until 2 blocks above)
anti_xray_visgraph = false   # section visibility graph (vanilla VisGraph idea): underground sections the player has no face-connected path to are sent as rock
vis_margin = 2               # sections always sent real around the player (1 to 4)
vis_lookahead = 3            # sections revealed ahead of a player moving faster than ~1 block/tick (0 to 6; 0 = off)
anti_xray_hide_ores = true   # an ore, ancient debris, chest or spawner with no open face is sent as its host stone
anti_xray_depth = true       # Donut-style: chunks farther than anti_xray_depth_distance blocks are sent with everything deeper than anti_xray_depth_keep below the surface as solid rock (caves and ores vanish); resent real when you approach
anti_xray_depth_distance = 40 # blocks (16 to 256) from the player inside which terrain is real
anti_xray_depth_keep = 3     # blocks below the top solid block that stay real in far chunks
anti_xray_reveal_radius = 3  # an enclosed masked ore, spawner or container this close (blocks) to a player is shown
entity_cull_distance = 48    # entities farther than this (blocks, horizontal) from a player are not sent; 0 sends everything
entity_cull_vertical = 24    # and, when player and entity are both underground, farther than this vertically
entity_cull_hysteresis = 4   # blocks: a hidden entity must come this much inside the distance to be shown, so the edge does not flicker
protect_explosions = true    # explosions (TNT, creepers, crystals, beds/anchors, wither, fireballs, minecarts) do not break blocks in the protected zone
protect_environment = true   # fire and fluids (lava, water) spreading from outside do not enter the protected zone
protect_zone = "minecraft:overworld,-46,50,-78,14,320,-18;minecraft:overworld,-838,55,1994,-714,125,2120;minecraft:overworld,-1142,71,-2178,-1018,137,-2058;minecraft:the_nether,382,35,-337,492,110,-223;minecraft:overworld,1794,51,2306,1902,120,2416" # `;`-separated dimension,minX,minY,minZ,maxX,maxY,maxZ (the spawn zone, the Winter, Spring, Summer and Autumn temples); "" turns zone protection off
protect_buffer = 8           # blocks around the zone where pistons and dispensers also do nothing
anti_xray_clear_radius = 2   # diamond radius (|dx|+|dz| <= r chunks; 2 = 13 chunks) around such a player that are sent real; the rest are re-hidden
anti_esp_entities = true     # hide occluded non-player entities
anti_esp = true              # no player is sent to someone who cannot see it through walls (vanilla's own hints are kept)
timer = "setback"            # game-speed (timer) check
phase = "setback"            # walking through blocks
click_tp = "setback"         # teleporting to a clicked spot
no_fall = "setback"          # claiming not to fall
flight = "setback"           # flying without permission
speed = "setback"            # moving faster than allowed
spider = "setback"           # climbing plain walls
jesus = "setback"            # walking on water
step = "setback"             # stepping up too high
elytra = "setback"           # elytra speed and rockets
vehicle = "setback"          # boat and minecart movement
anti_knockback = "log"       # taking less knockback than due

# Secret seeds against seed crackers, for chunks generated after a switch goes on; old chunks never change.
[anti_seed]
hashed_seed = false          # send a random hashed seed at login; slightly moves client biome colour blending
structures = false           # secret structure placement; an existing world's structures stop continuing into new chunks
strongholds = false          # secret stronghold rings; leave off on an existing world, or eyes of ender lead to new rings
end_pillars = false          # secret End pillars and gateway order; ignored if the End is already generated
features = false             # a secret seed per decoration feature (ores, trees, dungeons, wells)
bedrock = false              # secret bedrock patterns

# Leaf SMP: spawner variety, season temples and the mace / netherite-armor limits. World-generation keys
# (spawner_*, temple_*) only affect chunks generated after the server starts with them.
[leaf]
spawner_variety = true       # natural dungeon spawners are re-rolled with spawner_mix (mineshaft and fortress spawners stay vanilla)
spawner_mix = "zombie=20,skeleton=20,spider=15,creeper=12,enderman=8,witch=8,slime=10,blaze=7" # entity=weight, comma-separated; blaze=0 for none
temples = true               # four season temples (spring NW, summer NE, fall SE, winter SW of the origin), coordinates in leaf-temples.txt
temple_min_distance = 1500   # blocks from the origin (0,0)
temple_max_distance = 4000   # blocks from the origin (0,0); the farthest a temple may be
farlands_inner_radius = 0    # Farlands terrain ring starts where max(|x|,|z|) reaches this (blocks); 0 turns it off. Leaf v2 (4000x4000 map): 1500
farlands_outer_radius = 0    # ring ends here (blocks); must be >= the inner radius. Leaf v2: 2000. Only affects chunks generated after start
temple_respawn_seconds = 60  # guardian spawner delay; the winter boss uses five times this
temple_winter_boss = "minecraft:warden" # or "minecraft:iron_golem"
item_limits = true           # no one can craft or smith the mace or netherite armor; found ones are removed (admin-tagged ones survive)
netherite_armor = "delete"   # untagged netherite armor: "delete" or "downgrade" (to diamond)
admin_maces = 1              # how many admin maces /leafadmin givemace may ever issue
admin_netherite_sets = 1     # how many admin netherite armor sets /leafadmin givenetherite may ever issue
item_sweep_ticks = 40        # how often (ticks) the sweep looks through inventories, containers, drops and frames
mob_cap_per_chunk = 200      # most despawnable mobs in one chunk (a lag guard, once a second); the newest go first. Natural-spawn caps stay vanilla
persistent_mob_cap_per_chunk = 512 # most persistent (name-tagged, placed, summoned) mobs in one chunk, counted apart so a breeze cannon keeps its breezes
item_cap_per_chunk = 200     # most dropped item entities in one chunk

# Any other server.properties key, spelled as vanilla spells it, for example:
# spawn-protection = 16
[properties]

[engine]
path = ""                    # the game program; empty: the one installed beside horizon-server
resources = ""               # the prepared game files; empty: resources/ here, else the usual places
restart_on_crash = true      # start the game again when it crashes
low_memory = false           # true: no transparent huge pages, ~60 MB less idle for ~1 % more tick time

[backups]
every = "6h"                 # automatic backups while the server runs: 30m, 6h, 1d...; "0" turns them off
keep = 12                    # automatic backups kept (backups made by hand are never deleted)

[updates]
keep = 1                     # other releases kept by updates, besides the one in use and the one rollback goes to

[panel]
bind = "127.0.0.1:8130"      # the web panel: this computer only, or a tailnet address (100.x); "" turns it off
allow_public = false         # true lets bind be any address; never put the panel on the open internet

[api]
bind = ""                    # the control API: "" a free port on 127.0.0.1; or a fixed one, like 127.0.0.1:8131 or a tailnet address
token = ""                   # its token (16 characters or more); "" a new random one at every start
allow_public = false         # true lets bind be any address; the token is then all that guards the server

# Post the chat, joins, leaves and deaths to a Discord channel, drawn like the in-game chat (docs/hosting.md)
[discord]
webhook = ""                 # the channel's webhook URL (a secret: anyone with it can post there); "" off
events = ["chat", "join", "leave", "death"]   # what is posted; "kick" too if you like
enabled = true               # false pauses it and keeps the webhook

# Leaf's own anticheat is `[anticheat]` (the keys below it in this file). Upstream Horizon's (docs/anticheat.md) is OFF
# here, so two systems never judge the same move; the section is `[upstream_anticheat]` and when present it is on: `combat` drops attacks no vanilla client sends and
# `ground` the false ground claims of a no-fall or a walk on water; both kick, and ban at the second kick.
# timer and prediction only write logs/anticheat.log until they're trusted. To change it:
# [upstream_anticheat]
# enabled = true             # false: the server checks only what vanilla's checks
# alerts = true              # tell online operators (alert_level = 2) in their chat; the console always is
# log = "logs/anticheat.log" # every flag, one line each
# [upstream_anticheat.timer] # a sped-up game: more client ticks than the server's clock allows
# enabled = true             # false turns this check off
# setback = 2                # the violation level from which the player is sent back; 0: never
# alert = 5
# kick = 20
# decay = 0.02               # violation level lost each second
# ban_after = 0              # the kick (counting this check's earlier ones) that bans instead; 0: never

# The chat filter (docs/chat-filter.md) is on: a message, sign, anvil name or book title with a hate slur reaches
# nobody, the sender is told, and logs/chat-filter.log keeps it for operators. To change it:
# [chat_filter]
# enabled = true             # false: players' text goes out as they wrote it
# mute_after = 2             # the hit (within window_minutes) that mutes for mute_minutes; 0: never
# tempban_after = 3          # the hit that bans for tempban_hours; 0: never
# words_file = ""            # your own list, in the format of the built-in one; "": the built-in list
"##;

/// Each typed setting: its section, its name, and the vanilla key it writes.
pub(crate) const TYPED: [(&str, &str, &str); 81] = [
    ("server", "motd", "motd"),
    ("server", "port", "server-port"),
    ("server", "bind", "server-ip"),
    ("server", "max_players", "max-players"),
    ("server", "online_mode", "online-mode"),
    ("server", "allow_end", "allow-end"),
    ("server", "forwarding_mode", "forwarding-mode"),
    ("server", "forwarding_secret", "forwarding-secret"),
    ("server", "forwarding_secret_file", "forwarding-secret-file"),
    ("server", "whitelist", "white-list"),
    ("server", "enforce_whitelist", "enforce-whitelist"),
    ("server", "view_distance", "view-distance"),
    ("server", "simulation_distance", "simulation-distance"),
    ("server", "max_view_distance", "horizon-max-view-distance"),
    (
        "server",
        "admin_feedback_to_ops",
        "horizon-admin-feedback-to-ops",
    ),
    ("world", "name", "level-name"),
    ("world", "seed", "level-seed"),
    ("world", "game_mode", "gamemode"),
    ("world", "difficulty", "difficulty"),
    ("world", "hardcore", "hardcore"),
    ("anticheat", "timer", "horizon-anticheat-timer"),
    ("anticheat", "phase", "horizon-anticheat-phase"),
    ("anticheat", "click_tp", "horizon-anticheat-click-tp"),
    ("anticheat", "no_fall", "horizon-anticheat-no-fall"),
    ("anticheat", "flight", "horizon-anticheat-flight"),
    ("anticheat", "speed", "horizon-anticheat-speed"),
    ("anticheat", "spider", "horizon-anticheat-spider"),
    ("anticheat", "jesus", "horizon-anticheat-jesus"),
    ("anticheat", "step", "horizon-anticheat-step"),
    ("anticheat", "elytra", "horizon-anticheat-elytra"),
    ("anticheat", "vehicle", "horizon-anticheat-vehicle"),
    (
        "anticheat",
        "anti_knockback",
        "horizon-anticheat-anti-knockback",
    ),
    ("anticheat", "anti_xray", "horizon-anti-xray"),
    ("anticheat", "anti_xray_ores", "horizon-anti-xray-ores"),
    ("anticheat", "anti_esp", "horizon-anti-esp"),
    (
        "anticheat",
        "anti_esp_entities",
        "horizon-anti-esp-entities",
    ),
    (
        "anticheat",
        "anti_xray_block_entities",
        "horizon-anti-xray-block-entities",
    ),
    ("anticheat", "anti_xray_caves", "horizon-anti-xray-caves"),
    ("anticheat", "anti_xray_canonical_states", "horizon-anti-xray-canonical-states"),
    (
        "anticheat",
        "cave_reveal_margin_sections",
        "horizon-cave-reveal-margin-sections",
    ),
    ("anticheat", "anti_xray_mask_y", "horizon-anti-xray-mask-y"),
    ("anticheat", "anti_xray_clear_y", "horizon-anti-xray-clear-y"),
    ("anticheat", "anti_xray_clear_radius", "horizon-anti-xray-clear-radius"),
    ("anticheat", "anti_xray_visgraph", "horizon-anti-xray-visgraph"),
    ("anticheat", "vis_margin", "horizon-vis-margin"),
    ("anticheat", "vis_lookahead", "horizon-vis-lookahead"),
    ("anticheat", "anti_xray_hide_ores", "horizon-anti-xray-hide-ores"),
    ("anticheat", "anti_xray_depth", "horizon-anti-xray-depth"),
    ("anticheat", "anti_xray_depth_distance", "horizon-anti-xray-depth-distance"),
    ("anticheat", "anti_xray_depth_keep", "horizon-anti-xray-depth-keep"),
    ("anticheat", "anti_xray_reveal_radius", "horizon-anti-xray-reveal-radius"),
    ("anticheat", "entity_cull_distance", "horizon-entity-cull-distance"),
    ("anticheat", "entity_cull_vertical", "horizon-entity-cull-vertical"),
    ("anticheat", "entity_cull_hysteresis", "horizon-entity-cull-hysteresis"),
    ("anticheat", "protect_explosions", "horizon-protect-explosions"),
    ("anticheat", "protect_environment", "horizon-protect-environment"),
    ("anticheat", "protect_zone", "horizon-protect-zone"),
    ("anticheat", "protect_buffer", "horizon-protect-buffer"),
    ("leaf", "spawner_variety", "horizon-leaf-spawner-variety"),
    ("leaf", "spawner_mix", "horizon-leaf-spawner-mix"),
    ("leaf", "temples", "horizon-leaf-temples"),
    ("leaf", "temple_min_distance", "horizon-leaf-temple-min-distance"),
    ("leaf", "temple_max_distance", "horizon-leaf-temple-max-distance"),
    ("leaf", "farlands_inner_radius", "horizon-leaf-farlands-inner-radius"),
    ("leaf", "farlands_outer_radius", "horizon-leaf-farlands-outer-radius"),
    ("leaf", "temple_respawn_seconds", "horizon-leaf-temple-respawn-seconds"),
    ("leaf", "temple_winter_boss", "horizon-leaf-temple-winter-boss"),
    ("leaf", "item_limits", "horizon-leaf-item-limits"),
    ("leaf", "netherite_armor", "horizon-leaf-netherite-armor"),
    ("leaf", "admin_maces", "horizon-leaf-admin-maces"),
    ("leaf", "admin_netherite_sets", "horizon-leaf-admin-netherite-sets"),
    ("leaf", "item_sweep_ticks", "horizon-leaf-item-sweep-ticks"),
    ("leaf", "mob_cap_per_chunk", "horizon-leaf-mob-cap"),
    ("leaf", "persistent_mob_cap_per_chunk", "horizon-leaf-persistent-mob-cap"),
    ("leaf", "item_cap_per_chunk", "horizon-leaf-item-cap"),
    ("anti_seed", "hashed_seed", "horizon-anti-seed-hashed-seed"),
    ("anti_seed", "structures", "horizon-anti-seed-structures"),
    ("anti_seed", "strongholds", "horizon-anti-seed-strongholds"),
    ("anti_seed", "end_pillars", "horizon-anti-seed-end-pillars"),
    ("anti_seed", "features", "horizon-anti-seed-features"),
    ("anti_seed", "bedrock", "horizon-anti-seed-bedrock"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub server: Server,
    #[serde(default)]
    pub world: World,
    #[serde(default)]
    pub properties: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pub engine: Engine,
    #[serde(default)]
    pub backups: Backups,
    #[serde(default)]
    pub updates: Updates,
    #[serde(default)]
    pub panel: Panel,
    #[serde(default)]
    pub anticheat: Anticheat,
    #[serde(default)]
    pub anti_seed: AntiSeed,
    #[serde(default)]
    pub leaf: Leaf,
    #[serde(default)]
    pub api: Api,
    /// Chat and players posted to a Discord channel (discord.rs).
    #[serde(default)]
    pub discord: crate::discord::Settings,
    /// Leaf: upstream's anticheat, OFF unless this section exists (Leaf's own is `[anticheat]`). The game
    /// reads it itself; written only when it isn't the default.
    #[serde(default, skip_serializing_if = "anticheat_default", rename = "upstream_anticheat")]
    pub upstream_anticheat: horizon_anticheat::Config,
    /// The game reads this section itself (docs/chat-filter.md); written only when it isn't the default.
    #[serde(default, skip_serializing_if = "chat_filter_default")]
    pub chat_filter: horizon_chat_filter::Config,
}

/// Leaf SMP rules: spawner variety, season temples, mace and netherite-armor limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Leaf {
    pub spawner_variety: bool,
    pub spawner_mix: String,
    pub temples: bool,
    pub temple_min_distance: u32,
    pub temple_max_distance: u32,
    pub farlands_inner_radius: u32,
    pub farlands_outer_radius: u32,
    pub temple_respawn_seconds: u32,
    pub temple_winter_boss: String,
    pub item_limits: bool,
    pub netherite_armor: String,
    pub admin_maces: u32,
    pub admin_netherite_sets: u32,
    pub item_sweep_ticks: u32,
    pub mob_cap_per_chunk: u32,
    pub persistent_mob_cap_per_chunk: u32,
    pub item_cap_per_chunk: u32,
}
impl Default for Leaf {
    fn default() -> Self {
        Self {
            spawner_variety: true,
            spawner_mix: "zombie=20,skeleton=20,spider=15,creeper=12,enderman=8,witch=8,slime=10,blaze=7".to_owned(),
            temples: true,
            temple_min_distance: 1500,
            temple_max_distance: 4000,
            farlands_inner_radius: 0,
            farlands_outer_radius: 0,
            temple_respawn_seconds: 60,
            temple_winter_boss: "minecraft:warden".to_owned(),
            item_limits: true,
            netherite_armor: "delete".to_owned(),
            admin_maces: 1,
            admin_netherite_sets: 1,
            item_sweep_ticks: 40,
            mob_cap_per_chunk: 200,
            persistent_mob_cap_per_chunk: 512,
            item_cap_per_chunk: 200,
        }
    }
}

/// Horizon's anti-cheat for joined players: what they are sent of hidden ores
/// and of other players.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Anticheat {
    pub timer: String,
    pub phase: String,
    pub click_tp: String,
    pub no_fall: String,
    pub flight: String,
    pub speed: String,
    pub spider: String,
    pub jesus: String,
    pub step: String,
    pub elytra: String,
    pub vehicle: String,
    pub anti_knockback: String,

    pub anti_xray: bool,
    /// Comma-separated ore names; empty for the vanilla list.
    pub anti_xray_ores: String,
    pub anti_esp: bool,
    pub anti_esp_entities: bool,
    pub anti_xray_block_entities: bool,
    pub anti_xray_caves: bool,
    pub anti_xray_canonical_states: bool,
    pub cave_reveal_margin_sections: u32,
    pub anti_xray_mask_y: i32,
    pub anti_xray_clear_y: i32,
    pub anti_xray_clear_radius: u32,
    pub anti_xray_visgraph: bool,
    pub vis_margin: u32,
    pub vis_lookahead: u32,
    pub anti_xray_hide_ores: bool,
    pub anti_xray_depth: bool,
    pub anti_xray_depth_distance: u32,
    pub anti_xray_depth_keep: u32,
    pub anti_xray_reveal_radius: u32,
    pub entity_cull_distance: u32,
    pub entity_cull_vertical: u32,
    pub entity_cull_hysteresis: u32,
    pub protect_explosions: bool,
    pub protect_environment: bool,
    pub protect_zone: String,
    pub protect_buffer: u32,
}

impl Default for Anticheat {
    fn default() -> Self {
        Self {
            timer: "setback".to_owned(),
            phase: "setback".to_owned(),
            click_tp: "setback".to_owned(),
            no_fall: "setback".to_owned(),
            flight: "setback".to_owned(),
            speed: "setback".to_owned(),
            spider: "setback".to_owned(),
            jesus: "setback".to_owned(),
            step: "setback".to_owned(),
            elytra: "setback".to_owned(),
            vehicle: "setback".to_owned(),
            anti_knockback: "log".to_owned(),
            anti_xray: true,
            anti_xray_ores: String::new(),
            anti_esp: true,
            anti_esp_entities: true,
            anti_xray_block_entities: true,
            anti_xray_caves: false,
            anti_xray_canonical_states: true,
            cave_reveal_margin_sections: 1,
            anti_xray_mask_y: -64,
            anti_xray_clear_y: 16,
            anti_xray_clear_radius: 2,
            anti_xray_visgraph: false,
            vis_margin: 2,
            vis_lookahead: 3,
            anti_xray_hide_ores: true,
            anti_xray_depth: true,
            anti_xray_depth_distance: 40,
            anti_xray_depth_keep: 3,
            anti_xray_reveal_radius: 3,
            entity_cull_distance: 48,
            entity_cull_vertical: 24,
            entity_cull_hysteresis: 4,
            protect_explosions: true,
            protect_environment: true,
            protect_zone: "minecraft:overworld,-46,50,-78,14,320,-18;minecraft:overworld,-838,55,1994,-714,125,2120;minecraft:overworld,-1142,71,-2178,-1018,137,-2058;minecraft:the_nether,382,35,-337,492,110,-223;minecraft:overworld,1794,51,2306,1902,120,2416".to_owned(),
            protect_buffer: 8,
        }
    }
}

/// Each switch only touches chunks generated after it goes on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AntiSeed {
    pub hashed_seed: bool,
    pub structures: bool,
    pub strongholds: bool,
    pub end_pillars: bool,
    pub features: bool,
    pub bedrock: bool,
}

/// The game reads this section itself too (docs/chat-filter.md).
fn chat_filter_default(c: &horizon_chat_filter::Config) -> bool {
    *c == horizon_chat_filter::Config::default()
}

fn anticheat_default(c: &horizon_anticheat::Config) -> bool {
    *c == horizon_anticheat::Config::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    pub motd: String,
    pub port: u16,
    pub bind: String,
    pub max_players: u32,
    pub online_mode: bool,
    pub allow_end: bool,
    pub forwarding_mode: String,
    pub forwarding_secret: String,
    pub forwarding_secret_file: String,
    pub whitelist: bool,
    pub enforce_whitelist: bool,
    pub view_distance: u32,
    pub simulation_distance: u32,
    /// Horizon's far ring (docs/hosting.md): saved chunks sent past `view_distance`, up to this; 0 is off.
    pub max_view_distance: u32,
    /// Whether operators get each other's command feedback (`[name: ...]`, vanilla's broadcastToAdmins);
    /// false leaves it to the console's log, so nobody in game sees an operator's commands.
    pub admin_feedback_to_ops: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct World {
    pub name: String,
    /// A number or any text (vanilla hashes text); empty for a random seed.
    #[serde(deserialize_with = "text_or_number")]
    pub seed: String,
    pub game_mode: String,
    pub difficulty: String,
    pub hardcore: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Engine {
    pub path: String,
    pub resources: String,
    pub restart_on_crash: bool,
    /// The game without transparent huge pages (docs/hosting.md): less memory, slightly slower ticks.
    pub low_memory: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panel {
    pub bind: String,
    pub allow_public: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8130".into(),
            allow_public: false,
        }
    }
}

impl Panel {
    /// Where the panel listens; `None` when it is off.
    pub fn address(&self) -> Result<Option<std::net::SocketAddr>, String> {
        listen_address("panel", &self.bind, self.allow_public, 8130)
    }
}

/// The control API's fixed address and token (docs/api/server.md); by default neither: a free port on
/// 127.0.0.1 and a random token, both written to `.horizon/api.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Api {
    pub bind: String,
    pub token: String,
    pub allow_public: bool,
}

impl Api {
    /// Where the API listens: `bind`, or a free port on 127.0.0.1.
    pub fn address(&self) -> Result<std::net::SocketAddr, String> {
        Ok(listen_address("api", &self.bind, self.allow_public, 8131)?
            .unwrap_or_else(|| (std::net::Ipv4Addr::LOCALHOST, 0).into()))
    }

    fn check(&self) -> Result<(), String> {
        self.address()?;
        let token = self.token.trim();
        if !token.is_empty() && (token.len() < 16 || token.chars().any(|c| !c.is_ascii_graphic())) {
            return Err(
                "api.token must be 16 characters or more, without spaces (or \"\": a random one)"
                    .into(),
            );
        }
        Ok(())
    }
}

/// A `bind` setting: `None` when empty; anything but this computer or the tailnet needs `allow_public`.
fn listen_address(
    what: &str,
    bind: &str,
    allow_public: bool,
    example_port: u16,
) -> Result<Option<std::net::SocketAddr>, String> {
    if bind.trim().is_empty() {
        return Ok(None);
    }
    let address: std::net::SocketAddr = bind.trim().parse().map_err(|_| {
        format!(
            "{what}.bind is \"{bind}\": use an address and a port, like 127.0.0.1:{example_port}"
        )
    })?;
    if !allow_public && !private(address.ip()) {
        return Err(format!(
            "{what}.bind is \"{bind}\": the {what} listens only on this computer (127.0.0.1) or a tailnet \
             address (100.64.0.0/10, fd7a:115c:a1e0::/48); reach it from elsewhere over Tailscale or SSH"
        ));
    }
    Ok(Some(address))
}

/// Loopback, or a Tailscale address: reachable only from this computer or the owner's tailnet.
pub fn private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_loopback() || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0]
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backups {
    pub every: String,
    pub keep: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Updates {
    /// Releases kept in `releases/` after an update besides the one in use and the one `rollback` goes
    /// back to (crate::update::Install::prune).
    pub keep: u32,
}

impl Default for Updates {
    fn default() -> Self {
        Self { keep: 1 }
    }
}

impl Default for Server {
    fn default() -> Self {
        Self {
            motd: "A Minecraft Server".into(),
            port: 25565,
            bind: String::new(),
            max_players: 20,
            online_mode: true,
            allow_end: true,
            forwarding_mode: "none".into(),
            forwarding_secret: String::new(),
            forwarding_secret_file: String::new(),
            whitelist: true,
            enforce_whitelist: false,
            view_distance: 10,
            simulation_distance: 10,
            max_view_distance: 0,
            admin_feedback_to_ops: true,
        }
    }
}
impl Default for World {
    fn default() -> Self {
        Self {
            name: "world".into(),
            seed: String::new(),
            game_mode: "survival".into(),
            difficulty: "easy".into(),
            hardcore: false,
        }
    }
}
impl Default for Engine {
    fn default() -> Self {
        Self {
            path: String::new(),
            resources: String::new(),
            restart_on_crash: true,
            low_memory: false,
        }
    }
}

impl Default for Backups {
    fn default() -> Self {
        Self {
            every: "6h".into(),
            keep: 12,
        }
    }
}

fn text_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Seed {
        Text(String),
        Number(i64),
    }
    Ok(match Seed::deserialize(d)? {
        Seed::Text(s) => s,
        Seed::Number(n) => n.to_string(),
    })
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        config.check()?;
        Ok(config)
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("{}: {e} (run `horizon-server init` first)", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn check(&self) -> Result<(), String> {
        let w = &self.world;
        if !GAME_MODES.contains(&w.game_mode.as_str()) {
            return Err(format!(
                "world.game_mode is \"{}\": use {}",
                w.game_mode,
                GAME_MODES.join(", ")
            ));
        }
        if !DIFFICULTIES.contains(&w.difficulty.as_str()) {
            return Err(format!(
                "world.difficulty is \"{}\": use {}",
                w.difficulty,
                DIFFICULTIES.join(", ")
            ));
        }
        if w.name.is_empty() || w.name.contains(['/', '\\']) || w.name == ".." {
            return Err(format!(
                "world.name \"{}\" must be a folder name, without slashes",
                w.name
            ));
        }
        if !["delete", "downgrade"].contains(&self.leaf.netherite_armor.as_str()) {
            return Err(format!("leaf.netherite_armor is \"{}\": use delete or downgrade", self.leaf.netherite_armor));
        }
        if !["minecraft:warden", "minecraft:iron_golem"].contains(&self.leaf.temple_winter_boss.as_str()) {
            return Err(format!("leaf.temple_winter_boss is \"{}\": use minecraft:warden or minecraft:iron_golem", self.leaf.temple_winter_boss));
        }
        crate::backup::interval(&self.backups.every)?;
        self.panel.address()?;
        self.api.check()?;
        self.discord.check()?;
        self.upstream_anticheat.check()?;
        self.chat_filter.check()?;
        if self.server.port == 0 {
            return Err("server.port must be a port number from 1 to 65535".into());
        }
        if let Some((section, field, key)) =
            TYPED.iter().find(|t| self.properties.contains_key(t.2))
        {
            return Err(format!(
                "[properties] sets {key}: set {section}.{field} instead"
            ));
        }
        Ok(())
    }

    /// The vanilla keys and values this configuration sets, typed settings first.
    pub fn vanilla(&self) -> Vec<(String, String)> {
        let table = toml::Table::try_from(self).expect("a configuration is a table");
        let mut out: Vec<(String, String)> = TYPED
            .iter()
            .map(|(section, field, key)| {
                ((*key).to_owned(), property_text(&table[*section][*field]))
            })
            .collect();
        out.extend(
            self.properties
                .iter()
                .map(|(k, v)| (k.clone(), property_text(v))),
        );
        out
    }

    /// Writes this configuration into `server.properties`, keeping the keys it doesn't set. Returns what it
    /// wrote, for [`sync_back`].
    pub fn write_properties(&self, dir: &Path) -> std::io::Result<Vec<(String, String)>> {
        let path = dir.join(PROPERTIES);
        let mut properties = read_properties(&path).unwrap_or_default();
        let written = self.vanilla();
        for (key, value) in &written {
            properties.put(key, value.clone());
        }
        let text = properties.store(
            Some("Minecraft server properties"),
            &date_string(now_millis()),
            false,
        );
        std::fs::write(path, text)?;
        Ok(written)
    }

    /// A configuration from a vanilla `server.properties`: typed settings from their keys, and every other
    /// key the file sets to something other than vanilla's default under `[properties]`.
    pub fn import(source: &Properties) -> Result<Self, String> {
        let parsed = ServerProperties::new(source.clone(), &mut SystemEntropy::default())?;
        let defaults = ServerProperties::new(Properties::default(), &mut SystemEntropy::default())?;
        let mut table = toml::Table::try_from(Self::default()).map_err(|e| e.to_string())?;
        for (section, field, key) in TYPED {
            let (Some(text), Some(slot)) = (
                parsed.raw.get(key),
                table
                    .get_mut(section)
                    .and_then(|s| s.as_table_mut())
                    .and_then(|s| s.get_mut(field)),
            ) else {
                continue;
            };
            if let Some(value) = typed_value(text, slot) {
                *slot = value;
            }
        }
        let mut extra = toml::Table::new();
        let mut keys: Vec<&String> = source.map.keys().collect();
        keys.sort();
        for key in keys {
            let value = parsed.raw.get(key).unwrap_or_default();
            if TYPED.iter().any(|t| t.2 == key) || defaults.raw.get(key) == Some(value) {
                continue;
            }
            extra.insert(key.clone(), loose_value(value));
        }
        table.insert("properties".into(), toml::Value::Table(extra));
        let config: Self = table.try_into().map_err(|e| e.to_string())?;
        config.check()?;
        Ok(config)
    }
}

/// `server.toml` for a configuration: the template's comments with this configuration's values.
pub fn render(config: &Config) -> String {
    let mut doc: toml_edit::DocumentMut = TEMPLATE.parse().expect("the template parses");
    let table = toml::Table::try_from(config).expect("a configuration is a table");
    for (section, field, _) in TYPED {
        set(&mut doc, section, field, &table[section][field]);
    }
    for (key, value) in &config.properties {
        set(&mut doc, "properties", key, value);
    }
    for (section, field) in [
        ("engine", "path"),
        ("engine", "resources"),
        ("engine", "restart_on_crash"),
        ("engine", "low_memory"),
        ("backups", "every"),
        ("backups", "keep"),
        ("updates", "keep"),
        ("panel", "bind"),
        ("panel", "allow_public"),
        ("api", "bind"),
        ("api", "token"),
        ("api", "allow_public"),
    ] {
        set(&mut doc, section, field, &table[section][field]);
    }
    let mut text = doc.to_string();
    for section in ["upstream_anticheat", "chat_filter"] {
        if let Some(settings) = table.get(section) {
            let mut only = toml::Table::new();
            only.insert(section.into(), settings.clone());
            text.push('\n');
            text.push_str(&toml::to_string(&only).expect("a section's settings are a table"));
        }
    }
    text
}

/// After the game stopped: copies into `server.toml` the keys it wrote that the game changed in
/// `server.properties` (`/whitelist on` stores `white-list`), keeping the owner's comments. Returns the keys
/// copied.
pub fn sync_back(dir: &Path, written: &[(String, String)]) -> Result<Vec<String>, String> {
    let Ok(now) = read_properties(&dir.join(PROPERTIES)) else {
        return Ok(Vec::new());
    };
    let changed: Vec<(&str, &str)> = written
        .iter()
        .filter_map(|(key, value)| {
            now.get(key)
                .filter(|v| v != value)
                .map(|v| (key.as_str(), v))
        })
        .collect();
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let defaults = toml::Table::try_from(Config::default()).map_err(|e| e.to_string())?;
    for (key, value) in &changed {
        match TYPED.iter().find(|t| t.2 == *key) {
            Some((section, field, _)) => {
                if let Some(v) = typed_value(value, &defaults[*section][*field]) {
                    set(&mut doc, section, field, &v);
                }
            }
            None => set(&mut doc, "properties", key, &loose_value(value)),
        }
    }
    let updated = doc.to_string();
    Config::parse(&updated)?;
    std::fs::write(&path, updated).map_err(|e| e.to_string())?;
    Ok(changed.iter().map(|(k, _)| (*k).to_owned()).collect())
}

/// Sets one typed setting in `server.toml` (`whitelist on`), keeping the owner's comments.
pub fn update(dir: &Path, section: &str, field: &str, value: toml::Value) -> Result<(), String> {
    update_all(dir, &[(section.to_owned(), field.to_owned(), value)])
}

/// Sets settings in `server.toml`, keeping the owner's comments; nothing is written unless the result is
/// a valid configuration.
pub fn update_all(dir: &Path, changes: &[(String, String, toml::Value)]) -> Result<(), String> {
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    for (section, field, value) in changes {
        set(&mut doc, section, field, value);
    }
    let updated = doc.to_string();
    Config::parse(&updated)?;
    std::fs::write(&path, updated).map_err(|e| e.to_string())
}

pub fn read_properties(path: &Path) -> Result<Properties, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Properties::load_file(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Sets one value in a TOML document, keeping the comment after the old value.
fn set(doc: &mut toml_edit::DocumentMut, section: &str, key: &str, value: &toml::Value) {
    let Some(table) = doc
        .entry(section)
        .or_insert_with(toml_edit::table)
        .as_table_mut()
    else {
        return;
    };
    let mut new = match value {
        toml::Value::String(s) => toml_edit::value(s.as_str()),
        toml::Value::Integer(n) => toml_edit::value(*n),
        toml::Value::Float(f) => toml_edit::value(*f),
        toml::Value::Boolean(b) => toml_edit::value(*b),
        other => toml_edit::value(other.to_string()),
    };
    if let (Some(old), Some(v)) = (
        table.get(key).and_then(|i| i.as_value()),
        new.as_value_mut(),
    ) {
        *v.decor_mut() = old.decor().clone();
    }
    match table.get_mut(key) {
        Some(item) => *item = new,
        None => {
            table.insert(key, new);
        }
    }
}

/// How a TOML value reads in server.properties.
fn property_text(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A server.properties value as the TOML type of `like`.
fn typed_value(text: &str, like: &toml::Value) -> Option<toml::Value> {
    Some(match like {
        toml::Value::Boolean(_) => toml::Value::Boolean(text.eq_ignore_ascii_case("true")),
        toml::Value::Integer(_) => toml::Value::Integer(text.trim().parse().ok()?),
        _ => toml::Value::String(text.to_owned()),
    })
}

/// A server.properties value for `[properties]`: a boolean or a number when it reads back the same.
pub fn loose_value(text: &str) -> toml::Value {
    match text {
        "true" => toml::Value::Boolean(true),
        "false" => toml::Value::Boolean(false),
        _ => match text.parse::<i64>() {
            Ok(n) if n.to_string() == text => toml::Value::Integer(n),
            _ => toml::Value::String(text.to_owned()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn properties(pairs: &[(&str, &str)]) -> Properties {
        let mut p = Properties::default();
        for (k, v) in pairs {
            p.put(k, (*v).to_owned());
        }
        p
    }

    #[test]
    fn template_is_the_default() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
        assert_eq!(render(&Config::default()), TEMPLATE);
    }

    #[test]
    fn the_chat_filter_is_on_unless_its_section_turns_it_off() {
        assert!(Config::default().chat_filter.enabled);
        assert!(!TEMPLATE.lines().any(|l| l.trim() == "[chat_filter]"));
        let text =
            format!("{TEMPLATE}\n[chat_filter]\nmute_after = 3\nwords_file = \"slurs.txt\"\n");
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.chat_filter.mute_after, 3);
        assert_eq!(Config::parse(&render(&c)).unwrap(), c);
        // The game reads the same section from the same file.
        assert_eq!(
            horizon_chat_filter::Config::from_server_toml(&text).unwrap(),
            c.chat_filter
        );
        let off = Config::parse(&format!("{TEMPLATE}\n[chat_filter]\nenabled = false\n")).unwrap();
        assert!(!off.chat_filter.enabled);
        assert_eq!(Config::parse(&render(&off)).unwrap(), off);
        assert!(Config::parse("[chat_filter]\nmute = 2\n").is_err());
    }

    #[test]
    fn upstream_anticheat_is_read_from_its_own_section() {
        assert!(Config::default().upstream_anticheat.enabled);
        assert!(!TEMPLATE.lines().any(|l| l.trim() == "[upstream_anticheat]"));
        let text =
            format!("{TEMPLATE}\n[upstream_anticheat]\nenabled = true\n[upstream_anticheat.timer]\nkick = 20\n");
        let c = Config::parse(&text).unwrap();
        assert!(c.upstream_anticheat.enabled);
        assert_eq!(c.upstream_anticheat.timer.kick, 20.0);
        let off = Config::parse(&format!("{TEMPLATE}\n[upstream_anticheat]\nenabled = false\n")).unwrap();
        assert!(!off.upstream_anticheat.enabled);
        assert_eq!(Config::parse(&render(&off)).unwrap(), off);
        // The game reads the same section from the same file.
        assert_eq!(
            horizon_anticheat::Config::from_server_toml_section(&text, "upstream_anticheat").unwrap(),
            c.upstream_anticheat
        );
        assert_eq!(Config::parse(&render(&c)).unwrap(), c);
        assert!(Config::parse("[upstream_anticheat]\nenable = true\n").is_err());
        assert!(Config::parse("[upstream_anticheat.timer]\nalert = -1\n").is_err());
    }

    #[test]
    fn defaults_are_vanilla() {
        // Every typed default is what vanilla 26.3 writes for a missing key.
        let vanilla =
            ServerProperties::new(Properties::default(), &mut SystemEntropy::default()).unwrap();
        // Leaf's own sections (`[anticheat]`, `[leaf]`, `[anti_seed]`) are on by default (that is their point), so they are not vanilla-like.
        let leaf_keys: Vec<&str> = TYPED
            .iter()
            .filter(|(section, _, _)| !matches!(*section, "server" | "world"))
            .map(|(_, _, key)| *key)
            .collect();
        for (key, value) in Config::default().vanilla() {
            if leaf_keys.contains(&key.as_str()) {
                continue;
            }
            // Horizon's own, which vanilla doesn't have: their defaults behave as vanilla does
            // (the far ring off, operators told of each other's commands).
            if key.starts_with("horizon-") {
                let vanilla_like = if key == "horizon-admin-feedback-to-ops" {
                    "true"
                } else {
                    "0"
                };
                assert_eq!(value, vanilla_like, "{key}");
                continue;
            }
            assert_eq!(vanilla.raw.get(&key), Some(value.as_str()), "{key}");
        }
    }

    #[test]
    fn import_keeps_what_differs() {
        let source = properties(&[
            ("motd", "Hello"),
            ("server-port", "25600"),
            ("white-list", "false"),
            ("gamemode", "1"),
            ("level-seed", "12345"),
            ("spawn-protection", "0"),
            ("allow-flight", "false"),
            ("rate-limit", "10"),
        ]);
        let c = Config::import(&source).unwrap();
        assert_eq!(c.server.motd, "Hello");
        assert_eq!(c.server.port, 25600);
        assert!(!c.server.whitelist);
        assert_eq!(c.world.game_mode, "creative");
        assert_eq!(c.world.seed, "12345");
        // allow-flight=false is vanilla's default: dropped.
        assert_eq!(
            c.properties,
            BTreeMap::from([
                ("rate-limit".to_owned(), toml::Value::Integer(10)),
                ("spawn-protection".to_owned(), toml::Value::Integer(0)),
            ])
        );
        let text = render(&c);
        assert!(text.contains("spawn-protection = 0"), "{text}");
        assert!(text.contains("port = 25600"), "{text}");
        assert_eq!(Config::parse(&text).unwrap(), c);
    }

    #[test]
    fn the_panel_stays_private() {
        let panel = |bind: &str, allow_public| Panel {
            bind: bind.into(),
            allow_public,
        };
        assert!(panel("127.0.0.1:8130", false).address().unwrap().is_some());
        assert!(panel("[::1]:8130", false).address().unwrap().is_some());
        assert!(
            panel("100.101.102.103:8130", false)
                .address()
                .unwrap()
                .is_some()
        );
        assert!(
            panel("[fd7a:115c:a1e0::1]:8130", false)
                .address()
                .unwrap()
                .is_some()
        );
        assert_eq!(panel("", false).address().unwrap(), None);
        assert!(panel("0.0.0.0:8130", false).address().is_err());
        assert!(panel("100.128.0.1:8130", false).address().is_err());
        assert!(panel("192.168.1.2:8130", false).address().is_err());
        assert!(panel("192.168.1.2:8130", true).address().unwrap().is_some());
        assert!(panel("localhost", false).address().is_err());
    }

    #[test]
    fn seed_may_be_a_number() {
        let c = Config::parse("[world]\nseed = -42\n").unwrap();
        assert_eq!(c.world.seed, "-42");
    }

    #[test]
    fn rejects_mistakes() {
        assert!(Config::parse("[world]\ngame_mode = \"creatve\"\n").is_err());
        assert!(Config::parse("[server]\nprot = 1\n").is_err());
        assert!(Config::parse("[properties]\nmotd = \"x\"\n").is_err());
        assert!(Config::parse("[world]\nname = \"../x\"\n").is_err());
    }

    #[test]
    fn writes_properties_and_syncs_back() {
        let dir =
            std::env::temp_dir().join(format!("horizon-server-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Config::default();
        c.properties
            .insert("spawn-protection".into(), toml::Value::Integer(0));
        std::fs::write(dir.join(FILE), render(&c)).unwrap();
        std::fs::write(dir.join(PROPERTIES), "rcon.port=25576\nmotd=old\n").unwrap();
        let written = c.write_properties(&dir).unwrap();
        let p = read_properties(&dir.join(PROPERTIES)).unwrap();
        assert_eq!(p.get("motd"), Some("A Minecraft Server"));
        assert_eq!(p.get("rcon.port"), Some("25576"), "other keys are kept");
        assert_eq!(p.get("spawn-protection"), Some("0"));
        // The game turns the whitelist off and changes spawn protection.
        let mut p = p;
        p.put("white-list", "false".into());
        p.put("spawn-protection", "4".into());
        std::fs::write(dir.join(PROPERTIES), p.store(None, "date", false)).unwrap();
        let mut changed = sync_back(&dir, &written).unwrap();
        changed.sort();
        assert_eq!(changed, ["spawn-protection", "white-list"]);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(
            text.contains("whitelist = false             # only whitelisted"),
            "the comment stays: {text}"
        );
        let back = Config::parse(&text).unwrap();
        assert!(!back.server.whitelist);
        assert_eq!(back.properties["spawn-protection"], toml::Value::Integer(4));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
