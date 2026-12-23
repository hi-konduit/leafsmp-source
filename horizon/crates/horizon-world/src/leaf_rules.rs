//! Leaf SMP rule switches (server.toml `[properties]`, read once at dedicated start-up). Process-wide
//! because the rules they gate live in crates that never see the server settings.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static INFINITE_TRADING: AtomicBool = AtomicBool::new(false);
static PEARL_GLOW: AtomicBool = AtomicBool::new(false);
static TRIPWIRE_DUPE: AtomicBool = AtomicBool::new(false);

/// Villager trades never lock and demand never raises prices (`horizon-infinite-trading`).
pub fn infinite_trading() -> bool {
    INFINITE_TRADING.load(Relaxed)
}
/// Thrown ender pearls glow for every viewer and are never culled (`horizon-pearl-glow`).
pub fn pearl_glow() -> bool {
    PEARL_GLOW.load(Relaxed)
}
/// Vanilla 1.21.1 tripwire-hook string dupe works (`horizon-tripwire-dupe`).
pub fn tripwire_dupe() -> bool {
    TRIPWIRE_DUPE.load(Relaxed)
}
pub fn set_infinite_trading(on: bool) {
    INFINITE_TRADING.store(on, Relaxed)
}
pub fn set_pearl_glow(on: bool) {
    PEARL_GLOW.store(on, Relaxed)
}
pub fn set_tripwire_dupe(on: bool) {
    TRIPWIRE_DUPE.store(on, Relaxed)
}

// ---- Leaf SMP spawner variety, temples and item limits (server.toml `[leaf]`) ----
use std::sync::RwLock;

/// Weighted dungeon-spawner mix: `(entity id, weight)`, empty = vanilla.
static SPAWNER_MIX: RwLock<Vec<(String, u32)>> = RwLock::new(Vec::new());

/// Parses `"zombie=20,minecraft:blaze=5"` (weights 0 drop an entry; bad entries are skipped).
pub fn parse_mix(spec: &str) -> Vec<(String, u32)> {
    spec.split(',')
        .filter_map(|e| {
            let (name, weight) = e.split_once('=')?;
            let name = name.trim();
            let weight: u32 = weight.trim().parse().ok()?;
            if name.is_empty() || weight == 0 {
                return None;
            }
            let id = if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") };
            Some((id, weight))
        })
        .collect()
}
/// Turns the dungeon re-roll on with `spec`, or off (vanilla) when `enabled` is false or the mix is empty.
pub fn set_spawner_mix(enabled: bool, spec: &str) {
    let mix = if enabled { parse_mix(spec) } else { Vec::new() };
    *SPAWNER_MIX.write().unwrap() = mix;
}
/// Picks from the mix with `roll(total)` returning a value below `total`; None when the mix is off.
pub fn pick_spawner_mob(roll: impl FnOnce(i32) -> i32) -> Option<String> {
    let mix = SPAWNER_MIX.read().unwrap();
    let total: u32 = mix.iter().map(|m| m.1).sum();
    if total == 0 {
        return None;
    }
    let mut r = roll(total.min(i32::MAX as u32) as i32).max(0) as u32;
    for (id, w) in mix.iter() {
        if r < *w {
            return Some(id.clone());
        }
        r -= *w;
    }
    None
}

/// Season temples (`[leaf] temples*`).
#[derive(Clone, Debug)]
pub struct TempleConfig {
    pub enabled: bool,
    pub min_distance: i32,
    pub max_distance: i32,
    /// Seconds between spawner attempts for the guardians.
    pub respawn_seconds: i32,
    /// Entity id of the winter boss.
    pub winter_boss: String,
}
impl Default for TempleConfig {
    fn default() -> Self {
        Self { enabled: false, min_distance: 1500, max_distance: 4000, respawn_seconds: 60, winter_boss: "minecraft:warden".into() }
    }
}
static TEMPLES: RwLock<Option<TempleConfig>> = RwLock::new(None);
pub fn set_temples(c: TempleConfig) {
    *TEMPLES.write().unwrap() = Some(c);
}
pub fn temples() -> TempleConfig {
    TEMPLES.read().unwrap().clone().unwrap_or_default()
}

/// Mace and netherite-armor limits.
#[derive(Clone, Debug)]
pub struct ItemLimits {
    pub enabled: bool,
    /// "delete" | "downgrade"
    pub netherite_mode: String,
    pub max_maces: u32,
    pub max_netherite_sets: u32,
    pub sweep_interval_ticks: u32,
}
impl Default for ItemLimits {
    fn default() -> Self {
        Self { enabled: false, netherite_mode: "delete".into(), max_maces: 1, max_netherite_sets: 1, sweep_interval_ticks: 40 }
    }
}
/// Per-chunk entity caps (the lag guard in the game's `entity_caps`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityCaps {
    /// Despawnable mobs in one chunk.
    pub mobs: usize,
    /// Persistent mobs in one chunk, counted apart from `mobs`.
    pub persistent_mobs: usize,
    /// Dropped item entities in one chunk.
    pub items: usize,
}
impl Default for EntityCaps {
    fn default() -> Self {
        Self { mobs: 200, persistent_mobs: 512, items: 200 }
    }
}
/// Farlands terrain ring (`[leaf] farlands_*`); radii of 0 turn it off.
static FARLANDS: RwLock<crate::worldgen::farlands::FarlandsConfig> =
    RwLock::new(crate::worldgen::farlands::FarlandsConfig::DISABLED);
pub fn set_farlands(c: crate::worldgen::farlands::FarlandsConfig) {
    *FARLANDS.write().unwrap() = c;
}
pub fn farlands() -> crate::worldgen::farlands::FarlandsConfig {
    *FARLANDS.read().unwrap()
}

static ENTITY_CAPS: RwLock<EntityCaps> = RwLock::new(EntityCaps { mobs: 200, persistent_mobs: 512, items: 200 });
pub fn set_entity_caps(c: EntityCaps) {
    *ENTITY_CAPS.write().unwrap() = c;
}
pub fn entity_caps() -> EntityCaps {
    *ENTITY_CAPS.read().unwrap()
}

static LIMITS: RwLock<Option<ItemLimits>> = RwLock::new(None);
pub fn set_item_limits(c: ItemLimits) {
    *LIMITS.write().unwrap() = Some(c);
}
pub fn item_limits() -> ItemLimits {
    LIMITS.read().unwrap().clone().unwrap_or_default()
}
/// Items that cannot be crafted or smithed by anyone while the limits are on.
pub fn is_limited_item(id: &str) -> bool {
    matches!(
        id,
        "minecraft:mace"
            | "minecraft:netherite_helmet"
            | "minecraft:netherite_chestplate"
            | "minecraft:netherite_leggings"
            | "minecraft:netherite_boots"
    )
}
pub fn crafting_blocked(result_id: &str) -> bool {
    is_limited_item(result_id) && item_limits().enabled
}

#[cfg(test)]
mod leaf_tests {
    use super::*;
    #[test]
    fn entity_caps_default_then_set() {
        assert_eq!(EntityCaps::default(), EntityCaps { mobs: 200, persistent_mobs: 512, items: 200 });
        set_entity_caps(EntityCaps { mobs: 48, persistent_mobs: 512, items: 128 });
        assert_eq!(entity_caps().mobs, 48);
        assert_eq!(entity_caps().items, 128);
        set_entity_caps(EntityCaps::default());
        assert_eq!(entity_caps(), EntityCaps::default());
    }
    #[test]
    fn mix_parses_and_picks() {
        let m = parse_mix("zombie=2, creeper=1,bad,x=0,minecraft:blaze=1");
        assert_eq!(m.len(), 3);
        set_spawner_mix(true, "zombie=2,creeper=1");
        assert_eq!(pick_spawner_mob(|t| { assert_eq!(t, 3); 0 }).unwrap(), "minecraft:zombie");
        assert_eq!(pick_spawner_mob(|_| 2).unwrap(), "minecraft:creeper");
        set_spawner_mix(false, "zombie=2");
        assert!(pick_spawner_mob(|_| 0).is_none());
    }
}
pub fn spawner_mix_on() -> bool {
    !SPAWNER_MIX.read().unwrap().is_empty()
}

static SITES: RwLock<Vec<(String, i32, i32, i32)>> = RwLock::new(Vec::new());
/// Planned temples: (season, x, y, z) of each temple's centre floor.
pub fn set_temple_sites(sites: Vec<(String, i32, i32, i32)>) {
    *SITES.write().unwrap() = sites;
}
pub fn temple_sites() -> Vec<(String, i32, i32, i32)> {
    SITES.read().unwrap().clone()
}
