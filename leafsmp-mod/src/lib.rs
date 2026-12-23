//! Leaf SMP server mod. Gameplay state is one atomically replaced storage value.
// Disabled for the lifesteal build, never registered: challenges, ranks, the market and referrals
// in social. Leaf v2 Day 1 turns teleport (/tpa) and waypoint (/waypoint, /warp) ON; ranks stay off until Week 2. They stay compiled so an old config and old state still load, hence the dead code.
#![allow(dead_code)]
use horizon_mod_sdk::{
    server::{
        BlockPos, GameMode, InventorySlot, ItemStack, Killer, Player, Registration, ServerMod, level,
        players::{self, BossBar, BossBarColor, BossBarDivision},
    },
    storage,
};
use serde::{Deserialize, Serialize};
mod antifarm;
mod challenges;
mod eliminate;
mod exitspawn;
mod hmac;
mod ranks;
mod journeyman;
mod juice;
mod kit;
mod linked;
mod menu;
mod graves;
mod newbie;
mod shrine;
mod social;
mod spawnguy;
mod spawnzone;
mod story;
mod teleport;
mod temples;
mod waypoint;
mod welcome;
use challenges::{ChallengeRuntime, ChallengeState, Challenges};
use eliminate::{Eliminated, Hearts};
use juice::Juice;
use menu::Ui;
use antifarm::KillRec;
use shrine::Shrine;
use social::{Market, Referral, Social};
use spawnguy::Guy;
use spawnzone::SpawnZone;
use story::StoryState;
use teleport::{Teleport, TpState};
use waypoint::Waypoints;
use std::collections::{BTreeMap, BTreeSet};

const SEASONS: [&str; 4] = ["winter", "summer", "fall", "spring"];
/// How a player uses a gem: F (swap hands) or a double tap of sneak.
const TRIGGERS: [&str; 6] = ["swap", "swap_hands", "double_sneak", "both", "sneak_swap", "smart"];
/// Whether the swap-hands key fires the ability under `mode`. "smart" and "sneak_swap" need Shift + F so plain F
/// stays the vanilla offhand swap; the legacy modes fire on plain F and leave Shift + F to vanilla.
fn swap_fires(mode: &str, sneaking: bool) -> bool {
    match mode {
        "smart" | "sneak_swap" => sneaking,
        "swap" | "swap_hands" | "both" => !sneaking,
        _ => false,
    }
}
/// Whether a double tap of sneak fires the ability under `mode`.
fn double_sneak_fires(mode: &str) -> bool {
    matches!(mode, "double_sneak" | "both" | "smart")
}
/// The game's tick rate, not a setting: the altar countdown is in seconds.
const TICKS_PER_SECOND: u64 = 20;

fn default_alt_min_playtime() -> u64 {
    60
}
fn default_alt_drop_cooldown() -> u64 {
    60
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    juice: Juice,
    #[serde(default)]
    ui: Ui,
    /// XP teleport (`/leaf tp`); old configs without the section use defaults.
    #[serde(default)]
    teleport: Teleport,
    /// Protected spawn zone; old configs without the section use the defaults.
    #[serde(default)]
    spawn_zone: SpawnZone,
    /// The roaming Journeyman; old configs without the section use the defaults.
    #[serde(default)]
    journeyman: journeyman::Cfg,
    /// Weekly challenges; old configs without the section use the defaults.
    #[serde(default)]
    challenges: Challenges,
    /// Player market; old configs without the section use defaults.
    #[serde(default)]
    market: Market,
    /// Referrals and their reward choices.
    #[serde(default)]
    referral: Referral,
    /// First-join cutscene and `/story`; old configs without the section use the defaults (on).
    #[serde(default)]
    story: story::Story,
    /// Seasonal temples; old configs without the section use the defaults.
    #[serde(default)]
    temples: temples::Temples,
    /// Set when `[temples]` could not be read and the bundled defaults are in use.
    #[serde(skip)]
    temples_error: Option<String>,
    /// Supporter ranks, homes and the Frostwalk buff; old configs without the section use the defaults.
    #[serde(default)]
    ranks: ranks::Ranks,
    /// Minutes of online time a first join is protected from PvP (0 = off). Unset: the legacy
    /// `[newbie_protection]` table, else 10. Read through `join_minutes()`.
    #[serde(default)]
    join_protection_minutes: Option<f64>,
    /// true: every join grants it again (off by default, so relogging cannot be used to escape fights).
    #[serde(default)]
    join_protection_every_join: bool,
    /// Legacy table, still accepted.
    #[serde(default)]
    newbie_protection: Option<newbie::NewbieProtection>,
    /// Death gravestones; old configs without the section use the defaults.
    #[serde(default)]
    graves: graves::Graves,
    shard_min: i32,
    shard_max: i32,
    #[serde(default = "default_full_power")]
    full_power_shards: i32,
    #[serde(default)]
    gameplay: Gameplay,
    #[serde(default = "default_item_models")]
    item_models: BTreeMap<String, ItemModel>,
    shard_start: i32,
    shards_lost_on_death: i32,
    shards_per_consumption: i32,
    /// Hearts, elimination, the Spawn Guy, the farm guard and the Season Shrine; see `eliminate::Hearts`.
    #[serde(default)]
    hearts: Hearts,
    /// Old key, no longer used: `hearts.health_per_heart` replaced it. Still read so an old config loads.
    #[serde(default)]
    health_per_negative_shard: f64,
    shard_item: String,
    shard_drop_count: u32,
    /// Anti alt-farming: minutes a player must have played before their deaths drop shards.
    #[serde(default = "default_alt_min_playtime")]
    alt_min_playtime_minutes: u64,
    /// Anti alt-farming: minutes of victim playtime between drops to the same killer.
    #[serde(default = "default_alt_drop_cooldown")]
    alt_drop_cooldown_minutes: u64,
    gem_item: String,
    /// Permission level (0 to 4) that may spawn and cancel altars.
    admin_permission_level: u8,
    altar_block: String,
    altar_duration_seconds: u64,
    #[serde(default)]
    altar_visuals: AltarVisuals,
    /// How often an active altar's countdown is written to disk.
    altar_save_interval_ticks: u64,
    /// How often the altar's boss bar is refreshed for each player.
    altar_bar_interval_ticks: u64,
    /// Durations scale by this percentage at 1 to 3 shards (full power is 4).
    weak_duration_percent: u64,
    /// Cooldowns scale by this percentage at 1 to 3 shards.
    weak_cooldown_percent: u64,
    winter_cooldown_seconds: u64,
    winter_radius: f64,
    winter_freeze_seconds: u64,
    #[serde(default = "default_frozen_damage_multiplier")]
    winter_frozen_damage_multiplier: f32,
    #[serde(default = "default_post_freeze_immunity_seconds")]
    winter_post_freeze_immunity_seconds: u64,
    winter_ice_seconds: u64,
    winter_ice_block: String,
    summer_cooldown_seconds: u64,
    summer_beam_range: f64,
    summer_beam_damage: f32,
    summer_buff_seconds: u64,
    fall_dash_charges: u32,
    fall_dash_speed: f64,
    fall_dash_lift: f64,
    fall_dash_cooldown_seconds: u64,
    spring_cooldown_seconds: u64,
    spring_build_seconds: u64,
    spring_wall_width: u32,
    spring_wall_height: u32,
    spring_wall_distance: u32,
    spring_bridge_width: u32,
    spring_bridge_length: u32,
    spring_shelter_width: u32,
    spring_shelter_depth: u32,
    spring_shelter_height: u32,
    spring_block: String,
    spring_regen_seconds: u64,
    /// Regeneration amplifier for the Spring gem (1 = Regeneration II).
    #[serde(default = "default_spring_regen_amplifier")]
    spring_regen_amplifier: u32,
    /// How far (blocks) the Spring wall can be aimed; it lands where you look.
    #[serde(default = "default_spring_wall_range")]
    spring_wall_range: u32,
    java_trigger: String,
    bedrock_trigger: String,
    bedrock_name_prefix: String,
    double_sneak_window_ticks: u64,
    team_max_size: usize,
    team_name_max_chars: usize,
}
fn default_full_power() -> i32 {
    4
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Gameplay {
    base_cooldown_seconds: u64,
    matching_gem_cooldown_percent: u64,
    reroll_cost: u32,
    winter_radius: f64,
    winter_slowness_seconds: u64,
    winter_slowness_amplifier: u32,
    summer_fire_resistance_seconds: u64,
    spring_regeneration_seconds: u64,
    spring_regeneration_amplifier: u32,
    /// Summer base: Speed for this long, after clearing Slowness.
    summer_speed_seconds: u64,
    summer_speed_amplifier: u32,
    /// Spring base: health points healed at once (2 per heart), Poison and
    /// Wither cleared, and Harming (magic damage) blocked for a short while.
    spring_instant_heal_points: u32,
    spring_harming_shield_seconds: u64,
    /// Fall base: no fall damage until this long after the next landing.
    fall_base_safe_landing_seconds: u64,
    use_sound: String,
    use_sound_volume: f32,
    use_sound_pitch: f32,
    particle_count: u32,
}
impl Default for Gameplay {
    fn default() -> Self {
        Self {
            base_cooldown_seconds: 60,
            matching_gem_cooldown_percent: 75,
            reroll_cost: 3,
            winter_radius: 4.0,
            winter_slowness_seconds: 2,
            winter_slowness_amplifier: 1,
            summer_fire_resistance_seconds: 8,
            spring_regeneration_seconds: 5,
            spring_regeneration_amplifier: 0,
            summer_speed_seconds: 4,
            summer_speed_amplifier: 0,
            spring_instant_heal_points: 6,
            spring_harming_shield_seconds: 3,
            fall_base_safe_landing_seconds: 3,
            use_sound: "minecraft:entity.player.levelup".into(),
            use_sound_volume: 0.7,
            use_sound_pitch: 1.2,
            particle_count: 24,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemModel {
    item_model: String,
    custom_model_data: f32,
}
fn default_item_models() -> BTreeMap<String, ItemModel> {
    let mut models = BTreeMap::new();
    models.insert(
        "leaf_shard".into(),
        ItemModel {
            item_model: "leafsmp:leaf_shard".into(),
            custom_model_data: 1001.0,
        },
    );
    for (i, season) in SEASONS.iter().enumerate() {
        for (prefix, base) in [("gem", 2001), ("altar_gem", 3001)] {
            let key = format!("{prefix}_{season}");
            models.insert(
                key.clone(),
                ItemModel {
                    item_model: format!("leafsmp:{key}"),
                    custom_model_data: (base + i) as f32,
                },
            );
        }
    }
    models
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AltarVisuals {
    beacon_height: u32,
    beacon_interval_ticks: u64,
    beacon_particle_count: u32,
    beacon_particle_spread: f32,
    marker_height: f64,
    marker_turn_degrees_per_second: f32,
    marker_bob_height: f64,
    marker_bob_period_seconds: f64,
    update_interval_ticks: u64,
    particle_count: u32,
    particle_spread: f32,
    particle_scale: f32,
    drop_particle_count: u32,
    drop_height: f64,
    drop_sound: String,
    drop_sound_volume: f32,
    drop_sound_pitch: f32,
    reminder_seconds: Vec<u64>,
    seasons: BTreeMap<String, AltarTheme>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AltarTheme {
    floor_block: String,
    pedestal_block: String,
    color: u32,
}
impl Default for AltarVisuals {
    fn default() -> Self {
        Self {
            beacon_height: 20,
            beacon_interval_ticks: 30,
            beacon_particle_count: 2,
            beacon_particle_spread: 0.15,
            marker_height: 1.5,
            marker_turn_degrees_per_second: 30.0,
            marker_bob_height: 0.15,
            marker_bob_period_seconds: 4.0,
            update_interval_ticks: 20,
            particle_count: 12,
            particle_spread: 1.2,
            particle_scale: 1.0,
            drop_particle_count: 64,
            drop_height: 2.0,
            drop_sound: "minecraft:entity.player.levelup".into(),
            drop_sound_volume: 1.0,
            drop_sound_pitch: 1.0,
            reminder_seconds: vec![1800, 600, 300, 60],
            seasons: [
                (
                    "winter",
                    "minecraft:packed_ice",
                    "minecraft:blue_ice",
                    0x80DFFF,
                ),
                (
                    "summer",
                    "minecraft:magma_block",
                    "minecraft:gold_block",
                    0xFFD040,
                ),
                (
                    "spring",
                    "minecraft:moss_block",
                    "minecraft:flowering_azalea",
                    0x70ED90,
                ),
                (
                    "fall",
                    "minecraft:orange_terracotta",
                    "minecraft:hay_block",
                    0xE07830,
                ),
            ]
            .into_iter()
            .map(|(s, f, p, c)| {
                (
                    s.into(),
                    AltarTheme {
                        floor_block: f.into(),
                        pedestal_block: p.into(),
                        color: c,
                    },
                )
            })
            .collect(),
        }
    }
}
impl AltarVisuals {
    fn valid(&self) -> bool {
        self.beacon_height <= 64
            && self.beacon_interval_ticks > 0
            && (1..=128).contains(&self.beacon_particle_count)
            && (0.0..=16.0).contains(&self.beacon_particle_spread)
            && self.marker_height.is_finite()
            && (1.0..=8.0).contains(&self.marker_height)
            && self.marker_turn_degrees_per_second.is_finite()
            && self.marker_bob_height.is_finite()
            && (0.0..=0.5).contains(&self.marker_bob_height)
            && self.marker_bob_period_seconds.is_finite()
            && self.marker_bob_period_seconds > 0.0
            && self.update_interval_ticks > 0
            && (1..=128).contains(&self.particle_count)
            && (1..=128).contains(&self.drop_particle_count)
            && self.drop_height.is_finite()
            && (1.0..=8.0).contains(&self.drop_height)
            && (0.0..=16.0).contains(&self.particle_spread)
            && (0.01..=4.0).contains(&self.particle_scale)
            && (0.0..=4.0).contains(&self.drop_sound_volume)
            && (0.5..=2.0).contains(&self.drop_sound_pitch)
            && !self.drop_sound.is_empty()
            && SEASONS.iter().all(|s| {
                self.seasons.get(*s).is_some_and(|t| {
                    !t.floor_block.is_empty() && !t.pedestal_block.is_empty() && t.color <= 0xFFFFFF
                })
            })
    }
}
fn default_spring_regen_amplifier() -> u32 {
    1
}
fn default_spring_wall_range() -> u32 {
    8
}
fn default_frozen_damage_multiplier() -> f32 {
    0.5
}
fn default_post_freeze_immunity_seconds() -> u64 {
    2
}
/// Where a death-produced Leaf Shard goes: to a different player who is online with a free slot, else the grave.
fn shard_goes_to_killer(killer: Option<&str>, victim: &str, killer_online: bool, has_room: bool) -> bool {
    killer.is_some_and(|k| k != victim) && killer_online && has_room
}
impl Config {
    fn join_minutes(&self) -> f64 {
        newbie::resolve_minutes(self.join_protection_minutes, self.newbie_protection.as_ref())
    }
    fn load() -> Result<Self, String> {
        let bytes = match storage::get("config.toml") {
            Some(bytes) => bytes,
            None => {
                let bytes = include_bytes!("../config.toml").to_vec();
                storage::set("config.toml", &bytes)?;
                bytes
            }
        };
        let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        Self::parse(text)
    }
    /// Parses and validates a config file. A broken `[temples]` section never takes the whole mod down: it
    /// falls back to the bundled temples defaults and records why in `temples_error`. Every other section
    /// stays strict.
    fn parse(text: &str) -> Result<Self, String> {
        let mut config: Self = match toml::from_str(text) {
            Ok(c) => c,
            Err(e) => {
                // A stale or broken [temples] section (an old schema, say) must not take the whole mod down:
                // use the bundled temples defaults, say why, and keep every strict check on the rest.
                let mut v: toml::Value = toml::from_str(text).map_err(|_| e.to_string())?;
                let had = v.as_table_mut().and_then(|t| t.remove("temples")).is_some();
                let mut c: Self = if had { v.try_into().map_err(|_| e.to_string())? } else { return Err(e.to_string()) };
                let why = e.to_string().lines().next().unwrap_or("").to_owned();
                eprintln!("[leafsmp] config.toml [temples] ignored, bundled defaults used: {why}");
                c.temples = temples::Temples::bundled();
                c.temples_error = Some(why);
                c
            }
        };
        config.temples.fill_defaults();
        if let Err(why) = config.temples.valid() {
            let why = why.lines().next().unwrap_or("").to_owned();
            eprintln!("[leafsmp] config.toml [temples] ignored, bundled defaults used: {why}");
            config.temples = temples::Temples::bundled();
            config.temples_error = Some(why);
        }
        config.ranks.valid()?;
        config.graves.valid()?;
        if !newbie::minutes_valid(config.join_minutes()) {
            return Err("join_protection_minutes must be 0 (off) or at most 1440".into());
        }
        if config.full_power_shards <= 0
            || config.full_power_shards > config.shard_max
            || config.gameplay.base_cooldown_seconds == 0
            || !(1..=100).contains(&config.gameplay.matching_gem_cooldown_percent)
            || !(1..=99).contains(&config.gameplay.reroll_cost)
            || !config.gameplay.winter_radius.is_finite()
            || !(0.0..=64.0).contains(&config.gameplay.winter_radius)
            || config.gameplay.winter_slowness_seconds == 0
            || config.gameplay.summer_fire_resistance_seconds == 0
            || config.gameplay.spring_regeneration_seconds == 0
            || config.gameplay.winter_slowness_amplifier > 255
            || config.gameplay.spring_regeneration_amplifier > 255
            || config.gameplay.summer_speed_amplifier > 255
            || config.gameplay.spring_instant_heal_points > 40
            || !(1..=128).contains(&config.gameplay.particle_count)
            || config.gameplay.use_sound.is_empty()
            || !(0.0..=4.0).contains(&config.gameplay.use_sound_volume)
            || !(0.5..=2.0).contains(&config.gameplay.use_sound_pitch)
            || default_item_models().keys().any(|key| {
                !config.item_models.get(key).is_some_and(|m| {
                    m.item_model.contains(':')
                        && m.item_model.len() <= 128
                        && m.custom_model_data.is_finite()
                })
            })
            || config.shard_min > config.shard_start
            || config.shard_start > config.shard_max
            || config.shards_lost_on_death < 0
            || config.shards_per_consumption <= 0
            || !config.hearts.valid(config.shard_min, config.shard_max)
            || !config.health_per_negative_shard.is_finite()
            || config.health_per_negative_shard < 0.0
            || config.shard_drop_count == 0
            || config.gem_item.is_empty()
            || config.admin_permission_level > 4
            || !config.juice.valid()
            || !config.teleport.valid()
            || !config.spawn_zone.valid()
            || !config.challenges.valid()
            || !config.market.valid()
            || !config.referral.valid()
            || config.altar_block.is_empty()
            || !config.altar_visuals.valid()
            || config.altar_duration_seconds == 0
            || config.altar_save_interval_ticks == 0
            || config.altar_bar_interval_ticks == 0
            || config.weak_duration_percent == 0
            || config.weak_cooldown_percent == 0
            || config.winter_cooldown_seconds == 0
            || !config.winter_radius.is_finite()
            || config.winter_radius <= 0.0
            || config.winter_freeze_seconds == 0
            || !config.winter_frozen_damage_multiplier.is_finite()
            || !(0.0..=1.0).contains(&config.winter_frozen_damage_multiplier)
            || config.winter_post_freeze_immunity_seconds == 0
            || config.winter_ice_seconds == 0
            || config.winter_ice_block.is_empty()
            || config.summer_cooldown_seconds == 0
            || !config.summer_beam_range.is_finite()
            || config.summer_beam_range <= 0.0
            || !config.summer_beam_damage.is_finite()
            || config.summer_beam_damage < 0.0
            || config.summer_buff_seconds == 0
            || config.fall_dash_charges == 0
            || !config.fall_dash_speed.is_finite()
            || config.fall_dash_speed <= 0.0
            || !config.fall_dash_lift.is_finite()
            || config.fall_dash_cooldown_seconds == 0
            || config.spring_cooldown_seconds == 0
            || config.spring_build_seconds == 0
            || !(1..=31).contains(&config.spring_bridge_width)
            || !(1..=31).contains(&config.spring_bridge_length)
            || !(3..=31).contains(&config.spring_shelter_width)
            || !(3..=31).contains(&config.spring_shelter_depth)
            || !(3..=31).contains(&config.spring_shelter_height)
            || config.spring_shelter_width.is_multiple_of(2)
            || config.spring_shelter_depth.is_multiple_of(2)
            || config.spring_wall_width == 0
            || config.spring_wall_height == 0
            || config.spring_wall_distance == 0
            || config.spring_block.is_empty()
            || config.spring_regen_seconds == 0
            || config.spring_regen_amplifier > 255
            || config.spring_wall_range < config.spring_wall_distance
            || config.spring_wall_range > 32
            || !TRIGGERS.contains(&config.java_trigger.as_str())
            || !TRIGGERS.contains(&config.bedrock_trigger.as_str())
            || config.bedrock_name_prefix.is_empty()
            || config.double_sneak_window_ticks == 0
            || config.team_max_size == 0
            || config.team_name_max_chars == 0
        {
            return Err("invalid Leaf SMP configuration".into());
        }
        Ok(config)
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Location {
    Unclaimed,
    Held {
        player: String,
    },
    Ground {
        dimension: String,
        x: f64,
        y: f64,
        z: f64,
    },
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Gem {
    serial: u64,
    location: Location,
}
/// A block an altar replaced, so cancelling it can put the block back.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Saved {
    x: i32,
    y: i32,
    z: i32,
    state: String,
}
/// An active altar. Its gem drops at (x, y + 1, z) when the countdown ends.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Altar {
    dimension: String,
    x: i32,
    y: i32,
    z: i32,
    total_ticks: u64,
    remaining_ticks: u64,
    originals: Vec<Saved>,
}
/// Blocks an ability changed for a while. They go back when the time runs out,
/// so a restart does not leave ice or a temporary build behind.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct TempBlocks {
    dimension: String,
    originals: Vec<Saved>,
    remaining_ticks: u64,
    /// Spring only restores cells still containing the block type it placed.
    #[serde(default)]
    placed_state: Option<String>,
}
/// A team players made with /leafteam. Members are keyed by UUID and hold
/// the name they had when they joined.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Team {
    name: String,
    leader: String,
    members: BTreeMap<String, String>,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum SpringBuild {
    #[default]
    Wall,
    Bridge,
    Shelter,
}
impl SpringBuild {
    fn name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Bridge => "bridge",
            Self::Shelter => "shelter",
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct State {
    shards: BTreeMap<String, i32>,
    #[serde(default)]
    triggers: BTreeMap<String, String>,
    #[serde(default)]
    seasons: BTreeMap<String, String>,
    /// Persistent entropy mixed with each caller UUID and the current tick.
    #[serde(default)]
    random_counter: u64,
    /// Spring build choice per player UUID. Missing choices use the wall.
    #[serde(default)]
    spring_builds: BTreeMap<String, SpringBuild>,
    gems: BTreeMap<String, Gem>,
    #[serde(default)]
    altars: BTreeMap<String, Altar>,
    #[serde(default)]
    temp_blocks: Vec<TempBlocks>,
    /// Teams by lowercase name, so two teams never differ only by case.
    #[serde(default)]
    teams: BTreeMap<String, Team>,
    /// /starterkit cooldown left per player UUID, in server ticks.
    #[serde(default)]
    kit_cooldown: BTreeMap<String, u64>,
    /// Anti alt-farming: online ticks per player UUID (counted once a second).
    #[serde(default)]
    playtime: BTreeMap<String, u64>,
    /// Anti alt-farming: `victim|killer` (killer "" for non-player deaths) to
    /// the victim's playtime when that death last dropped a shard.
    #[serde(default)]
    shard_drops: BTreeMap<String, u64>,
    /// Weekly challenges: this week's set, progress and payouts.
    #[serde(default)]
    challenges: ChallengeState,
    /// Settings, rerolls, market and referrals.
    #[serde(default)]
    social: Social,
    /// Players who are out (0 hearts, or removed for farming), by UUID.
    #[serde(default)]
    eliminated: BTreeMap<String, Eliminated>,
    /// Hearts each player took out with /withdraw and has not eaten back.
    #[serde(default)]
    outstanding: BTreeMap<String, u32>,
    /// Unix seconds of each player's last Spawn Guy heart.
    #[serde(default)]
    daily: BTreeMap<String, u64>,
    /// The Leaf SMP Guy at spawn.
    #[serde(default)]
    spawn_guy: Option<Guy>,
    /// The roaming Journeyman: who is out, marks and jobs.
    #[serde(default)]
    journeyman: journeyman::JState,
    /// `killer|victim` to the player kills of that pair inside the farm window.
    #[serde(default)]
    kills: BTreeMap<String, KillRec>,
    /// Season Shrine blocks.
    #[serde(default)]
    shrines: Vec<Shrine>,
    /// Discord link rewards already paid: player UUIDs and `d:<discord id>` (once each, even after an unlink).
    #[serde(default)]
    linked_rewarded: BTreeSet<String>,
    /// Temple clears, weekly fragment ledger and the Rush plan.
    #[serde(default)]
    temples: temples::TempleState,
    /// New-player PvP protection left per player UUID, in played ticks.
    #[serde(default)]
    newbie: BTreeMap<String, u64>,
    /// Death gravestones (the items themselves are in `grave-<id>.json`).
    #[serde(default)]
    graves: graves::GraveState,
    /// Who has seen the first-join cutscene, and who must be put back at Spawn after a crash or disconnect.
    #[serde(default)]
    story: StoryState,
}
impl State {
    /// Brings numbers a hand-edited, old or partly written state may hold back inside what the config allows:
    /// shard banks outside `shard_min..=shard_max` (a lowered cap, or a typo) and altar countdowns with no length
    /// or more left than their length. Returns one line per change, for the log.
    fn sanitize(&mut self, shard_min: i32, shard_max: i32) -> Vec<String> {
        let mut notes = Vec::new();
        for (id, n) in &mut self.shards {
            let c = (*n).clamp(shard_min, shard_max);
            if c != *n {
                notes.push(format!("shards of {id} {n} -> {c} (allowed {shard_min} to {shard_max})"));
                *n = c;
            }
        }
        // Teams: a player is in one team (the first by key keeps them), a team has members, its leader is one.
        let mut seen = BTreeSet::new();
        for (key, team) in &mut self.teams {
            let before = team.members.len();
            team.members.retain(|id, _| seen.insert(id.clone()));
            if team.members.len() != before {
                notes.push(format!("team {key}: {} member(s) already in another team removed", before - team.members.len()));
            }
            if !team.members.is_empty() && !team.members.contains_key(&team.leader) {
                let leader = team.members.keys().next().cloned().unwrap_or_default();
                notes.push(format!("team {key}: leader {} is not a member, {leader} leads now", team.leader));
                team.leader = leader;
            }
        }
        let empty: Vec<String> = self.teams.iter().filter(|(_, t)| t.members.is_empty()).map(|(k, _)| k.clone()).collect();
        for key in empty {
            self.teams.remove(&key);
            notes.push(format!("team {key} had no members and was removed"));
        }
        for (season, a) in &mut self.altars {
            if a.total_ticks == 0 || a.remaining_ticks > a.total_ticks {
                let total = a.total_ticks.max(a.remaining_ticks).max(1);
                notes.push(format!("altar {season} countdown {}/{} -> {}/{total}", a.remaining_ticks, a.total_ticks, a.remaining_ticks.min(total)));
                a.total_ticks = total;
                a.remaining_ticks = a.remaining_ticks.min(total);
            }
        }
        notes
    }
}
struct Leaf {
    rerolls: BTreeMap<String, (u64, String)>,
    config: Config,
    state: State,
    /// The tick of the latest `tick` call.
    now: u64,
    /// Per player and season: the tick a gem can be used again. Not saved, so
    /// a restart clears cooldowns.
    cooldowns: BTreeMap<String, u64>,
    /// Damage protection per victim: freeze end, then immunity end. Like the
    /// host's freeze and ability cooldowns, this belongs to the current session.
    frozen: BTreeMap<String, (u64, u64)>,
    /// Air dashes left, per player; refilled while standing. Not saved.
    dash_charges: BTreeMap<String, u32>,
    /// The base Fall ability has only one dash per flight, even on long flights.
    base_dashed: BTreeSet<String>,
    /// Tick of each player's last player-versus-player damage (given or taken). Not saved.
    last_combat: BTreeMap<String, u64>,
    /// Players whose fall damage the fall gem's modifier currently cancels.
    immune: BTreeSet<String>,
    /// Fall base dashers whose fall damage is cancelled: until this tick, or
    /// `u64::MAX` while still airborne.
    safe_landing: BTreeMap<String, u64>,
    /// Spring base: magic damage (Harming) is blocked until this tick.
    harming_shield: BTreeMap<String, u64>,
    /// Spring base: Regeneration to start once the heal burst ends, as
    /// (tick, duration ticks, amplifier).
    pending_regen: BTreeMap<String, (u64, u32, u8)>,
    /// The tick of each player's last sneak press that could start a double tap.
    last_sneak: BTreeMap<String, u64>,
    /// Players currently holding sneak; sneak + swap swaps hands normally.
    sneaking: BTreeSet<String>,
    /// Pending team invites: invitee UUID to the team's lowercase name. Not saved.
    invites: BTreeMap<String, String>,
    /// XP teleport requests, warmups, cooldowns and the combat clock. Not saved.
    tp: TpState,
    /// Named `/warp` destinations, saved in `waypoints.json`.
    waypoints: Waypoints,
    /// Ranks, homes, ad tokens and the Frostwalk buff, saved in `ranks.json`.
    rank_store: ranks::RankStore,
    rank_rt: ranks::RankRuntime,
    inv_snapshot: BTreeMap<String, String>,
    /// Weekly challenge bookkeeping that is not saved.
    chal: ChallengeRuntime,
    /// Temple runs, hazards and the Rush clock. Not saved, but the Rush plan is.
    tm: temples::Runtime,
    /// /exitspawn cooldown end tick and players waiting for their target chunk. Not saved.
    exit_cd: BTreeMap<String, u64>,
    exit_probe: BTreeMap<String, exitspawn::Probe>,
    /// Attacker UUID to the tick of their last "protected" notice.
    newbie_notice: BTreeMap<String, u64>,
    /// Attackers owed a "protected" action bar, sent on the next tick.
    newbie_pending: Vec<String>,
    /// Grave labels and the tick bookkeeping of the grave passes. Not saved.
    grave_rt: graves::Runtime,
    /// Cutscenes queued or playing. Not saved; `state.story.restore` covers a crash.
    story: story::Director,
    /// The Winter Guardian actor (mob UUID) spawned for each player's show.
    story_actors: BTreeMap<String, String>,
}
/// The attribute modifier that cancels fall damage for the fall gem's holder.
const FALL_MODIFIER: &str = "leafsmp:fall_immunity";
const SAFE_LANDING_MODIFIER: &str = "leafsmp:safe_landing";

/// Read a scalar from our own custom-data tags in canonical SNBT. These tags
/// are only created by the mod or by a trusted administrator's vanilla /give.
fn scalar<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let start = s.find(key)? + key.len();
    let rest = s[start..].trim_start_matches('"').trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        Some(quoted.split('"').next()?)
    } else {
        Some(rest.split([',', '}', ' ']).next()?)
    }
}
fn gem_tag(s: &str) -> Option<(&str, u64)> {
    let season = scalar(s, "leafsmp_gem")?;
    if !SEASONS.contains(&season) {
        return None;
    }
    let serial = scalar(s, "leafsmp_serial")?
        .trim_end_matches(['L', 'l'])
        .parse()
        .ok()?;
    Some((season, serial))
}
fn slots() -> impl Iterator<Item = InventorySlot> {
    // Slot count is the vanilla inventory layout, not a gameplay setting.
    std::iter::once(InventorySlot::Offhand)
        .chain((0..36).map(InventorySlot::Main))
        .chain(std::iter::once(InventorySlot::Cursor))
}
/// The season with its first letter capitalised.
fn title(season: &str) -> String {
    let mut chars = season.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
/// A duration as `mm:ss`, for a countdown.
fn clock(ticks: u64) -> String {
    let seconds = ticks / TICKS_PER_SECOND;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
/// A duration in words for an announcement.
fn span(seconds: u64) -> String {
    if seconds >= 60 {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}
/// The 3 by 3 floor an altar covers, centred on (x, y, z).
fn footprint(x: i32, y: i32, z: i32) -> impl Iterator<Item = (i32, i32, i32)> {
    (-1..=1).flat_map(move |dx| (-1..=1).map(move |dz| (x + dx, y, z + dz)))
}
fn bar_id(season: &str) -> String {
    format!("leafsmp:altar:{season}")
}
impl Leaf {
    fn save(&self) -> Result<(), String> {
        storage::set(
            "state.json",
            &serde_json::to_vec(&self.state).map_err(|e| e.to_string())?,
        )
    }
    fn persist(&self) {
        // Stop this mod on persistence failure rather than continue with a
        // registry that would disagree with disk after restart.
        self.save().expect("Leaf SMP state persistence failed");
    }
    fn shards(&self, id: &str) -> i32 {
        self.state
            .shards
            .get(id)
            .copied()
            .unwrap_or(self.config.shard_start)
    }
    fn refresh(&self, p: &Player) {
        let amount = eliminate::health_modifier(self.shards(&p.id), self.config.shard_start, self.config.hearts.health_per_heart);
        players::add_max_health_modifier(&p.id, "leafsmp:shards", amount);
        // The sidebar is ours alone; the action bar is shared with other mods.
        let title = serde_json::json!({"text": self.render_ui(p, &self.config.ui.sidebar_title), "color": format!("#{:06x}", self.config.altar_visuals.seasons[self.season(&p.id)].color)}).to_string();
        let settings = self.settings_of(&p.id);
        if !settings.sidebar {
            players::clear_sidebar(&p.id);
            return;
        }
        let template = if settings.full_sidebar { &self.config.ui.sidebar_lines } else { &self.config.ui.compact_sidebar_lines };
        let mut lines = template
            .iter()
            .map(|line| self.render_ui(p, line))
            .collect::<Vec<_>>();
        lines.extend(self.challenge_sidebar(p));
        players::set_sidebar_formatted(&p.id, &title, &lines, true);
    }
    fn ground(p: &Player) -> Location {
        Location::Ground {
            dimension: p.dimension.clone(),
            x: p.x,
            y: p.y,
            z: p.z,
        }
    }
    fn is_admin(&self, id: &str) -> bool {
        players::permission_level(id)
            .is_some_and(|permission| permission >= self.config.admin_permission_level)
    }
    fn altar_bar(season: &str, altar: &Altar) -> BossBar {
        BossBar {
            id: bar_id(season),
            title: format!("{} gem: {}", title(season), clock(altar.remaining_ticks)),
            // A hand-edited or old state can hold total_ticks 0 or remaining above total: never NaN or past full.
            health: (altar.remaining_ticks as f32 / altar.total_ticks.max(1) as f32).clamp(0.0, 1.0),
            color: BossBarColor::Purple,
            division: BossBarDivision::Progress,
            darken_sky: false,
            dragon_music: false,
            create_fog: false,
        }
    }
    /// Shows every active altar's bar to one player.
    fn show_bars(&self, player: &str) {
        for (season, altar) in &self.state.altars {
            players::create_boss_bar(player, &Self::altar_bar(season, altar));
        }
    }
    /// Puts each saved block back where an altar replaced it.
    fn restore(dimension: &str, originals: &[Saved]) {
        for saved in originals {
            let pos = level::BlockPos {
                x: saved.x,
                y: saved.y,
                z: saved.z,
            };
            level::set_block(dimension, pos, &saved.state);
        }
    }
    fn spawn_altar(&mut self, p: &Player, season: &str) -> Result<String, String> {
        if self.state.altars.contains_key(season) {
            return Err(format!("the {season} altar is already active"));
        }
        if self.state.gems[season].location != Location::Unclaimed {
            return Err(format!("the {season} gem is already out"));
        }
        // A temple has a fixed altar site; otherwise the floor is under
        // the admin's feet.
        let (dim, x, y, z) = self.tm_altar_site(season).unwrap_or_else(|| {
            (
                p.dimension.clone(),
                p.x.floor() as i32,
                p.y.floor() as i32 - 1,
                p.z.floor() as i32,
            )
        });
        let mut originals = Vec::new();
        for (bx, by, bz) in footprint(x, y, z).chain(std::iter::once((x, y + 1, z))) {
            let Some(state) = level::get_block(
                &dim,
                level::BlockPos {
                    x: bx,
                    y: by,
                    z: bz,
                },
            ) else {
                return Err("the altar site is not loaded".into());
            };
            originals.push(Saved {
                x: bx,
                y: by,
                z: bz,
                state,
            });
        }
        let mut placed = Vec::new();
        for saved in &originals {
            let pos = level::BlockPos {
                x: saved.x,
                y: saved.y,
                z: saved.z,
            };
            let theme = &self.config.altar_visuals.seasons[season];
            let block = if saved.y > y {
                &theme.pedestal_block
            } else if saved.x == x && saved.z == z {
                &self.config.altar_block
            } else {
                &theme.floor_block
            };
            if level::set_block(&dim, pos, block) {
                placed.push(saved.clone());
            } else {
                Self::restore(&dim, &placed);
                return Err("the altar could not be placed here".into());
            }
        }
        let total_ticks = self
            .config
            .altar_duration_seconds
            .saturating_mul(TICKS_PER_SECOND);
        let altar = Altar {
            dimension: dim.clone(),
            x,
            y,
            z,
            total_ticks,
            remaining_ticks: total_ticks,
            originals,
        };
        self.show_altar(season, &altar);
        self.state.altars.insert(season.to_owned(), altar);
        self.persist();
        for online in players::online() {
            self.show_bars(&online.id);
        }
        players::broadcast(&format!(
            "The {season} altar is at {x},{},{z} in {}. Its gem drops in {}.",
            y + 1,
            dim,
            span(self.config.altar_duration_seconds)
        ));
        Ok(format!("Spawned the {season} altar at {x},{},{z}.", y + 1))
    }
    fn cancel_altar(&mut self, season: &str) -> Result<String, String> {
        let Some(altar) = self.state.altars.remove(season) else {
            return Err(format!("no {season} altar is active"));
        };
        level::remove_item_marker(&bar_id(season), &altar.dimension);
        Self::restore(&altar.dimension, &altar.originals);
        for online in players::online() {
            players::remove_boss_bar(&online.id, &bar_id(season));
        }
        self.persist();
        Ok(format!(
            "Cancelled the {season} altar; its blocks are restored."
        ))
    }
    fn list_altars(&self) -> String {
        if self.state.altars.is_empty() {
            return "No altars are active.".into();
        }
        self.state
            .altars
            .iter()
            .map(|(season, altar)| {
                format!(
                    "{season} at {},{},{} in {}: {} left",
                    altar.x,
                    altar.y + 1,
                    altar.z,
                    altar.dimension,
                    clock(altar.remaining_ticks)
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
    fn show_altar(&self, season: &str, altar: &Altar) {
        let v = &self.config.altar_visuals;
        let elapsed = (altar.total_ticks - altar.remaining_ticks) as f64 / TICKS_PER_SECOND as f64;
        let bob = (elapsed * std::f64::consts::TAU / v.marker_bob_period_seconds).sin()
            * v.marker_bob_height;
        level::set_item_marker(
            &bar_id(season),
            &altar.dimension,
            &level::ItemMarker {
                item_model: Some(
                    self.config.item_models[&format!("altar_gem_{season}")]
                        .item_model
                        .clone(),
                ),
                custom_model_data: Some(
                    self.config.item_models[&format!("altar_gem_{season}")].custom_model_data,
                ),
                x: altar.x as f64 + 0.5,
                y: altar.y as f64 + v.marker_height + bob,
                z: altar.z as f64 + 0.5,
                item: self.config.gem_item.clone(),
                label: format!("{} Gem · {}", title(season), clock(altar.remaining_ticks)),
                yaw: (elapsed as f32 * v.marker_turn_degrees_per_second).rem_euclid(360.0),
            },
        );
        level::dust(
            &altar.dimension,
            altar.x as f64 + 0.5,
            altar.y as f64 + v.marker_height,
            altar.z as f64 + 0.5,
            v.seasons[season].color,
            v.particle_scale,
            v.particle_count,
            v.particle_spread,
        );
    }
    /// The countdown and gem drop. Each altar ends once: its gem is placed
    /// on the floor, or the altar closes if that gem is already out.
    fn tick_altars(&mut self, tick: u64) {
        let mut ended = Vec::new();
        for (season, altar) in &mut self.state.altars {
            altar.remaining_ticks = altar.remaining_ticks.saturating_sub(1);
            if altar.remaining_ticks == 0 {
                ended.push(season.clone());
            }
        }
        for (season, altar) in &self.state.altars {
            let v = &self.config.altar_visuals;
            let j = &self.config.juice;
            if j.enabled
                && altar.remaining_ticks > 0
                && altar.remaining_ticks <= j.altar_charge_seconds * TICKS_PER_SECOND
                && altar.remaining_ticks.is_multiple_of(TICKS_PER_SECOND)
            {
                level::play_sound(
                    &altar.dimension,
                    altar.x as f64 + 0.5,
                    altar.y as f64 + 1.0,
                    altar.z as f64 + 0.5,
                    &j.charge_sound,
                    j.volume_scale * 0.7,
                    1.0 + (1.0
                        - altar.remaining_ticks as f32
                            / (j.altar_charge_seconds * TICKS_PER_SECOND) as f32),
                );
            }
            if tick.is_multiple_of(v.beacon_interval_ticks) {
                for dy in 1..=v.beacon_height {
                    level::dust_with_distance(
                        &altar.dimension,
                        altar.x as f64 + 0.5,
                        altar.y as f64 + v.marker_height + f64::from(dy),
                        altar.z as f64 + 0.5,
                        v.seasons[season].color,
                        v.particle_scale,
                        v.beacon_particle_count,
                        v.beacon_particle_spread,
                        true,
                    );
                }
            }
            if tick.is_multiple_of(self.config.altar_visuals.update_interval_ticks) {
                self.show_altar(season, altar);
            }
            if altar.remaining_ticks.is_multiple_of(TICKS_PER_SECOND)
                && self
                    .config
                    .altar_visuals
                    .reminder_seconds
                    .contains(&(altar.remaining_ticks / TICKS_PER_SECOND))
            {
                players::broadcast(&format!(
                    "{} Gem · {} left at {},{},{} in {}.",
                    title(season),
                    clock(altar.remaining_ticks),
                    altar.x,
                    altar.y + 1,
                    altar.z,
                    altar.dimension
                ));
            }
        }
        for season in &ended {
            self.drop_gem(season);
        }
        if tick.is_multiple_of(self.config.altar_bar_interval_ticks) {
            for online in players::online() {
                for (season, altar) in &self.state.altars {
                    players::update_boss_bar(&online.id, &Self::altar_bar(season, altar));
                }
            }
        }
        if !ended.is_empty()
            || (tick.is_multiple_of(self.config.altar_save_interval_ticks)
                && !self.state.altars.is_empty())
        {
            self.persist();
        }
    }
    fn drop_gem(&mut self, season: &str) {
        let Some(altar) = self.state.altars.remove(season) else {
            return;
        };
        level::remove_item_marker(&bar_id(season), &altar.dimension);
        Self::restore(&altar.dimension, &altar.originals);
        for online in players::online() {
            players::remove_boss_bar(&online.id, &bar_id(season));
        }
        let (x, y, z) = (
            f64::from(altar.x) + 0.5,
            f64::from(altar.y) + self.config.altar_visuals.drop_height,
            f64::from(altar.z) + 0.5,
        );
        let gem = self.state.gems.get_mut(season).expect("known season");
        if gem.location != Location::Unclaimed {
            players::broadcast(&format!(
                "The {season} gem is already out, so the altar closed without dropping one."
            ));
            return;
        }
        let stack = ItemStack {
            item_model: Some(
                self.config.item_models[&format!("gem_{season}")]
                    .item_model
                    .clone(),
            ),
            custom_model_data: Some(
                self.config.item_models[&format!("gem_{season}")].custom_model_data,
            ),
            item: self.config.gem_item.clone(),
            count: 1,
            custom_name: Some(format!("{} gem", title(season))),
            lore: Vec::new(),
            custom_data: Some(format!(
                "{{leafsmp_gem:\"{season}\",leafsmp_serial:{}}}",
                gem.serial
            )),
        };
        if !players::drop_item(&altar.dimension, x, y, z, &stack) {
            players::broadcast(&format!(
                "The {season} gem could not drop; the altar closed."
            ));
            return;
        }
        let v = &self.config.altar_visuals;
        level::play_sound(
            &altar.dimension,
            x,
            y,
            z,
            &v.drop_sound,
            v.drop_sound_volume,
            v.drop_sound_pitch,
        );
        level::dust(
            &altar.dimension,
            x,
            y,
            z,
            v.seasons[season].color,
            v.particle_scale,
            v.drop_particle_count,
            v.particle_spread,
        );
        gem.location = Location::Ground {
            dimension: altar.dimension.clone(),
            x,
            y,
            z,
        };
        players::broadcast(&format!(
            "The {season} gem dropped at {},{},{} in {}.",
            altar.x,
            altar.y + 1,
            altar.z,
            altar.dimension
        ));
        self.persist();
    }
    fn reconcile(&mut self) {
        let before = self.state.clone();
        let online = players::online();
        let mut seen = BTreeSet::new();
        for p in &online {
            // A corpse's vanilla death drops are handled by the death hook.
            if p.health <= 0.0 {
                continue;
            }
            let mut held = false;
            for slot in slots() {
                let Some(mut stack) = players::get_slot(&p.id, slot) else {
                    continue;
                };
                let Some((season, serial)) = stack.custom_data.as_deref().and_then(gem_tag) else {
                    // Upgrade old tagged shards without changing identity or count.
                    if stack
                        .custom_data
                        .as_deref()
                        .and_then(|tag| scalar(tag, "leafsmp_shard"))
                        == Some("1b")
                    {
                        let model = &self.config.item_models["leaf_shard"];
                        if stack.item_model.as_deref() != Some(model.item_model.as_str())
                            || stack.custom_model_data != Some(model.custom_model_data)
                        {
                            stack.item_model = Some(model.item_model.clone());
                            stack.custom_model_data = Some(model.custom_model_data);
                            players::set_slot(&p.id, slot, Some(&stack));
                        }
                    }
                    continue;
                };
                let season = season.to_owned();
                let gem = self.state.gems.get(&season).expect("known season");
                if serial != gem.serial
                    || seen.contains(&season)
                    || matches!(&gem.location, Location::Held { player } if player != &p.id)
                {
                    players::set_slot(&p.id, slot, None);
                    continue;
                }
                let model = &self.config.item_models[&format!("gem_{season}")];
                let model_changed = stack.item_model.as_deref() != Some(model.item_model.as_str())
                    || stack.custom_model_data != Some(model.custom_model_data);
                stack.item_model = Some(model.item_model.clone());
                stack.custom_model_data = Some(model.custom_model_data);
                if held {
                    players::set_slot(&p.id, slot, None);
                    stack.count = 1;
                    players::drop_item(&p.dimension, p.x, p.y, p.z, &stack);
                    self.state.gems.get_mut(&season).unwrap().location = Self::ground(p);
                    seen.insert(season);
                    continue;
                }
                if stack.count != 1 || model_changed {
                    stack.count = 1;
                    players::set_slot(&p.id, slot, Some(&stack));
                }
                if gem.location
                    != (Location::Held {
                        player: p.id.clone(),
                    })
                {
                    self.juice_gem(p, &season);
                }
                self.state.gems.get_mut(&season).unwrap().location = Location::Held {
                    player: p.id.clone(),
                };
                seen.insert(season);
                held = true;
            }
        }
        for (season, gem) in &mut self.state.gems {
            if let Location::Held { player } = &gem.location
                && !seen.contains(season)
                && let Some(p) = online.iter().find(|p| &p.id == player && p.health > 0.0)
            {
                gem.location = Self::ground(p);
            }
        }
        if self.state != before {
            self.persist();
        }
    }
    /// Puts blocks back once their ability time is up.
    fn tick_temp_blocks(&mut self) {
        let mut ended = false;
        let mut i = 0;
        while i < self.state.temp_blocks.len() {
            let blocks = &mut self.state.temp_blocks[i];
            blocks.remaining_ticks = blocks.remaining_ticks.saturating_sub(1);
            if blocks.remaining_ticks == 0 {
                let done = self.state.temp_blocks.remove(i);
                if let Some(placed) = &done.placed_state {
                    for saved in &done.originals {
                        let pos = level::BlockPos {
                            x: saved.x,
                            y: saved.y,
                            z: saved.z,
                        };
                        if level::get_block(&done.dimension, pos).is_some_and(|current| {
                            current.split('[').next() == placed.split('[').next()
                        }) {
                            level::set_block(&done.dimension, pos, &saved.state);
                        }
                    }
                } else {
                    Self::restore(&done.dimension, &done.originals);
                }
                ended = true;
            } else {
                i += 1;
            }
        }
        if ended {
            self.persist();
        }
    }
    /// The duration and cooldown percentages for a player's shards, or why
    /// their gem does nothing.
    fn power(&self, id: &str, season: &str) -> Result<(u64, u64), String> {
        let shards = self.shards(id);
        if shards <= 0 {
            return Err(format!("The {season} ability needs at least 1 Leaf shard."));
        }
        if shards >= self.config.full_power_shards {
            Ok((100, 100))
        } else {
            Ok((
                self.config.weak_duration_percent,
                self.config.weak_cooldown_percent,
            ))
        }
    }
    /// The key of the team `id` is on, if any.
    fn team_key_of(&self, id: &str) -> Option<String> {
        self.state
            .teams
            .iter()
            .find(|(_, team)| team.members.contains_key(id))
            .map(|(key, _)| key.clone())
    }
    /// Whether two different players are on the same team.
    fn same_team(&self, a: &str, b: &str) -> bool {
        a != b
            && self
                .team_key_of(a)
                .is_some_and(|key| self.state.teams[&key].members.contains_key(b))
    }
    fn team_command(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let words: Vec<&str> = args.split_whitespace().collect();
        match words.as_slice() {
            [] | ["list"] => Ok(Some(self.team_list(&p.id))),
            ["create", name] => self.create_team(p, name).map(Some),
            ["invite", name] => self.invite_player(p, name).map(Some),
            ["join", name] => self.join_team(p, name).map(Some),
            ["leave"] => self.leave_team(p).map(Some),
            ["kick", name] => self.kick_member(p, name).map(Some),
            _ => Err("usage: /leafteam create|invite|join|leave|kick|list".into()),
        }
    }
    fn team_list(&self, id: &str) -> String {
        let Some(key) = self.team_key_of(id) else {
            return "You are not in a team.".into();
        };
        let team = &self.state.teams[&key];
        let names: Vec<&str> = team.members.values().map(String::as_str).collect();
        format!(
            "Team {} ({} of {}): {}",
            team.name,
            team.members.len(),
            self.config.team_max_size,
            names.join(", ")
        )
    }
    fn create_team(&mut self, p: &Player, name: &str) -> Result<String, String> {
        if let Some(key) = self.team_key_of(&p.id) {
            return Err(format!(
                "You are already in team {}.",
                self.state.teams[&key].name
            ));
        }
        let valid = !name.is_empty()
            && name.chars().count() <= self.config.team_name_max_chars
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(format!(
                "Team names are 1 to {} letters, digits or underscores.",
                self.config.team_name_max_chars
            ));
        }
        let key = name.to_lowercase();
        if self.state.teams.contains_key(&key) {
            return Err(format!("A team called {name} already exists."));
        }
        let team = Team {
            name: name.to_owned(),
            leader: p.id.clone(),
            members: BTreeMap::from([(p.id.clone(), p.name.clone())]),
        };
        self.state.teams.insert(key, team);
        self.persist();
        Ok(format!(
            "Created team {name}. Invite players with /leafteam invite <player>."
        ))
    }
    fn invite_player(&mut self, p: &Player, target: &str) -> Result<String, String> {
        let key = self
            .team_key_of(&p.id)
            .ok_or_else(|| "You are not in a team.".to_owned())?;
        let team = &self.state.teams[&key];
        let team_name = team.name.clone();
        if team.members.len() >= self.config.team_max_size {
            return Err(format!("Team {team_name} is full."));
        }
        let Some(other) = players::online()
            .into_iter()
            .find(|q| q.name.eq_ignore_ascii_case(target))
        else {
            return Err(format!("No online player called {target}."));
        };
        if self.team_key_of(&other.id).is_some() {
            return Err(format!("{} is already in a team.", other.name));
        }
        self.invites.insert(other.id.clone(), key);
        players::tell(
            &other.id,
            &format!(
                "{} invited you to team {team_name}. Type /leafteam join {team_name}.",
                p.name
            ),
        );
        Ok(format!("Invited {} to team {team_name}.", other.name))
    }
    fn join_team(&mut self, p: &Player, name: &str) -> Result<String, String> {
        if self.team_key_of(&p.id).is_some() {
            return Err("Leave your team before joining another.".into());
        }
        let key = name.to_lowercase();
        if self.invites.get(&p.id) != Some(&key) {
            return Err(format!("You have no invite to team {name}."));
        }
        let Some(team) = self.state.teams.get_mut(&key) else {
            return Err(format!("Team {name} no longer exists."));
        };
        if team.members.len() >= self.config.team_max_size {
            return Err(format!("Team {} is full.", team.name));
        }
        team.members.insert(p.id.clone(), p.name.clone());
        let team_name = team.name.clone();
        self.invites.remove(&p.id);
        self.persist();
        Ok(format!("Joined team {team_name}."))
    }
    fn leave_team(&mut self, p: &Player) -> Result<String, String> {
        let key = self
            .team_key_of(&p.id)
            .ok_or_else(|| "You are not in a team.".to_owned())?;
        let team = self.state.teams.get_mut(&key).expect("known team");
        team.members.remove(&p.id);
        let name = team.name.clone();
        if team.members.is_empty() {
            self.state.teams.remove(&key);
            // An invite names the team by key: a later team with the same name must not inherit it.
            self.invites.retain(|_, k| *k != key);
        } else if team.leader == p.id {
            team.leader = team.members.keys().next().cloned().unwrap_or_default();
        }
        self.persist();
        Ok(format!("Left team {name}."))
    }
    fn kick_member(&mut self, p: &Player, target: &str) -> Result<String, String> {
        let key = self
            .team_key_of(&p.id)
            .ok_or_else(|| "You are not in a team.".to_owned())?;
        let team = self.state.teams.get_mut(&key).expect("known team");
        if team.leader != p.id {
            return Err("Only the team leader can kick players.".into());
        }
        let Some(id) = team
            .members
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(target))
            .map(|(id, _)| id.clone())
        else {
            return Err(format!("{target} is not in your team."));
        };
        if id == p.id {
            return Err("Use /leafteam leave to leave your own team.".into());
        }
        team.members.remove(&id);
        let team_name = team.name.clone();
        self.persist();
        Ok(format!("Kicked {target} from team {team_name}."))
    }
    /// How `p` uses gems: by the Java or the Bedrock trigger, from the name.
    fn trigger(&self, p: &Player) -> &str {
        self.state
            .triggers
            .get(&p.id)
            .map(String::as_str)
            .unwrap_or(if p.name.starts_with(&self.config.bedrock_name_prefix) {
                &self.config.bedrock_trigger
            } else {
                &self.config.java_trigger
            })
    }
    /// The season of the gem `p` holds in the offhand, if it is current.
    fn offhand_gem(&self, p: &Player) -> Option<String> {
        let stack = players::get_slot(&p.id, InventorySlot::Offhand)?;
        let (season, serial) = stack.custom_data.as_deref().and_then(gem_tag)?;
        let held = self.state.gems.get(season).is_some_and(|gem| {
            gem.serial == serial
                && matches!(&gem.location, Location::Held { player } if player == &p.id)
        });
        held.then(|| season.to_owned())
    }
    /// Uses `season`'s ability for `p` when it is ready. Returns the feedback.
    fn use_gem(&mut self, p: &Player, season: &str) -> Result<String, String> {
        let (duration, cooldown) = self.power(&p.id, season)?;
        let key = format!("{}:{season}", p.id);
        if let Some(&ready) = self.cooldowns.get(&key)
            && self.now < ready
        {
            return Err(format!(
                "{} recharging: {} left.",
                title(season),
                clock(ready - self.now)
            ));
        }
        let (seconds, message) = match season {
            "winter" => (
                self.config.winter_cooldown_seconds,
                self.winter(p, duration),
            ),
            "summer" => (
                self.config.summer_cooldown_seconds,
                self.summer(p, duration)?,
            ),
            "fall" => (self.config.fall_dash_cooldown_seconds, self.fall_dash(p)?),
            "spring" => (
                self.config.spring_cooldown_seconds,
                self.spring(p, duration)?,
            ),
            _ => return Err(format!("The {season} gem has no ability yet.")),
        };
        self.cooldowns.insert(
            key,
            self.now
                + seconds
                    * cooldown
                    * if self.season(&p.id) == season {
                        self.config.gameplay.matching_gem_cooldown_percent
                    } else {
                        100
                    }
                    * TICKS_PER_SECOND
                    / 10_000,
        );
        self.ability_effects(p, season);
        Ok(message)
    }
    /// Summer: a fire beam along the user's look that hits the first player
    /// it reaches, or the first mob when no player is in its path (not armor
    /// stands, nor the pets or mounts of the user and its teammates), then
    /// Strength II and Fire Resistance for the user. Only in daytime, clear
    /// weather and open sky, so a refusal starts no cooldown.
    fn summer(&mut self, p: &Player, duration_percent: u64) -> Result<String, String> {
        let weather = level::get_weather();
        let head = level::BlockPos {
            x: p.x.floor() as i32,
            y: p.y.floor() as i32 + 2,
            z: p.z.floor() as i32,
        };
        let daytime = level::get_time_of_day() % 24_000 < 12_000;
        if !daytime
            || weather.raining
            || weather.thundering
            || !level::sky_visible(&p.dimension, head)
        {
            return Err("Summer needs daytime, clear weather and open sky.".into());
        }
        let Some(pose) = players::get_pose(&p.id) else {
            return Err("Summer could not read where you are looking.".into());
        };
        let yaw = f64::from(pose.yaw).to_radians();
        let pitch = f64::from(pose.pitch).to_radians();
        // Minecraft's direction for a yaw and pitch, from the eyes.
        let dir = (
            -yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        );
        let eye = (p.x, p.y + 1.6, p.z);
        // The beam passes through the user's teammates.
        let others: Vec<Player> = players::online()
            .into_iter()
            .filter(|q| {
                q.id != p.id
                    && q.dimension == p.dimension
                    && q.health > 0.0
                    && !self.same_team(&p.id, &q.id)
            })
            .collect();
        // The beam passes through armor stands, and through the pets and
        // mounts of the user and its teammates.
        let friendly = |uuid: &Option<String>| {
            uuid.as_deref()
                .is_some_and(|u| u == p.id || self.same_team(&p.id, u))
        };
        let mobs: Vec<players::Mob> = players::mobs_near(
            &p.dimension,
            p.x,
            p.y,
            p.z,
            self.config.summer_beam_range + 2.0,
        )
        .into_iter()
        .filter(|m| {
            m.kind != "minecraft:armor_stand" && !friendly(&m.owner) && !friendly(&m.ridden_by)
        })
        .collect();
        // Steps of a quarter block; a player is hit when the beam passes
        // within 0.9 blocks of their body centre, a mob when it passes within
        // 0.3 blocks of its box. Players come first: the beam goes through
        // mobs, and hits the first one only when it reaches no player.
        let steps = (self.config.summer_beam_range * 4.0) as u32;
        let mut hit = None;
        let mut first_mob: Option<&players::Mob> = None;
        'beam: for step in 1..=steps {
            let t = f64::from(step) / 4.0;
            let point = (eye.0 + dir.0 * t, eye.1 + dir.1 * t, eye.2 + dir.2 * t);
            // The beam travels through air only. Check the voxel before looking
            // for players, so a target behind a wall cannot be hit through it.
            // Unavailable chunks also stop the beam rather than bypassing cover.
            let block = level::get_block(
                &p.dimension,
                level::BlockPos {
                    x: point.0.floor() as i32,
                    y: point.1.floor() as i32,
                    z: point.2.floor() as i32,
                },
            );
            if !matches!(
                block.as_deref(),
                Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
            ) {
                break;
            }
            for q in &others {
                let (dx, dy, dz) = (q.x - point.0, q.y + 0.9 - point.1, q.z - point.2);
                if dx * dx + dy * dy + dz * dz <= 0.81 {
                    hit = Some(q.clone());
                    break 'beam;
                }
            }
            if first_mob.is_none() {
                first_mob = mobs.iter().find(|m| beam_touches_mob(m, point));
            }
        }
        let damage = match (&hit, first_mob) {
            (Some(q), _) => {
                players::damage(
                    &q.id,
                    self.config.summer_beam_damage,
                    "leafsmp:summer",
                    true,
                );
                format!(
                    "hit {} for {} damage",
                    q.name, self.config.summer_beam_damage
                )
            }
            (None, Some(m)) => {
                players::damage_mob(
                    m.id,
                    self.config.summer_beam_damage,
                    "leafsmp:summer",
                    p.x,
                    p.z,
                );
                format!(
                    "hit {} for {} damage",
                    mob_name(&m.kind),
                    self.config.summer_beam_damage
                )
            }
            (None, None) => "hit nobody".into(),
        };
        let buff_ticks =
            self.config.summer_buff_seconds * TICKS_PER_SECOND * duration_percent / 100;
        players::apply_effect(&p.id, "minecraft:strength", buff_ticks as u32, 1, true);
        players::apply_effect(
            &p.id,
            "minecraft:fire_resistance",
            buff_ticks as u32,
            0,
            true,
        );
        Ok(format!("Summer used: fire beam {damage}."))
    }
    /// Spring: an aimed wall, built over air only and cleared
    /// after its build time, so it cannot grief a base. The user regenerates.
    fn spring(&mut self, p: &Player, duration_percent: u64) -> Result<String, String> {
        let Some(pose) = players::get_pose(&p.id) else {
            return Err("Spring could not read where you are looking.".into());
        };
        let yaw = f64::from(pose.yaw).to_radians();
        let (forward_x, forward_z) = (-yaw.sin(), yaw.cos());
        let mode = self
            .state
            .spring_builds
            .get(&p.id)
            .copied()
            .unwrap_or_default();
        let distance = self.config.spring_wall_distance as i32;
        let width = self.config.spring_wall_width as i32;
        let height = self.config.spring_wall_height as i32;
        // The wall runs across the look's dominant horizontal axis.
        let across_z = forward_z.abs() >= forward_x.abs();
        let (bx, bz) = (p.x.floor() as i32, p.z.floor() as i32);
        let base_y = p.y.floor() as i32;
        let first = -((width - 1) / 2);
        let mut cells = Vec::new();
        match mode {
            SpringBuild::Wall => {
                // Aim: follow the look ray (with pitch) to the last open block
                // before something solid, up to spring_wall_range. The wall is
                // centred there and settles down onto the ground. If nothing
                // usable is in sight it falls back to the fixed distance.
                let pitch = f64::from(pose.pitch).to_radians();
                let dir = (
                    -yaw.sin() * pitch.cos(),
                    -pitch.sin(),
                    yaw.cos() * pitch.cos(),
                );
                let eye = (p.x, p.y + 1.6, p.z);
                let is_air = |x: i32, y: i32, z: i32| {
                    matches!(
                        level::get_block(&p.dimension, level::BlockPos { x, y, z }).as_deref(),
                        Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
                    )
                };
                let steps = self.config.spring_wall_range * 4;
                let mut aim = None;
                for step in 1..=steps {
                    let t = f64::from(step) / 4.0;
                    let cell = (
                        (eye.0 + dir.0 * t).floor() as i32,
                        (eye.1 + dir.1 * t).floor() as i32,
                        (eye.2 + dir.2 * t).floor() as i32,
                    );
                    if !is_air(cell.0, cell.1, cell.2) {
                        break;
                    }
                    aim = Some(cell);
                }
                let min_dist = f64::from(distance);
                let (cx, mut cy, cz) = match aim {
                    Some(c)
                        if (f64::from(c.0) + 0.5 - p.x).hypot(f64::from(c.2) + 0.5 - p.z)
                            >= min_dist =>
                    {
                        c
                    }
                    _ => {
                        let (fx, fz) = if across_z {
                            (bx, bz + if forward_z < 0.0 { -distance } else { distance })
                        } else {
                            (bx + if forward_x < 0.0 { -distance } else { distance }, bz)
                        };
                        (fx, base_y, fz)
                    }
                };
                // Settle onto the ground, at most 8 blocks.
                let mut dropped = 0;
                while dropped < 8 && is_air(cx, cy - 1, cz) {
                    cy -= 1;
                    dropped += 1;
                }
                for offset in first..first + width {
                    for dy in 0..height {
                        cells.push(if across_z {
                            (cx + offset, cy + dy, cz)
                        } else {
                            (cx, cy + dy, cz + offset)
                        });
                    }
                }
            }
            SpringBuild::Bridge => {
                let width = self.config.spring_bridge_width as i32;
                let first = -((width - 1) / 2);
                // Foot level means the supporting layer directly below the feet.
                for step in 1..=self.config.spring_bridge_length as i32 {
                    for offset in first..first + width {
                        cells.push(if across_z {
                            (
                                bx + offset,
                                base_y - 1,
                                bz + if forward_z < 0.0 { -step } else { step },
                            )
                        } else {
                            (
                                bx + if forward_x < 0.0 { -step } else { step },
                                base_y - 1,
                                bz + offset,
                            )
                        });
                    }
                }
            }
            SpringBuild::Shelter => {
                let half_x = self.config.spring_shelter_width as i32 / 2;
                let half_z = self.config.spring_shelter_depth as i32 / 2;
                let height = self.config.spring_shelter_height as i32;
                // Hollow box: perimeter walls and a roof, leaving the player air.
                // Existing interior blocks are never cleared.
                for dx in -half_x..=half_x {
                    for dz in -half_z..=half_z {
                        for dy in 0..height {
                            if dx.abs() == half_x || dz.abs() == half_z || dy == height - 1 {
                                cells.push((bx + dx, base_y + dy, bz + dz));
                            }
                        }
                    }
                }
            }
        }
        let mut originals = Vec::new();
        for (x, y, z) in cells {
            let Some(state) = level::get_block(&p.dimension, level::BlockPos { x, y, z }) else {
                continue;
            };
            // Conservative replaceability: air variants only. This never
            // overwrites existing player blocks, plants, fluids or decorations.
            if !matches!(
                state.as_str(),
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            ) {
                continue;
            }
            if level::set_block(
                &p.dimension,
                level::BlockPos { x, y, z },
                &self.config.spring_block,
            ) {
                originals.push(Saved { x, y, z, state });
            }
        }
        if originals.is_empty() {
            return Err("There is no open air for this Spring build.".into());
        }
        let count = originals.len();
        let build_ticks =
            self.config.spring_build_seconds * TICKS_PER_SECOND * duration_percent / 100;
        self.state.temp_blocks.push(TempBlocks {
            dimension: p.dimension.clone(),
            originals,
            remaining_ticks: build_ticks,
            placed_state: Some(self.config.spring_block.clone()),
        });
        let regen_ticks =
            self.config.spring_regen_seconds * TICKS_PER_SECOND * duration_percent / 100;
        players::apply_effect(
            &p.id,
            "minecraft:regeneration",
            regen_ticks as u32,
            self.config.spring_regen_amplifier as u8,
            true,
        );
        self.persist();
        Ok(format!(
            "Spring used: {count} block(s) of {} for {} s.",
            mode.name(),
            build_ticks / TICKS_PER_SECOND
        ))
    }
    /// Fall: a dash along the look while in the air. Each flight has
    /// `fall_dash_charges`; standing on the ground refills them.
    fn fall_dash(&mut self, p: &Player) -> Result<String, String> {
        let Some(pose) = players::get_pose(&p.id) else {
            return Err("Fall dash could not read where you are.".into());
        };
        if pose.on_ground {
            return Err("Fall dash works only in the air.".into());
        }
        let charges = self
            .dash_charges
            .get(&p.id)
            .copied()
            .unwrap_or(self.config.fall_dash_charges);
        if charges == 0 {
            return Err("Fall dash has no charges until you land.".into());
        }
        let yaw = f64::from(pose.yaw).to_radians();
        let speed = self.config.fall_dash_speed;
        players::set_velocity(
            &p.id,
            -yaw.sin() * speed,
            self.config.fall_dash_lift,
            yaw.cos() * speed,
        );
        self.dash_charges.insert(p.id.clone(), charges - 1);
        Ok(format!("Fall dash used: {} left.", charges - 1))
    }
    /// Keeps the fall gem's fall-damage modifier on its holder only, and
    /// refills dash charges for players standing on the ground.
    fn tick_fall(&mut self) {
        for p in players::online() {
            let holds = matches!(
                self.state.gems.get("fall").map(|gem| &gem.location),
                Some(Location::Held { player }) if player == &p.id
            );
            if holds && !self.immune.contains(&p.id) {
                players::set_attribute_modifier(
                    &p.id,
                    "minecraft:fall_damage_multiplier",
                    FALL_MODIFIER,
                    -1.0,
                    "add_multiplied_total",
                );
                self.immune.insert(p.id.clone());
            } else if !holds && self.immune.remove(&p.id) {
                players::remove_attribute_modifier(
                    &p.id,
                    "minecraft:fall_damage_multiplier",
                    FALL_MODIFIER,
                );
            }
            let on_ground = players::get_pose(&p.id).is_some_and(|pose| pose.on_ground);
            if on_ground {
                self.dash_charges.remove(&p.id);
                self.base_dashed.remove(&p.id);
            }
            // Fall base: the landing after the dash is safe, then the
            // modifier goes once the grace time has passed.
            if let Some(until) = self.safe_landing.get_mut(&p.id) {
                if on_ground && *until == u64::MAX {
                    *until = self.now
                        + self.config.gameplay.fall_base_safe_landing_seconds * TICKS_PER_SECOND;
                } else if *until != u64::MAX && self.now >= *until {
                    self.safe_landing.remove(&p.id);
                    players::remove_attribute_modifier(
                        &p.id,
                        "minecraft:fall_damage_multiplier",
                        SAFE_LANDING_MODIFIER,
                    );
                }
            }
        }
    }
    /// Winter: ice under the user, and a freeze for players within the radius.
    fn winter(&mut self, p: &Player, duration_percent: u64) -> String {
        let freeze_ticks =
            self.config.winter_freeze_seconds * TICKS_PER_SECOND * duration_percent / 100;
        let ice_ticks = self.config.winter_ice_seconds * TICKS_PER_SECOND * duration_percent / 100;
        let (x, y, z) = (
            p.x.floor() as i32,
            p.y.floor() as i32 - 1,
            p.z.floor() as i32,
        );
        let mut originals = Vec::new();
        for (bx, by, bz) in footprint(x, y, z) {
            let Some(state) = level::get_block(
                &p.dimension,
                level::BlockPos {
                    x: bx,
                    y: by,
                    z: bz,
                },
            ) else {
                continue;
            };
            if level::set_block(
                &p.dimension,
                level::BlockPos {
                    x: bx,
                    y: by,
                    z: bz,
                },
                &self.config.winter_ice_block,
            ) {
                originals.push(Saved {
                    x: bx,
                    y: by,
                    z: bz,
                    state,
                });
            }
        }
        if !originals.is_empty() {
            self.state.temp_blocks.push(TempBlocks {
                dimension: p.dimension.clone(),
                originals,
                remaining_ticks: ice_ticks,
                placed_state: None,
            });
        }
        let radius_squared = self.config.winter_radius * self.config.winter_radius;
        let mut frozen = 0;
        for q in players::online() {
            // Teammates are never frozen by a teammate's ability.
            if q.id == p.id
                || q.dimension != p.dimension
                || q.health <= 0.0
                || self.same_team(&p.id, &q.id)
            {
                continue;
            }
            let (dx, dy, dz) = (q.x - p.x, q.y - p.y, q.z - p.z);
            if dx * dx + dy * dy + dz * dz <= radius_squared
                && players::freeze(&q.id, freeze_ticks as u32)
            {
                // Input hooks can run just before the next mod tick. Include
                // that boundary tick so reduction covers the whole host freeze.
                let thaw = self.now + freeze_ticks + 1;
                let immunity = self.config.winter_post_freeze_immunity_seconds
                    * TICKS_PER_SECOND
                    * duration_percent
                    / 100;
                self.frozen.insert(q.id.clone(), (thaw, thaw + immunity));
                frozen += 1;
            }
        }
        self.persist();
        format!(
            "Winter used: ice underfoot, {frozen} nearby player(s) frozen for {} s.",
            freeze_ticks / TICKS_PER_SECOND
        )
    }
    fn season(&self, id: &str) -> &str {
        self.state
            .seasons
            .get(id)
            .map(String::as_str)
            .unwrap_or("winter")
    }
    fn balanced_seasons(&self) -> Vec<&'static str> {
        let counts: Vec<usize> = SEASONS
            .iter()
            .map(|s| {
                self.state
                    .seasons
                    .values()
                    .filter(|assigned| assigned.as_str() == *s)
                    .count()
            })
            .collect();
        let minimum = *counts.iter().min().unwrap();
        SEASONS
            .iter()
            .zip(counts)
            .filter_map(|(s, n)| (n == minimum).then_some(*s))
            .collect()
    }
    fn random_choice(&mut self, id: &str, candidates: &[&str]) -> String {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        // UUIDs supply entropy on first assignment; the persisted counter means
        // repeated rerolls (including after restart) get a fresh draw.
        self.state.random_counter = self.state.random_counter.wrapping_add(1);
        (id, self.now, self.state.random_counter).hash(&mut hash);
        candidates[(hash.finish() % candidates.len() as u64) as usize].into()
    }
    /// Anti alt-farming: a death drops a shard item only when the victim's bank
    /// was positive, the victim has played `alt_min_playtime_minutes`, and the
    /// same killer (or the environment) got no drop from this victim within the
    /// victim's last `alt_drop_cooldown_minutes` of playtime. The bank still
    /// goes down either way.
    fn shard_drop_allowed(&mut self, p: &Player, killer: Option<&Killer>, old: i32) -> bool {
        let played = self.state.playtime.get(&p.id).copied().unwrap_or(0);
        let killer_id = killer.and_then(|k| k.player_id.clone()).unwrap_or_default();
        let why = if old <= 0 {
            Some("bank was not positive")
        } else if played < self.config.alt_min_playtime_minutes * 1200 {
            Some("victim is a new account")
        } else if killer_id == p.id {
            Some("self kill")
        } else {
            None
        };
        let key = format!("{}|{}", p.id, killer_id);
        let why = why.or_else(|| {
            self.state
                .shard_drops
                .get(&key)
                .is_some_and(|&at| played < at + self.config.alt_drop_cooldown_minutes * 1200)
                .then_some("same killer within cooldown")
        });
        if let Some(why) = why {
            eprintln!("[leafsmp] no shard drop for {}: {why}", p.name);
            return false;
        }
        self.state.shard_drops.insert(key, played);
        true
    }
    fn shard_stack(&self, count: u32) -> ItemStack {
        let model = &self.config.item_models["leaf_shard"];
        ItemStack {
            item: self.config.shard_item.clone(),
            count,
            custom_name: Some("Heart".into()),
            lore: vec!["Eat it to get a heart back.".into()],
            custom_data: Some("{leafsmp_shard:1b}".into()),
            item_model: Some(model.item_model.clone()),
            custom_model_data: Some(model.custom_model_data),
        }
    }
    /// PvP shard steal: give the death-produced shard to the killer. False (nothing given) means it goes in the grave.
    fn shard_steal(&mut self, victim: &Player, killer: Option<&Killer>) -> bool {
        let Some(kid) = killer.and_then(|k| k.player_id.as_deref()) else { return false };
        let online = players::online().into_iter().find(|q| q.id == kid);
        let room = online.is_some() && (0..36).any(|i| players::get_slot(kid, InventorySlot::Main(i)).is_none());
        if !shard_goes_to_killer(Some(kid), &victim.id, online.is_some(), room) {
            return false;
        }
        if !players::give_item(kid, &self.shard_stack(self.config.shard_drop_count)) {
            return false;
        }
        let killer_name = online.map_or_else(|| killer.map(|k| k.name.clone()).unwrap_or_default(), |q| q.name);
        players::tell(kid, &format!("You took a heart from {}.", victim.name));
        players::tell(&victim.id, &format!("{killer_name} took a heart from you."));
        true
    }
    /// `ItemStack.CODEC` SNBT of the Leaf Shard stack, the form a grave stores. Same fields as `shard_stack`.
    fn shard_snbt(&self, count: u32) -> String {
        let s = self.shard_stack(count);
        let q = |t: &str| serde_json::to_string(t).expect("string serialization");
        let model = s.item_model.as_deref().map(|m| format!(r#","minecraft:item_model":{}"#, q(m))).unwrap_or_default();
        let cmd = s.custom_model_data.filter(|v| v.is_finite()).map(|v| format!(r#","minecraft:custom_model_data":{{floats:[{v:?}f]}}"#)).unwrap_or_default();
        format!(
            r#"{{id:"{}",count:{},components:{{"minecraft:custom_name":{},"minecraft:lore":[{}],"minecraft:custom_data":{}{model}{cmd}}}}}"#,
            s.item,
            s.count,
            q(s.custom_name.as_deref().unwrap_or("Heart")),
            s.lore.iter().map(|l| q(l)).collect::<Vec<_>>().join(","),
            s.custom_data.as_deref().unwrap_or("{}"),
        )
    }
    fn withdraw(&mut self, p: &Player, args: &str) -> Result<String, String> {
        if self.is_out(&p.id) {
            return Err("You are out of hearts.".into());
        }
        let min = self.config.hearts.withdraw_min;
        let have = self.shards(&p.id);
        let ask: u32 = if args.trim() == "all" {
            (have - min).max(0) as u32
        } else {
            args.trim()
                .parse()
                .map_err(|_| "usage: /withdraw <number|all>".to_owned())?
        };
        let n = eliminate::withdraw_allowed(have, ask, min)
            .ok_or_else(|| format!("You have to keep at least {min} heart."))?;
        // give_item fills inventory and drops the remainder at the player's feet.
        // Each call fits the SDK's stack count limit.
        let mut remaining = n;
        while remaining > 0 {
            let count = remaining.min(64);
            if !players::give_item(&p.id, &self.shard_stack(count)) {
                return Err("Could not give the hearts.".into());
            }
            self.state
                .shards
                .insert(p.id.clone(), self.shards(&p.id) - count as i32);
            *self.state.outstanding.entry(p.id.clone()).or_default() += count;
            self.persist();
            remaining -= count;
        }
        self.refresh(p);
        Ok(format!(
            "Took out {n} heart{}. You have {}/{}.",
            if n == 1 { "" } else { "s" },
            self.shards(&p.id),
            self.config.shard_max
        ))
    }
    fn reroll(&mut self, p: &Player) -> Result<String, String> {
        let selected =
            players::selected_slot(&p.id).ok_or_else(|| "Could not read main hand.".to_owned())?;
        let slot = InventorySlot::Main(selected);
        let cost = self.config.gameplay.reroll_cost;
        let stack = players::get_slot(&p.id, slot)
            .filter(|s| {
                s.count >= cost
                    && s.custom_data
                        .as_deref()
                        .and_then(|tag| scalar(tag, "leafsmp_shard"))
                        == Some("1b")
            })
            .ok_or_else(|| format!("Hold at least {cost} Leaf Shard items in your main hand."))?;
        let candidates: Vec<&str> = SEASONS
            .iter()
            .copied()
            .filter(|s| *s != self.season(&p.id))
            .collect();
        let next = self.random_choice(&p.id, &candidates);
        let mut remainder = stack;
        let model = &self.config.item_models["leaf_shard"];
        remainder.item_model = Some(model.item_model.clone());
        remainder.custom_model_data = Some(model.custom_model_data);
        remainder.count -= cost;
        if !players::set_slot(&p.id, slot, (remainder.count > 0).then_some(&remainder)) {
            return Err("Could not remove reroll cost.".into());
        }
        self.rerolls.insert(p.id.clone(), (self.now, next.clone()));
        self.state.seasons.insert(p.id.clone(), next.clone());
        self.persist();
        self.refresh(p);
        Ok(format!("Season rerolled: {}", title(&next)))
    }
    fn remaining_cooldown(&self, key: &str) -> u64 {
        self.cooldowns
            .get(key)
            .copied()
            .unwrap_or(0)
            .saturating_sub(self.now)
            .div_ceil(TICKS_PER_SECOND)
    }
    fn status(&self, p: &Player) -> String {
        if self.is_out(&p.id) {
            return "You are out of hearts.".into();
        }
        format!(
            "Season: {} | Hearts: {}/{} | Base ability: {}",
            title(self.season(&p.id)),
            self.shards(&p.id),
            self.config.shard_max,
            match self.remaining_cooldown(&format!("{}:base", p.id)) {
                0 => "ready".to_owned(),
                s => format!("{s}s"),
            }
        )
    }
    fn ability_effects(&self, p: &Player, season: &str) {
        if !self.config.juice.enabled {
            return;
        }
        self.juice_burst(p, season, self.config.gameplay.particle_count);
        self.juice_sound(
            p,
            &self.config.juice.season_sounds[season],
            self.config.gameplay.use_sound_pitch,
        );
        players::send_action_bar(&p.id, &format!("{} ability used", title(season)));
    }

    fn activate_trigger(&mut self, p: &Player) {
        if let Some(season) = self.offhand_gem(p) {
            let _ = self.use_gem(p, &season).map_err(|m| players::tell(&p.id, &m)).map(|m| players::tell(&p.id, &m));
        } else {
            let (Ok(message) | Err(message)) = self.use_base(p);
            players::tell(&p.id, &message);
        }
    }
    fn use_base(&mut self, p: &Player) -> Result<String, String> {
        let season = self.season(&p.id).to_owned();
        let (duration, cooldown) = self.power(&p.id, &season)?;
        let key = format!("{}:base", p.id);
        let left = self.remaining_cooldown(&key);
        if left > 0 {
            return Err(format!("{} base recharging: {left}s left.", title(&season)));
        }
        let g = &self.config.gameplay;
        let ticks = |seconds: u64| (seconds * TICKS_PER_SECOND * duration / 100) as u32;
        match season.as_str() {
            "winter" => {
                for q in players::online() {
                    if q.id != p.id
                        && q.dimension == p.dimension
                        && q.health > 0.0
                        && !self.same_team(&p.id, &q.id)
                        && (q.x - p.x).powi(2) + (q.y - p.y).powi(2) + (q.z - p.z).powi(2)
                            <= g.winter_radius.powi(2)
                    {
                        players::apply_effect(
                            &q.id,
                            "minecraft:slowness",
                            ticks(g.winter_slowness_seconds),
                            g.winter_slowness_amplifier as u8,
                            true,
                        );
                    }
                }
            }
            "summer" => {
                players::apply_effect(
                    &p.id,
                    "minecraft:fire_resistance",
                    ticks(g.summer_fire_resistance_seconds),
                    0,
                    true,
                );
                // Break free: Winter's chill ends and the user speeds away.
                players::clear_effect(&p.id, "minecraft:slowness");
                players::apply_effect(
                    &p.id,
                    "minecraft:speed",
                    ticks(g.summer_speed_seconds),
                    g.summer_speed_amplifier as u8,
                    true,
                );
            }
            "spring" => {
                players::clear_effect(&p.id, "minecraft:poison");
                players::clear_effect(&p.id, "minecraft:wither");
                // The heal at once: Instant Health I gives 4 points, and a
                // one-point-per-tick Regeneration burst gives the rest.
                let mut points = g.spring_instant_heal_points;
                if points >= 4 {
                    players::apply_effect(&p.id, "minecraft:instant_health", 1, 0, true);
                    points -= 4;
                }
                let burst = points;
                if burst > 0 {
                    players::apply_effect(&p.id, "minecraft:regeneration", burst, 5, true);
                }
                // Then the slow heal, once the burst has ended.
                self.pending_regen.insert(
                    p.id.clone(),
                    (
                        self.now + u64::from(burst) + 1,
                        ticks(g.spring_regeneration_seconds),
                        g.spring_regeneration_amplifier as u8,
                    ),
                );
                self.harming_shield.insert(
                    p.id.clone(),
                    self.now + ticks(g.spring_harming_shield_seconds) as u64,
                );
            }
            "fall" => {
                if self.base_dashed.contains(&p.id) {
                    return Err("Fall base dash has no charge until you land.".into());
                }
                self.fall_dash(p)?;
                self.base_dashed.insert(p.id.clone());
                if self.safe_landing.insert(p.id.clone(), u64::MAX).is_none() {
                    players::set_attribute_modifier(
                        &p.id,
                        "minecraft:fall_damage_multiplier",
                        SAFE_LANDING_MODIFIER,
                        -1.0,
                        "add_multiplied_total",
                    );
                }
            }
            _ => return Err("Unknown season.".into()),
        }
        self.cooldowns.insert(
            key,
            self.now
                + self.config.gameplay.base_cooldown_seconds * cooldown * TICKS_PER_SECOND / 100,
        );
        self.ability_effects(p, &season);
        Ok(format!(
            "{} {} used.",
            title(&season),
            if season == "winter" {
                "Chill"
            } else {
                "base ability"
            }
        ))
    }
    fn leaf_command(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        if args.trim().is_empty() {
            return self.menu(p, "main");
        }
        if let Some(page) = args.trim().strip_prefix("menu") {
            let page = page.trim();
            if page == "close" {
                players::clear_dialog(&p.id);
                return Ok(None);
            }
            return self.menu(p, if page.is_empty() { "main" } else { page });
        }

        let words: Vec<&str> = args.split_whitespace().collect();
        if let ["story"] = words.as_slice() {
            return self.story_command(p);
        }
        if let ["skip"] = words.as_slice() {
            return self.skip_command(p);
        }
        if let ["poi", rest @ ..] = words.as_slice() {
            return self.tm_poi_command(p, rest);
        }
        if let ["temples", rest @ ..] = words.as_slice() {
            return self.tm_command(p, &rest.join(" "));
        }
        if let ["summer", "netherite", n] = words.as_slice() {
            let n = n.parse::<u32>().map_err(|_| "usage: /leaf summer netherite <amount>".to_owned())?;
            return self.tm_netherite_event(p, n);
        }
        if let ["trigger", mode] = words.as_slice() {
            if !TRIGGERS.contains(mode) {
                return Err("usage: /leaf trigger smart|sneak_swap|swap|double_sneak|both".into());
            }
            self.state.triggers.insert(p.id.clone(), mode.to_string());
            self.last_sneak.remove(&p.id);
            self.persist();
            return Ok(Some(format!(
                "Ability trigger: {mode}. smart = Shift+F or double-sneak (plain F keeps swapping hands); sneak_swap = Shift+F only; Bedrock always supports double-sneak."
            )));
        }
        if let ["spring", mode] = words.as_slice() {
            let mode = match *mode {
                "wall" => SpringBuild::Wall,
                "bridge" => SpringBuild::Bridge,
                "shelter" => SpringBuild::Shelter,
                _ => return Err("usage: /leaf spring <wall|bridge|shelter>".into()),
            };
            self.state.spring_builds.insert(p.id.clone(), mode);
            self.persist();
            return Ok(Some(format!("Spring build: {}", mode.name())));
        }
        if let ["withdraw", n] = words.as_slice() {
            return self.withdraw(p, n).map(Some);
        }
        match words.as_slice() {
            ["settings", rest @ ..] => return self.settings_command(p, rest),
            ["season", season] => return self.shrine_swap(p, season),
            ["shrine", what] => return self.shrine_admin(p, what),
            ["daily"] => return self.daily_command(p),
            ["spawnguy"] => return self.spawn_guy_command(p),
            ["journeyman", rest @ ..] => return self.journeyman_command(p, rest),
            ["journey"] => return self.journey_talk(p).map(Some),
            ["trade"] => return self.trade_command(p, None),
            ["trade", id] => return self.trade_command(p, Some(id)),
            ["tp", name] => return self.tp_request(p, name),
            ["tpaccept"] => return self.tp_accept(p, ""),
            ["tpaccept", name] => return self.tp_accept(p, name),
            ["tpdeny"] => return self.tp_deny(p, ""),
            ["tpdeny", name] => return self.tp_deny(p, name),
            ["tpcancel"] => return self.tp_cancel(p),
            ["revive", name] => return self.revive_command(p, name),
            ["pardon", name] => return self.pardon_command(p, name),
            ["reviveitem"] => return self.revive_item_command(p, None),
            ["reviveitem", name] => return self.revive_item_command(p, Some(name)),
            ["out"] if self.is_admin(&p.id) => return Ok(Some(self.out_list())),
            _ => {}
        }
        if let ["setseason", name, season] = words.as_slice() {
            if !self.is_admin(&p.id) {
                return Err("only admins can set seasons".into());
            }
            if !SEASONS.contains(season) {
                return Err("unknown season".into());
            }
            let target = players::online()
                .into_iter()
                .find(|q| q.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| "player must be online".to_owned())?;
            self.state
                .seasons
                .insert(target.id.clone(), season.to_string());
            self.persist();
            self.refresh(&target);
            return Ok(Some(format!("{} season: {}", target.name, title(season))));
        }
        if let ["clearprotect", name] = words.as_slice() {
            return self.newbie_clear_command(p, name);
        }
        if let ["protect", name, what] = words.as_slice() {
            return self.newbie_protect_command(p, name, what, None);
        }
        if let ["protect", name, "on", minutes] = words.as_slice() {
            return self.newbie_protect_command(p, name, "on", Some(minutes));
        }
        if let ["spawnzone", "status"] = words.as_slice() {
            if !self.is_admin(&p.id) {
                return Err("only admins can read the spawn zone status".into());
            }
            return Ok(Some(self.zone_status_text()));
        }
        match args.trim() {
            "status" | "" => Ok(Some(self.status(p))),
            "registry" => {
                self.reconcile();
                Ok(Some(
                SEASONS
                    .iter()
                    .map(|s| {
                        let label = match &self.state.gems[*s].location {
                            Location::Unclaimed => "unclaimed".into(),
                            Location::Held { player } => format!("held:{player}"),
                            Location::Ground { dimension, x, y, z } => {
                                format!("ground:{dimension}:{x},{y},{z}")
                            }
                        };
                        format!("{s}={label}")
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                ))
            }
            _ => Err("usage: /leaf status|withdraw <n>|revive <name>|spring <wall|bridge|shelter>|settings".into()),
        }
    }
}
impl ServerMod for Leaf {
    fn init() -> Result<(Self, Registration), String> {
        let config = Config::load()?;
        // eprintln from the mod never reaches the server log; warn does, so an admin sees why temples fell back.
        if let Some(why) = &config.temples_error {
            horizon_mod_sdk::warn(&format!("temples config: [temples] ignored, bundled defaults used: {why}"));
        }
        let mut state: State = match storage::get("state.json") {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid Leaf SMP state: {e}"))?,
            None => State::default(),
        };
        for season in SEASONS {
            state.gems.entry(season.into()).or_insert(Gem {
                serial: 0,
                location: Location::Unclaimed,
            });
        }
        for note in state.sanitize(config.shard_min, config.shard_max) {
            horizon_mod_sdk::warn(&format!("state.json repaired: {note}"));
        }
        if state
            .triggers
            .values()
            .any(|trigger| !TRIGGERS.contains(&trigger.as_str()))
        {
            return Err("invalid Leaf SMP state: unknown trigger".into());
        }
        if state
            .seasons
            .values()
            .any(|season| !SEASONS.contains(&season.as_str()))
        {
            return Err("invalid Leaf SMP state: unknown assigned season".into());
        }
        let tm = temples::Runtime::load(&config.temples);
        let leaf = Self {
            rerolls: BTreeMap::new(),
            config,
            state,
            now: 0,
            cooldowns: BTreeMap::new(),
            frozen: BTreeMap::new(),
            dash_charges: BTreeMap::new(),
            base_dashed: BTreeSet::new(),
            last_combat: BTreeMap::new(),
            immune: BTreeSet::new(),
            safe_landing: BTreeMap::new(),
            harming_shield: BTreeMap::new(),
            pending_regen: BTreeMap::new(),
            last_sneak: BTreeMap::new(),
            sneaking: BTreeSet::new(),
            invites: BTreeMap::new(),
            tp: TpState::default(),
            waypoints: Self::load_waypoints(),
            rank_store: Self::load_ranks(),
            rank_rt: ranks::RankRuntime::default(),
            inv_snapshot: BTreeMap::new(),
            chal: ChallengeRuntime::default(),
            tm,
            exit_cd: BTreeMap::new(),
            exit_probe: BTreeMap::new(),
            newbie_notice: BTreeMap::new(),
            newbie_pending: Vec::new(),
            grave_rt: graves::Runtime::default(),
            story: story::Director::default(),
            story_actors: BTreeMap::new(),
        };
        leaf.save()?;
        Ok((
            leaf,
            Registration::new()
                .command("leaf")
                .command("a")
                .command("menu")
                .command("withdraw")
                .command("revive")
                .command("spawn")
                .command("altar")
                .command("leafteam")
                .command("starterkit")
                .command("story")
                .command("skip")
                .command("exitspawn")
                .command("temples")
                .command("graves")
                .command("tpa")
                .command("tpaccept")
                .command("tpdeny")
                .command("tpcancel")
                .command("waypoint")
                .command("waypoints")
                .command("warp")
                .on_tick()
                .on_joins()
                .on_deaths()
                .on_damage()
                .on_swaps()
                .on_sneaks()
                .on_consumes()
                .on_container_inserts()
                .on_item_removals()
                .on_blocks()
                .on_item_uses()
                .on_entity_interactions()
                .on_mob_kills()
                .on_fishing(),
        ))
    }
    fn tick(&mut self, tick: u64) {
        // The engine ticks this mod once more in every other level that has players: those passes only
        // run that level's temple work (mobs and blocks can only be reached from the level a call runs in).
        let again = self.grave_rt.seen == Some(tick);
        self.grave_rt.seen = Some(tick);
        if self.tm_extra_pass(tick) || again {
            // Another level's pass: only that level's graves (and temples, above).
            self.grave_dim_pass(tick);
            return;
        }
        self.now = tick;
        self.grave_second(tick);
        self.grave_dim_pass(tick);
        self.tick_juice();
        self.frozen
            .retain(|_, (_, immune_until)| tick < *immune_until);
        self.reconcile();
        self.tick_altars(tick);
        self.tick_temp_blocks();
        self.tick_fall();
        self.tick_zone(tick);
        self.tick_kit(tick);
        self.tick_story(tick);
        self.exit_tick();
        self.tm_tick(tick);
        self.tp_tick();
        self.newbie_flush();
        if tick.is_multiple_of(20) {
            for online in players::online() {
                *self.state.playtime.entry(online.id.clone()).or_default() += 20;
            }
            self.eliminate_second();
            self.journeyman_second(tick);
            self.newbie_second(tick);
        }
        if tick.is_multiple_of(100) {
            self.tick_mail();
            self.tick_linked();
        }
        if tick.is_multiple_of(200) {
            self.write_feed();
        }
        let due: Vec<_> = self
            .pending_regen
            .iter()
            .filter(|(_, (at, _, _))| tick >= *at)
            .map(|(id, &(_, duration, amplifier))| (id.clone(), duration, amplifier))
            .collect();
        for (id, duration, amplifier) in due {
            self.pending_regen.remove(&id);
            players::apply_effect(&id, "minecraft:regeneration", duration, amplifier, true);
        }
        self.harming_shield.retain(|_, until| tick < *until);
        if self
            .now
            .is_multiple_of(self.config.ui.refresh_ticks.max(20))
        {
            for p in players::online() {
                self.refresh(&p);
            }
        }
    }
    fn incoming_damage(
        &mut self,
        p: &Player,
        attacker: Option<&Killer>,
        _source: &str,
        amount: f32,
    ) -> f32 {
        // The cutscene camera cannot be hurt by anything.
        if self.in_cutscene(&p.id) {
            return 0.0;
        }
        // New-player protection never covers a temple POI: PvP is always on inside one.
        if let Some(aid) = attacker.and_then(|a| a.player_id.as_deref())
            && !self.tm_pvp_zone(p)
            && self.newbie_blocks(&p.id, aid)
        {
            return 0.0;
        }
        // Someone who is out takes no damage and deals none.
        if self.is_out(&p.id) || attacker.and_then(|a| a.player_id.as_deref()).is_some_and(|id| self.is_out(id)) {
            return 0.0;
        }
        if attacker
            .and_then(|a| a.player_id.as_deref())
            .is_some_and(|id| self.same_team(id, &p.id))
        {
            return 0.0;
        }
        // No PvP in the spawn zone: a player hit by a player inside it, or
        // by one standing inside it, takes nothing.
        if let Some(aid) = attacker.and_then(|a| a.player_id.as_deref())
            && aid != p.id
        {
            let zone = &self.config.spawn_zone;
            let attacker_in = players::online().into_iter().find(|a| a.id == aid)
                .is_some_and(|a| zone.contains(&a.dimension, a.x, a.y, a.z));
            if zone.contains(&p.dimension, p.x, p.y, p.z) || attacker_in {
                return 0.0;
            }
        }
        if let Some(aid) = attacker.and_then(|a| a.player_id.as_deref())
            && aid != p.id
        {
            self.combat_mark(&p.id, aid);
        }
        self.tp_damage(&p.id, attacker.and_then(|a| a.player_id.as_deref()), amount);
        if matches!(_source, "minecraft:magic" | "minecraft:indirect_magic")
            && self.harming_shield.get(&p.id).is_some_and(|&until| self.now < until)
        {
            return 0.0;
        }
        if let Some(&(thaw, immune_until)) = self.frozen.get(&p.id) {
            if self.now < thaw {
                return amount * self.config.winter_frozen_damage_multiplier;
            }
            if self.now < immune_until {
                return 0.0;
            }
        }
        amount
    }
    fn swap_hands(&mut self, p: &Player) -> bool {
        let mode = self.trigger(p).to_owned();
        // Legacy modes: an offhand gem never moves into the main hand; swap fires it instead.
        if !matches!(mode.as_str(), "smart" | "sneak_swap") && self.offhand_gem(p).is_some() {
            if swap_fires(&mode, false) {
                self.activate_trigger(p);
            }
            return true;
        }
        // Plain F is always vanilla in smart/sneak_swap; Shift + F fires.
        if !swap_fires(&mode, self.sneaking.contains(&p.id)) {
            return false;
        }
        self.activate_trigger(p);
        true
    }
    fn sneak_changed(&mut self, p: &Player, sneaking: bool) {
        // Sneaking skips the cutscene.
        if sneaking && self.story.filming(&p.id) {
            self.story_skip(&p.id);
            return;
        }
        if sneaking {
            self.sneaking.insert(p.id.clone());
        } else {
            self.sneaking.remove(&p.id);
        }
        if !sneaking
            || !(double_sneak_fires(self.trigger(p))
                || p.name.starts_with(&self.config.bedrock_name_prefix))
        {
            return;
        }
        let now = self.now;
        let window = self.config.double_sneak_window_ticks;
        // A second press inside the window is the double tap; the next press starts over.
        match self.last_sneak.remove(&p.id) {
            Some(last) if now - last <= window => {
                self.activate_trigger(p);
            }
            _ => {
                self.last_sneak.insert(p.id.clone(), now);
            }
        }
    }
    fn player_joined(&mut self, p: &Player) {
        let is_new = !self.state.shards.contains_key(&p.id);
        let start = self.config.shard_start;
        self.state.shards.entry(p.id.clone()).or_insert(start);
        if !self.state.seasons.contains_key(&p.id) {
            let candidates = self.balanced_seasons();
            let choice = self.random_choice(&p.id, &candidates);
            self.state.seasons.insert(p.id.clone(), choice);
        }
        self.newbie_joined(&p.id, is_new);
        self.grave_policy(&p.id);
        self.persist();
        self.flush_mail(&p.id);
        self.refresh(p);
        self.show_bars(&p.id);
        if self.is_out(&p.id) {
            if let Some(me) = players::online().into_iter().find(|q| q.id == p.id) {
                self.ghost_hold(&me);
            }
        }
        self.welcome_chat(p);
        self.story_joined(p, is_new);
    }
    fn player_respawned(&mut self, p: &Player) {
        self.base_dashed.remove(&p.id);
        self.frozen.remove(&p.id);
        // A new body has none of the old attribute modifiers; tick_fall re-adds it.
        self.immune.remove(&p.id);
        self.safe_landing.remove(&p.id);
        self.harming_shield.remove(&p.id);
        self.pending_regen.remove(&p.id);
        self.refresh(p);
        if self.is_out(&p.id) {
            self.ghost_hold(p);
            self.ghost_message(&p.id);
        }
    }
    fn player_left(&mut self, p: &Player) {
        self.rerolls.remove(&p.id);
        self.story_left(&p.id);
        self.newbie_left(&p.id);
        self.base_dashed.remove(&p.id);
        self.frozen.remove(&p.id);
        self.immune.remove(&p.id);
        if self.safe_landing.remove(&p.id).is_some() {
            players::remove_attribute_modifier(
                &p.id,
                "minecraft:fall_damage_multiplier",
                SAFE_LANDING_MODIFIER,
            );
        }
        self.dash_charges.remove(&p.id);
        self.harming_shield.remove(&p.id);
        self.pending_regen.remove(&p.id);
        self.last_sneak.remove(&p.id);
        self.sneaking.remove(&p.id);
        self.invites.remove(&p.id);
        self.last_combat.remove(&p.id);
        self.tp_forget(&p.id);
        self.tm_left(p);
    }
    fn player_died(&mut self, p: &Player, killer: Option<&Killer>) {
        self.log_death(p, killer.map(|k| k.name.as_str()));
        self.last_combat.remove(&p.id);
        self.tp.clear_combat(&p.id);
        self.rerolls.remove(&p.id);
        self.base_dashed.remove(&p.id);
        self.frozen.remove(&p.id);
        let old_shards = self.shards(&p.id);
        // Quiet starter-grace rule: a protected player loses no heart to any death (mob, fall, lava, void,
        // player), so nothing drops, no killer is paid and nobody is eliminated. Never announced.
        let grace = self.newbie_active(&p.id);
        let n = newbie::hearts_after_death(old_shards, self.config.shards_lost_on_death, self.config.shard_min, self.config.shard_max, grace);
        self.state.shards.insert(p.id.clone(), n);
        for gem in self.state.gems.values_mut() {
            if matches!(&gem.location, Location::Held { player } if player == &p.id) {
                gem.location = Self::ground(p);
            }
        }
        // If keepInventory is on, the vanilla stack is still present. Force
        // the gem out; with keepInventory off vanilla has already dropped it.
        for slot in slots() {
            if let Some(mut stack) = players::get_slot(&p.id, slot)
                && let Some((season, _)) = stack.custom_data.as_deref().and_then(gem_tag)
            {
                let model = &self.config.item_models[&format!("gem_{season}")];
                stack.item_model = Some(model.item_model.clone());
                stack.custom_model_data = Some(model.custom_model_data);
                players::set_slot(&p.id, slot, None);
                players::drop_item(&p.dimension, p.x, p.y, p.z, &stack);
            }
        }
        // Everything else the body carries goes to a grave (the gems above were forced out first and keep
        // dropping on the ground, as before). The Leaf Shard this death drops (same anti-farming rules as
        // before) goes into the same grave; only with graves off does it fall on the ground.
        // PvP: the death's shard goes straight to the player who killed them (when they are online with room);
        // every other death, and a full killer inventory, puts it in the grave.
        let farm = if grace { antifarm::Farm::Clean } else { self.farm_kill(p, killer) };
        let produced = n < old_shards && farm == antifarm::Farm::Clean && self.shard_drop_allowed(p, killer, old_shards);
        let stolen = produced && self.shard_steal(p, killer);
        let shard = (produced && !stolen).then(|| self.shard_snbt(self.config.shard_drop_count));
        if self.grave_died(p, shard.as_deref()) {
            players::drop_item(&p.dimension, p.x, p.y, p.z, &self.shard_stack(self.config.shard_drop_count));
        }
        if !grace && n <= self.config.shard_min {
            self.eliminate(&p.id, &p.name, false);
        }
        if farm == antifarm::Farm::Banned
            && let Some(k) = killer.filter(|k| k.player_id.is_some())
        {
            let kid = k.player_id.clone().unwrap_or_default();
            self.eliminate(&kid, &k.name, true);
        }
        self.persist();
        self.refresh(p);
    }
    fn item_consumed(&mut self, p: &Player, stack: &str) {
        if scalar(stack, "leafsmp_shard") != Some("1b") {
            self.challenge_consumed(p);
            return;
        }
        if self.shards(&p.id) >= self.config.shard_max {
            // Consumption events run after vanilla finishes the item. Refund one,
            // using give_item's overflow-at-feet behavior for a full inventory.
            players::give_item(&p.id, &self.shard_stack(1));
            players::tell(&p.id, "You are at the heart limit. Heart returned.");
            return;
        }
        if self.is_out(&p.id) {
            players::give_item(&p.id, &self.shard_stack(1));
            players::tell(&p.id, "You are out. Hearts do not bring you back.");
            return;
        }
        let old = self.shards(&p.id);
        let n = self
            .shards(&p.id)
            .saturating_add(self.config.shards_per_consumption)
            .clamp(self.config.shard_min, self.config.shard_max);
        self.state.shards.insert(p.id.clone(), n);
        // An eaten heart is no longer "withdrawn": it counts in the bank again.
        if let Some(w) = self.state.outstanding.get_mut(&p.id) {
            *w = w.saturating_sub(self.config.shards_per_consumption.max(0) as u32);
            if *w == 0 {
                self.state.outstanding.remove(&p.id);
            }
        }
        self.persist();
        self.refresh(p);
        self.juice_shard(p, old, n);
    }
    fn container_insert(
        &mut self,
        player: Option<&Player>,
        _: BlockPos,
        _: &str,
        stack: &str,
    ) -> bool {
        if gem_tag(stack).is_none() {
            return false;
        }
        if let Some(p) = player {
            players::tell(&p.id, "Leaf gems can't be stored in containers.");
        }
        true
    }
    fn item_used_on_block(&mut self, p: &Player, hand: &str, pos: BlockPos, face: &str, stack: &str) -> bool {
        self.is_out(&p.id) || self.grave_click(p, pos) || self.shrine_click(p, hand, pos) || self.tm_item_use(p, hand, pos, face, stack) || self.zone_item_use(p, pos, face, stack)
    }
    fn player_action(&mut self, p: &Player, action: &str, _: BlockPos, _: u32, stack: &str) -> bool {
        self.is_out(&p.id) || self.zone_action(p, action, stack) || self.tm_action(p, action, stack)
    }
    fn block_broken(&mut self, p: &Player, pos: BlockPos, state: &str) {
        self.grave_block_broken(p, pos, state);
        self.zone_block_broken(p, pos, state);
        self.tm_block_broken(p, pos, state);
        self.challenge_block_broken(p, pos, state);
    }
    fn block_placed(&mut self, p: &Player, pos: BlockPos, state: &str) {
        self.zone_block_placed(p, pos, state);
        if self.tm_table_placed(p, pos, state) {
            return;
        }
        self.tm_block_placed(p, pos, state);
        self.challenge_block_placed(p, pos);
    }
    fn item_entity_removed(&mut self, stack: &str, _: BlockPos, _: &str) {
        if let Some((season, serial)) = gem_tag(stack)
            && let Some(gem) = self.state.gems.get_mut(season)
            && gem.serial == serial
            && matches!(gem.location, Location::Ground { .. })
        {
            gem.serial += 1;
            gem.location = Location::Unclaimed;
            self.persist();
        }
    }
    fn mob_killed(&mut self, p: &Player, kind: &str) {
        self.challenge_mob_killed(p, kind);
        self.tm_credit_kill(p, kind);
        self.tm_key_drop(p, kind);
    }
    fn fish_caught(&mut self, p: &Player, item: &str) {
        self.challenge_fish_caught(p, item);
    }
    fn entity_interacted(&mut self, p: &Player, mob: u32, hand: &str, _: bool, _: &str) -> bool {
        if self.guy_interact(p, mob, hand) || self.journeyman_interact(p, mob, hand) {
            return true;
        }
        self.challenge_mob_interacted(p, mob, hand);
        false
    }
    fn command(&mut self, p: &Player, name: &str, args: &horizon_mod_sdk::server::Args) -> Result<Option<String>, String> {
        let args = args.text();
        match name {
            "menu" => self.menu(p, "main"),
            "a" => {
                self.activate_trigger(p);
                Ok(None)
            }
            "spawn" => {
                if !self.is_admin(&p.id) {
                    return Err("only admins can spawn altars".into());
                }
                let season = args
                    .trim()
                    .strip_prefix("altar:")
                    .filter(|season| SEASONS.contains(season))
                    .ok_or_else(|| "usage: /spawn altar:winter|summer|fall|spring".to_owned())?;
                self.spawn_altar(p, season).map(Some)
            }
            "altar" => {
                if !self.is_admin(&p.id) {
                    return Err("only admins can manage altars".into());
                }
                let words: Vec<&str> = args.split_whitespace().collect();
                match words.as_slice() {
                    ["list"] => Ok(Some(self.list_altars())),
                    ["cancel", season] if SEASONS.contains(season) => {
                        self.cancel_altar(season).map(Some)
                    }
                    _ => Err("usage: /altar list | /altar cancel <season>".into()),
                }
            }
            "withdraw" => self.withdraw(p, args).map(Some),
            "starterkit" => self.starter_kit(p).map(Some),
            "story" => self.story_command(p),
            "skip" => self.skip_command(p),
            "exitspawn" => self.exit_command(p),
            "temples" => self.tm_command(p, args),
            "graves" => self.graves_command(p),
            "tpa" => self.tp_request(p, args.trim()),
            "tpaccept" => self.tp_accept(p, args.trim()),
            "tpdeny" => self.tp_deny(p, args.trim()),
            "tpcancel" => self.tp_cancel(p),
            "waypoint" => self.waypoint_command(p, args),
            "waypoints" => self.waypoint_command(p, "list"),
            "warp" => self.warp_command(p, args.trim()),
            "revive" => self.revive_command(p, args),
            "leafteam" => self.team_command(p, args),
            _ => self.leaf_command(p, args),
        }
    }
}
horizon_mod_sdk::export_server_mod!(Leaf);

/// Whether a beam point is within 0.3 blocks of a mob's bounding box.
fn beam_touches_mob(m: &players::Mob, point: (f64, f64, f64)) -> bool {
    let half = m.width / 2.0 + 0.3;
    (point.0 - m.x).abs() <= half
        && (point.2 - m.z).abs() <= half
        && point.1 >= m.y - 0.3
        && point.1 <= m.y + m.height + 0.3
}

/// `minecraft:zombie_villager` as "zombie villager".
fn mob_name(kind: &str) -> String {
    kind.rsplit(':').next().unwrap_or(kind).replace('_', " ")
}

#[cfg(test)]
mod steal_tests {
    use super::*;

    #[test]
    fn shard_goes_to_a_different_online_killer_with_room() {
        assert!(shard_goes_to_killer(Some("k"), "v", true, true));
        assert!(!shard_goes_to_killer(None, "v", true, true), "mob or world death: grave");
        assert!(!shard_goes_to_killer(Some("v"), "v", true, true), "self kill: grave");
        assert!(!shard_goes_to_killer(Some("k"), "v", false, true), "killer offline: grave");
        assert!(!shard_goes_to_killer(Some("k"), "v", true, false), "full inventory: grave, never the ground");
    }
    #[test]
    fn the_bundled_config_parses_with_no_temples_fallback() {
        let c = Config::parse(include_str!("../config.toml")).expect("bundled config is valid");
        assert!(c.temples_error.is_none());
    }
    #[test]
    fn day_one_has_teleport_and_waypoints_on_and_ranks_off() {
        assert!(Teleport::default().enabled && !ranks::Ranks::default().enabled, "code defaults: tp on, ranks off");
        let c = Config::parse(include_str!("../config.toml")).unwrap();
        assert!(c.teleport.enabled, "/tpa is on");
        assert!(!c.ranks.enabled, "ranks wait for Week 2");
        assert!(c.temples.exclusive.rare_items.is_empty(), "no elytra is given by any POI");
        assert!(temples::Temples::bundled().exclusive.rare_items.is_empty());
        let c = Config::parse(include_str!("../config.toml")).unwrap();
        for w in c.temples.wave.iter().filter(|w| w.temple == "winter" && w.number == 6) {
            for players in [2usize, 4, 8] {
                let q = temples::waves::wave_queue(&w.mobs, players, c.temples.director.extra_player_percent, None);
                for boss in ["rime_king", "avalanche"] {
                    assert_eq!(q.iter().filter(|k| *k == boss).count(), 1, "config.toml: {players} players, {boss}");
                }
            }
        }
    }
    #[test]
    fn a_temples_section_that_parses_but_fails_valid_degrades_to_bundled_defaults() {
        let bundled = include_str!("../config.toml");
        let bad = bundled.replace("nudge_blocks = 8.0", "nudge_blocks = nan");
        assert_ne!(bad, bundled, "the test edit must hit a line");
        let c = Config::parse(&bad).expect("a bad [temples] value must not refuse the whole mod");
        let why = c.temples_error.expect("the reason is recorded");
        assert!(why.contains("nudge_blocks"), "reason names the bad key: {why}");
        assert_eq!(c.temples.director.nudge_blocks, 8.0, "bundled value in use");
        c.temples.valid().unwrap();
    }
    #[test]
    fn a_bad_value_outside_temples_still_refuses_the_config() {
        let bundled = include_str!("../config.toml");
        let bad = bundled.replace("\nteam_max_size = 3\n", "\nteam_max_size = 0\n");
        assert_ne!(bad, bundled, "the test edit must hit a line");
        assert!(Config::parse(&bad).is_err());
    }
    #[test]
    fn legacy_newbie_table_still_loads_and_new_keys_win() {
        let bundled = include_str!("../config.toml");
        let c: Config = toml::from_str(bundled).unwrap();
        assert_eq!(c.join_minutes(), 30.0);
        assert!(!c.join_protection_every_join);
        let legacy = bundled.replace("join_protection_minutes = 30\n", "").replace("join_protection_every_join = false\n", "")
            + "\n[newbie_protection]\nenabled = true\nminutes = 7\n";
        let c: Config = toml::from_str(&legacy).unwrap();
        assert_eq!(c.join_minutes(), 7.0);
        let both = bundled.to_owned() + "\n[newbie_protection]\nenabled = true\nminutes = 7\n";
        assert_eq!(toml::from_str::<Config>(&both).unwrap().join_minutes(), 30.0);
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;

    fn altar(total: u64, remaining: u64) -> Altar {
        Altar { dimension: "minecraft:overworld".into(), x: 0, y: 64, z: 0, total_ticks: total, remaining_ticks: remaining, originals: Vec::new() }
    }
    #[test]
    fn the_smallest_state_file_loads_and_every_optional_part_defaults() {
        let s: State = serde_json::from_str(r#"{"shards":{},"gems":{}}"#).unwrap();
        assert!(s.altars.is_empty() && s.teams.is_empty() && s.social.market.is_empty());
        // `shards` and `gems` are the registry: a file without them is refused, never read as empty.
        assert!(serde_json::from_str::<State>(r#"{"gems":{}}"#).is_err());
        assert!(serde_json::from_str::<State>(r#"{"shards":{}}"#).is_err());
        // A truncated file (a crash mid-write on a filesystem without atomic rename) is refused.
        assert!(serde_json::from_str::<State>(r#"{"shards":{"a":1},"gems":{"#).is_err());
    }
    #[test]
    fn shard_values_outside_i32_are_refused() {
        assert!(serde_json::from_str::<State>(r#"{"shards":{"a":2147483648},"gems":{}}"#).is_err());
        assert!(serde_json::from_str::<State>(r#"{"shards":{"a":-1.5},"gems":{}}"#).is_err());
    }
    #[test]
    fn duplicate_json_keys_keep_the_last_value() {
        let s: State = serde_json::from_str(r#"{"shards":{"a":1,"a":3},"gems":{}}"#).unwrap();
        assert_eq!(s.shards["a"], 3);
    }
    #[test]
    fn sanitize_clamps_shards_into_the_configured_range() {
        let mut s = State::default();
        s.shards.insert("hi".into(), 9_999);
        s.shards.insert("lo".into(), i32::MIN);
        s.shards.insert("ok".into(), 2);
        let notes = s.sanitize(-5, 10);
        assert_eq!((s.shards["hi"], s.shards["lo"], s.shards["ok"]), (10, -5, 2));
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(s.sanitize(-5, 10).is_empty(), "a clean state is left alone");
    }
    #[test]
    fn sanitize_repairs_broken_altar_countdowns() {
        let mut s = State::default();
        s.altars.insert("winter".into(), altar(0, 0));
        s.altars.insert("summer".into(), altar(100, 250));
        s.altars.insert("fall".into(), altar(100, 40));
        let notes = s.sanitize(-10, 10);
        assert_eq!((s.altars["winter"].total_ticks, s.altars["winter"].remaining_ticks), (1, 0));
        assert_eq!((s.altars["summer"].total_ticks, s.altars["summer"].remaining_ticks), (250, 250));
        assert_eq!((s.altars["fall"].total_ticks, s.altars["fall"].remaining_ticks), (100, 40));
        assert_eq!(notes.len(), 2, "{notes:?}");
    }
    fn team(name: &str, leader: &str, members: &[&str]) -> Team {
        Team { name: name.into(), leader: leader.into(), members: members.iter().map(|m| (m.to_string(), m.to_uppercase())).collect() }
    }
    #[test]
    fn sanitize_leaves_each_player_in_one_team_with_a_member_leading() {
        let mut s = State::default();
        s.teams.insert("alpha".into(), team("Alpha", "a", &["a", "b"]));
        s.teams.insert("beta".into(), team("Beta", "b", &["b", "c"]));
        s.teams.insert("gamma".into(), team("Gamma", "a", &["a"]));
        s.teams.insert("delta".into(), team("Delta", "z", &[]));
        let notes = s.sanitize(-10, 10);
        assert_eq!(s.teams.keys().map(String::as_str).collect::<Vec<_>>(), ["alpha", "beta"], "{notes:?}");
        assert_eq!(s.teams["alpha"].members.keys().map(String::as_str).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(s.teams["beta"].members.keys().map(String::as_str).collect::<Vec<_>>(), ["c"]);
        assert_eq!(s.teams["beta"].leader, "c", "b left beta, so its only member leads");
        assert!(s.sanitize(-10, 10).is_empty(), "a second pass changes nothing");
    }
    #[test]
    fn altar_bar_health_is_never_nan_or_past_full() {
        for (total, left) in [(0, 0), (0, 50), (100, 250), (100, 50), (u64::MAX, u64::MAX)] {
            let h = Leaf::altar_bar("winter", &altar(total, left)).health;
            assert!(h.is_finite() && (0.0..=1.0).contains(&h), "{total}/{left}: {h}");
        }
        assert_eq!(Leaf::altar_bar("winter", &altar(100, 50)).health, 0.5);
    }
    #[test]
    fn gem_tags_read_both_serial_spellings_and_refuse_unknown_seasons() {
        assert_eq!(gem_tag(r#"{leafsmp_gem:"winter",leafsmp_serial:7L}"#), Some(("winter", 7)));
        assert_eq!(gem_tag(r#"{leafsmp_gem:"fall",leafsmp_serial:12}"#), Some(("fall", 12)));
        assert_eq!(gem_tag(r#"{leafsmp_serial:3L,leafsmp_gem:"spring"}"#), Some(("spring", 3)));
        assert_eq!(gem_tag(r#"{leafsmp_gem:"autumn",leafsmp_serial:1L}"#), None, "only the four season ids");
        assert_eq!(gem_tag(r#"{leafsmp_gem:"winter"}"#), None, "a gem without a serial is not a gem");
        assert_eq!(gem_tag(r#"{leafsmp_gem:"winter",leafsmp_serial:-1L}"#), None, "serials are never negative");
        assert_eq!(gem_tag(r#"{leafsmp_gem:"winter",leafsmp_serial:99999999999999999999}"#), None, "past u64");
        assert_eq!(gem_tag(""), None);
    }
    #[test]
    fn a_shard_never_goes_to_the_victim_or_an_offline_or_full_killer() {
        assert!(!shard_goes_to_killer(Some("a"), "a", true, true), "suicide");
        assert!(!shard_goes_to_killer(None, "a", true, true), "no killer");
        assert!(!shard_goes_to_killer(Some("b"), "a", false, true), "killer logged out");
        assert!(!shard_goes_to_killer(Some("b"), "a", true, false), "killer at the cap");
        assert!(shard_goes_to_killer(Some("b"), "a", true, true));
    }
    #[test]
    fn text_helpers_handle_empty_and_long_values() {
        assert_eq!(title(""), "");
        assert_eq!(title("winter"), "Winter");
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(TICKS_PER_SECOND * 3_661), "61:01");
        assert_eq!(span(59), "59 s");
        assert_eq!(span(60), "1 min");
        assert_eq!(footprint(0, 64, 0).count(), 9);
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::*;

    #[test]
    fn smart_leaves_plain_f_as_vanilla_swap() {
        assert!(!swap_fires("smart", false));
        assert!(!swap_fires("sneak_swap", false));
    }
    #[test]
    fn smart_fires_on_shift_f() {
        assert!(swap_fires("smart", true));
        assert!(swap_fires("sneak_swap", true));
    }
    #[test]
    fn smart_fires_on_double_sneak_air_or_ground() {
        // sneak_changed has no ground check, so the air-dash fires mid-air too.
        assert!(double_sneak_fires("smart"));
        assert!(!double_sneak_fires("sneak_swap"));
    }
    #[test]
    fn legacy_modes_unchanged() {
        assert!(swap_fires("swap", false) && !swap_fires("swap", true));
        assert!(swap_fires("both", false) && double_sneak_fires("both"));
        assert!(double_sneak_fires("double_sneak") && !swap_fires("double_sneak", false));
        assert!(TRIGGERS.contains(&"smart") && TRIGGERS.contains(&"sneak_swap"));
    }
}
