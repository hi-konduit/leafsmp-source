//! Leaf SMP season temples: four 29x29 hangout/fight builds, one per quadrant around the world
//! origin, each tied to a season altar. They are written chunk by chunk during decoration: every
//! chunk places only the part of a temple inside it, so no cross-chunk writes or state are needed.
//! Guardians come from spawner blocks (timer = spawner delay). Overworld only.
use super::*;
use crate::leaf_rules::TempleConfig;
use crate::nbt::{Compound, Tag};
use std::sync::Mutex;

/// Half the side of the temple: it spans `-R..=R` around its centre.
const R: i32 = 14;
/// Quadrant signs (x, z) per season: spring NW, summer NE, fall SE, winter SW.
const QUADRANT: [(i32, i32); 4] = [(-1, -1), (1, -1), (1, 1), (-1, 1)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TemplePlan {
    pub season: usize,
    /// Centre block column and the y of the floor.
    pub x: i32,
    pub z: i32,
    pub y: i32,
}
impl TemplePlan {
    /// Chunk range (inclusive) the temple touches.
    fn covers(&self, cx: i32, cz: i32) -> bool {
        (self.x - R) >> 4 <= cx && cx <= (self.x + R) >> 4 && (self.z - R) >> 4 <= cz && cz <= (self.z + R) >> 4
    }
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
fn unit(seed: i64, season: usize, attempt: u64, salt: u64) -> f64 {
    let h = mix((seed as u64) ^ mix(season as u64 * 1000 + attempt * 10 + salt + 77));
    (h >> 11) as f64 / (1u64 << 53) as f64
}
/// The candidate centre for a season: a distance in `[min, max]` from the origin, 10..80 degrees into
/// its quadrant, snapped to a chunk centre.
pub(crate) fn candidate(seed: i64, cfg: &TempleConfig, origin: [i32; 2], season: usize, attempt: u64) -> [i32; 2] {
    let (lo, hi) = (cfg.min_distance.min(cfg.max_distance) as f64, cfg.max_distance.max(cfg.min_distance) as f64);
    let dist = lo + unit(seed, season, attempt, 1) * (hi - lo);
    let angle = (10.0 + unit(seed, season, attempt, 2) * 70.0).to_radians();
    let (sx, sz) = QUADRANT[season];
    let x = origin[0] + sx * (dist * angle.cos()) as i32;
    let z = origin[1] + sz * (dist * angle.sin()) as i32;
    [(x >> 4) * 16 + 8, (z >> 4) * 16 + 8]
}

static CACHE: Mutex<Option<((i64, i32, i32, [i32; 2]), Vec<TemplePlan>)>> = Mutex::new(None);

/// The four plans for this world, searched once (the first chunk decorated pays for it): the first of
/// 24 candidates per season that is dry, and flat within 12 blocks, else the flattest.
pub(crate) fn plans(
    seed: i64,
    cfg: &TempleConfig,
    origin: [i32; 2],
    mut height: impl FnMut(i32, i32) -> Option<(i32, bool)>,
) -> Vec<TemplePlan> {
    let key = (seed, cfg.min_distance, cfg.max_distance, origin);
    let mut cache = CACHE.lock().unwrap();
    if let Some((k, p)) = cache.as_ref()
        && *k == key
    {
        return p.clone();
    }
    let mut out = Vec::new();
    for season in 0..4 {
        let mut best: Option<(i32, TemplePlan)> = None;
        for attempt in 0..24 {
            let [x, z] = candidate(seed, cfg, origin, season, attempt);
            let mut hs = Vec::new();
            let mut wet = false;
            for (dx, dz) in [(0, 0), (-12, -12), (12, -12), (-12, 12), (12, 12)] {
                if let Some((h, w)) = height(x + dx, z + dz) {
                    hs.push(h);
                    wet |= w;
                }
            }
            if hs.len() < 5 {
                continue;
            }
            let (lo, hi) = (*hs.iter().min().unwrap(), *hs.iter().max().unwrap());
            let spread = hi - lo + if wet { 40 } else { 0 };
            let plan = TemplePlan { season, x, z, y: hs[0].max(lo + (hi - lo) / 2) };
            if best.as_ref().is_none_or(|b| spread < b.0) {
                best = Some((spread, plan));
            }
            if spread <= 12 {
                break;
            }
        }
        out.extend(best.map(|b| b.1));
    }
    let sites: Vec<_> = out.iter().map(|p| (["spring", "summer", "fall", "winter"][p.season].to_owned(), p.x, p.y, p.z)).collect();
    let text: String = sites.iter().map(|(n, x, y, z)| format!("{n} {x} {y} {z}\n")).collect();
    let _ = std::fs::write("leaf-temples.txt", text);
    crate::leaf_rules::set_temple_sites(sites);
    *cache = Some((key, out.clone()));
    out
}
/// Plans whose footprint includes chunk (cx, cz).
pub(crate) fn touching(all: &[TemplePlan], cx: i32, cz: i32) -> Vec<TemplePlan> {
    all.iter().copied().filter(|p| p.covers(cx, cz)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cell {
    Keep,
    Air,
    Block(&'static str),
    Chest(&'static str),
    Spawner(&'static str, u8),
}

fn palette(season: usize) -> (&'static str, &'static str, &'static str) {
    // (floor accent, pillar, altar block)
    match season {
        0 => ("minecraft:mossy_stone_bricks", "minecraft:cherry_log", "minecraft:cherry_planks"),
        1 => ("minecraft:cut_sandstone", "minecraft:chiseled_sandstone", "minecraft:smooth_sandstone"),
        2 => ("minecraft:orange_terracotta", "minecraft:dark_oak_log", "minecraft:red_terracotta"),
        _ => ("minecraft:snow_block", "minecraft:quartz_pillar", "minecraft:packed_ice"),
    }
}
fn loot(season: usize) -> &'static str {
    ["minecraft:chests/jungle_temple", "minecraft:chests/desert_pyramid", "minecraft:chests/pillager_outpost", "minecraft:chests/woodland_mansion"][season]
}
/// The guardian of a spawner slot: 0/1 at (-7,0)/(7,0), 2/3 at (0,-7)/(0,7).
fn guardian(season: usize, slot: u8, boss: &'static str) -> &'static str {
    match (season, slot) {
        (0, 0 | 1) => "minecraft:vindicator",
        (0, _) => "minecraft:evoker",
        (1, 0 | 1) => "minecraft:husk",
        (1, _) => "minecraft:blaze",
        (2, 0 | 1) => "minecraft:pillager",
        (2, _) => "minecraft:ravager",
        (_, 3) => boss,
        _ => "minecraft:stray",
    }
}

/// What the temple has at offset (u, v) and height dy over its floor (dy 0 is the floor).
fn cell(season: usize, u: i32, v: i32, dy: i32) -> Cell {
    let (floor, pillar, altar) = palette(season);
    let (au, av) = (u.abs(), v.abs());
    let r = au.max(av);
    if r > R {
        return Cell::Keep;
    }
    if dy < 0 {
        return Cell::Block("minecraft:stone_bricks");
    }
    if dy > 16 {
        return Cell::Keep;
    }
    if dy == 0 {
        return Cell::Block(if au + av <= 7 || (au % 4 == 0 && av % 4 == 0) { floor } else { "minecraft:stone_bricks" });
    }
    // Outer wall with a 5-wide gate in the middle of each side.
    if r == R {
        let gate = (au <= 2 && av == R) || (av <= 2 && au == R);
        return match dy {
            1..=4 if gate => Cell::Air,
            5 if gate => Cell::Block(altar),
            1..=5 => Cell::Block("minecraft:stone_bricks"),
            6 if (u + v) % 2 == 0 => Cell::Block("minecraft:stone_bricks"),
            _ => Cell::Air,
        };
    }
    // Spawner pedestals and the guardians' spawners.
    for (slot, (su, sv)) in [(-7, 0), (7, 0), (0, -7), (0, 7)].into_iter().enumerate() {
        if u == su && v == sv {
            return match dy {
                1 => Cell::Spawner("", slot as u8),
                _ => Cell::Air,
            };
        }
    }
    // Loot chests in the corners and mid-sides, inside the wall.
    if dy == 1 && ((au == 12 && av == 12) || (au == 12 && v == 0) || (u == 0 && av == 12)) {
        return Cell::Chest(loot(season));
    }
    // Colonnade.
    if (au == 10 && (av == 10 || v == 0)) || (u == 0 && av == 10) {
        return match dy {
            1..=6 => Cell::Block(pillar),
            7 => Cell::Block(altar),
            _ => Cell::Air,
        };
    }
    // Inner four pillars.
    if au == 5 && av == 5 {
        return match dy {
            1..=3 => Cell::Block("minecraft:chiseled_stone_bricks"),
            4 => Cell::Block("minecraft:sea_lantern"),
            _ => Cell::Air,
        };
    }
    // Central altar.
    if au <= 1 && av <= 1 {
        return match dy {
            1 => Cell::Block(altar),
            2 | 3 if u == 0 && v == 0 => Cell::Block("minecraft:chiseled_stone_bricks"),
            4 if u == 0 && v == 0 => Cell::Block("minecraft:sea_lantern"),
            _ => Cell::Air,
        };
    }
    Cell::Air
}

fn short(v: i32) -> Tag {
    Tag::Short(v.clamp(0, 32767) as i16)
}
fn spawner_nbt(entity: &str, slot_boss: bool, respawn_ticks: i32) -> Compound {
    let mut mob = Compound::new();
    mob.insert("id".into(), Tag::String(entity.into()));
    mob.insert("PersistenceRequired".into(), Tag::Byte(1));
    let mut data = Compound::new();
    data.insert("entity".into(), Tag::Compound(mob));
    // Any light level: the courtyard is open to the sky.
    data.insert("custom_spawn_rules".into(), Tag::Compound(Compound::new()));
    let mut nbt = Compound::new();
    nbt.insert("id".into(), Tag::String("minecraft:mob_spawner".into()));
    nbt.insert("SpawnData".into(), Tag::Compound(data));
    nbt.insert("SpawnPotentials".into(), Tag::List(Vec::new()));
    let mul = if slot_boss { 5 } else { 1 };
    nbt.insert("Delay".into(), short(100));
    nbt.insert("MinSpawnDelay".into(), short(respawn_ticks * mul));
    nbt.insert("MaxSpawnDelay".into(), short(respawn_ticks * mul * 3 / 2));
    nbt.insert("SpawnCount".into(), short(1));
    nbt.insert("MaxNearbyEntities".into(), short(if slot_boss { 1 } else { 3 }));
    nbt.insert("RequiredPlayerRange".into(), short(28));
    nbt.insert("SpawnRange".into(), short(5));
    nbt
}

impl World<'_> {
    /// Writes the parts of `plans` that lie in the centre chunk.
    pub(super) fn place_temples(
        &mut self,
        blocks: &super::super::tree_blocks::TreeBlocks,
        plans: &[TemplePlan],
        cfg: &TempleConfig,
        seed: i64,
    ) -> Result<(), PlacementQueryError> {
        use super::super::tree_blocks as tb;
        let (cx, cz) = (self.center.x, self.center.z);
        let stone = blocks.default_state("minecraft:stone_bricks");
        let air = blocks.default_state("minecraft:air");
        let (Some(stone), Some(air)) = (stone, air) else {
            return Ok(());
        };
        let respawn = (cfg.respawn_seconds.max(5) * 20).min(20000);
        for plan in plans {
            let mut random = horizon_core::random::LegacyRandom::new(seed ^ mix((plan.x as u64) << 32 ^ plan.z as u64) as i64);
            let (min_y, max_y) = (self.build.0 + 1, self.build.1 - 2);
            for lx in 0..16 {
                for lz in 0..16 {
                    let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                    let (u, v) = (x - plan.x, z - plan.z);
                    if u.abs() > R || v.abs() > R {
                        continue;
                    }
                    // Foundation: down through anything soft until real ground (60 blocks at most).
                    let mut dy = -1;
                    while dy > -60 {
                        let y = plan.y + dy;
                        if y < min_y {
                            break;
                        }
                        let here = self.region.block([x, y, z]).map_err(query)?;
                        if dy < -2 && blocks.has(here, tb::SOLID_RENDER) {
                            break;
                        }
                        self.region.set_block_worldgen([x, y, z], stone).map_err(query)?;
                        dy -= 1;
                    }
                    for dy in 0..=16 {
                        let y = plan.y + dy;
                        if y > max_y {
                            break;
                        }
                        let p = [x, y, z];
                        match cell(plan.season, u, v, dy) {
                            Cell::Keep => {}
                            Cell::Air => {
                                self.region.set_block_worldgen(p, air).map_err(query)?;
                            }
                            Cell::Block(name) => {
                                let s = blocks.default_state(name).unwrap_or(stone);
                                self.region.set_block_worldgen(p, s).map_err(query)?;
                            }
                            Cell::Chest(table) => {
                                let s = blocks.default_state("minecraft:chest").unwrap_or(stone);
                                self.region.set_block_worldgen(p, s).map_err(query)?;
                                self.set_block_entity_loot_table(p, table, &mut random)?;
                            }
                            Cell::Spawner(_, slot) => {
                                let s = blocks.default_state("minecraft:spawner").unwrap_or(stone);
                                self.region.set_block_worldgen(p, s).map_err(query)?;
                                let entity = guardian(plan.season, slot, boss_id(cfg));
                                let boss = plan.season == 3 && slot == 3;
                                self.set_block_entity(p, spawner_nbt(entity, boss, respawn))?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
fn boss_id(cfg: &TempleConfig) -> &'static str {
    // The boss id comes from the config; only the two supported ids are accepted.
    if cfg.winter_boss.ends_with("iron_golem") { "minecraft:iron_golem" } else { "minecraft:warden" }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn candidates_sit_in_their_quadrant_and_range() {
        let cfg = TempleConfig::default();
        for season in 0..4 {
            for attempt in 0..24 {
                let [x, z] = candidate(1234, &cfg, [0, 0], season, attempt);
                let d = ((x as f64).powi(2) + (z as f64).powi(2)).sqrt();
                assert!(d > 1400.0 && d < 4100.0, "{d}");
                assert_eq!((x.signum(), z.signum()), QUADRANT[season]);
            }
        }
    }
    #[test]
    fn layout_has_gates_chests_and_four_spawners() {
        let mut spawners = 0;
        let mut chests = 0;
        for u in -R..=R {
            for v in -R..=R {
                for dy in 0..=16 {
                    match cell(3, u, v, dy) {
                        Cell::Spawner(..) => spawners += 1,
                        Cell::Chest(_) => chests += 1,
                        _ => {}
                    }
                }
            }
        }
        assert_eq!(spawners, 4);
        assert_eq!(chests, 8);
        assert_eq!(cell(0, 0, R, 2), Cell::Air);
        assert_eq!(cell(0, 3, R, 2), Cell::Block("minecraft:stone_bricks"));
    }
}
