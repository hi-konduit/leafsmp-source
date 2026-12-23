//! `/exitspawn`: a random safe dry-land spot 100+ blocks from spawn (rings widen to 1000,
//! then known land), outside the spawn zone. Only usable near spawn, with a cooldown. The target chunk is often not
//! loaded, so when no loaded column fits, the player is parked high with Slow Falling
//! and moved onto the ground as soon as the chunk is readable.
use super::*;

const COOLDOWN_TICKS: u64 = 5 * 60 * TICKS_PER_SECOND;
/// How far outside the zone box `/exitspawn` still works.
const NEAR_MARGIN: i32 = 40;
const PARK_Y: f64 = 250.0;
/// Rings of (min, max) distance from spawn, three tries each: a dry spot is rarely
/// 100 blocks from an ocean spawn, so the search widens up to 1000 blocks.
const RINGS: [(f64, f64); 6] = [(100.0, 150.0), (150.0, 250.0), (250.0, 400.0), (400.0, 600.0), (600.0, 800.0), (800.0, 1000.0)];
const TRIES_PER_RING: u8 = 3;
const MAX_TRIES: u8 = RINGS.len() as u8 * TRIES_PER_RING;
/// The world border is 10000 wide; stay well inside it.
const BORDER_LIMIT: i32 = 4900;
/// Once a parked player's chunk is loaded, columns this far around it are loaded too.
const SCAN_RADIUS: i32 = 64;
const SCAN_STEP: i32 = 8;
/// Known land to fall back on when every ring is ocean: (x, y, z) of the season temples.
const KNOWN_LAND: [(i32, i32, i32); 4] = [(-1080, 83, -2120), (3384, 67, -1240), (1848, 71, 2360), (-776, 67, 2056)];
const MIN_DISTANCE: f64 = 100.0;

pub(super) struct Probe {
    x: i32,
    z: i32,
    origin: (f64, f64, f64),
    tries: u8,
    since: u64,
    /// Heading for known land after the rings found nothing.
    fallback: Option<(i32, i32, i32)>,
}

fn name_of(state: &str) -> &str {
    let s = state.strip_prefix("minecraft:").unwrap_or(state);
    s.split('[').next().unwrap_or(s)
}
fn is_air(state: &str) -> bool {
    matches!(name_of(state), "air" | "cave_air" | "void_air")
}
/// Non-solid ground cover a player stands inside: skipped to reach the block below.
fn is_cover(state: &str) -> bool {
    let n = name_of(state);
    is_air(state)
        || matches!(n, "short_grass" | "tall_grass" | "fern" | "large_fern" | "dead_bush" | "snow" | "vine" | "glow_lichen" | "brown_mushroom" | "red_mushroom")
        || n.ends_with("sapling")
        || n.ends_with("_tulip")
        || matches!(n, "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "sunflower" | "lilac" | "rose_bush" | "peony")
}
fn is_liquid(state: &str) -> bool {
    let n = name_of(state);
    n.contains("water") || n.contains("lava") || n.contains("kelp") || n.contains("seagrass") || n.contains("bubble")
}
fn unsafe_ground(state: &str) -> bool {
    let n = name_of(state);
    n.ends_with("leaves")
        || is_liquid(state)
        || matches!(n, "cactus" | "magma_block" | "fire" | "soul_fire" | "powder_snow" | "sweet_berry_bush" | "cobweb" | "campfire" | "soul_campfire" | "wither_rose" | "bedrock" | "ice" | "lily_pad")
}

/// What a column holds. `None`: chunk not loaded.
pub(super) enum Column {
    /// Feet y of a safe standing spot: solid ground below, two blocks of air above.
    Safe(i32),
    /// Dry but unusable (leaves, ice, powder snow ...), with the y just above it.
    Dry(i32),
    /// Water, lava, or nothing to stand on.
    Bad,
}
pub(super) fn surface(dim: &str, x: i32, z: i32) -> Option<Column> {
    for y in (40..=200).rev() {
        let b = level::get_block(dim, level::BlockPos { x, y, z })?;
        if is_cover(&b) {
            continue;
        }
        if is_liquid(&b) {
            return Some(Column::Bad);
        }
        if unsafe_ground(&b) {
            return Some(Column::Dry(y + 1));
        }
        // 2 air (or cover) blocks above the feet block; the scan came down through them
        // unless a lower overhang exists, so check explicitly.
        for dy in 1..=2 {
            match level::get_block(dim, level::BlockPos { x, y: y + dy, z }) {
                Some(a) if is_cover(&a) => {}
                Some(_) => return Some(Column::Bad),
                None => return None,
            }
        }
        return Some(Column::Safe(y + 1));
    }
    Some(Column::Bad)
}

impl Leaf {
    fn exit_rand(&mut self, id: &str) -> f64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.state.random_counter = self.state.random_counter.wrapping_add(1);
        (id, self.now, self.state.random_counter, "exit").hash(&mut h);
        (h.finish() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// A random point on the ring this try belongs to.
    fn exit_candidate(&mut self, id: &str, tries: u8) -> (i32, i32) {
        let [sx, _, sz, _] = self.config.spawn_zone.spawn;
        let (lo, hi) = RINGS[(usize::from(tries.saturating_sub(1)) / usize::from(TRIES_PER_RING)).min(RINGS.len() - 1)];
        let angle = self.exit_rand(id) * std::f64::consts::TAU;
        let dist = lo + self.exit_rand(id) * (hi - lo);
        let x = ((sx + angle.cos() * dist).floor() as i32).clamp(-BORDER_LIMIT, BORDER_LIMIT);
        let z = ((sz + angle.sin() * dist).floor() as i32).clamp(-BORDER_LIMIT, BORDER_LIMIT);
        (x, z)
    }
    /// Scan the loaded columns around (cx, cz), nearest first, for a safe spot at least
    /// 100 blocks from spawn and outside the zone. Also notes the nearest dry column.
    fn exit_scan(&self, cx: i32, cz: i32, dry: &mut Option<(i32, i32, i32)>) -> Option<(i32, i32, i32)> {
        let zone = &self.config.spawn_zone;
        let [sx, _, sz, _] = zone.spawn;
        let mut offsets = Vec::new();
        let mut dx = -SCAN_RADIUS;
        while dx <= SCAN_RADIUS {
            let mut dz = -SCAN_RADIUS;
            while dz <= SCAN_RADIUS {
                offsets.push((dx, dz));
                dz += SCAN_STEP;
            }
            dx += SCAN_STEP;
        }
        offsets.sort_by_key(|&(a, b)| a * a + b * b);
        for (dx, dz) in offsets {
            let (x, z) = ((cx + dx).clamp(-BORDER_LIMIT, BORDER_LIMIT), (cz + dz).clamp(-BORDER_LIMIT, BORDER_LIMIT));
            let far = (f64::from(x) - sx).hypot(f64::from(z) - sz) >= MIN_DISTANCE;
            match surface(&zone.dimension, x, z) {
                Some(Column::Safe(y)) if far && !zone.near(&zone.dimension, f64::from(x), f64::from(y), f64::from(z), 0) => return Some((x, y, z)),
                Some(Column::Dry(y)) if far && dry.is_none() => *dry = Some((x, y, z)),
                _ => {}
            }
        }
        None
    }
    pub(super) fn exit_command(&mut self, p: &Player) -> Result<Option<String>, String> {
        let zone = self.config.spawn_zone.clone();
        if !zone.enabled || p.dimension != zone.dimension || !zone.near(&p.dimension, p.x, p.y, p.z, NEAR_MARGIN) {
            return Err("You can only use /exitspawn near spawn.".into());
        }
        if self.exit_probe.contains_key(&p.id) {
            return Err("Already looking for a spot. Hold on.".into());
        }
        if let Some(&until) = self.exit_cd.get(&p.id)
            && self.now < until
        {
            return Err(format!("/exitspawn is recharging: {}s left.", (until - self.now).div_ceil(TICKS_PER_SECOND)));
        }
        if self.tp_combat_left(&p.id) > 0 {
            return Err("You were in a fight. Try again in a moment.".into());
        }
        let (x, z) = self.exit_candidate(&p.id, 1);
        let mut dry = None;
        if let Some((x, y, z)) = self.exit_scan(x, z, &mut dry) {
            self.exit_finish(p, x, y, z);
            return Ok(None);
        }
        self.exit_park(&p.id, &zone.dimension, x, z);
        self.exit_probe.insert(p.id.clone(), Probe { x, z, origin: (p.x, p.y, p.z), tries: 1, since: self.now, fallback: None });
        Ok(Some("§7Finding a safe spot...".into()))
    }
    fn exit_park(&self, id: &str, dim: &str, x: i32, z: i32) {
        players::teleport(id, dim, f64::from(x) + 0.5, PARK_Y, f64::from(z) + 0.5, None, None);
        players::apply_effect(id, "minecraft:slow_falling", 600, 0, true);
    }
    fn exit_finish(&mut self, p: &Player, x: i32, y: i32, z: i32) {
        let dim = self.config.spawn_zone.dimension.clone();
        players::teleport(&p.id, &dim, f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5, None, None);
        players::clear_effect(&p.id, "minecraft:slow_falling");
        self.exit_cd.insert(p.id.clone(), self.now + COOLDOWN_TICKS);
        let [sx, _, sz, _] = self.config.spawn_zone.spawn;
        let d = ((f64::from(x) - sx).powi(2) + (f64::from(z) - sz).powi(2)).sqrt().round();
        players::tell(&p.id, &format!("§aTeleported {d} blocks from spawn. §7You are on your own now!"));
        level::play_sound(&dim, f64::from(x), f64::from(y), f64::from(z), &self.config.teleport.sound, 0.6, 1.0);
    }
    /// Move parked players onto the ground once their chunk is readable.
    pub(super) fn exit_tick(&mut self) {
        if self.exit_probe.is_empty() {
            return;
        }
        let dim = self.config.spawn_zone.dimension.clone();
        let ids: Vec<String> = self.exit_probe.keys().cloned().collect();
        for id in ids {
            let Some(me) = players::online().into_iter().find(|q| q.id == id) else {
                self.exit_probe.remove(&id);
                continue;
            };
            let (x, z, tries, since, origin, fallback) = {
                let pr = &self.exit_probe[&id];
                (pr.x, pr.z, pr.tries, pr.since, pr.origin, pr.fallback)
            };
            // The parked player's chunk (and its neighbours) is readable once the centre column is.
            let loaded = surface(&dim, x, z).is_some();
            let mut dry = None;
            if loaded
                && let Some((fx, fy, fz)) = self.exit_scan(x, z, &mut dry) {
                    self.exit_probe.remove(&id);
                    self.exit_finish(&me, fx, fy, fz);
                    continue;
                }
            let waited = self.now.saturating_sub(since);
            if !loaded && waited <= 100 {
                continue;
            }
            // Out of rings: head for known land, and as a last resort stand on the nearest
            // dry column seen or on the temple itself.
            if let Some((tx, ty, tz)) = fallback {
                if loaded || waited > 200 {
                    self.exit_probe.remove(&id);
                    let (fx, fy, fz) = dry.unwrap_or((tx, ty + 1, tz));
                    self.exit_finish(&me, fx, fy, fz);
                }
                continue;
            }
            if tries >= MAX_TRIES {
                let [sx, _, sz, _] = self.config.spawn_zone.spawn;
                let (tx, ty, tz) = KNOWN_LAND
                    .iter()
                    .copied()
                    .min_by(|a, b| {
                        let d = |c: &(i32, i32, i32)| (f64::from(c.0) - sx).hypot(f64::from(c.2) - sz);
                        d(a).total_cmp(&d(b))
                    })
                    .expect("known land");
                self.exit_park(&id, &dim, tx, tz);
                self.exit_probe.insert(id, Probe { x: tx, z: tz, origin, tries, since: self.now, fallback: Some((tx, ty, tz)) });
                continue;
            }
            let (nx, nz) = self.exit_candidate(&id, tries + 1);
            self.exit_park(&id, &dim, nx, nz);
            self.exit_probe.insert(id, Probe { x: nx, z: nz, origin, tries: tries + 1, since: self.now, fallback: None });
        }
    }
}
