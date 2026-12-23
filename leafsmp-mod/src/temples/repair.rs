//! Auto-repair: every `repair_minutes` each temple compares its region with the blueprint it was built from
//! (`blueprints/<id>.bin`, written by tools/temples/export_blueprint.py) and puts back every block whose kind
//! changed. Natural blocks are not in the blueprint. A block a player placed as a combat block, and any block
//! next to a player, is left for the next pass; players themselves are never touched. The pass is spread over
//! ticks (`repair_per_tick` blocks each) and only looks at loaded chunks.
use super::*;

/// One run of identical blocks: palette index and the two corners (inclusive).
pub struct Run {
    pub state: u32,
    pub min: [i32; 3],
    pub max: [i32; 3],
}

#[derive(Default)]
pub struct Blueprint {
    pub palette: Vec<String>,
    pub runs: Vec<Run>,
}

struct Reader<'a>(&'a [u8], usize);
impl Reader<'_> {
    fn varint(&mut self) -> Result<u64, String> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = *self.0.get(self.1).ok_or("blueprint ends early")?;
            self.1 += 1;
            v |= u64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 63 {
                return Err("bad varint".into());
            }
        }
    }
    fn zig(&mut self) -> Result<i32, String> {
        let v = self.varint()?;
        i32::try_from((v >> 1) as i64 ^ -((v & 1) as i64)).map_err(|_| "blueprint coordinate out of range".to_string())
    }
    fn small(&mut self) -> Result<i32, String> {
        i32::try_from(self.varint()?).map_err(|_| "blueprint box size out of range".to_string())
    }
}

impl Blueprint {
    /// Reads a blueprint. Never panics and never allocates more than the data can hold, whatever the bytes say.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.get(..4) != Some(b"LBP1") {
            return Err("not a blueprint".into());
        }
        let mut r = Reader(data, 4);
        // Every palette entry takes at least one byte, every box at least seven, so a bigger count is a lie.
        let n = usize::try_from(r.varint()?).ok().filter(|&n| n <= data.len()).ok_or("bad palette size")?;
        let mut palette = Vec::with_capacity(n);
        for _ in 0..n {
            let len = usize::try_from(r.varint()?).map_err(|_| "blueprint ends early")?;
            let end = r.1.checked_add(len).filter(|&e| e <= data.len()).ok_or("blueprint ends early")?;
            palette.push(String::from_utf8(data[r.1..end].to_vec()).map_err(|e| e.to_string())?);
            r.1 = end;
        }
        let boxes = usize::try_from(r.varint()?).ok().filter(|&b| b <= data.len() / 7).ok_or("bad box count")?;
        let mut runs = Vec::with_capacity(boxes);
        for _ in 0..boxes {
            let state = u32::try_from(r.varint()?).ok().filter(|&s| (s as usize) < palette.len()).ok_or("bad palette index")?;
            let min = [r.zig()?, r.zig()?, r.zig()?];
            let d = [r.small()?, r.small()?, r.small()?];
            let mut max = min;
            for i in 0..3 {
                max[i] = min[i].checked_add(d[i]).ok_or("blueprint box out of range")?;
            }
            // `max + 1` is used as an exclusive end when walking the box.
            if max.contains(&i32::MAX) {
                return Err("blueprint box out of range".into());
            }
            runs.push(Run { state, min, max });
        }
        Ok(Self { palette, runs })
    }
    #[cfg(test)]
    pub fn cells(&self) -> u64 {
        self.runs.iter().map(|r| (0..3).map(|i| (r.max[i] - r.min[i] + 1) as u64).product::<u64>()).sum()
    }
}

/// The bundled blueprints by temple id.
pub fn bundled() -> BTreeMap<String, Rc<Blueprint>> {
    let mut out = BTreeMap::new();
    for (id, data) in [
        ("winter", &include_bytes!("../../blueprints/winter.bin")[..]),
        ("spring", &include_bytes!("../../blueprints/spring.bin")[..]),
        ("summer", &include_bytes!("../../blueprints/summer.bin")[..]),
        ("autumn", &include_bytes!("../../blueprints/autumn.bin")[..]),
    ] {
        match Blueprint::parse(data) {
            Ok(b) => {
                out.insert(id.to_owned(), Rc::new(b));
            }
            Err(e) => horizon_mod_sdk::warn(&format!("temples: blueprint {id}: {e}")),
        }
    }
    out
}

/// Where one temple's pass is.
#[derive(Default)]
pub struct RepairRun {
    /// Tick the next pass starts (0: not scheduled yet).
    pub next: u64,
    pub active: bool,
    pub run: usize,
    pub cell: u64,
    pub checked: u64,
    pub fixed: u64,
    pub waiting: u64,
    pub unloaded: u64,
}

/// A block name without namespace-less states: `minecraft:stone_bricks[x=1]` -> `minecraft:stone_bricks`.
fn kind(s: &str) -> &str {
    s.split('[').next().unwrap_or(s)
}

/// Whether a block cell is too close to a player to be changed now (their body, or the cell below or above it).
pub fn near_player(players: &[(f64, f64, f64)], pos: [i32; 3]) -> bool {
    players.iter().any(|&(x, y, z)| {
        (f64::from(pos[0]) + 0.5 - x).abs() <= 1.3 && (f64::from(pos[2]) + 0.5 - z).abs() <= 1.3 && pos[1] >= y.floor() as i32 - 1 && pos[1] <= y.floor() as i32 + 2
    })
}

impl Leaf {
    /// Advance this temple's pass by up to `repair_per_tick` cells.
    pub(super) fn tm_repair(&mut self, tid: &str, t: &Temple, tick: u64) {
        let cfg = self.tm.cfg.clone();
        if cfg.repair_minutes == 0 {
            return;
        }
        let Some(bp) = self.tm.blueprints.get(tid).cloned() else { return };
        let every = cfg.repair_minutes * 60 * TICKS_PER_SECOND;
        let st = self.tm.repair.entry(tid.to_owned()).or_default();
        if st.next == 0 {
            st.next = tick + every;
        }
        if !st.active {
            if tick < st.next {
                return;
            }
            // A blueprint of a build outside this POI's region (a layout moved to real coordinates) is not pasted.
            let region = t.region();
            if bp.runs.iter().any(|r| !region.contains(r.min) || !region.contains(r.max)) {
                st.next = tick + every;
                return;
            }
            *st = RepairRun { next: st.next, active: true, ..RepairRun::default() };
        }
        let near: Vec<(f64, f64, f64)> = players::online().iter().filter(|p| p.dimension == t.dimension).map(|p| (p.x, p.y, p.z)).collect();
        let combat: Vec<[i32; 3]> = self.tm.pois.get(tid).map(|r| r.combat_blocks.iter().map(|(p, _)| *p).collect()).unwrap_or_default();
        let graves = self.grave_cells(&t.dimension);
        let st = self.tm.repair.entry(tid.to_owned()).or_default();
        let mut budget = u64::from(cfg.repair_per_tick);
        while budget > 0 && st.run < bp.runs.len() {
            let r = &bp.runs[st.run];
            let (w, h) = ((r.max[0] - r.min[0] + 1) as u64, (r.max[1] - r.min[1] + 1) as u64);
            let total = w * h * (r.max[2] - r.min[2] + 1) as u64;
            let want = &bp.palette[r.state as usize];
            while budget > 0 && st.cell < total {
                let c = st.cell;
                let pos = [r.min[0] + (c % w) as i32, r.min[1] + ((c / w) % h) as i32, r.min[2] + (c / (w * h)) as i32];
                st.cell += 1;
                budget -= 1;
                st.checked += 1;
                match level::get_block(&t.dimension, level::BlockPos { x: pos[0], y: pos[1], z: pos[2] }) {
                    None => st.unloaded += 1,
                    Some(now) if kind(&now) == kind(want) => {}
                    Some(_) => {
                        if combat.contains(&pos) || graves.contains(&pos) || near_player(&near, pos) {
                            st.waiting += 1;
                        } else {
                            level::set_block(&t.dimension, level::BlockPos { x: pos[0], y: pos[1], z: pos[2] }, want);
                            st.fixed += 1;
                        }
                    }
                }
            }
            if st.cell >= total {
                st.run += 1;
                st.cell = 0;
            }
        }
        if st.run >= bp.runs.len() {
            st.active = false;
            st.next = tick + every;
            horizon_mod_sdk::info(&format!(
                "temples repair {tid}: checked {}, restored {}, left for later {} (players/combat blocks), unloaded {}",
                st.checked, st.fixed, st.waiting, st.unloaded
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_blueprints_parse_and_are_not_empty() {
        let all = bundled();
        assert_eq!(all.keys().map(String::as_str).collect::<Vec<_>>(), vec!["autumn", "spring", "summer", "winter"]);
        for (id, b) in &all {
            assert!(b.cells() > 10_000, "{id}: {} cells", b.cells());
            assert!(b.palette.iter().all(|s| s.starts_with("minecraft:")));
            for natural in ["grass_block", "dirt", "water", "vine", "lily_pad", "cactus", "bamboo", ":air"] {
                assert!(!b.palette.iter().any(|s| kind(s).ends_with(natural) && !kind(s).ends_with("_dirt") || kind(s) == format!("minecraft:{natural}")), "{id} has {natural}");
            }
        }
    }
    #[test]
    fn every_blueprint_lies_in_its_temples_region() {
        let layout = Layout::parse(include_str!("../../temples-layout.toml")).unwrap();
        for (id, b) in &bundled() {
            let r = layout.temples[id].region();
            // Either the whole blueprint lies in the region (the layout sits on the built site), or none of it does: the
            // layout was moved to real coordinates and the repair pass skips the POI (see `tm_repair`). A partial overlap
            // would paste half a temple.
            let inside = b.runs.iter().filter(|run| r.contains(run.min) && r.contains(run.max)).count();
            assert!(inside == 0 || inside == b.runs.len(), "{id}: blueprint only partly inside {:?}", (r.min, r.max));
        }
    }
    #[test]
    fn a_player_blocks_the_cells_around_their_body_only() {
        let p = [(10.5, 64.0, 10.5)];
        assert!(near_player(&p, [10, 64, 10]) && near_player(&p, [11, 65, 10]) && near_player(&p, [10, 63, 10]));
        assert!(!near_player(&p, [13, 64, 10]) && !near_player(&p, [10, 70, 10]) && !near_player(&p, [10, 60, 10]));
    }
    #[test]
    fn bad_data_is_refused() {
        assert!(Blueprint::parse(b"nope").is_err());
        assert!(Blueprint::parse(b"LBP1\x01").is_err());
    }
    fn varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    fn zig(v: i32) -> u64 {
        ((v << 1) ^ (v >> 31)) as u32 as u64
    }
    /// One palette entry and one box at `min` with sizes `d`, written the way the exporter does.
    fn one_box(state: u64, min: [i32; 3], d: [u64; 3]) -> Vec<u8> {
        let mut b = b"LBP1".to_vec();
        varint(1, &mut b);
        varint(15, &mut b);
        b.extend_from_slice(b"minecraft:stone");
        varint(1, &mut b);
        varint(state, &mut b);
        for m in min {
            varint(zig(m), &mut b);
        }
        for x in d {
            varint(x, &mut b);
        }
        b
    }
    #[test]
    fn a_hand_built_blueprint_parses_with_negative_coordinates() {
        let b = Blueprint::parse(&one_box(0, [-5, 60, -7], [1, 2, 3])).unwrap();
        assert_eq!(b.palette, vec!["minecraft:stone"]);
        assert_eq!((b.runs[0].min, b.runs[0].max), ([-5, 60, -7], [-4, 62, -4]));
        assert_eq!(b.cells(), 2 * 3 * 4);
    }
    #[test]
    fn lying_counts_and_sizes_are_refused_not_panicked_on() {
        // A palette bigger than the file, a string longer than the file, a string length that wraps the offset.
        for head in [&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F][..], &[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F][..]] {
            let mut d = b"LBP1".to_vec();
            d.extend_from_slice(head);
            assert!(Blueprint::parse(&d).is_err(), "{head:?}");
        }
        // More boxes than the bytes can hold.
        let mut d = b"LBP1\x00".to_vec();
        varint(1 << 40, &mut d);
        assert!(Blueprint::parse(&d).is_err());
        // A palette index that only fits after truncation to 32 bits.
        assert!(Blueprint::parse(&one_box(1 << 32, [0, 0, 0], [0, 0, 0])).is_err());
        assert!(Blueprint::parse(&one_box(1, [0, 0, 0], [0, 0, 0])).is_err());
        // A size that does not fit an i32 (it used to wrap negative), and a box whose far corner overflows.
        assert!(Blueprint::parse(&one_box(0, [0, 0, 0], [1 << 31, 0, 0])).is_err());
        assert!(Blueprint::parse(&one_box(0, [i32::MAX - 1, 0, 0], [5, 0, 0])).is_err());
        assert!(Blueprint::parse(&one_box(0, [i32::MAX - 1, 0, 0], [1, 0, 0])).is_err());
        assert!(Blueprint::parse(&one_box(0, [0, 0, 0], [1 << 31, 0, 0])).is_err());
        // A coordinate outside i32.
        let mut d = b"LBP1".to_vec();
        varint(1, &mut d);
        varint(1, &mut d);
        d.push(b'x');
        varint(1, &mut d);
        varint(0, &mut d);
        varint(zig(0) | (1 << 40), &mut d);
        d.extend_from_slice(&[0; 5]);
        assert!(Blueprint::parse(&d).is_err());
    }
    #[test]
    fn every_bundled_blueprint_file_parses_and_corrupted_copies_never_panic() {
        let files: [(&str, &[u8]); 4] = [
            ("winter", include_bytes!("../../blueprints/winter.bin")),
            ("spring", include_bytes!("../../blueprints/spring.bin")),
            ("summer", include_bytes!("../../blueprints/summer.bin")),
            ("autumn", include_bytes!("../../blueprints/autumn.bin")),
        ];
        for (id, data) in files {
            let b = Blueprint::parse(data).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(!b.runs.is_empty() && b.runs.iter().all(|r| (0..3).all(|i| r.min[i] <= r.max[i]) && (r.state as usize) < b.palette.len()), "{id}");
            // Wrong magic, empty input, and a flipped byte at many offsets: an error or a parse, never a panic.
            assert!(Blueprint::parse(&[]).is_err() && Blueprint::parse(b"LBP2").is_err());
            let mut bad = data.to_vec();
            bad[0] ^= 0xFF;
            assert!(Blueprint::parse(&bad).is_err(), "{id} magic");
            for at in (4..data.len().min(4000)).step_by(7) {
                let mut m = data.to_vec();
                m[at] ^= 0xA5;
                let _ = Blueprint::parse(&m);
            }
        }
    }
    #[test]
    fn every_truncation_of_a_real_blueprint_is_an_error_not_a_panic() {
        let data = include_bytes!("../../blueprints/winter.bin");
        for cut in (0..300).chain([data.len() / 2, data.len() - 1]) {
            let _ = Blueprint::parse(&data[..cut]);
        }
        assert!(Blueprint::parse(&data[..data.len() - 1]).is_err());
    }
}
