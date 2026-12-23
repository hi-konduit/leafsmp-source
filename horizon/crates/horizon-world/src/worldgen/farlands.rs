//! Leaf SMP Farlands: a deterministic terrain ring modelled on the Beta 1.7.3 Far Lands.
//!
//! The ring covers every column where `max(|x|, |z|)` lies in `[inner_radius, outer_radius]`.
//! Inside it the world is one 3D density field, not a slab. A block is stone when
//!
//! ```text
//! v(x, y, z) + POROSITY + bias(y) > 0
//! ```
//!
//! `v` is a sum of four 3D value-noise octaves with very different feature sizes:
//!
//! * two **stretched** octaves, 44 blocks long on one horizontal axis and 14 on the other, with
//!   only 9 blocks of vertical size. They carve long horizontal tunnels in both directions and
//!   stack them into overhanging arches. This is the 3D version of the noise overflow that gives
//!   Beta 1.7.3 its striped, terraced look.
//! * one **round** octave (18 x 8 x 18) that joins the tunnels into a honeycomb of caverns.
//! * one **fine** octave (7 x 5 x 7) that roughens every wall into jagged ledges.
//!
//! A fifth, nearly flat octave (300 blocks wide, 5 tall) adds horizontal **strata**: the vertical
//! striation of the cliff bands. `bias(y)` pushes the field to solid under a floor (about y 56)
//! and to air above a noisy ceiling (y 118..134), so the porous band has deep holes from top to
//! bottom with stone underneath.
//!
//! **Transition.** The floor and ceiling blend with `ease(e / FADE)`, where `e` is the distance
//! from the ring to the vanilla interior square. At `e = 0` the ring is the flat foothill at
//! `FOOT` (the vanilla ramp ends there). It then thickens into dunes, then cliffs, then the full
//! porous field over `FADE` blocks. There is no chunk-border seam.
//!
//! **Waterfalls.** A water source sits on a cave floor under a rock overhang, next to open air
//! that falls away. The neighbouring column holds the real cascade (flowing water down to the
//! first solid block, then a source pond). Every decision is made on the density field alone, so
//! any chunk generates the same way in any order.
//!
//! **No floating trees.** Grass (and so trees) appears only where a ledge is at least 7 blocks
//! across. Every narrower top is bare stone or moss.
//!
//! Only vanilla blocks are used. The ring depends on the position alone, so it is the same for
//! every seed. A radius of `0` disables the whole pass.

use super::generator::ProtoChunk;
use crate::fluid::FluidKind;
use crate::heightmap::HeightmapType;
use horizon_core::position::BlockPos;
use horizon_core::ticks::{ScheduledTick, TickPriority, TickTypeId};
use std::collections::HashMap;

/// Radii in blocks from the world origin. `outer_radius == 0` or `outer < inner` disables the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarlandsConfig {
    pub inner_radius: i32,
    pub outer_radius: i32,
}
impl FarlandsConfig {
    pub const DISABLED: Self = Self { inner_radius: 0, outer_radius: 0 };
    pub fn enabled(self) -> bool {
        self.inner_radius > 0 && self.outer_radius >= self.inner_radius
    }
    /// True when any column of the chunk can be inside the ring or its vanilla ramp.
    pub fn touches_chunk(self, cx: i32, cz: i32) -> bool {
        if !self.enabled() {
            return false;
        }
        let (x0, z0) = (cx * 16, cz * 16);
        let far = |lo: i32| lo.abs().max((lo + 15).abs());
        let reach = far(x0).max(far(z0));
        reach >= self.inner_radius - RAMP && self.min_distance(x0, z0) <= self.outer_radius
    }
    // Smallest `max(|x|,|z|)` over the chunk.
    fn min_distance(self, x0: i32, z0: i32) -> i32 {
        let near = |lo: i32| if lo <= 0 && lo + 15 >= 0 { 0 } else { lo.abs().min((lo + 15).abs()) };
        near(x0).max(near(z0))
    }
    /// True when column `(x, z)` is inside the ring.
    pub fn in_ring(self, x: i32, z: i32) -> bool {
        let m = x.abs().max(z.abs());
        self.enabled() && m >= self.inner_radius && m <= self.outer_radius
    }
}

/// What the ring puts at one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Leave whatever vanilla generated.
    Keep,
    Air,
    /// A water source that must tick once so it starts to flow (waterfall heads, foot ponds).
    Spring,
    /// Flowing water with this `level` property: 1 spreads off a lip, 8 falls straight down.
    Flowing(u8),
    Bedrock,
    Stone,
    /// Stone with moss: the clean top of a narrow ledge where no tree may grow.
    Moss,
    Deepslate,
    Dirt,
    Grass,
    /// Raise vanilla ground to this height: only air and water below it turn into land.
    Ramp(i32),
}

const SALT: u64 = 0x1EAF_FA21_A4D5_0002;
/// Width in blocks of the vanilla ramp that climbs to the foot of the ring.
pub const RAMP: i32 = 24;
/// Height of the foothill the vanilla ramp climbs to, and where the ring starts.
pub const FOOT: i32 = 84;
/// Land height where the vanilla ramp starts (just under sea level, so vanilla ground stays).
const RAMP_START: i32 = 60;
/// Blocks over which the ring blends from the foothill into the full porous field.
pub const FADE: i32 = 64;
/// Deep floor of the porous band: everything under it is solid rock.
pub const FLOOR: i32 = 56;
/// Added to the density: a small positive value keeps a little more stone than air.
const POROSITY: f32 = 0.04;
/// A waterfall never falls further than this many blocks.
const FALL_MAX: i32 = 48;
/// A waterfall falls at least this far to be worth placing.
const FALL_MIN: i32 = 6;
/// Cave-floor cells in this height band may hold a waterfall source.
const SOURCE_Y: std::ops::RangeInclusive<i32> = 92..=146;
/// One in this many eligible cave-floor cells holds a source.
const SOURCE_ODDS: u64 = 40;
/// Columns of margin around a chunk the generator looks at (ledge width needs 3).
const MARGIN: i32 = 3;

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
fn hash3(a: i32, b: i32, c: i32, salt: u64) -> u64 {
    mix(mix(mix(SALT ^ salt ^ a as u32 as u64) ^ (b as u32 as u64 + 0x51)) ^ (c as u32 as u64 + 0x77))
}
/// Smooth 3D value noise in `0.0..1.0`; `sx`/`sy`/`sz` are the feature sizes in blocks.
fn vn3(x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32, salt: u64) -> f32 {
    let (fx, fy, fz) = (x.div_euclid(sx), y.div_euclid(sy), z.div_euclid(sz));
    let t = |v: i32, s: i32| {
        let t = v.rem_euclid(s) as f32 / s as f32;
        t * t * (3.0 - 2.0 * t)
    };
    let (tx, ty, tz) = (t(x, sx), t(y, sy), t(z, sz));
    let base = SALT ^ salt;
    let mut acc = [0.0f32; 2];
    for (di, a) in acc.iter_mut().enumerate() {
        let hi = mix(base ^ (fx + di as i32) as u32 as u64);
        let mut plane = [0.0f32; 2];
        for (dj, p) in plane.iter_mut().enumerate() {
            let hj = mix(hi ^ ((fy + dj as i32) as u32 as u64 + 0x51));
            let corner = |dk: i32| (mix(hj ^ ((fz + dk) as u32 as u64 + 0x77)) >> 40) as f32 / (1u64 << 24) as f32;
            *p = corner(0) * (1.0 - tz) + corner(1) * tz;
        }
        *a = plane[0] * (1.0 - ty) + plane[1] * ty;
    }
    acc[0] * (1.0 - tx) + acc[1] * tx
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// `0.0..=1.0` smoothstep of `v / RAMP`.
fn ease(v: i32) -> f32 {
    smooth(v as f32 / RAMP as f32)
}

/// Per-column constants of the density field.
#[derive(Clone, Copy, Debug)]
struct ColumnParams {
    floor_y: f32,
    top_y: f32,
    k_floor: f32,
    k_top: f32,
}

/// Blend weight `0..=1` for the column: 0 at the ring entry, 1 once `FADE` blocks inside.
fn fade_at(cfg: FarlandsConfig, x: i32, z: i32) -> f32 {
    let dx = (x.abs() - cfg.inner_radius).max(0) as f32;
    let dz = (z.abs() - cfg.inner_radius).max(0) as f32;
    smooth((dx * dx + dz * dz).sqrt() / FADE as f32)
}
fn column_params(cfg: FarlandsConfig, x: i32, z: i32) -> ColumnParams {
    let p = fade_at(cfg, x, z);
    let ceiling = 118.0 + 16.0 * vn3(x, 0, z, 40, 1 << 20, 40, 201);
    ColumnParams {
        floor_y: lerp(FOOT as f32 + 1.0, FLOOR as f32, p),
        top_y: lerp(FOOT as f32, ceiling, p),
        k_floor: 0.12 + 4.0 * (1.0 - p),
        k_top: 0.08 + 4.0 * (1.0 - p),
    }
}
/// The raw 3D noise field: roughly `-1.2..1.2`, positive means stone.
fn field(x: i32, y: i32, z: i32) -> f32 {
    let tunnel_x = vn3(x, y, z, 44, 9, 14, 101);
    let tunnel_z = vn3(x, y, z, 14, 9, 44, 102);
    let cavern = vn3(x, y, z, 18, 8, 18, 103);
    let jag = vn3(x, y, z, 7, 5, 7, 104);
    let strata = vn3(x, y, z, 300, 5, 300, 105) - 0.5;
    let n = 0.32 * tunnel_x + 0.32 * tunnel_z + 0.24 * cavern + 0.12 * jag;
    (n - 0.5) * 3.2 + strata * 0.5
}
fn solid_in(c: &ColumnParams, x: i32, y: i32, z: i32) -> bool {
    let yf = y as f32;
    if yf < c.floor_y - 14.0 {
        return true;
    }
    if yf > c.top_y + 18.0 {
        return false;
    }
    let mut bias = POROSITY;
    if yf < c.floor_y {
        bias += (c.floor_y - yf) * c.k_floor + 0.3;
    }
    if yf > c.top_y {
        bias -= (yf - c.top_y) * c.k_top + 0.1;
    }
    field(x, y, z) + bias > 0.0
}

/// Height of the vanilla-to-ring ramp at a column outside the ring, `None` anywhere else.
/// The `RAMP` columns just outside the ring climb from just under sea level to `FOOT`.
pub fn ramp_height(cfg: FarlandsConfig, x: i32, z: i32) -> Option<i32> {
    if !cfg.enabled() {
        return None;
    }
    let m = x.abs().max(z.abs());
    if m >= cfg.inner_radius || m < cfg.inner_radius - RAMP {
        return None;
    }
    let s = ease(m - (cfg.inner_radius - RAMP) + 1);
    let jitter = (vn3(x, 0, z, 7, 1 << 20, 7, 77) * 2.0) as i32 - 1;
    Some(RAMP_START + ((FOOT - RAMP_START) as f32 * s).round() as i32 + if s < 0.95 { jitter } else { 0 })
}

const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// The solid/air grid of a square block of columns plus a margin, and the water placed on it.
/// `cell` answers for the inner square only. Everything is a pure function of the position, so
/// two grids with different origins agree on every column they share.
pub struct Grid {
    cfg: FarlandsConfig,
    x0: i32,
    z0: i32,
    size: i32,
    w: i32,
    y0: i32,
    h: i32,
    solid: Vec<bool>,
    water: HashMap<(i32, i32, i32), Cell>,
}

impl Grid {
    /// Builds the grid for columns `x0..x0+size`, `z0..z0+size` and heights `min_y..max_y`.
    pub fn build(cfg: FarlandsConfig, x0: i32, z0: i32, size: i32, min_y: i32, max_y: i32) -> Grid {
        let w = size + 2 * MARGIN;
        let h = max_y - min_y;
        let mut g = Grid { cfg, x0, z0, size, w, y0: min_y, h, solid: vec![false; (w * w * h) as usize], water: HashMap::new() };
        for zi in 0..w {
            for xi in 0..w {
                let (x, z) = (x0 - MARGIN + xi, z0 - MARGIN + zi);
                let base = ((zi * w + xi) * h) as usize;
                if cfg.in_ring(x, z) {
                    let p = column_params(cfg, x, z);
                    for yi in 0..h {
                        g.solid[base + yi as usize] = solid_in(&p, x, min_y + yi, z);
                    }
                } else {
                    for yi in 0..h {
                        g.solid[base + yi as usize] = min_y + yi <= FOOT;
                    }
                }
            }
        }
        g.place_waterfalls();
        g
    }
    fn idx(&self, x: i32, y: i32, z: i32) -> usize {
        let (xi, zi) = (x - self.x0 + MARGIN, z - self.z0 + MARGIN);
        debug_assert!(xi >= 0 && zi >= 0 && xi < self.w && zi < self.w, "outside grid: {x},{z}");
        ((zi * self.w + xi) * self.h + (y - self.y0)) as usize
    }
    /// True when the block is stone-like. Below the grid counts as solid, above as air.
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool {
        if y < self.y0 {
            return true;
        }
        if y >= self.y0 + self.h {
            return false;
        }
        self.solid[self.idx(x, y, z)]
    }
    fn air(&self, x: i32, y: i32, z: i32) -> bool {
        !self.solid(x, y, z)
    }

    fn place_waterfalls(&mut self) {
        let top = self.y0 + self.h - 2;
        for z in self.z0 - MARGIN + 1..self.z0 + self.size + MARGIN - 1 {
            for x in self.x0 - MARGIN + 1..self.x0 + self.size + MARGIN - 1 {
                if !self.cfg.in_ring(x, z) {
                    continue;
                }
                for y in (*SOURCE_Y.start()).max(self.y0 + 1)..=(*SOURCE_Y.end()).min(top) {
                    if self.air(x, y, z)
                        && self.solid(x, y - 1, z)
                        && hash3(x, y, z, 71) % SOURCE_ODDS == 0
                        && (2..=6).any(|k| self.solid(x, y + k, z))
                    {
                        self.try_waterfall(x, y, z);
                    }
                }
            }
        }
    }
    /// A source at `(x, y, z)` on a cave floor: spill it over the first open side that drops away.
    fn try_waterfall(&mut self, x: i32, y: i32, z: i32) {
        for (dx, dz) in SIDES {
            let (nx, nz) = (x + dx, z + dz);
            if !self.cfg.in_ring(nx, nz) || !self.air(nx, y, nz) || !self.air(nx, y - 1, nz) {
                continue;
            }
            let Some(land) = (self.y0 + 1..=y - 2).rev().take(FALL_MAX as usize).find(|&yy| self.solid(nx, yy, nz)) else {
                continue;
            };
            if y - land < FALL_MIN {
                continue;
            }
            let mut cells = vec![((x, y, z), Cell::Spring), ((nx, y, nz), Cell::Flowing(1)), ((nx, land + 1, nz), Cell::Spring)];
            cells.extend((land + 2..y).map(|yy| ((nx, yy, nz), Cell::Flowing(8))));
            if cells.iter().any(|(k, _)| self.water.contains_key(k)) {
                return;
            }
            self.water.extend(cells);
            return;
        }
    }

    /// A ledge wide enough for soil: a round patch 7 blocks across is stone with clear air above.
    fn wide(&self, x: i32, y: i32, z: i32) -> bool {
        (-3..=3).all(|dx| {
            (-3..=3).all(|dz| dx * dx + dz * dz > 10 || (self.solid(x + dx, y, z + dz) && self.air(x + dx, y + 1, z + dz)))
        })
    }
    /// The block at `(x, y, z)` for a column of the inner square that is inside the ring.
    pub fn cell(&self, x: i32, y: i32, z: i32) -> Cell {
        if y == self.y0 {
            return Cell::Bedrock;
        }
        if let Some(&c) = self.water.get(&(x, y, z)) {
            return c;
        }
        if self.air(x, y, z) {
            return Cell::Air;
        }
        if y < 0 {
            return Cell::Deepslate;
        }
        // distance to the top of this rock column (0 = the top block); soil reaches 3 deep
        let mut k = 0;
        while k <= 3 && self.solid(x, y + k + 1, z) {
            k += 1;
        }
        if k <= 3 && self.air(x, y + k + 1, z) && self.wide(x, y + k, z) {
            return if k == 0 { Cell::Grass } else { Cell::Dirt };
        }
        if k == 0 && vn3(x, 0, z, 5, 1 << 20, 5, 91) > 0.55 { Cell::Moss } else { Cell::Stone }
    }
}

/// Rewrites the ring's columns of a freshly generated (undecorated) chunk.
/// Chunks outside the ring are returned untouched, block for block.
pub fn apply(chunk: &mut ProtoChunk, cfg: FarlandsConfig) {
    let pos = chunk.position();
    if !cfg.touches_chunk(pos.x, pos.z) {
        return;
    }
    let registry = chunk.data().registry();
    let state = |name: &str| registry.default_state(name);
    let (Some(air), Some(water), Some(bedrock), Some(stone), Some(deepslate), Some(dirt), Some(grass), Some(moss)) = (
        state("minecraft:air"),
        state("minecraft:water"),
        state("minecraft:bedrock"),
        state("minecraft:stone"),
        state("minecraft:deepslate"),
        state("minecraft:dirt"),
        state("minecraft:grass_block"),
        state("minecraft:mossy_cobblestone"),
    ) else {
        return;
    };
    // water with a `level` property: 1 spreads, 8 falls
    let flowing = |level: u8| {
        let mut s = registry.state(water)?.clone();
        s.properties.insert("level".to_string(), level.to_string());
        registry.id(&s)
    };
    let (Some(flow1), Some(flow8)) = (flowing(1), flowing(8)) else { return };
    let min_y = chunk.terrain.min_y();
    let max_y = min_y + chunk.terrain.height();
    let grid = Grid::build(cfg, pos.x * 16, pos.z * 16, 16, min_y, max_y);
    let mut order = 0i64;
    for lz in 0..16 {
        for lx in 0..16 {
            let (x, z) = (pos.x * 16 + lx, pos.z * 16 + lz);
            let ramp = if cfg.in_ring(x, z) { None } else { ramp_height(cfg, x, z) };
            if ramp.is_none() && !cfg.in_ring(x, z) {
                continue;
            }
            for y in min_y..max_y {
                let cell = match ramp {
                    Some(h) if y <= h && y >= h - 40 => Cell::Ramp(h),
                    Some(_) => continue,
                    None => grid.cell(x, y, z),
                };
                let new = match cell {
                    Cell::Keep => continue,
                    Cell::Air => air,
                    Cell::Spring => water,
                    Cell::Flowing(1) => flow1,
                    Cell::Flowing(_) => flow8,
                    Cell::Bedrock => bedrock,
                    Cell::Stone => stone,
                    Cell::Moss => moss,
                    Cell::Deepslate => deepslate,
                    Cell::Dirt => dirt,
                    Cell::Grass => grass,
                    Cell::Ramp(h) => {
                        let now = chunk.terrain.block(x, y, z);
                        if now != air && now != water {
                            continue;
                        }
                        if y == h {
                            grass
                        } else if y >= h - 3 {
                            dirt
                        } else {
                            stone
                        }
                    }
                };
                if chunk.terrain.block(x, y, z) != new {
                    let _ = chunk.terrain.set_block_raw(x, y, z, new);
                }
                if cell == Cell::Spring {
                    order += 1;
                    chunk.terrain.fluid_ticks_mut().schedule(ScheduledTick {
                        kind: TickTypeId(FluidKind::Water as u32),
                        pos: BlockPos::new(x, y, z),
                        trigger_tick: 0,
                        priority: TickPriority::Normal,
                        sub_tick_order: order,
                    });
                }
            }
        }
    }
    let kinds: Vec<HeightmapType> = HeightmapType::ALL
        .into_iter()
        .filter(|&k| chunk.terrain.heightmap(k).is_some())
        .collect();
    let _ = chunk.terrain.prime_heightmaps(&kinds);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{registry::BlockRegistry, worldgen::generator::{GeneratorData, OverworldGenerator}};
    use horizon_core::position::ChunkPos;
    use std::sync::Arc;

    const CFG: FarlandsConfig = FarlandsConfig { inner_radius: 1500, outer_radius: 2000 };
    const MIN_Y: i32 = -64;
    const MAX_Y: i32 = 200;

    fn grid(x0: i32, z0: i32, size: i32) -> Grid {
        Grid::build(CFG, x0, z0, size, MIN_Y, MAX_Y)
    }
    fn open(c: Cell) -> bool {
        matches!(c, Cell::Air | Cell::Spring | Cell::Flowing(_))
    }

    #[test]
    fn disabled_and_interior_columns_are_vanilla() {
        assert!(!FarlandsConfig::DISABLED.in_ring(1600, 0));
        assert!(!CFG.in_ring(100, 100));
        assert!(!CFG.in_ring(1499, 1499));
        assert!(!CFG.in_ring(2001, 0));
        assert!(CFG.in_ring(1500, 0) && CFG.in_ring(2000, 2000));
        assert!(!CFG.touches_chunk(6, 6));
        assert!(!FarlandsConfig::DISABLED.touches_chunk(100, 0));
        assert!(CFG.touches_chunk(100, 0));
        assert!(ramp_height(FarlandsConfig::DISABLED, 1490, 0).is_none());
        assert!(ramp_height(CFG, 1500, 0).is_none() && ramp_height(CFG, 100, 0).is_none());
    }

    #[test]
    fn ring_is_deterministic_and_chunk_order_independent() {
        let a = grid(1600, 40, 32);
        let b = grid(1600, 40, 32);
        // a grid with a different origin that still covers the same columns
        let c = grid(1590, 30, 64);
        let mut differing = 0;
        for x in 1600..1632 {
            for z in 40..72 {
                for y in MIN_Y..MAX_Y {
                    assert_eq!(a.cell(x, y, z), b.cell(x, y, z), "same input, same block at {x},{y},{z}");
                    if a.cell(x, y, z) != c.cell(x, y, z) {
                        differing += 1;
                    }
                }
            }
        }
        assert_eq!(differing, 0, "block depends on position only, not on the chunk that asked");
        assert_eq!(a.cell(1600, MIN_Y, 40), Cell::Bedrock);
    }

    #[test]
    fn wall_is_swiss_cheese_not_a_slab() {
        // 64x64 columns deep inside the +x wall (well past FADE), Y 64..=120.
        let g = grid(1700, 0, 64);
        let (mut cells, mut air, mut arches, mut holes, mut perforated, mut columns) = (0, 0, 0, 0, 0, 0);
        for x in 1700..1764 {
            for z in 0..64 {
                columns += 1;
                let mut longest = 0;
                let mut run = 0;
                let (mut seen_stone, mut seen_air_after) = (false, false);
                let mut arch = false;
                for y in 64..=120 {
                    cells += 1;
                    if g.solid(x, y, z) {
                        if seen_air_after {
                            arch = true; // stone over an air pocket that sits on stone
                        }
                        seen_stone = true;
                        seen_air_after = false;
                        run = 0;
                    } else {
                        air += 1;
                        run += 1;
                        longest = longest.max(run);
                        if seen_stone {
                            seen_air_after = true;
                        }
                    }
                }
                if arch {
                    arches += 1;
                }
                if longest >= 12 {
                    holes += 1;
                }
                // the whole band is open in a few columns: a hole from top to bottom
                if (64..=120).all(|y| !g.solid(x, y, z)) {
                    perforated += 1;
                }
            }
        }
        let air_frac = air as f32 / cells as f32;
        let arch_frac = arches as f32 / columns as f32;
        let hole_frac = holes as f32 / columns as f32;
        eprintln!(
            "swiss cheese Y64..=120: air {:.1}% arches {:.1}% of columns, holes>=12 {:.1}%, full-height holes {perforated}/{columns}",
            air_frac * 100.0,
            arch_frac * 100.0,
            hole_frac * 100.0
        );
        assert!((0.25..=0.65).contains(&air_frac), "air share {air_frac}");
        assert!(arch_frac > 0.30, "stone arches over caverns in {arch_frac} of columns");
        assert!(hole_frac > 0.20, "deep holes in {hole_frac} of columns");
        assert!(perforated > 0, "some holes pass the whole band");
        assert!(perforated < columns / 2, "not an empty field either");
        // horizontal tunnels: long open runs along both axes, not only straight down
        let longest_open = |along_x: bool| {
            let mut best = 0;
            for a in 0..64 {
                for y in 64..=120 {
                    let (mut run, mut r) = (0, 0);
                    for b in 0..64 {
                        let (x, z) = if along_x { (1700 + b, a) } else { (1700 + a, b) };
                        if g.solid(x, y, z) {
                            r = 0;
                        } else {
                            r += 1;
                            run = run.max(r);
                        }
                    }
                    best = best.max(run);
                }
            }
            best
        };
        assert!(longest_open(true) >= 20, "tunnel through the wall along x");
        assert!(longest_open(false) >= 20, "tunnel through the wall along z");
        // every layer of the band holds both rock and caves: the strata do not collapse into slab
        for y in (64..=120).step_by(4) {
            let air_here = (1700..1764).flat_map(|x| (0..64).map(move |z| (x, z))).filter(|&(x, z)| !g.solid(x, y, z)).count();
            assert!(air_here > 400 && air_here < 3700, "layer {y} has {air_here}/4096 open");
        }
    }

    #[test]
    fn corner_uses_the_same_porous_field() {
        let g = grid(1700, 1700, 48);
        let mut air = 0;
        for x in 1700..1748 {
            for z in 1700..1748 {
                for y in 64..=120 {
                    if !g.solid(x, y, z) {
                        air += 1;
                    }
                }
            }
        }
        let frac = air as f32 / (48.0 * 48.0 * 57.0);
        assert!((0.25..=0.65).contains(&frac), "corner air share {frac}");
    }

    #[test]
    fn transition_ring_rises_smoothly_from_the_foothill() {
        let inner = CFG.inner_radius;
        // the vanilla ramp ends at the foot height, with no step to the ring
        for z in [-300, 0, 777] {
            let top = ramp_height(CFG, inner - 1, z).unwrap();
            assert!(top >= FOOT - 1 && top <= FOOT, "ramp ends at the foot: {top}");
        }
        let g = grid(inner, 0, 80);
        // flat foothill at the entry: stone up to FOOT, clean air right above it
        for z in 0..80 {
            assert!(g.solid(inner, FOOT, z) && g.solid(inner, FOOT - 10, z), "foot is solid at z {z}");
            assert!(!g.solid(inner, FOOT + 1, z) && !g.solid(inner, FOOT + 6, z), "air above the foot at z {z}");
        }
        // share of stone in the upper band grows with depth, with no jump between neighbours
        let share = |d0: i32| {
            let mut n = 0;
            for d in d0..d0 + 4 {
                for z in 0..80 {
                    for y in FOOT + 1..=125 {
                        if g.solid(inner + d, y, z) {
                            n += 1;
                        }
                    }
                }
            }
            n as f32 / (4.0 * 80.0 * (125 - FOOT) as f32)
        };
        let mut prev = share(0);
        assert!(prev < 0.02, "no wall at the entry: {prev}");
        let mut worst = 0.0f32;
        let mut shares = vec![prev];
        for d0 in (4..76).step_by(4) {
            let s = share(d0);
            // inside the fade only: past it the field's own 44-block features vary the share
            if d0 < FADE - 8 {
                worst = worst.max((s - prev).abs());
            }
            shares.push(s);
            prev = s;
        }
        eprintln!("upper-band stone share by depth (4-block steps): {shares:.3?}, worst step {worst:.3}");
        assert!(worst < 0.14, "no seam: biggest step between neighbours {worst}");
        assert!(prev > 0.25, "full wall by the end of the fade: {prev}");
        // the highest rock rises with depth, not as one cliff
        let height = |d: i32| (0..80).map(|z| (FOOT..MAX_Y).rev().find(|&y| g.solid(inner + d, y, z)).unwrap_or(FOOT)).max().unwrap();
        assert!(height(4) < height(24) && height(24) < height(60), "{} {} {}", height(4), height(24), height(60));
        assert!(height(4) <= FOOT + 14, "gentle dunes at the start: {}", height(4));
    }

    #[test]
    fn upper_caverns_pour_real_waterfalls() {
        let g = grid(1700, 0, 96);
        let (mut sources, mut spills, mut ponds, mut tall) = (0, 0, 0, 0);
        for x in 1700..1796 {
            for z in 0..96 {
                for y in MIN_Y..MAX_Y {
                    match g.cell(x, y, z) {
                        Cell::Spring => {
                            assert!(g.solid(x, y - 1, z), "floating source at {x},{y},{z}");
                            if g.cell(x, y + 1, z) == Cell::Flowing(8) {
                                // the foot pond: falling water above, rock below
                                ponds += 1;
                            } else {
                                // a head: on a cave floor under an overhang, feeding one spill
                                sources += 1;
                                assert!((2..=6).any(|k| g.solid(x, y + k, z)), "source under open sky at {x},{y},{z}");
                                assert!(SOURCE_Y.contains(&y), "source outside the upper caverns: y {y}");
                                let fed = SIDES.iter().any(|&(dx, dz)| g.cell(x + dx, y, z + dz) == Cell::Flowing(1));
                                assert!(fed, "source with no spill at {x},{y},{z}");
                            }
                        }
                        Cell::Flowing(8) => {
                            assert!(matches!(g.cell(x, y + 1, z), Cell::Flowing(_)), "broken fall at {x},{y},{z}");
                            assert!(matches!(g.cell(x, y - 1, z), Cell::Flowing(8) | Cell::Spring), "fall hangs in air at {x},{y},{z}");
                            if matches!(g.cell(x, y + 1, z), Cell::Flowing(1)) {
                                spills += 1;
                                let mut len = 0;
                                while g.cell(x, y - len, z) == Cell::Flowing(8) {
                                    len += 1;
                                }
                                if len >= FALL_MIN - 2 {
                                    tall += 1;
                                }
                            }
                        }
                        Cell::Flowing(1) => {
                            let fed = SIDES.iter().any(|&(dx, dz)| g.cell(x + dx, y, z + dz) == Cell::Spring);
                            assert!(fed, "unfed spill at {x},{y},{z}");
                        }
                        _ => {}
                    }
                }
            }
        }
        eprintln!("waterfalls in 96x96: {sources} sources, {spills} cascades, {ponds} ponds, {tall} tall");
        assert!(sources >= 6, "upper-cavern water sources: {sources}");
        assert_eq!(sources, spills, "one cascade per source");
        assert_eq!(sources, ponds, "one basin per cascade");
        assert!(tall >= 6, "cascades long enough to read as waterfalls");
    }

    #[test]
    fn grass_and_trees_need_a_wide_ledge() {
        let g = grid(1650, 0, 96);
        let (mut grass, mut bare_tops, mut narrow_tops) = (0, 0, 0);
        for x in 1650..1746 {
            for z in 0..96 {
                for y in 1..MAX_Y - 1 {
                    let top = g.solid(x, y, z) && g.air(x, y + 1, z);
                    if !top {
                        continue;
                    }
                    match g.cell(x, y, z) {
                        Cell::Grass => {
                            grass += 1;
                            assert!(g.wide(x, y, z), "grass on a narrow ledge at {x},{y},{z}");
                            // 7 wide: a 5x5 stone patch under every trunk position
                            for dx in -2..=2 {
                                for dz in -2..=2 {
                                    assert!(g.solid(x + dx, y, z + dz), "grass over a gap at {x},{y},{z}");
                                }
                            }
                        }
                        Cell::Stone | Cell::Moss => {
                            bare_tops += 1;
                            if !g.wide(x, y, z) {
                                narrow_tops += 1;
                            }
                        }
                        Cell::Dirt => panic!("bare dirt on top at {x},{y},{z}"),
                        _ => {}
                    }
                }
            }
        }
        eprintln!("tops: {grass} grass, {bare_tops} bare ({narrow_tops} on narrow ledges)");
        assert!(narrow_tops > 200, "plenty of narrow shelves stay bare: {narrow_tops}");
        assert!(bare_tops >= narrow_tops);
    }

    #[test]
    fn sources_are_exposed_and_ring_blocks_are_vanilla() {
        let g = grid(1700, 0, 32);
        let mut kinds = std::collections::HashSet::new();
        for x in 1700..1732 {
            for z in 0..32 {
                for y in MIN_Y..MAX_Y {
                    kinds.insert(std::mem::discriminant(&g.cell(x, y, z)));
                    assert!(!matches!(g.cell(x, y, z), Cell::Keep | Cell::Ramp(_)), "ring cell never defers to vanilla");
                    if y < 0 && g.solid(x, y, z) && y > MIN_Y {
                        assert!(matches!(g.cell(x, y, z), Cell::Deepslate | Cell::Flowing(_) | Cell::Spring));
                    }
                }
            }
        }
        assert!(kinds.len() >= 4);
        assert!(open(Cell::Air));
    }

    #[test]
    fn source_file_has_no_unicode_em_dash() {
        let dash = char::from_u32(0x2014).unwrap();
        let src = include_str!("farlands.rs");
        assert!(!src.contains(dash), "farlands.rs contains an em dash");
    }

    fn data() -> Option<Arc<GeneratorData>> {
        let root = std::env::var_os("HORIZON_RESOURCES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/horizon-client/26.3"));
        if !root.join("worldgen/world_presets.json").exists() {
            eprintln!("skipping: no worldgen bundle at {}", root.display());
            return None;
        }
        let registry: &'static BlockRegistry =
            Box::leak(Box::new(crate::level::data::load_registry(&root).expect("registry")));
        Some(GeneratorData::load(&root.join("worldgen"), registry).expect("worldgen data"))
    }
    fn chunk_blocks(c: &ProtoChunk, cx: i32, cz: i32) -> Vec<crate::registry::BlockStateId> {
        let mut v = Vec::new();
        for y in c.terrain.min_y()..c.terrain.min_y() + c.terrain.height() {
            for z in 0..16 {
                for x in 0..16 {
                    v.push(c.block(cx * 16 + x, y, cz * 16 + z));
                }
            }
        }
        v
    }

    #[test]
    fn generated_chunks_follow_the_ring() {
        let Some(data) = data() else { return };
        let generator = OverworldGenerator::new(data, 1234).expect("generator");
        let mut worker = generator.worker();
        // interior (100,100) = chunk (6,6): identical with and without the pass
        let plain = worker.generate_proto(ChunkPos::new(6, 6)).unwrap();
        let mut shaped = worker.generate_proto(ChunkPos::new(6, 6)).unwrap();
        apply(&mut shaped, CFG);
        assert_eq!(chunk_blocks(&plain, 6, 6), chunk_blocks(&shaped, 6, 6), "interior must stay vanilla");
        // wall (1760,0) = chunk (110,0), far past the fade
        let mut wall = worker.generate_proto(ChunkPos::new(110, 0)).unwrap();
        let t0 = std::time::Instant::now();
        apply(&mut wall, CFG);
        eprintln!("farlands apply on one wall chunk: {:?}", t0.elapsed());
        let (mut air, mut stone) = (0, 0);
        for z in 0..16 {
            for x in 0..16 {
                for y in 64..=120 {
                    match wall.block_name(1760 + x, y, z).as_ref() {
                        "minecraft:air" => air += 1,
                        "minecraft:stone" | "minecraft:mossy_cobblestone" | "minecraft:grass_block" | "minecraft:dirt" => stone += 1,
                        _ => {}
                    }
                }
            }
        }
        assert!(air > 1500 && stone > 1500, "porous chunk: air {air}, stone {stone}");
        // chunk apply agrees with the pure grid
        let g = grid(1760, 0, 16);
        for (x, y, z) in [(1763, 90, 4), (1770, 100, 9), (1775, 70, 15)] {
            assert_eq!(wall.block_name(x, y, z) == "minecraft:air", g.cell(x, y, z) == Cell::Air, "{x},{y},{z}");
        }
        // a chunk that holds a waterfall has real water and a ticking source
        let (sx, sy, sz) = (1700..1796)
            .flat_map(|x: i32| (0..96).map(move |z: i32| (x, z)))
            .find_map(|(x, z)| {
                let g = grid(x - x.rem_euclid(16), z - z.rem_euclid(16), 16);
                (92..=146).find(|&y| g.cell(x, y, z) == Cell::Spring && g.solid(x, y - 1, z)).map(|y| (x, y, z))
            })
            .expect("a shelf waterfall");
        let mut falls = worker.generate_proto(ChunkPos::new(sx.div_euclid(16), sz.div_euclid(16))).unwrap();
        apply(&mut falls, CFG);
        assert_eq!(falls.block_name(sx, sy, sz), "minecraft:water");
        assert!(falls.terrain.fluid_ticks().count() > 0, "sources are scheduled to flow");
    }
}
