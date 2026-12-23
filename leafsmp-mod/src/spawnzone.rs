//! Protected spawn zone: a non-op can only move around in it (and chat and run
//! commands): no breaking, placing, buckets, fire, using items on blocks,
//! opening blocks, touching or hitting entities, throwing or dropping. Mobs are
//! swept out. Players walk in and out freely. The pure math is at the top and
//! unit tested; the hooks that use it are at the bottom.
use super::*;

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct SpawnZone {
    pub enabled: bool,
    pub dimension: String,
    /// Inclusive block corner with the smallest coordinates.
    pub min: [i32; 3],
    /// Inclusive block corner with the largest coordinates.
    pub max: [i32; 3],
    /// Unused since players may walk in and out; kept so existing configs parse.
    pub check_ticks: u64,
    /// Ticks between mob sweeps (the engine has no spawn hook, so mobs are
    /// removed after they appear).
    pub mob_sweep_ticks: u64,
    /// Also remove passive mobs found inside (hostile ones always go).
    pub remove_passive: bool,
    /// Mob kinds the sweep never removes (villagers trading at spawn, ...).
    pub keep_kinds: Vec<String>,
    /// Where `/spawn` and `/warp spawn` land (x, y, z, yaw) when no public
    /// waypoint called "spawn" exists. A warp in is the one way back inside.
    pub spawn: [f64; 4],
    /// Blocks around the box where a non-op may not empty a bucket or light a
    /// fire, so fluid and fire cannot be started just outside and flow in.
    pub buffer: i32,
    /// A non-op can do nothing in the box but move (see the module doc). Off:
    /// only building, buckets and fire are refused, as before.
    pub lockdown: bool,
}
impl Default for SpawnZone {
    fn default() -> Self {
        Self {
            enabled: true,
            dimension: "minecraft:overworld".into(),
            min: [-46, 50, -78],
            max: [14, 320, -18],
            check_ticks: 2,
            mob_sweep_ticks: 20,
            remove_passive: true,
            keep_kinds: vec!["minecraft:villager".into(), "minecraft:wandering_trader".into()],
            spawn: [-15.5, 71.0, -39.5, 0.0],
            buffer: 8,
            lockdown: true,
        }
    }
}

impl SpawnZone {
    pub(super) fn valid(&self) -> bool {
        (0..3).all(|i| self.min[i] <= self.max[i])
            && (1..=20).contains(&self.check_ticks)
            && (1..=1200).contains(&self.mob_sweep_ticks)
            && (0..=64).contains(&self.buffer)
            && self.dimension.contains(':')
    }
    /// Whether a non-op's item used on block `pos` (clicked `face`) is refused, and whether the click is
    /// inside the zone (else only within the buffer).
    pub(super) fn item_use_hit(&self, dimension: &str, pos: BlockPos, face: &str, stack: &str) -> (bool, bool) {
        let (dx, dy, dz) = match face {
            "down" => (0, -1, 0),
            "up" => (0, 1, 0),
            "north" => (0, 0, -1),
            "south" => (0, 0, 1),
            "west" => (-1, 0, 0),
            _ => (1, 0, 0),
        };
        let inside = self.contains_block(dimension, pos.x, pos.y, pos.z)
            || self.contains_block(dimension, pos.x + dx, pos.y + dy, pos.z + dz);
        let hit = (inside && (self.lockdown || grief_item(stack)))
            || (fluid_or_fire_item(stack)
                && (self.near_block(dimension, pos.x, pos.y, pos.z, self.buffer)
                    || self.near_block(dimension, pos.x + dx, pos.y + dy, pos.z + dz, self.buffer)));
        (hit, inside)
    }
    /// Whether a block is in the zone (corners inclusive).
    pub(super) fn contains_block(&self, dimension: &str, x: i32, y: i32, z: i32) -> bool {
        self.enabled
            && dimension == self.dimension
            && (self.min[0]..=self.max[0]).contains(&x)
            && (self.min[1]..=self.max[1]).contains(&y)
            && (self.min[2]..=self.max[2]).contains(&z)
    }
    /// Whether a block is in the zone or within `margin` blocks of it.
    pub(super) fn near_block(&self, dimension: &str, x: i32, y: i32, z: i32, margin: i32) -> bool {
        self.enabled
            && dimension == self.dimension
            && (self.min[0] - margin..=self.max[0] + margin).contains(&x)
            && (self.min[1] - margin..=self.max[1] + margin).contains(&y)
            && (self.min[2] - margin..=self.max[2] + margin).contains(&z)
    }
    /// Whether a position (feet, in blocks) is in the zone or within `margin` of it.
    pub(super) fn near(&self, dimension: &str, x: f64, y: f64, z: f64, margin: i32) -> bool {
        x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && self.near_block(dimension, x.floor() as i32, y.floor() as i32, z.floor() as i32, margin)
    }
    /// Whether a position (feet, in blocks) is in the zone.
    pub(super) fn contains(&self, dimension: &str, x: f64, y: f64, z: f64) -> bool {
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            return false;
        }
        self.contains_block(dimension, x.floor() as i32, y.floor() as i32, z.floor() as i32)
    }
    /// Query centres (radius 64 spheres) whose union covers the zone.
    pub(super) fn sweep_centres(&self) -> Vec<(f64, f64, f64)> {
        // A sphere of radius 64 covers a cube of side 70 around its centre.
        const SIDE: i64 = 70;
        let axis = |lo: i32, hi: i32| -> Vec<f64> {
            let len = i64::from(hi) - i64::from(lo) + 1;
            let n = (len + SIDE - 1) / SIDE;
            (0..n)
                .map(|i| {
                    let start = i64::from(lo) + i * SIDE;
                    let end = (start + SIDE).min(i64::from(hi) + 1);
                    (start + end) as f64 / 2.0
                })
                .collect()
        };
        let (xs, ys, zs) = (
            axis(self.min[0], self.max[0]),
            axis(self.min[1], self.max[1]),
            axis(self.min[2], self.max[2]),
        );
        let mut out = Vec::new();
        for &x in &xs {
            for &y in &ys {
                for &z in &zs {
                    out.push((x, y, z));
                }
            }
        }
        out
    }
}

const HOSTILE: &[&str] = &[
    "blaze", "bogged", "breeze", "cave_spider", "creaking", "creeper", "drowned", "elder_guardian",
    "enderman", "endermite", "evoker", "ghast", "giant", "guardian", "hoglin", "husk", "magma_cube",
    "phantom", "piglin_brute", "pillager", "ravager", "shulker", "silverfish", "skeleton", "slime",
    "spider", "stray", "vex", "vindicator", "warden", "witch", "wither_skeleton", "zoglin", "zombie",
    "zombie_villager", "zombified_piglin", "piglin",
];
pub(super) fn is_hostile(kind: &str) -> bool {
    HOSTILE.contains(&kind.strip_prefix("minecraft:").unwrap_or(kind))
}
/// Held items that never get used on a block inside the zone by a non-op:
/// buckets, fire and things that place entities.
/// The item a placed block state came from (`oak_stairs[..]` -> `oak_stairs`).
pub(super) fn placed_item(state: &str) -> Option<String> {
    let id = state.split('[').next()?.trim();
    if id.is_empty() || id.ends_with(":air") {
        return None;
    }
    let id = match id {
        "minecraft:wall_torch" => "minecraft:torch".to_string(),
        "minecraft:soul_wall_torch" => "minecraft:soul_torch".to_string(),
        "minecraft:redstone_wall_torch" => "minecraft:redstone_torch".to_string(),
        "minecraft:redstone_wire" => "minecraft:redstone".to_string(),
        "minecraft:tripwire" => "minecraft:string".to_string(),
        other => other
            .replace("_wall_hanging_sign", "_hanging_sign")
            .replace("_wall_sign", "_sign")
            .replace("_wall_banner", "_banner")
            .replace("_wall_head", "_head")
            .replace("_wall_skull", "_skull")
            .replace("_wall_fan", "_fan"),
    };
    Some(id)
}

/// The short item id of a stack's SNBT (`minecraft:` removed); empty for `-`.
pub(super) fn short_id(stack: &str) -> &str {
    let id = stack
        .split("id:\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or("");
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Items that put fluid or fire into the world.
pub(super) fn fluid_or_fire_item(stack: &str) -> bool {
    let short = short_id(stack);
    short.ends_with("_bucket") || short == "bucket" || short == "flint_and_steel" || short == "fire_charge"
}

/// Items a non-op may not use in the air or on a fluid in the zone: buckets,
/// everything thrown or shot, fire, spawn eggs, boats, fishing and so on.
/// Food and drink are fine.
pub(super) fn use_item_denied(stack: &str) -> bool {
    let short = short_id(stack);
    grief_item(stack)
        || fluid_or_fire_item(stack)
        || [
            "ender_pearl", "ender_eye", "snowball", "egg", "blue_egg", "brown_egg", "trident", "bow", "crossbow",
            "splash_potion", "lingering_potion", "experience_bottle", "firework_rocket", "wind_charge",
            "fishing_rod", "lead", "brush", "shears", "name_tag",
        ]
        .contains(&short)
        || short.ends_with("_egg")
}

pub(super) fn grief_item(stack: &str) -> bool {
    let id = stack
        .split("id:\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or("");
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    short.ends_with("_bucket")
        || short == "bucket"
        || ["flint_and_steel", "fire_charge", "armor_stand", "end_crystal", "tnt_minecart",
            "lava_bucket", "water_bucket", "item_frame", "glow_item_frame", "painting"]
            .contains(&short)
        || short.ends_with("_spawn_egg")
        || short.ends_with("_boat")
        || short.ends_with("_raft")
        || short.ends_with("minecart")
}

/// A break at `pos` is undone: the zone is on, the block is inside it (corners included) and the player is no admin.
pub(super) fn zone_denies_break(zone: &SpawnZone, dimension: &str, pos: BlockPos, admin: bool) -> bool {
    !admin && zone.contains_block(dimension, pos.x, pos.y, pos.z)
}

impl Leaf {
    pub(super) fn zone_in(&self, p: &Player) -> bool {
        self.config.spawn_zone.contains(&p.dimension, p.x, p.y, p.z)
    }
    pub(super) fn tick_zone(&mut self, tick: u64) {
        let zone = &self.config.spawn_zone;
        if zone.enabled && tick.is_multiple_of(zone.mob_sweep_ticks) {
            self.sweep_zone_mobs();
        }
    }
    fn sweep_zone_mobs(&self) {
        let zone = &self.config.spawn_zone;
        // Only sweep a loaded area: skip when nobody is online.
        if players::online().is_empty() {
            return;
        }
        let mut seen = BTreeSet::new();
        for (cx, cy, cz) in zone.sweep_centres() {
            for m in players::mobs_near(&zone.dimension, cx, cy, cz, 64.0) {
                if !seen.insert(m.id) || !zone.contains(&zone.dimension, m.x, m.y, m.z) {
                    continue;
                }
                if m.owner.is_some()
                    || m.ridden_by.is_some()
                    || zone.keep_kinds.contains(&m.kind)
                    || (!zone.remove_passive && !is_hostile(&m.kind))
                {
                    continue;
                }
                players::remove_mob(m.id);
            }
        }
    }
    /// An item used on a block. In the zone a non-op can use nothing on any
    /// block (this includes an empty hand: no chests, doors, levers, ...). Just
    /// outside it, within `buffer`, fluid and fire items are refused too.
    pub(super) fn zone_item_use(&self, p: &Player, pos: BlockPos, face: &str, stack: &str) -> bool {
        self.zone_item_use_in(&self.config.spawn_zone, "spawn", p, pos, face, stack)
    }
    /// `zone_item_use` for any zone; `name` completes the refusal message.
    pub(super) fn zone_item_use_in(&self, zone: &SpawnZone, name: &str, p: &Player, pos: BlockPos, face: &str, stack: &str) -> bool {
        if !zone.enabled || self.is_admin(&p.id) {
            return false;
        }
        let (hit, inside) = zone.item_use_hit(&p.dimension, pos, face, stack);
        if hit {
            players::send_action_bar(&p.id, &if inside { format!("§cYou can't do that in {name}.") } else { format!("§cToo close to {name} for that.") });
        }
        hit
    }
    /// A guest's action that is not an item used on a block: `use-item` (air,
    /// fluid), `attack`, `interact` or `drop`. True cancels it.
    pub(super) fn zone_action(&self, p: &Player, action: &str, stack: &str) -> bool {
        self.zone_action_in(&self.config.spawn_zone, "spawn", p, action, stack)
    }
    pub(super) fn zone_action_in(&self, zone: &SpawnZone, name: &str, p: &Player, action: &str, stack: &str) -> bool {
        if !zone.enabled || self.is_admin(&p.id) {
            return false;
        }
        let inside = zone.contains(&p.dimension, p.x, p.y, p.z);
        let hit = match action {
            "use-item" => {
                (inside && if zone.lockdown { use_item_denied(stack) } else { grief_item(stack) })
                    // A bucket reaches ~5 blocks: refuse it where its water could reach the buffer.
                    || (fluid_or_fire_item(stack)
                        && zone.near(&p.dimension, p.x, p.y, p.z, zone.buffer + 6))
            }
            "attack" | "interact" | "drop" => inside && zone.lockdown,
            _ => false,
        };
        if hit {
            players::send_action_bar(&p.id, &format!("§cYou can't do that in {name}."));
        }
        hit
    }
    /// `block-broken` is only told after the fact: put the block back.
    pub(super) fn zone_block_broken(&self, p: &Player, pos: BlockPos, state: &str) {
        self.zone_block_broken_in(&self.config.spawn_zone, "spawn", p, pos, state);
    }
    pub(super) fn zone_block_broken_in(&self, zone: &SpawnZone, name: &str, p: &Player, pos: BlockPos, state: &str) {
        // Horizon refuses a non-op's break inside `horizon-protect-zone` before anything is removed or dropped
        // (`protect::player_break_blocked`); this puts the block back for any zone that list does not cover.
        if zone_denies_break(zone, &p.dimension, pos, self.is_admin(&p.id)) {
            level::set_block(&p.dimension, level::BlockPos { x: pos.x, y: pos.y, z: pos.z }, state);
            players::send_action_bar(&p.id, &format!("§cYou can't break blocks in {name}."));
        }
    }
    /// Same for placement: take the block away again.
    pub(super) fn zone_block_placed(&self, p: &Player, pos: BlockPos, state: &str) {
        self.zone_block_placed_in(&self.config.spawn_zone, "spawn", p, pos, state);
    }
    pub(super) fn zone_block_placed_in(&self, zone: &SpawnZone, name: &str, p: &Player, pos: BlockPos, state: &str) {
        if zone.contains_block(&p.dimension, pos.x, pos.y, pos.z) && !self.is_admin(&p.id) {
            level::set_block(&p.dimension, level::BlockPos { x: pos.x, y: pos.y, z: pos.z }, "minecraft:air");
            // The block goes back to the player who placed it.
            if let Some(item) = placed_item(state) {
                players::give_item(&p.id, &super::kit::plain(&item, 1));
            }
            players::send_action_bar(&p.id, &format!("§cYou can't build in {name}."));
        }
    }
    /// `/spawn`: a warp (warmup, combat and cooldown rules) to the public
    /// "spawn" waypoint, or the configured spawn point.
    pub(super) fn warp_spawn(&mut self, p: &Player) -> Result<Option<String>, String> {
        let dest = match self.waypoints.resolve(&p.id, "spawn") {
            Some((point, _)) => point.clone(),
            None => {
                let [x, y, z, yaw] = self.config.spawn_zone.spawn;
                super::waypoint::Waypoint {
                    dimension: self.config.spawn_zone.dimension.clone(),
                    x,
                    y,
                    z,
                    yaw: yaw as f32,
                    pitch: 0.0,
                }
            }
        };
        self.tp_warp(p, "spawn".into(), dest)
    }
    pub(super) fn zone_status_text(&self) -> String {
        let z = &self.config.spawn_zone;
        let online = players::online();
        let inside = online.iter().filter(|p| z.contains(&p.dimension, p.x, p.y, p.z)).count();
        format!(
            "spawn_zone enabled={} lockdown={} buffer={} dimension={} min={:?} max={:?} mob_sweep_ticks={} remove_passive={}\nplayers physically inside: {} of {} online",
            z.enabled, z.lockdown, z.buffer, z.dimension, z.min, z.max, z.mob_sweep_ticks, z.remove_passive,
            inside, online.len()
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_non_admin_break_inside_the_zone_is_undone_on_every_face_of_the_box() {
        let z = SpawnZone::default();
        let bp = |x, y, z| BlockPos { x, y, z };
        for pos in [bp(-46, 50, -78), bp(14, 320, -18), bp(-16, 71, -40), bp(14, 50, -78)] {
            assert!(zone_denies_break(&z, "minecraft:overworld", pos, false), "{pos:?}");
            assert!(!zone_denies_break(&z, "minecraft:overworld", pos, true), "an admin may edit {pos:?}");
        }
        for pos in [bp(15, 71, -40), bp(-47, 71, -40), bp(0, 49, -40), bp(0, 321, -40), bp(0, 71, -17)] {
            assert!(!zone_denies_break(&z, "minecraft:overworld", pos, false), "{pos:?} is outside");
        }
        assert!(!zone_denies_break(&z, "minecraft:the_nether", bp(0, 71, -40), false), "other dimension");
        let off = SpawnZone { enabled: false, ..SpawnZone::default() };
        assert!(!zone_denies_break(&off, "minecraft:overworld", bp(0, 71, -40), false), "a disabled zone protects nothing");
    }

    use super::*;

    const OV: &str = "minecraft:overworld";

    #[test]
    fn temple_zone_refuses_buckets_and_building_items_but_not_chests() {
        let z = SpawnZone {
            dimension: OV.into(),
            min: [-868, 55, 1922],
            max: [-674, 107, 2136],
            buffer: 8,
            lockdown: false,
            ..SpawnZone::default()
        };
        let at = |x, y, z| BlockPos { x, y, z };
        let bucket = r#"{id:"minecraft:water_bucket",count:1}"#;
        let chest_use = "-";
        // A bucket on a block anywhere in the region, face outward from it, is refused.
        assert_eq!(z.item_use_hit(OV, at(-800, 66, 2000), "up", bucket), (true, true));
        // A bucket clicked just outside the region is still refused inside the buffer, not beyond it.
        assert_eq!(z.item_use_hit(OV, at(-868 - 8, 66, 2000), "up", bucket), (true, false));
        assert_eq!(z.item_use_hit(OV, at(-868 - 9, 66, 2000), "up", bucket), (false, false));
        // Lava and fire, armor stands and boats too; an empty hand on a block in the region is fine.
        for item in ["lava_bucket", "flint_and_steel", "fire_charge", "armor_stand", "oak_boat", "powder_snow_bucket"] {
            assert!(z.item_use_hit(OV, at(-800, 66, 2000), "up", &format!(r#"{{id:"minecraft:{item}",count:1}}"#)).0, "{item}");
        }
        assert!(!z.item_use_hit(OV, at(-800, 66, 2000), "up", chest_use).0);
        // Other dimension: nothing.
        assert!(!z.item_use_hit("minecraft:the_nether", at(-800, 66, 2000), "up", bucket).0);
    }
    #[test]
    fn placed_blocks_refund_their_item() {
        assert_eq!(placed_item("minecraft:oak_stairs[facing=east]").as_deref(), Some("minecraft:oak_stairs"));
        assert_eq!(placed_item("minecraft:wall_torch[facing=north]").as_deref(), Some("minecraft:torch"));
        assert_eq!(placed_item("minecraft:oak_wall_sign[facing=north]").as_deref(), Some("minecraft:oak_sign"));
        assert_eq!(placed_item("minecraft:air"), None);
    }
    #[test]
    fn contains_is_inclusive_on_blocks() {
        let z = SpawnZone::default();
        assert!(z.contains_block(OV, -46, 50, -78));
        assert!(z.contains_block(OV, 14, 320, -18));
        assert!(!z.contains_block(OV, 15, 100, -40));
        assert!(!z.contains_block(OV, -47, 100, -40));
        assert!(!z.contains_block(OV, 0, 49, -40));
        assert!(!z.contains_block(OV, 0, 321, -40));
        assert!(!z.contains_block("minecraft:the_nether", 0, 100, -40));
    }
    #[test]
    fn contains_position_floors_and_rejects_nan() {
        let z = SpawnZone::default();
        assert!(z.contains(OV, 14.99, 60.0, -18.01));
        assert!(!z.contains(OV, 15.0, 60.0, -30.0));
        assert!(z.contains(OV, -45.5, 60.0, -77.9));
        assert!(!z.contains(OV, -46.01, 60.0, -30.0), "-46.01 floors to block -47");
        assert!(!z.contains(OV, f64::NAN, 60.0, -30.0));
        let mut off = z.clone();
        off.enabled = false;
        assert!(!off.contains(OV, 0.0, 60.0, -30.0));
    }
    #[test]
    fn buffer_extends_the_box_on_every_side() {
        let z = SpawnZone::default();
        assert!(z.near_block(OV, 15 + 7, 100, -40, 8));
        assert!(z.near_block(OV, 14 + 8, 100, -40, 8));
        assert!(!z.near_block(OV, 14 + 9, 100, -40, 8));
        assert!(z.near_block(OV, -46 - 8, 100, -40, 8));
        assert!(!z.near_block(OV, -46 - 9, 100, -40, 8));
        assert!(z.near_block(OV, 0, 100, -78 - 8, 8));
        assert!(!z.near_block(OV, 0, 100, -18 + 9, 8));
        assert!(!z.near_block("minecraft:the_nether", 0, 100, -40, 8));
        assert!(z.near(OV, 22.9, 70.0, -40.0, 8));
        assert!(!z.near(OV, 23.0, 70.0, -40.0, 8));
        let mut off = z.clone();
        off.enabled = false;
        assert!(!off.near(OV, 0.0, 70.0, -40.0, 8));
    }
    #[test]
    fn use_item_deny_list() {
        for id in ["ender_pearl", "snowball", "egg", "trident", "bow", "crossbow", "splash_potion", "water_bucket",
            "bucket", "lava_bucket", "flint_and_steel", "fire_charge", "wind_charge", "firework_rocket", "fishing_rod",
            "pig_spawn_egg", "oak_boat"] {
            assert!(use_item_denied(&format!(r#"{{id:"minecraft:{id}",count:1}}"#)), "{id}");
        }
        for id in ["bread", "golden_apple", "potion", "cobblestone", "shield", "diamond_sword"] {
            assert!(!use_item_denied(&format!(r#"{{id:"minecraft:{id}",count:1}}"#)), "{id}");
        }
        assert!(!use_item_denied("-"));
        assert!(fluid_or_fire_item(r#"{id:"minecraft:milk_bucket",count:1}"#));
        assert!(!fluid_or_fire_item(r#"{id:"minecraft:ender_pearl",count:1}"#));
    }
    #[test]
    fn sweep_centres_cover_the_zone() {
        let z = SpawnZone::default();
        let centres = z.sweep_centres();
        assert!(!centres.is_empty() && centres.len() <= 8);
        // Every sampled block of the zone is within 64 of some centre.
        for x in (-46..=14).step_by(5) {
            for y in (50..=320).step_by(7) {
                for zz in (-78..=-18).step_by(5) {
                    let ok = centres.iter().any(|c| {
                        let d = (f64::from(x) - c.0).powi(2) + (f64::from(y) - c.1).powi(2) + (f64::from(zz) - c.2).powi(2);
                        d.sqrt() <= 64.0
                    });
                    assert!(ok, "{x},{y},{zz} uncovered");
                }
            }
        }
    }
    #[test]
    fn config_defaults_and_old_configs() {
        let z: SpawnZone = toml::from_str("").unwrap();
        assert!(z.enabled && z.valid());
        assert_eq!(z.min, [-46, 50, -78]);
        assert_eq!(z.max, [14, 320, -18]);
        assert!(z.lockdown && z.buffer == 8, "new keys default on for configs without them");
        let z: SpawnZone = toml::from_str("enabled = false\nmin = [0,0,0]\nmax = [1,1,1]").unwrap();
        assert!(!z.enabled && z.valid());
        let bad: SpawnZone = toml::from_str("min = [5,0,0]\nmax = [1,1,1]").unwrap();
        assert!(!bad.valid());
        assert!(toml::from_str::<SpawnZone>("bogus = 1").is_err());
    }
    #[test]
    fn bundled_config_parses_with_the_zone() {
        let c: Config = toml::from_str(include_str!("../config.toml")).unwrap();
        assert!(c.spawn_zone.valid() && c.spawn_zone.enabled);
        assert_eq!(c.spawn_zone.min, [-46, 50, -78]);
    }
    #[test]
    fn grief_items() {
        assert!(grief_item(r#"{id:"minecraft:lava_bucket",count:1}"#));
        assert!(grief_item(r#"{id:"minecraft:flint_and_steel",count:1}"#));
        assert!(grief_item(r#"{id:"minecraft:oak_boat",count:1}"#));
        assert!(!grief_item(r#"{id:"minecraft:cobblestone",count:1}"#));
        assert!(!grief_item("-"));
    }
    #[test]
    fn hostile_list() {
        assert!(is_hostile("minecraft:zombie"));
        assert!(is_hostile("minecraft:creeper"));
        assert!(!is_hostile("minecraft:cow"));
    }
}
