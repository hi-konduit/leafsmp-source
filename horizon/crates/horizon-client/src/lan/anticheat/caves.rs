//! Cave hiding (`anti_xray_caves`): a viewer is sent only the underground it
//! could see. Section by section, each of the six faces of a 16x16x16 section
//! is joined to the others through the blocks that do not stop the eye (the
//! vanilla client's chunk occlusion graph); a flood fill from the viewer's eye
//! section through those joins, widened by a margin of sections, gives the
//! sections the viewer may see. Underground sections outside it are sent as
//! solid rock (`chunks::ChunkEncoder::cave_wire`) with dark light, and
//! revealed with their real blocks before they come into view.
//!
//! This file is the pure part: the face joins, their cache, the flood fill and
//! what a viewer has been sent. The hub applies it (`hub/caves.rs`).
use crate::chunk::{MIN_Y, Section};
use crate::fast_hash::FxHashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

/// `Conn[a]` has bit `b` set when faces `a` and `b` of a section (in
/// `xray::FACES` order: -x, +x, -y, +y, -z, +z) touch the same connected
/// volume of open blocks; bit `a` itself when face `a` has an open block.
pub type Conn = [u8; 6];
pub const ALL_FACES: u8 = 0x3F;
const OPPOSITE: [usize; 6] = [1, 0, 3, 2, 5, 4];
const OPEN: Conn = [ALL_FACES; 6];
const START: u8 = 0x40;
const LOOKED: u8 = 0x80;
const SEALED: Conn = [0; 6];

/// The face joins of a section; `opaque` tells which block states stop the eye.
pub fn compute_conn(section: &Section, opaque: &impl Fn(u32) -> bool) -> Conn {
    if let Some(v) = section.blocks.uniform() {
        return if opaque(v) { SEALED } else { OPEN };
    }
    if !section.blocks.maybe_has(|v| !opaque(v)) {
        return SEALED;
    }
    let mut values = [0u32; 4096];
    section.unpack(&mut values);
    let mut seen = [false; 4096];
    let mut conn = SEALED;
    let mut stack: Vec<u16> = Vec::new();
    for start in 0..4096usize {
        if seen[start] || opaque(values[start]) {
            continue;
        }
        seen[start] = true;
        stack.push(start as u16);
        let mut faces = 0u8;
        while let Some(i) = stack.pop() {
            let i = usize::from(i);
            let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
            faces |= u8::from(x == 0)
                | u8::from(x == 15) << 1
                | u8::from(y == 0) << 2
                | u8::from(y == 15) << 3
                | u8::from(z == 0) << 4
                | u8::from(z == 15) << 5;
            let mut visit = |n: usize| {
                if !seen[n] && !opaque(values[n]) {
                    seen[n] = true;
                    stack.push(n as u16);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x < 15 {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - 256);
            }
            if y < 15 {
                visit(i + 256);
            }
            if z > 0 {
                visit(i - 16);
            }
            if z < 15 {
                visit(i + 16);
            }
        }
        for (a, row) in conn.iter_mut().enumerate() {
            if faces >> a & 1 != 0 {
                *row |= faces;
            }
        }
    }
    conn
}

/// Whether a section holds no sky light at all (a level without sky light,
/// like the Nether, is all dark). A dark section is underground; one with sky
/// light may be too (a cave near an opening, a sea floor), which the column's
/// surface decides (`Graph::underground_mask`).
pub fn is_underground(section: &Section, sky: bool) -> bool {
    !sky || match &section.light {
        crate::chunk::Light::Uniform(v) => v >> 4 == 0,
        light => (0..4096).all(|i| light.get(i) >> 4 == 0),
    }
}

struct Entry {
    section: Weak<Section>,
    conn: Conn,
    underground: bool,
}

/// The face joins and the underground flag of every section looked at, by
/// (column x, section index, column z). A section's entry is valid while the
/// section is the same allocation (sections are copy-on-write, and the `Weak`
/// keeps an address from being reused).
#[derive(Default)]
pub struct Graph {
    entries: FxHashMap<(i32, i32, i32), Entry>,
    /// Counts the changes to a section's joins or underground flag, so a
    /// viewer knows its flood fill is out of date.
    pub version: u64,
}

const GRAPH_SWEEP: usize = 1 << 17;

impl Graph {
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.entries.clear();
        self.version += 1;
    }

    fn look(
        &mut self,
        key: (i32, i32, i32),
        section: &Arc<Section>,
        opaque: &impl Fn(u32) -> bool,
        sky: bool,
    ) -> (Conn, bool, bool) {
        if let Some(e) = self.entries.get(&key)
            && std::ptr::eq(e.section.as_ptr(), Arc::as_ptr(section))
        {
            return (e.conn, e.underground, false);
        }
        if self.entries.len() >= GRAPH_SWEEP {
            self.entries.retain(|_, e| e.section.strong_count() > 0);
            if self.entries.len() >= GRAPH_SWEEP / 2 {
                self.entries.clear();
            }
        }
        let conn = compute_conn(section, opaque);
        let underground = is_underground(section, sky);
        let changed = self
            .entries
            .insert(
                key,
                Entry {
                    section: Arc::downgrade(section),
                    conn,
                    underground,
                },
            )
            .is_some_and(|old| old.conn != conn || old.underground != underground);
        (conn, underground, changed)
    }

    pub fn info(
        &mut self,
        key: (i32, i32, i32),
        section: &Arc<Section>,
        opaque: &impl Fn(u32) -> bool,
        sky: bool,
    ) -> (Conn, bool) {
        let (conn, underground, _) = self.look(key, section, opaque, sky);
        (conn, underground)
    }

    /// A section was edited or relit: look at it again now, and tell every
    /// viewer to fill again if its joins changed.
    pub fn touch(
        &mut self,
        key: (i32, i32, i32),
        section: &Arc<Section>,
        opaque: &impl Fn(u32) -> bool,
        sky: bool,
    ) {
        if self.look(key, section, opaque, sky).2 {
            self.version += 1;
        }
    }

    /// The underground sections of a column over `range`, as bits of the
    /// section index: those with no sky light, and those that lie wholly
    /// below the lowest surface block of the column (`floor`, a world y), where
    /// light leaking in from an opening does not make a cave any more visible.
    pub fn underground_mask(
        &mut self,
        x: i32,
        z: i32,
        sections: &[Arc<Section>],
        range: Range<usize>,
        floor: i32,
        opaque: &impl Fn(u32) -> bool,
        sky: bool,
    ) -> u32 {
        let mut mask = 0;
        for i in range {
            let below = MIN_Y + 16 * (i as i32 + 1) <= floor;
            if below || self.info((x, i as i32, z), &sections[i], opaque, sky).1 {
                mask |= 1 << i;
            }
        }
        mask
    }
}

/// The sections a viewer may see, as one bit per section index for each
/// column of a square window around a centre column.
pub struct Visible {
    pub cx: i32,
    pub cz: i32,
    pub radius: i32,
    masks: Vec<u32>,
}

impl Visible {
    fn side(&self) -> i32 {
        2 * self.radius + 1
    }

    /// The visible sections of column (x, z); none outside the window.
    pub fn at(&self, x: i32, z: i32) -> u32 {
        let (dx, dz) = (x - self.cx, z - self.cz);
        if dx.abs() > self.radius || dz.abs() > self.radius {
            return 0;
        }
        self.masks[((dz + self.radius) * self.side() + dx + self.radius) as usize]
    }

    /// Every section within `r` of the section (cx, k, cz) is visible.
    fn cube(&mut self, cx: i32, k: i32, cz: i32, r: i32, level: u32) {
        let lo = (k - r).max(0);
        let hi = (k + r).min(31);
        if lo > hi {
            return;
        }
        let bits = (((1u64 << (hi - lo + 1)) - 1) << lo) as u32 & level;
        for dz in -r..=r {
            for dx in -r..=r {
                let (dx, dz) = (cx + dx - self.cx, cz + dz - self.cz);
                if dx.abs() <= self.radius && dz.abs() <= self.radius {
                    let i = ((dz + self.radius) * self.side() + dx + self.radius) as usize;
                    self.masks[i] |= bits;
                }
            }
        }
    }

    fn widen(&mut self, level: u32) {
        let w = self.side() as usize;
        let tall: Vec<u32> = self
            .masks
            .iter()
            .map(|m| (m | m << 1 | m >> 1) & level)
            .collect();
        for zi in 0..w {
            for xi in 0..w {
                let mut m = 0;
                for z in zi.saturating_sub(1)..=(zi + 1).min(w - 1) {
                    for x in xi.saturating_sub(1)..=(xi + 1).min(w - 1) {
                        m |= tall[z * w + x];
                    }
                }
                self.masks[zi * w + xi] = m;
            }
        }
    }
}

pub struct FillParams {
    /// The eye's column x, section index and column z.
    pub eye: [i32; 3],
    /// Columns around the eye's that are looked through.
    pub radius: i32,
    /// Sections of margin past the flood fill (at least 1).
    pub margin: u32,
    /// The level's sections among a column's.
    pub range: Range<usize>,
    pub sky: bool,
    /// Sections around the eye's that are always visible (the player's own
    /// neighbourhood), whatever the joins say.
    pub near: u32,
    /// The viewer is moving fast: the direction in sections (each -1, 0 or 1)
    /// and how many sections ahead of the eye are revealed.
    pub ahead: [i32; 3],
    pub lookahead: u32,
}

/// The flood fill: from the eye's section through each section's face joins
/// (entering by one face that has an open block, leaving by any face joined to
/// it), then widened by the margin. Returns `None` when the eye's column is not there. `visits` is
/// raised by the sections looked at, for the caller's budget.
pub fn fill<'w>(
    graph: &mut Graph,
    p: &FillParams,
    column: impl Fn(i32, i32) -> Option<&'w [Arc<Section>]>,
    opaque: &impl Fn(u32) -> bool,
    visits: &mut usize,
) -> Option<Visible> {
    let n = p.range.len();
    if n == 0 {
        return None;
    }
    let r = p.radius.max(1);
    let w = (2 * r + 1) as usize;
    let [ex, ey, ez] = p.eye;
    let cols: Vec<Option<&[Arc<Section>]>> = (0..w * w)
        .map(|c| column(ex + (c % w) as i32 - r, ez + (c / w) as i32 - r))
        .collect();
    let at = |xi: usize, zi: usize, k: usize| (zi * w + xi) * n + k;
    let start_k = (ey.max(p.range.start as i32).min(p.range.end as i32 - 1) as usize) - p.range.start;
    let centre = r as usize;
    cols[centre * w + centre]?;
    let mut conn: Vec<Conn> = vec![SEALED; w * w * n];
    // Entry faces already taken into each section (bit 6: the start, bit 7:
    // its joins are read).
    let mut seen = vec![0u8; w * w * n];
    // Per section and entry face, the fewest directions moved on the way in
    // (a bit per `f`): vanilla's VisGraph rule, a path never steps back
    // along an axis it has moved away on. A section is looked at again only
    // when a path with fewer moved directions (a freer one) reaches it.
    const UNSEEN: u8 = 0x7F;
    let mut moved_in = vec![UNSEEN; w * w * n * 6];
    let mut look = |graph: &mut Graph, xi: usize, zi: usize, k: usize| -> Conn {
        *visits += 1;
        let section = &cols[zi * w + xi].expect("a loaded column")[p.range.start + k];
        graph
            .info(
                (ex + xi as i32 - r, (p.range.start + k) as i32, ez + zi as i32 - r),
                section,
                opaque,
                p.sky,
            )
            .0
    };
    let first = at(centre, centre, start_k);
    conn[first] = look(graph, centre, centre, start_k);
    seen[first] = LOOKED | START;
    let mut queue: Vec<(usize, u8, u8)> = vec![(first, 6, 0)];
    while let Some((c, entry, moved)) = queue.pop() {
        let (k, col) = (c % n, c / n);
        let (xi, zi) = (col % w, col / w);
        let row = if entry == 6 {
            ALL_FACES
        } else {
            conn[c][usize::from(entry)]
        };
        for f in 0..6usize {
            if row >> f & 1 == 0 || moved >> OPPOSITE[f] & 1 != 0 {
                continue;
            }
            let (nx, nk, nz) = match f {
                0 => (xi.wrapping_sub(1), k, zi),
                1 => (xi + 1, k, zi),
                2 => (xi, k.wrapping_sub(1), zi),
                3 => (xi, k + 1, zi),
                4 => (xi, k, zi.wrapping_sub(1)),
                _ => (xi, k, zi + 1),
            };
            if nx >= w || nz >= w || nk >= n || cols[nz * w + nx].is_none() {
                continue;
            }
            let into = OPPOSITE[f];
            let bit = 1u8 << into;
            let nc = at(nx, nz, nk);
            let now = moved | 1 << f;
            let old = moved_in[nc * 6 + into];
            if old != UNSEEN && old & !now == 0 {
                continue;
            }
            if seen[nc] & LOOKED == 0 {
                conn[nc] = look(graph, nx, nz, nk);
                seen[nc] |= LOOKED;
            }
            // The eye enters the section only where its wall has an open
            // block; solid rock on that face hides what is inside.
            if conn[nc][into] >> into & 1 == 0 {
                continue;
            }
            seen[nc] |= bit;
            moved_in[nc * 6 + into] = if old == UNSEEN { now } else { old & now };
            queue.push((nc, into as u8, now));
        }
    }
    let mut masks = vec![0u32; w * w];
    for (col, mask) in masks.iter_mut().enumerate() {
        for k in 0..n {
            if seen[col * n + k] & !LOOKED != 0 {
                *mask |= 1 << (p.range.start + k);
            }
        }
    }
    let mut visible = Visible {
        cx: ex,
        cz: ez,
        radius: r,
        masks,
    };
    let level: u32 = p.range.clone().fold(0, |m, i| m | 1 << i);
    for _ in 0..p.margin.max(1) {
        visible.widen(level);
    }
    // The player's own neighbourhood, and the sections ahead of a fast mover.
    visible.cube(ex, ey, ez, p.near as i32, level);
    if p.ahead != [0; 3] {
        for t in 1..=p.lookahead as i32 {
            visible.cube(
                ex + p.ahead[0] * t,
                ey + p.ahead[1] * t,
                ez + p.ahead[2] * t,
                1,
                level,
            );
        }
    }
    Some(visible)
}

/// What a flood fill was made for; a viewer fills again when it differs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FillKey {
    pub eye: [i32; 3],
    pub version: u64,
    /// Columns in the window that are loaded and lit.
    pub loaded: u32,
    /// The lookahead direction (`FillParams::ahead`).
    pub ahead: [i32; 3],
}

/// What the server holds of one viewer's cave hiding.
#[derive(Default)]
pub struct Viewer {
    pub visible: Option<Visible>,
    pub key: Option<FillKey>,
    /// The sections the viewer's client holds as real blocks, by sent
    /// column. A column that is not here (sent before hiding was on) is real.
    real: FxHashMap<(i32, i32), u32>,
    /// Visible sections are waiting to be revealed (rate-limited).
    pub pending: bool,
    /// The Y-mask is lifted around this column (the viewer is low enough),
    /// within `clear_radius` columns.
    pub clear: Option<(i32, i32)>,
    /// Latched "low" state with its hysteresis (`is_low`), and sections are
    /// waiting to be sent as rock again (`to_hide`).
    pub low: bool,
    pub rehide: bool,
    /// Last tick's position and the lookahead direction (`hub/caves.rs`).
    pub last_pos: Option<[f64; 3]>,
    pub ahead: [i32; 3],
    pub clear_radius: i32,
    /// The sections the Y-mask hides (bits of the section index).
    pub mask: u32,
}

impl Viewer {
    pub fn reset(&mut self) {
        let (mask, clear_radius) = (self.mask, self.clear_radius);
        *self = Self::default();
        self.mask = mask;
        self.clear_radius = clear_radius;
    }

    /// Whether the flood fill covers the viewer's own surroundings, so the
    /// columns near it can be sent.
    pub fn ready(&self, column: (i32, i32)) -> bool {
        self.visible
            .as_ref()
            .is_some_and(|v| (v.cx - column.0).abs() <= 1 && (v.cz - column.1).abs() <= 1)
    }

    /// The sections of a column about to be sent that stay solid rock: the
    /// underground ones the flood fill does not reach.
    pub fn hidden(&self, x: i32, z: i32, underground: u32) -> u32 {
        underground & !self.visible.as_ref().map_or(0, |v| v.at(x, z)) | self.masked(x, z)
    }

    /// The Y-mask's sections of column (x, z) while the viewer is not low
    /// enough, or too far, to be sent them.
    pub fn masked(&self, x: i32, z: i32) -> u32 {
        if self.cleared(x, z) { 0 } else { self.mask }
    }

    /// A diamond of columns around the viewer's: |dx| + |dz| <= radius.
    fn cleared(&self, x: i32, z: i32) -> bool {
        self.clear
            .is_some_and(|(cx, cz)| (cx - x).abs() + (cz - z).abs() <= self.clear_radius)
    }

    /// The viewer is at column (x, z), low enough to be sent the real blocks
    /// near it (`None`: not). True when that changed what it is owed.
    pub fn set_clear(&mut self, clear: Option<(i32, i32)>) -> bool {
        let changed = self.clear != clear && self.mask != 0;
        self.clear = clear;
        self.rehide |= changed;
        changed
    }

    /// The viewer's feet are at height `y`: it is low (sent the real blocks
    /// below the mask) from `clear_y` down, and stays low until it is 2 blocks
    /// above it, so a hop does not flap.
    pub fn is_low(&mut self, y: f64, clear_y: i32) -> bool {
        let limit = f64::from(clear_y) + if self.low { 2.0 } else { 0.0 };
        self.low = y < limit;
        self.low
    }

    /// The column's section `i` was sent as rock again.
    pub fn mark_hidden(&mut self, column: (i32, i32), i: usize) {
        *self.real.entry(column).or_insert(u32::MAX) &= !(1 << i);
    }

    /// Up to `limit` Y-mask sections that the viewer holds as real blocks
    /// but is no longer owed (it moved off, or went up), among `columns`
    /// (the ones it has been sent). Clears `rehide` when none are left.
    pub fn to_hide(
        &mut self,
        limit: usize,
        columns: impl Iterator<Item = (i32, i32)>,
    ) -> Vec<(i32, i32, usize)> {
        let mut out = Vec::new();
        for col in columns {
            let mut need = self.masked(col.0, col.1) & self.real_mask(col);
            while need != 0 && out.len() < limit {
                let i = need.trailing_zeros() as usize;
                need &= need - 1;
                out.push((col.0, col.1, i));
            }
            if out.len() >= limit {
                return out;
            }
        }
        self.rehide = false;
        out
    }

    /// The column was sent with `hidden` sections as rock.
    pub fn sent(&mut self, column: (i32, i32), hidden: u32) {
        if hidden != 0 {
            self.real.insert(column, !hidden);
            self.pending = true;
        } else {
            self.real.remove(&column);
        }
    }

    pub fn forget(&mut self, column: (i32, i32)) {
        self.real.remove(&column);
    }

    /// Whether the client holds section `i` of the column as real blocks.
    pub fn is_real(&self, column: (i32, i32), i: usize) -> bool {
        self.real.get(&column).is_none_or(|m| m >> i & 1 != 0)
    }

    /// The column's real sections as bits (all of them when it was not sent hidden).
    pub fn real_mask(&self, column: (i32, i32)) -> u32 {
        self.real.get(&column).copied().unwrap_or(u32::MAX)
    }

    pub fn mark_real(&mut self, column: (i32, i32), i: usize) {
        if let Some(m) = self.real.get_mut(&column) {
            *m |= 1 << i;
        }
    }

    /// The visible sections that are still rock for the client and whose
    /// column it has (`sent`), nearest to the eye first.
    pub fn to_reveal(
        &self,
        eye: [i32; 3],
        sent: impl Fn(&(i32, i32)) -> bool,
    ) -> Vec<(i32, i32, usize)> {
        let mut out = Vec::new();
        for (&col, &real) in &self.real {
            if !sent(&col) {
                continue;
            }
            let seen = self.visible.as_ref().map_or(0, |v| v.at(col.0, col.1));
            let mut need = (seen | self.mask & !self.masked(col.0, col.1)) & !real;
            while need != 0 {
                let i = need.trailing_zeros() as usize;
                need &= need - 1;
                out.push((col.0, col.1, i));
            }
        }
        out.sort_by_key(|&(x, z, i)| {
            let d = [x - eye[0], i as i32 - eye[1], z - eye[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], x, z, i)
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Light, index};

    /// Air is 0, stone 1 (opaque), glass 2 (not opaque).
    fn opaque(v: u32) -> bool {
        v == 1
    }

    fn solid(light: u8) -> Arc<Section> {
        let mut s = Section::default();
        for i in 0..4096 {
            s.set(i, 1);
        }
        s.light = Light::Uniform(light);
        Arc::new(s)
    }

    fn air(light: u8) -> Arc<Section> {
        let mut s = Section::default();
        s.light = Light::Uniform(light);
        Arc::new(s)
    }

    /// Stone with a tunnel of air from one face to another along `axis`
    /// (0: x, 1: y, 2: z), through the middle.
    fn tunnel(axis: usize) -> Arc<Section> {
        let mut s = Section::default();
        for i in 0..4096 {
            s.set(i, 1);
        }
        for t in 0..16 {
            let mut p = [8, 8, 8];
            p[axis] = t;
            s.set(index(p[0], p[1], p[2]), 0);
        }
        s.light = Light::Uniform(0);
        Arc::new(s)
    }

    #[test]
    fn open_sealed_and_partly_open_sections() {
        assert_eq!(compute_conn(&air(0), &opaque), OPEN);
        assert_eq!(compute_conn(&solid(0), &opaque), SEALED);
        let c = compute_conn(&tunnel(0), &opaque);
        // -x and +x are joined, nothing else is.
        assert_eq!(c[0], 0b000011);
        assert_eq!(c[1], 0b000011);
        assert_eq!(c[2], 0);
        assert_eq!(c[4], 0);
        // A pocket that touches no face joins nothing.
        let mut pocket = Section::default();
        for i in 0..4096 {
            pocket.set(i, 1);
        }
        pocket.set(index(8, 8, 8), 0);
        assert_eq!(compute_conn(&pocket, &opaque), SEALED);
        // Glass does not stop the eye.
        let mut pane = Section::default();
        for i in 0..4096 {
            pane.set(i, 2);
        }
        assert_eq!(compute_conn(&pane, &opaque), OPEN);
    }

    #[test]
    fn two_volumes_in_one_section_join_only_themselves() {
        let mut s = Section::default();
        for i in 0..4096 {
            s.set(i, 1);
        }
        for t in 0..16 {
            s.set(index(t, 2, 2), 0); // -x to +x
            s.set(index(2, t, 13), 0); // -y to +y
        }
        let c = compute_conn(&s, &opaque);
        assert_eq!(c[0], 0b000011);
        assert_eq!(c[2], 0b001100);
        assert_eq!(c[0] & 0b001100, 0);
    }

    #[test]
    fn underground_means_no_sky_light() {
        assert!(is_underground(&solid(0x07), true));
        assert!(!is_underground(&solid(0xF0), true));
        assert!(is_underground(&solid(0xF0), false));
        let mut s = Section::default();
        let mut a = Box::new([0u8; 4096]);
        a[77] = 0x10;
        s.light = Light::Full(a);
        assert!(!is_underground(&s, true));
    }

    #[test]
    fn light_leaking_in_does_not_keep_a_deep_section_visible() {
        let mut g = Graph::default();
        let lit: Vec<Arc<Section>> = (0..6).map(|_| solid(0xF0)).collect();
        // Surface at y -12: sections 0..=2 (to y -17) lie wholly below it.
        assert_eq!(g.underground_mask(0, 0, &lit, 0..6, -12, &opaque, true), 0b000111);
        // A section that holds the surface block stays as it is.
        assert_eq!(g.underground_mask(0, 0, &lit, 0..6, -16, &opaque, true), 0b000111);
        assert_eq!(g.underground_mask(0, 0, &lit, 0..6, -17, &opaque, true), 0b000011);
        // Dark sections are underground wherever the surface is.
        let dark: Vec<Arc<Section>> = (0..6).map(|_| solid(0)).collect();
        assert_eq!(g.underground_mask(0, 0, &dark, 0..6, MIN_Y, &opaque, true), 0b111111);
        // No sky: all of it.
        assert_eq!(g.underground_mask(0, 0, &lit, 0..6, i32::MAX, &opaque, false), 0b111111);
    }

    /// A world of columns, each a list of sections (index 0 the lowest).
    struct World(FxHashMap<(i32, i32), Vec<Arc<Section>>>);
    impl World {
        fn column(&self, x: i32, z: i32) -> Option<&[Arc<Section>]> {
            self.0.get(&(x, z)).map(|v| &v[..])
        }
    }

    fn params(eye: [i32; 3], margin: u32, sections: usize) -> FillParams {
        FillParams {
            eye,
            radius: 4,
            margin,
            range: 0..sections,
            sky: true,
            near: 1,
            ahead: [0; 3],
            lookahead: 0,
        }
    }

    /// A stone column 6 sections high, all dark, with sky above.
    fn rock_column(n: usize) -> Vec<Arc<Section>> {
        (0..n).map(|_| solid(0)).collect()
    }

    #[test]
    fn the_fill_follows_open_joins_and_stops_at_rock() {
        let mut w = World(FxHashMap::default());
        for x in -4..=4 {
            for z in -4..=4 {
                w.0.insert((x, z), rock_column(6));
            }
        }
        // A tunnel along x at section 2, columns 0..=3 (open -x to +x).
        for x in 0..=3 {
            w.0.get_mut(&(x, 0)).unwrap()[2] = tunnel(0);
        }
        // A sealed cave far away (section 3 of column (-3, -3): open air).
        w.0.get_mut(&(-3, -3)).unwrap()[3] = air(0);
        let mut g = Graph::default();
        let mut visits = 0;
        let v = fill(
            &mut g,
            &params([0, 2, 0], 1, 6),
            |x, z| w.column(x, z),
            &opaque,
            &mut visits,
        )
        .unwrap();
        // The tunnel is seen up to its end, and one more column (the margin).
        for x in 0..=3 {
            assert_ne!(v.at(x, 0) >> 2 & 1, 0, "tunnel section at column {x}");
        }
        assert_ne!(v.at(4, 0) >> 2 & 1, 0, "margin past the end of the tunnel");
        // Rock two columns past the end is not.
        assert_eq!(v.at(4, 2) >> 2 & 1, 0);
        // The far cave, not joined to the eye, stays hidden.
        assert_eq!(v.at(-3, -3) >> 3 & 1, 0);
        assert!(visits > 0);
        // The eye section and every neighbour of it are visible (digging).
        for dx in -1..=1 {
            for dz in -1..=1 {
                for s in 1..=3 {
                    assert_ne!(v.at(dx, dz) >> s & 1, 0);
                }
            }
        }
    }

    #[test]
    fn a_wider_margin_reaches_further_and_zero_counts_as_one() {
        let mut w = World(FxHashMap::default());
        for x in -4..=4 {
            for z in -4..=4 {
                w.0.insert((x, z), rock_column(6));
            }
        }
        let mut g = Graph::default();
        let mut visits = 0;
        let mut at = |margin| {
            fill(
                &mut g,
                &params([0, 2, 0], margin, 6),
                |x, z| w.column(x, z),
                &opaque,
                &mut visits,
            )
            .unwrap()
        };
        let (m0, m1, m2) = (at(0), at(1), at(2));
        assert_eq!(m0.at(2, 0) >> 2 & 1, 0);
        assert_eq!(m1.at(1, 0) >> 2 & 1, 1);
        assert_eq!(m1.at(2, 0) >> 2 & 1, 0);
        assert_eq!(m2.at(2, 0) >> 2 & 1, 1);
        assert_eq!(m2.at(3, 0) >> 2 & 1, 0);
        assert_eq!(m0.at(1, 0), m1.at(1, 0));
    }

    #[test]
    fn digging_into_a_cave_joins_it_and_bumps_the_version() {
        let mut w = World(FxHashMap::default());
        for x in -4..=5 {
            for z in -4..=4 {
                w.0.insert((x, z), rock_column(6));
            }
        }
        // A cave of open air in section 3 of column (4, 0): not joined.
        w.0.get_mut(&(4, 0)).unwrap()[3] = air(0);
        // The viewer's own tunnel in section 3 of columns 0..=1 (x axis).
        for x in 0..=1 {
            w.0.get_mut(&(x, 0)).unwrap()[3] = tunnel(0);
        }
        let mut g = Graph::default();
        let mut visits = 0;
        let mut run = |g: &mut Graph, w: &World| {
            let mut p = params([0, 3, 0], 1, 6);
            p.radius = 5;
            fill(g, &p, |x, z| w.column(x, z), &opaque, &mut visits).unwrap()
        };
        let before = run(&mut g, &w);
        assert_eq!(before.at(2, 0) >> 3 & 1, 1, "the margin past the tunnel");
        assert_eq!(before.at(4, 0) >> 3 & 1, 0, "cave hidden");
        // Columns 2 and 3 get a tunnel too: the cave is now reached through them.
        let version = g.version;
        for x in 2..=3 {
            w.0.get_mut(&(x, 0)).unwrap()[3] = tunnel(0);
            g.touch((x, 3, 0), &w.0[&(x, 0)][3], &opaque, true);
        }
        assert!(g.version > version, "new joins make the viewers fill again");
        let joined = run(&mut g, &w);
        assert_eq!(joined.at(4, 0) >> 3 & 1, 1, "cave reached");
        // The tunnel in column 2 is blocked in the middle: the way is shut again.
        let version = g.version;
        let mut edited = (*w.0[&(2, 0)][3]).clone();
        edited.set(index(8, 8, 8), 1);
        w.0.get_mut(&(2, 0)).unwrap()[3] = Arc::new(edited);
        g.touch((2, 3, 0), &w.0[&(2, 0)][3], &opaque, true);
        assert_eq!(g.version, version + 1, "blocking the tunnel changes the joins");
        let sealed = run(&mut g, &w);
        assert_eq!(sealed.at(4, 0) >> 3 & 1, 0);
        // Touching a section that did not change leaves the version alone.
        g.touch((2, 3, 0), &w.0[&(2, 0)][3], &opaque, true);
        assert_eq!(g.version, version + 1);
    }

    #[test]
    fn the_y_mask_hides_low_sections_until_the_viewer_is_low_and_near() {
        let mut v = Viewer::default();
        v.mask = 0b11;
        v.clear_radius = 4;
        // Far above: the masked sections are hidden wherever the caves are.
        assert_eq!(v.hidden(0, 0, 0), 0b11);
        v.sent((0, 0), 0b11);
        v.sent((9, 0), 0b11);
        assert!(v.to_reveal([0, 5, 0], |_| true).is_empty());
        // Low: the sections within the radius are owed, the far column is not.
        assert!(v.set_clear(Some((0, 0))));
        assert!(!v.set_clear(Some((0, 0))));
        assert_eq!(v.hidden(3, 2, 0), 0b11, "the corner of the square is outside the diamond");
        assert_eq!(v.hidden(4, 0, 0), 0);
        assert_eq!(v.hidden(5, 0, 0), 0b11);
        assert_eq!(v.to_reveal([0, 0, 0], |_| true), vec![(0, 0, 0), (0, 0, 1)]);
        v.mark_real((0, 0), 0);
        v.mark_real((0, 0), 1);
        assert!(v.to_hide(10, [(0, 0)].into_iter()).is_empty());
        // Going up hides the far ones again.
        assert!(v.set_clear(None));
        assert_eq!(v.hidden(0, 0, 0), 0b11);
        assert_eq!(v.to_hide(10, [(0, 0)].into_iter()), vec![(0, 0, 0), (0, 0, 1)]);
        v.mark_hidden((0, 0), 0);
        v.mark_hidden((0, 0), 1);
        assert!(v.to_hide(10, [(0, 0)].into_iter()).is_empty());
        assert!(!v.is_low(18.0, 16));
        assert!(v.is_low(15.9, 16));
        assert!(v.is_low(17.9, 16), "stays low until 2 blocks above");
        assert!(!v.is_low(18.0, 16));
        v.reset();
        assert_eq!(v.mask, 0b11);
    }

    #[test]
    fn viewer_tracks_what_the_client_holds() {
        let mut v = Viewer::default();
        assert!(v.is_real((0, 0), 5), "unknown columns count as real");
        v.sent((0, 0), 0b1100);
        assert!(!v.is_real((0, 0), 2));
        assert!(v.is_real((0, 0), 1));
        v.mark_real((0, 0), 2);
        assert!(v.is_real((0, 0), 2));
        assert_eq!(v.hidden(0, 0, 0b1100), 0b1100, "nothing visible yet");
        v.forget((0, 0));
        assert!(v.is_real((0, 0), 3));
    }
}
