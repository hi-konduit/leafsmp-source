//! Cave hiding on the server side (`anti_xray_caves`, see `anticheat/caves.rs`):
//! each tick the flood fill of every viewer that moved or whose surroundings
//! changed is redone (within a budget), and the sections it reaches that the
//! client still holds as rock are sent with their real blocks, light and block
//! entities, nearest first.
use super::Hub;
use crate::{
    chunk::{Chunk, MIN_Y},
    world::World,
};
use horizon_client_render::section_mask::SectionMask;
use horizon_protocol::packets::play::{self, Clientbound as C};

/// Sections looked at by flood fills in one tick, over all viewers; a viewer's
/// first fill is not held back by it (but see `FIRST_FILLS`).
pub const FILL_BUDGET: usize = 30_000;
/// First fills (a viewer who has none yet) done in one tick: each builds the
/// graph around the viewer from nothing, which costs tens of milliseconds, so
/// a crowd that joins at once is served over a few ticks (its chunks wait).
pub const FIRST_FILLS: usize = 2;
/// Sections revealed to one viewer in one tick, and the block entries
/// (about 4 bytes each) they may add up to; the nearest section is always sent.
pub const REVEAL_PER_TICK: usize = 12;
pub const REVEAL_ENTRIES: usize = 6000;
/// Distance (blocks) within which another block change next to a hidden
/// section reveals it at once (digging).
const NEAR: f64 = 12.0;

/// The section index of section coordinate `sy` (`y >> 4`).
pub fn index_of(sy: i32) -> usize {
    (sy - (MIN_Y >> 4)).max(0) as usize
}

impl Hub {
    /// The viewer's eye as (column x, section index, column z).
    fn cave_eye(&self, i: usize) -> [i32; 3] {
        let g = &self.guests[i];
        let range = self.encoder.level_sections();
        let y = g.position[1] + g.eye_height();
        let k = index_of((y.floor() as i32) >> 4).clamp(range.start, range.end.saturating_sub(1));
        let (x, z) = g.chunk();
        [x, k as i32, z]
    }

    /// Whether the flood fill is on (`anti_xray_caves`); the Y-mask needs only the hiding.
    fn fill_on(&self) -> bool {
        self.config.anti_xray_caves && self.config.anti_xray_visgraph && self.encoder.caves_on()
    }

    /// The Y-mask's settings, and whether viewer `i` is low enough to be sent
    /// the real blocks around it. True when that changed.
    fn mask_viewer(&mut self, i: usize) -> bool {
        let mask = self.encoder.mask_sections();
        let radius = self.config.anti_xray_clear_radius.clamp(1, 16) as i32;
        let g = &mut self.guests[i];
        g.caves.mask = mask;
        g.caves.clear_radius = radius;
        let low = g.caves.is_low(g.position[1], self.config.anti_xray_clear_y);
        let clear = low.then(|| g.chunk());
        if g.caves.set_clear(clear) {
            g.caves.pending = true;
            return true;
        }
        false
    }

    /// The direction (in sections) a viewer moving faster than about a block
    /// per tick is heading, so the fill reveals ahead of it; zero otherwise.
    /// Cheap: a viewer standing still costs one comparison.
    fn track_motion(&mut self, i: usize) {
        let g = &mut self.guests[i];
        let p = g.position;
        let last = g.caves.last_pos.replace(p).unwrap_or(p);
        let v = [p[0] - last[0], p[1] - last[1], p[2] - last[2]];
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        g.caves.ahead = if speed >= 1.0 {
            v.map(|c| if c.abs() >= 0.4 * speed { c.signum() as i32 } else { 0 })
        } else {
            [0; 3]
        };
    }

    /// Whether the viewer may be sent chunks: its flood fill covers where it is.
    pub(super) fn cave_ready(&self, i: usize) -> bool {
        !self.fill_on() || self.guests[i].caves.ready(self.guests[i].chunk())
    }

    /// The sections of `chunk` that are sent to viewer `i` as rock.
    pub(super) fn cave_hidden(&mut self, i: usize, chunk: &Chunk) -> u32 {
        if !self.encoder.caves_on() {
            return 0;
        }
        if !self.fill_on() {
            self.mask_viewer(i);
            return self.guests[i].caves.masked(chunk.x, chunk.z);
        }
        let opaque = |s: u32| self.encoder.is_opaque(s);
        // The lowest surface block of the column: below it is underground
        // whatever light leaks in. A level without sky is all underground.
        let floor = if self.encoder.has_sky() {
            let air = |s: u32| self.encoder.is_air(s);
            (0..256)
                .map(|c| chunk.world_surface(c & 15, c >> 4, air))
                .min()
                .unwrap_or(MIN_Y)
        } else {
            i32::MAX
        };
        let underground = self.cave_graph.underground_mask(
            chunk.x,
            chunk.z,
            &chunk.sections,
            self.encoder.level_sections(),
            floor,
            &opaque,
            self.encoder.has_sky(),
        );
        self.mask_viewer(i);
        self.guests[i].caves.hidden(chunk.x, chunk.z, underground)
    }

    /// Whether viewer `i` holds section (sx, sy, sz) as real blocks.
    pub(super) fn cave_real(&self, i: usize, sx: i32, sy: i32, sz: i32) -> bool {
        // A far column's rock sections are not told of changes inside them.
        if let Some(&below) = self.guests[i].far_cols.get(&(sx, sz))
            && sy * 16 + 15 < below
        {
            return false;
        }
        !self.encoder.caves_on() || self.guests[i].caves.is_real((sx, sz), index_of(sy))
    }

    /// Cave hiding's part of the tick, before the chunks are sent: the face
    /// joins of the sections that changed, each viewer's flood fill, and the
    /// reveals.
    pub(super) fn update_caves(&mut self, world: &World) {
        if !self.encoder.caves_on() {
            return;
        }
        let sky = self.encoder.has_sky();
        let range = self.encoder.level_sections();
        let fill = self.fill_on();
        // Sections edited or relit since the last tick.
        if fill {
            let opaque = |s: u32| self.encoder.is_opaque(s);
            let mut keys: Vec<(i32, i32, i32)> = Vec::new();
            if let Some(log) = &world.block_log {
                keys.extend(log.iter().map(|p| (p.0 >> 4, index_of(p.1 >> 4) as i32, p.2 >> 4)));
            }
            if let Some(log) = &world.light_log {
                for (&(x, z), &bits) in log {
                    keys.extend(bits.iter().filter(|&b| b < 32).map(|b| (x, b as i32, z)));
                }
            }
            keys.sort_unstable();
            keys.dedup();
            for (x, k, z) in keys {
                let Some(section) = world
                    .chunks
                    .get(&(x, z))
                    .and_then(|c| c.sections.get(k as usize))
                else {
                    continue;
                };
                if range.contains(&(k as usize)) {
                    self.cave_graph.touch((x, k, z), section, &opaque, sky);
                }
            }
        }
        let mut budget = FILL_BUDGET;
        let mut firsts = 0;
        for i in 0..self.guests.len() {
            if !self.here(&self.guests[i]) {
                continue;
            }
            self.mask_viewer(i);
            self.track_motion(i);
            if fill {
                self.fill_caves(i, world, &mut budget, &mut firsts);
            }
            self.dig_reveals(i, world);
            self.reveal_caves(i, world);
            self.rehide_caves(i, world);
        }
    }

    fn fill_caves(&mut self, i: usize, world: &World, budget: &mut usize, firsts: &mut usize) {
        let eye = self.cave_eye(i);
        let radius = (self.guests[i].view_distance + 1).clamp(2, 34);
        let g = &self.guests[i];
        let version = self.cave_graph.version;
        // The loaded, lit columns around: a column arriving changes what a fill reaches.
        let first = g.caves.key.is_none();
        let recount = first
            || g.caves.key.is_some_and(|k| k.eye != eye || k.version != version)
            || (self.ticks + i as u64) % 5 == 0;
        if !recount {
            return;
        }
        let mut loaded = 0u32;
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if world
                    .chunks
                    .get(&(eye[0] + dx, eye[2] + dz))
                    .is_some_and(|c| c.lit)
                {
                    loaded += 1;
                }
            }
        }
        let ahead = g.caves.ahead;
        let key = super::super::anticheat::caves::FillKey {
            eye,
            version,
            loaded,
            ahead,
        };
        if g.caves.key == Some(key) {
            return;
        }
        if !first && *budget == 0 {
            return;
        }
        if first && *firsts >= FIRST_FILLS {
            return;
        }
        let params = super::super::anticheat::caves::FillParams {
            eye,
            radius,
            margin: self.config.cave_reveal_margin_sections.clamp(1, 4),
            range: self.encoder.level_sections(),
            sky: self.encoder.has_sky(),
            near: self.config.vis_margin.clamp(1, 4),
            ahead,
            lookahead: self.config.vis_lookahead.min(6),
        };
        let opaque = |s: u32| self.encoder.is_opaque(s);
        let mut visits = 0;
        let visible = super::super::anticheat::caves::fill(
            &mut self.cave_graph,
            &params,
            |x, z| {
                world
                    .chunks
                    .get(&(x, z))
                    .filter(|c| c.lit)
                    .map(|c| &c.sections[..])
            },
            &opaque,
            &mut visits,
        );
        *budget = budget.saturating_sub(visits);
        let caves = &mut self.guests[i].caves;
        match visible {
            Some(v) => {
                *firsts += usize::from(first);
                caves.visible = Some(v);
                caves.key = Some(key);
                caves.pending = true;
            }
            // Its own column is not there yet: try again next tick.
            None => caves.key = None,
        }
    }

    /// Digging: a block changed next to a hidden section near the viewer
    /// reveals that section now, so a player never mines into fake rock.
    fn dig_reveals(&mut self, i: usize, world: &World) {
        let Some(log) = world.block_log.as_ref().filter(|l| !l.is_empty()) else {
            return;
        };
        let g = &self.guests[i];
        let eye = [g.position[0], g.position[1] + g.eye_height(), g.position[2]];
        let mut wanted: Vec<(i32, i32, usize)> = Vec::new();
        for &(x, y, z) in log.iter().take(512) {
            let d = [x as f64 + 0.5 - eye[0], y as f64 + 0.5 - eye[1], z as f64 + 0.5 - eye[2]];
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > NEAR * NEAR {
                continue;
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                        let (sx, sy, sz) = (nx >> 4, ny >> 4, nz >> 4);
                        // The Y-mask is not lifted by a block change: a viewer
                        // above it is never sent what is below.
                        if g.caves.is_real((sx, sz), index_of(sy))
                            || !g.sent_chunks.contains(&(sx, sz))
                            || g.caves.masked(sx, sz) >> index_of(sy) & 1 != 0
                        {
                            continue;
                        }
                        wanted.push((sx, sz, index_of(sy)));
                    }
                }
            }
        }
        wanted.sort_unstable();
        wanted.dedup();
        for (x, z, k) in wanted {
            self.reveal_section(i, world, x, z, k);
        }
    }

    /// Send the visible sections the client still holds as rock, nearest
    /// first, up to the per-tick limit.
    fn reveal_caves(&mut self, i: usize, world: &World) {
        if !self.guests[i].caves.pending {
            return;
        }
        let eye = self.cave_eye(i);
        let g = &self.guests[i];
        let todo = g.caves.to_reveal(eye, |c| g.sent_chunks.contains(c));
        let total = todo.len();
        let (mut sent, mut entries) = (0, 0);
        for (x, z, k) in todo {
            if sent == REVEAL_PER_TICK || (sent > 0 && entries >= REVEAL_ENTRIES) {
                break;
            }
            entries += self.reveal_section(i, world, x, z, k);
            sent += 1;
        }
        self.guests[i].caves.pending = total > sent;
    }

    /// The Y-mask sections the viewer holds as real blocks but is no longer
    /// owed (it left the diamond, or went up): sent as rock again, a few per
    /// tick, with the blocks that differ from the rock and dark light.
    fn rehide_caves(&mut self, i: usize, world: &World) {
        if !self.guests[i].caves.rehide {
            return;
        }
        let g = &mut self.guests[i];
        let columns: Vec<(i32, i32)> = g.sent_chunks.iter().copied().collect();
        let todo = g.caves.to_hide(REVEAL_PER_TICK, columns.into_iter());
        for (x, z, k) in todo {
            self.guests[i].caves.mark_hidden((x, z), k);
            let Some(chunk) = world.chunks.get(&(x, z)) else {
                continue;
            };
            let rock = self.encoder.mask_rock(k) as i32;
            let diff = self.encoder.reveal_diff(chunk, k, world);
            let sy = k as i32 + (MIN_Y >> 4);
            let g = &self.guests[i];
            match diff.as_slice() {
                [] => {}
                [(j, _)] => g.send(&C::BlockUpdate(play::BlockUpdate {
                    pos: [x * 16 + (j & 15) as i32, sy * 16 + (j >> 8) as i32, z * 16 + (j >> 4 & 15) as i32],
                    state: rock,
                })),
                _ => g.send(&C::SectionBlocksUpdate(play::SectionBlocksUpdate {
                    section: [x, sy, z],
                    changes: diff
                        .iter()
                        .map(|&(j, _)| {
                            i64::from(rock) << 12
                                | ((j & 15) as i64) << 8
                                | ((j >> 4 & 15) as i64) << 4
                                | (j >> 8) as i64
                        })
                        .collect(),
                })),
            }
            g.sender.send(self.encoder.dark_light_update(chunk, k));
        }
    }

    /// Section `k` of column (x, z), sent to viewer `i` as real blocks: its
    /// light, the blocks that differ from the rock, and its block entities.
    fn reveal_section(&mut self, i: usize, world: &World, x: i32, z: i32, k: usize) -> usize {
        self.guests[i].caves.mark_real((x, z), k);
        let Some(chunk) = world.chunks.get(&(x, z)) else {
            return 0;
        };
        let Some(section) = chunk.sections.get(k) else {
            return 0;
        };
        let diff = self.encoder.reveal_diff(chunk, k, world);
        let sy = k as i32 + (MIN_Y >> 4);
        let light = self.encoder.light_update(chunk, SectionMask::single(k));
        let entities = self.encoder.section_entities(section);
        let g = &self.guests[i];
        g.sender.send(light);
        match diff.as_slice() {
            [] => {}
            [(j, state)] => g.send(&C::BlockUpdate(play::BlockUpdate {
                pos: [x * 16 + (j & 15) as i32, sy * 16 + (j >> 8) as i32, z * 16 + (j >> 4 & 15) as i32],
                state: *state as i32,
            })),
            _ => g.send(&C::SectionBlocksUpdate(play::SectionBlocksUpdate {
                section: [x, sy, z],
                changes: diff
                    .iter()
                    .map(|&(j, state)| {
                        i64::from(state) << 12
                            | ((j & 15) as i64) << 8
                            | ((j >> 4 & 15) as i64) << 4
                            | (j >> 8) as i64
                    })
                    .collect(),
            })),
        }
        for &(j, state) in entities.iter() {
            let pos = [
                x * 16 + i32::from(j & 15),
                sy * 16 + i32::from(j >> 8),
                z * 16 + i32::from(j >> 4 & 15),
            ];
            let Some(tag) = self.encoder.block_entity_tag(world, pos) else {
                continue;
            };
            let Some(kind) = self.encoder.entity_type(state) else {
                continue;
            };
            g.send(&C::BlockEntityData(play::BlockEntityData { pos, kind, tag }));
        }
        diff.len()
    }
}
