//! POI self-repair from "golden" snapshots. An admin saves what a POI looks like now (`/leaf poi snapshot <poi|all>`)
//! and every `mend_minutes` the mod puts back each block that differs from it, `mend_sets_per_tick` blocks a tick.
//! Nothing is ever snapshotted by itself: the owner takes it after hand-fixing a POI.
//!
//! What is and is not put back:
//! * mod-managed blocks (the loot chest, vaults, enchanting table, the 3x3 altar floor) are never touched;
//! * a block entity that is still the same kind (chest, barrel, vault, spawner, sign ...) is never touched, so its
//!   contents stay; a destroyed container comes back empty (never refilled), and a block whose data cannot be saved
//!   (spawner, vault, sign, banner, head) is left alone and counted, because a bare one would be wrong;
//! * a cell in or next to a player waits and is retried every few seconds; a Summer combat block is the combat
//!   cleanup's business; fluids only count when their kind changes (water against lava or air);
//! * states a neighbour recomputes (pane / fence / wall connections, stair shapes) and growth or power states
//!   (age, level, lit ...) are not compared, so the pass does not fight the game.
//!
//! Blocks that hold others up are put back first; torches, doors, panes and the like when the pass is done.
use super::*;
use std::collections::{HashMap, VecDeque};

const MAGIC: &[u8; 4] = b"LGS1";
/// The mod's storage key of one POI's snapshot.
pub fn key(tid: &str) -> String {
    format!("poi-snapshot-{tid}.bin")
}

// ------------------------------------------------------------------ codec

fn put_varint(buf: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            buf.push(b);
            return;
        }
        buf.push(b | 0x80);
    }
}
fn put_zig(buf: &mut Vec<u8>, v: i32) {
    put_varint(buf, ((i64::from(v) << 1) ^ (i64::from(v) >> 31)) as u64 & 0xFFFF_FFFF);
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}
impl Reader<'_> {
    fn varint(&mut self) -> Result<u64, String> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = *self.data.get(self.pos).ok_or("snapshot ends early")?;
            self.pos += 1;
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
        Ok(((v >> 1) as i64 ^ -((v & 1) as i64)) as i32)
    }
}

/// A snapshot's header: when it was taken, its box and the palette. Index 0 of the palette is "not captured".
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub taken: u64,
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub palette: Vec<String>,
    /// Offset of the first run in the file.
    pub body: usize,
}
impl Header {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.get(..4) != Some(&MAGIC[..]) {
            return Err("not a POI snapshot".into());
        }
        let mut r = Reader { data, pos: 4 };
        let taken = r.varint()?;
        let min = [r.zig()?, r.zig()?, r.zig()?];
        let max = [r.zig()?, r.zig()?, r.zig()?];
        if (0..3).any(|i| min[i] > max[i]) {
            return Err("bad snapshot box".into());
        }
        let n = r.varint()? as usize;
        if n == 0 || n > 1_000_000 {
            return Err("bad snapshot palette".into());
        }
        let mut palette = Vec::with_capacity(n);
        for _ in 0..n {
            let len = r.varint()? as usize;
            let s = data.get(r.pos..r.pos + len).ok_or("snapshot ends early")?;
            r.pos += len;
            palette.push(String::from_utf8(s.to_vec()).map_err(|e| e.to_string())?);
        }
        Ok(Self { taken, min, max, palette, body: r.pos })
    }
    pub fn cells(&self) -> u64 {
        (0..3).map(|i| (self.max[i] - self.min[i] + 1) as u64).product()
    }
}

/// Builds a snapshot cell by cell (x fastest, then z, then y), run-length coded as it goes.
pub struct Builder {
    min: [i32; 3],
    max: [i32; 3],
    palette: Vec<String>,
    index: HashMap<String, u32>,
    body: Vec<u8>,
    cur: Option<(u32, u64)>,
    pub cells: u64,
    pub unknown: u64,
}
impl Builder {
    pub fn new(min: [i32; 3], max: [i32; 3]) -> Self {
        Self { min, max, palette: vec![String::new()], index: HashMap::new(), body: Vec::new(), cur: None, cells: 0, unknown: 0 }
    }
    /// The next cell: its block state, or None where the chunk is not loaded.
    pub fn push(&mut self, state: Option<&str>) {
        let idx = match state {
            None => {
                self.unknown += 1;
                0
            }
            Some(s) => {
                let s = canon(s);
                match self.index.get(s) {
                    Some(&i) => i,
                    None => {
                        let i = self.palette.len() as u32;
                        self.palette.push(s.to_owned());
                        self.index.insert(s.to_owned(), i);
                        i
                    }
                }
            }
        };
        match &mut self.cur {
            Some((i, n)) if *i == idx => *n += 1,
            _ => {
                self.flush();
                self.cur = Some((idx, 1));
            }
        }
        self.cells += 1;
    }
    fn flush(&mut self) {
        if let Some((i, n)) = self.cur.take() {
            put_varint(&mut self.body, u64::from(i));
            put_varint(&mut self.body, n);
        }
    }
    pub fn finish(mut self, taken: u64) -> Vec<u8> {
        self.flush();
        let mut out = MAGIC.to_vec();
        put_varint(&mut out, taken);
        for v in self.min.into_iter().chain(self.max) {
            put_zig(&mut out, v);
        }
        put_varint(&mut out, self.palette.len() as u64);
        for s in &self.palette {
            put_varint(&mut out, s.len() as u64);
            out.extend_from_slice(s.as_bytes());
        }
        out.extend_from_slice(&self.body);
        out
    }
}

// ------------------------------------------------------------------ what counts as the same block

/// `minecraft:oak_stairs[facing=north]` -> (`minecraft:oak_stairs`, `facing=north`).
fn split(s: &str) -> (&str, &str) {
    match s.split_once('[') {
        Some((k, p)) => (k, p.trim_end_matches(']')),
        None => (s, ""),
    }
}
fn kind(s: &str) -> &str {
    split(s).0
}
/// All three air blocks are air.
fn canon(s: &str) -> &str {
    match kind(s) {
        "minecraft:cave_air" | "minecraft:void_air" => "minecraft:air",
        _ => s,
    }
}
/// Water (and its bubble column) or lava: only the kind matters, never the level.
fn fluid(k: &str) -> Option<&'static str> {
    match k {
        "minecraft:water" | "minecraft:bubble_column" => Some("water"),
        "minecraft:lava" => Some("lava"),
        _ => None,
    }
}
/// Blocks whose block entity holds what cannot be put back from a block state: left alone when gone.
fn data_block(k: &str) -> bool {
    let n = k.strip_prefix("minecraft:").unwrap_or(k);
    matches!(n, "spawner" | "trial_spawner" | "vault" | "command_block" | "chain_command_block" | "repeating_command_block" | "structure_block" | "jigsaw" | "lectern" | "beehive" | "bee_nest" | "conduit" | "sculk_catalyst" | "sculk_shrieker" | "sculk_sensor" | "calibrated_sculk_sensor")
        || n.ends_with("_sign")
        || n.ends_with("_banner")
        || n.ends_with("_head")
        || n.ends_with("_skull")
        || n.ends_with("_hanging_sign")
}
/// Blocks that hold items: while they stand they are never replaced; a destroyed one is put back empty.
fn container(k: &str) -> bool {
    let n = k.strip_prefix("minecraft:").unwrap_or(k);
    matches!(n, "chest" | "trapped_chest" | "ender_chest" | "barrel" | "hopper" | "dropper" | "dispenser" | "furnace" | "blast_furnace" | "smoker" | "brewing_stand" | "jukebox" | "crafter" | "chiseled_bookshelf" | "decorated_pot" | "enchanting_table" | "beacon" | "campfire" | "soul_campfire" | "shulker_box" | "cauldron" | "composter")
        || n.ends_with("_shulker_box")
}
/// Properties a neighbour or the weather recomputes, so they are not compared.
fn ignored(kind: &str, prop: &str) -> bool {
    matches!(
        prop,
        "age" | "level" | "distance" | "persistent" | "power" | "powered" | "lit" | "snowy" | "moisture" | "stage" | "open" | "triggered" | "locked" | "delay" | "bites" | "waterlogged" | "north" | "south" | "east" | "west" | "up" | "down" | "layers"
            | "berries" | "hatch" | "eggs" | "honey_level" | "signal_fire" | "occupied" | "disarmed" | "attached" | "extended" | "eye" | "inverted" | "bottom" | "tilt" | "thickness" | "charges" | "cracked" | "crafting" | "enabled" | "conditional" | "dusted" | "sculk_sensor_phase" | "short"
    ) || prop.starts_with("has_")
        || prop.starts_with("slot_")
        || (prop == "shape" && kind.ends_with("_stairs"))
}
/// The block with its ignored properties taken out, for comparing.
fn key_of(s: &str) -> String {
    let (k, p) = split(canon(s));
    let kept: Vec<&str> = p.split(',').filter(|kv| !kv.is_empty() && !ignored(k, kv.split('=').next().unwrap_or(""))).collect();
    if kept.is_empty() { k.to_owned() } else { format!("{k}[{}]", kept.join(",")) }
}
/// Blocks that need a neighbour to stay up (put back last).
fn dependent(s: &str) -> bool {
    let k = kind(s);
    [
        "torch", "lantern", "rail", "flower_pot", "potted", "sapling", "button", "lever", "carpet", "banner", "sign", "pane", "bars", "fence", "wall", "candle", "chain", "bell", "bush", "petals", "end_rod", "campfire", "door", "trapdoor", "ladder", "head", "skull",
        "snow", "pointed_dripstone", "cocoa", "kelp", "vine", "lichen", "pressure_plate", "amethyst_cluster", "bud", "frame", "fern", "flower", "mushroom",
    ]
    .iter()
    .any(|d| k.contains(d))
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Same,
    /// Put the golden state back.
    Restore,
    /// Differs, but cannot be put back (block-entity data).
    Data,
}
/// Whether the world's `now` needs the golden `want` put back.
pub fn judge(want: &str, now: &str) -> Verdict {
    if want.is_empty() || want == now {
        return Verdict::Same;
    }
    let (want, now) = (canon(want), canon(now));
    let (kw, kn) = (kind(want), kind(now));
    if kw == kn {
        if data_block(kw) || container(kw) || fluid(kw).is_some() {
            return Verdict::Same;
        }
        return if key_of(want) == key_of(now) { Verdict::Same } else { Verdict::Restore };
    }
    if fluid(kw).is_some() && fluid(kw) == fluid(kn) {
        return Verdict::Same;
    }
    if data_block(kw) { Verdict::Data } else { Verdict::Restore }
}

// ------------------------------------------------------------------ runtime

/// Taking a snapshot: scanning the box a few thousand cells a tick.
pub struct Capture {
    pub b: Builder,
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub at: [i32; 3],
    pub total: u64,
    /// The player to tell when it is done.
    pub by: Option<String>,
}

/// One self-repair pass over a POI.
pub struct Mend {
    pub manual: bool,
    hdr: Header,
    data: Vec<u8>,
    /// Streaming position in the runs: byte offset, the current run's palette index and cells left in it.
    pos: usize,
    idx: u32,
    left: u64,
    at: [i32; 3],
    cell: u64,
    total: u64,
    dep: Vec<bool>,
    managed: BTreeSet<[i32; 3]>,
    queue: VecDeque<([i32; 3], u32)>,
    queue_late: VecDeque<([i32; 3], u32)>,
    pub checked: u64,
    pub fixed: u64,
    pub waiting: u64,
    pub unloaded: u64,
    pub data_left: u64,
    pub started: u64,
    told: bool,
}

#[derive(Default)]
pub struct Runtime {
    pub capture: BTreeMap<String, Capture>,
    pub mend: BTreeMap<String, Mend>,
    /// Tick each POI's next scheduled pass starts.
    pub next: BTreeMap<String, u64>,
    /// Cells that wait for a player to step away: position -> golden state.
    pub deferred: BTreeMap<String, BTreeMap<[i32; 3], String>>,
    /// One line about each POI's last pass or snapshot, for `/leaf poi status`.
    pub last: BTreeMap<String, String>,
}

const QUEUE_CAP: usize = 20_000;
const DEFERRED_CAP: usize = 5_000;

fn pos_of(p: [i32; 3]) -> level::BlockPos {
    level::BlockPos { x: p[0], y: p[1], z: p[2] }
}
fn step(at: &mut [i32; 3], min: [i32; 3], max: [i32; 3]) {
    at[0] += 1;
    if at[0] > max[0] {
        at[0] = min[0];
        at[2] += 1;
        if at[2] > max[2] {
            at[2] = min[2];
            at[1] += 1;
        }
    }
}
fn ago(secs: u64) -> String {
    let s = level::unix_seconds().saturating_sub(secs);
    match s {
        0..=119 => format!("{s} s ago"),
        120..=7199 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

impl Mend {
    fn new(tid: &str, t: &Temple, data: Vec<u8>, manual: bool, tick: u64, graves: &[[i32; 3]]) -> Result<Self, String> {
        let hdr = Header::parse(&data)?;
        let mut managed = BTreeSet::new();
        // A death grave's cell is never repaired while the grave exists (graves are not in the snapshot).
        managed.extend(graves.iter().copied());
        let w = &t.waves;
        for c in [w.chest, w.regular_vault, w.rare_vault, w.enchant_table].into_iter().flatten() {
            managed.insert(c);
        }
        for c in &w.loot_chests {
            managed.insert(c.pos);
        }
        if let Some(a) = w.altar {
            for (x, y, z) in footprint(a[0], a[1], a[2]).chain(std::iter::once((a[0], a[1] + 1, a[2]))) {
                managed.insert([x, y, z]);
            }
        }
        let _ = tid;
        let dep = hdr.palette.iter().map(|s| dependent(s)).collect();
        Ok(Self {
            manual,
            at: hdr.min,
            total: hdr.cells(),
            pos: hdr.body,
            hdr,
            data,
            idx: 0,
            left: 0,
            cell: 0,
            dep,
            managed,
            queue: VecDeque::new(),
            queue_late: VecDeque::new(),
            checked: 0,
            fixed: 0,
            waiting: 0,
            unloaded: 0,
            data_left: 0,
            started: tick,
            told: false,
        })
    }
    fn scanned(&self) -> bool {
        self.cell >= self.total
    }
    /// The next run, when the current one is used up.
    fn next_run(&mut self) -> Result<(), String> {
        let mut r = Reader { data: &self.data, pos: self.pos };
        let idx = r.varint()?;
        let n = r.varint()?;
        self.pos = r.pos;
        self.idx = u32::try_from(idx).map_err(|_| "bad palette index")?;
        if self.idx as usize >= self.hdr.palette.len() || n == 0 {
            return Err("bad snapshot run".into());
        }
        self.left = n;
        Ok(())
    }
}

impl Leaf {
    // ------------------------------------------------------------ tick

    /// One POI's share of this tick: a snapshot being taken, cells waiting for a player to leave, the scheduled or
    /// manual self-repair pass.
    pub(super) fn tm_mend(&mut self, tid: &str, t: &Temple, tick: u64) {
        let cfg = self.tm.cfg.clone();
        if self.tm.snap.capture.contains_key(tid) {
            self.snap_capture_step(tid, t, &cfg);
            return;
        }
        if tick.is_multiple_of(100) && self.tm.snap.deferred.get(tid).is_some_and(|d| !d.is_empty()) {
            self.snap_retry_deferred(tid, t, &cfg);
        }
        if !self.tm.snap.mend.contains_key(tid) {
            if cfg.mend_minutes == 0 {
                return;
            }
            let every = cfg.mend_minutes * 60 * TICKS_PER_SECOND;
            let next = *self.tm.snap.next.entry(tid.to_owned()).or_insert(tick + every);
            if tick < next {
                return;
            }
            self.tm.snap.next.insert(tid.to_owned(), tick + every);
            // A POI without a snapshot has nothing to be put back to.
            let Some(data) = storage::get(&key(tid)) else { return };
            match Mend::new(tid, t, data, false, tick, &self.grave_cells(&t.dimension)) {
                Ok(m) => {
                    self.tm.snap.mend.insert(tid.to_owned(), m);
                }
                Err(e) => {
                    horizon_mod_sdk::warn(&format!("temples mend {tid}: {e}"));
                    return;
                }
            }
        }
        self.snap_mend_step(tid, t, tick, &cfg);
    }

    fn snap_capture_step(&mut self, tid: &str, t: &Temple, cfg: &Temples) {
        let Some(cap) = self.tm.snap.capture.get_mut(tid) else { return };
        let mut budget = u64::from(cfg.mend_per_tick);
        while budget > 0 && cap.b.cells < cap.total {
            let now = level::get_block(&t.dimension, pos_of(cap.at));
            cap.b.push(now.as_deref());
            step(&mut cap.at, cap.min, cap.max);
            budget -= 1;
        }
        if cap.b.cells < cap.total {
            return;
        }
        let Some(cap) = self.tm.snap.capture.remove(tid) else { return };
        let (unknown, cells, by) = (cap.b.unknown, cap.b.cells, cap.by.clone());
        let bytes = cap.b.finish(level::unix_seconds());
        let line = match storage::set(&key(tid), &bytes) {
            Ok(()) => {
                let mut l = format!("{} cells saved ({} KB)", cells, bytes.len() / 1024);
                if unknown > 0 {
                    l += &format!(", but {unknown} are in chunks that were not loaded and will NOT be repaired: stand in the middle of the POI and run it again");
                }
                l
            }
            Err(e) => format!("could not be saved: {e}"),
        };
        self.tm.snap.last.insert(tid.to_owned(), format!("snapshot: {line}"));
        let msg = format!("§a[POI] §f{tid} snapshot: {line}.");
        horizon_mod_sdk::info(&format!("temples snapshot {tid}: {line}"));
        match by {
            Some(id) => {
                players::tell(&id, &msg);
            }
            None => players::broadcast(&msg),
        }
    }

    fn snap_mend_step(&mut self, tid: &str, t: &Temple, tick: u64, cfg: &Temples) {
        let online: Vec<(f64, f64, f64, String)> = players::online().iter().filter(|p| p.dimension == t.dimension).map(|p| (p.x, p.y, p.z, p.id.clone())).collect();
        let near: Vec<(f64, f64, f64)> = online.iter().map(|p| (p.0, p.1, p.2)).collect();
        let combat: Vec<[i32; 3]> = self.tm.pois.get(tid).map(|r| r.combat_blocks.iter().map(|(p, _)| *p).collect()).unwrap_or_default();
        // Cells of death graves that exist now (one made after the pass began is not in `managed`).
        let graves = self.grave_cells(&t.dimension);
        let Some(m) = self.tm.snap.mend.get_mut(tid) else { return };
        let mut fail = None;
        // ---- put back what earlier cells found
        let mut sets = cfg.mend_sets_per_tick;
        let late_ok = m.scanned();
        while sets > 0 {
            let (pos, idx) = match m.queue.pop_front() {
                Some(q) => q,
                None if late_ok => match m.queue_late.pop_front() {
                    Some(q) => q,
                    None => break,
                },
                None => break,
            };
            let want = &m.hdr.palette[idx as usize];
            // It may have been fixed (or become a mod-managed block) since the scan saw it.
            let Some(now) = level::get_block(&t.dimension, pos_of(pos)) else { continue };
            if judge(want, &now) != Verdict::Restore || combat.contains(&pos) || graves.contains(&pos) {
                continue;
            }
            if super::repair::near_player(&near, pos) {
                m.waiting += 1;
                let d = self.tm.snap.deferred.entry(tid.to_owned()).or_default();
                if d.len() < DEFERRED_CAP {
                    d.insert(pos, want.clone());
                }
                continue;
            }
            level::set_block(&t.dimension, pos_of(pos), want);
            m.fixed += 1;
            sets -= 1;
            if !m.told && cfg.mend_notify_radius > 0.0 {
                m.told = true;
                let r2 = cfg.mend_notify_radius * cfg.mend_notify_radius;
                for (x, y, z, id) in &online {
                    let d = (x - f64::from(pos[0])).powi(2) + (y - f64::from(pos[1])).powi(2) + (z - f64::from(pos[2])).powi(2);
                    if d <= r2 {
                        players::send_action_bar(id, &format!("§a{} mends itself...", t.name));
                    }
                }
            }
        }
        // ---- look for more
        let mut budget = u64::from(cfg.mend_per_tick);
        while budget > 0 && !m.scanned() && m.queue.len() + m.queue_late.len() < QUEUE_CAP && fail.is_none() {
            if m.left == 0
                && let Err(e) = m.next_run() {
                    fail = Some(e);
                    break;
                }
            let (pos, idx) = (m.at, m.idx);
            m.left -= 1;
            m.cell += 1;
            m.checked += 1;
            budget -= 1;
            step(&mut m.at, m.hdr.min, m.hdr.max);
            let want = &m.hdr.palette[idx as usize];
            if want.is_empty() {
                continue;
            }
            match level::get_block(&t.dimension, pos_of(pos)) {
                None => m.unloaded += 1,
                Some(now) => match judge(want, &now) {
                    Verdict::Same => {}
                    Verdict::Data => m.data_left += 1,
                    Verdict::Restore => {
                        if m.managed.contains(&pos) || combat.contains(&pos) || graves.contains(&pos) {
                            continue;
                        }
                        if m.dep[idx as usize] {
                            m.queue_late.push_back((pos, idx));
                        } else {
                            m.queue.push_back((pos, idx));
                        }
                    }
                },
            }
        }
        if let Some(e) = fail {
            horizon_mod_sdk::warn(&format!("temples mend {tid}: {e}"));
            self.tm.snap.mend.remove(tid);
            self.tm.snap.last.insert(tid.to_owned(), format!("self-repair stopped: {e}"));
            return;
        }
        if m.scanned() && m.queue.is_empty() && m.queue_late.is_empty() {
            let waiting = self.tm.snap.deferred.get(tid).map_or(0, BTreeMap::len);
            let line = format!(
                "self-repair {}: checked {}, restored {}, waiting for players to move {}, block data to fix by hand {}, unloaded {}, took {} s",
                if m.manual { "(manual)" } else { "pass" },
                m.checked,
                m.fixed,
                waiting,
                m.data_left,
                m.unloaded,
                tick.saturating_sub(m.started) / TICKS_PER_SECOND
            );
            horizon_mod_sdk::info(&format!("temples mend {tid}: {line}"));
            self.tm.snap.last.insert(tid.to_owned(), line);
            self.tm.snap.mend.remove(tid);
        }
    }

    /// Cells that were next to a player: put back once nobody is near them.
    fn snap_retry_deferred(&mut self, tid: &str, t: &Temple, cfg: &Temples) {
        let near: Vec<(f64, f64, f64)> = players::online().iter().filter(|p| p.dimension == t.dimension).map(|p| (p.x, p.y, p.z)).collect();
        let graves = self.grave_cells(&t.dimension);
        let Some(list) = self.tm.snap.deferred.get_mut(tid) else { return };
        let mut sets = cfg.mend_sets_per_tick;
        let mut done = Vec::new();
        for (pos, want) in list.iter() {
            if sets == 0 {
                break;
            }
            // A grave's cell stays as it is while the grave exists; the entry waits (after expiry it is restored).
            if graves.contains(pos) {
                continue;
            }
            match level::get_block(&t.dimension, pos_of(*pos)) {
                None => {}
                Some(now) if judge(want, &now) != Verdict::Restore => done.push(*pos),
                Some(_) if super::repair::near_player(&near, *pos) => {}
                Some(_) => {
                    level::set_block(&t.dimension, pos_of(*pos), want);
                    done.push(*pos);
                    sets -= 1;
                }
            }
        }
        for p in done {
            list.remove(&p);
        }
    }

    // ------------------------------------------------------------ commands

    /// The temple ids a command word names.
    fn poi_names(&self, word: &str) -> Result<Vec<String>, String> {
        let layout = self.tm.layout.as_ref().ok_or("temples are off")?;
        if word == "all" {
            return Ok(layout.temples.keys().cloned().collect());
        }
        if layout.temples.contains_key(word) {
            return Ok(vec![word.to_owned()]);
        }
        if let Some((id, _)) = layout.of_season(word) {
            return Ok(vec![id.to_owned()]);
        }
        Err(format!("no POI called {word}: use {} or all", layout.temples.keys().cloned().collect::<Vec<_>>().join(", ")))
    }

    /// `/leaf poi snapshot <poi|all>`, `/leaf poi restore <poi>`, `/leaf poi status`.
    pub(crate) fn tm_poi_command(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can use /leaf poi".into());
        }
        let layout = self.tm.layout.clone().ok_or("temples are off")?;
        match words {
            ["status"] | [] => Ok(Some(self.poi_status(&layout))),
            ["snapshot", what] => {
                let ids = self.poi_names(what)?;
                let mut out = Vec::new();
                for id in ids {
                    let t = &layout.temples[&id];
                    if self.tm.snap.capture.contains_key(&id) {
                        out.push(format!("{id}: a snapshot is already being taken"));
                        continue;
                    }
                    let r = t.region();
                    let b = Builder::new(r.min, r.max);
                    let total = (0..3).map(|i| (r.max[i] - r.min[i] + 1) as u64).product();
                    self.tm.snap.mend.remove(&id);
                    self.tm.snap.deferred.remove(&id);
                    self.tm.snap.capture.insert(id.clone(), Capture { b, min: r.min, max: r.max, at: r.min, total, by: Some(p.id.clone()) });
                    let secs = total / u64::from(self.tm.cfg.mend_per_tick).max(1) / TICKS_PER_SECOND + 1;
                    let wait = if t.dimension == p.dimension { String::new() } else { format!(" It runs while someone is in {}.", t.dimension) };
                    out.push(format!("{id} ({}): snapshotting the world as it is now, about {secs} s, I will tell you when it is saved.{wait}", t.name));
                }
                Ok(Some(out.join("\n")))
            }
            ["restore", what] => {
                let ids = self.poi_names(what)?;
                if ids.len() != 1 {
                    return Err("usage: /leaf poi restore <poi>".into());
                }
                let id = &ids[0];
                let t = &layout.temples[id];
                if self.tm.snap.capture.contains_key(id) {
                    return Err(format!("{id} is being snapshotted right now"));
                }
                let data = storage::get(&key(id)).ok_or_else(|| format!("{id} has no snapshot: take one with /leaf poi snapshot {id}"))?;
                let m = Mend::new(id, t, data, true, self.tm.last_tick.unwrap_or(0), &self.grave_cells(&t.dimension))?;
                self.tm.snap.mend.insert(id.clone(), m);
                Ok(Some(format!("{id} ({}): restoring it to its snapshot now; /leaf poi status shows progress.", t.name)))
            }
            _ => Err("usage: /leaf poi snapshot <name|all> | restore <name> | status".into()),
        }
    }

    fn poi_status(&self, layout: &Layout) -> String {
        let every = self.tm.cfg.mend_minutes;
        let mut out = vec![if every == 0 { "Self-repair is off (mend_minutes = 0).".to_owned() } else { format!("Self-repair every {every} min, {} blocks put back per tick.", self.tm.cfg.mend_sets_per_tick) }];
        for (id, t) in &layout.temples {
            let mut line = format!("{id} ({}): ", t.name);
            match storage::get(&key(id)).and_then(|d| Header::parse(&d).ok()) {
                Some(h) => line += &format!("snapshot {} ({} cells)", ago(h.taken), h.cells()),
                None => line += "NO snapshot (nothing is repaired)",
            }
            if let Some(c) = self.tm.snap.capture.get(id) {
                line += &format!("; snapshotting {}%", c.b.cells * 100 / c.total.max(1));
            }
            if let Some(m) = self.tm.snap.mend.get(id) {
                line += &format!("; repairing {}%, {} restored so far", m.cell * 100 / m.total.max(1), m.fixed);
            }
            if let Some(d) = self.tm.snap.deferred.get(id).filter(|d| !d.is_empty()) {
                line += &format!("; {} blocks waiting for players to move away", d.len());
            }
            if let Some(l) = self.tm.snap.last.get(id) {
                line += &format!("; last: {l}");
            }
            out.push(line);
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_round_trips_through_its_bytes() {
        let mut b = Builder::new([-5, 60, 7], [-3, 61, 8]);
        let cells = ["minecraft:air", "minecraft:air", "minecraft:stone", "minecraft:cave_air", "minecraft:oak_stairs[facing=north,half=bottom]", "minecraft:air", "minecraft:stone", "minecraft:stone", "minecraft:air", "minecraft:air", "minecraft:air", "minecraft:air"];
        for (i, c) in cells.iter().enumerate() {
            b.push(if i == 5 { None } else { Some(c) });
        }
        assert_eq!((b.cells, b.unknown), (12, 1));
        let bytes = b.finish(1234);
        let h = Header::parse(&bytes).unwrap();
        assert_eq!((h.taken, h.min, h.max, h.cells()), (1234, [-5, 60, 7], [-3, 61, 8], 12));
        assert_eq!(h.palette[0], "");
        assert!(h.palette.contains(&"minecraft:stone".to_owned()) && !h.palette.iter().any(|s| s.contains("cave_air")));
        let mut r = Reader { data: &bytes, pos: h.body };
        let mut got = Vec::new();
        while r.pos < bytes.len() {
            let i = r.varint().unwrap() as usize;
            for _ in 0..r.varint().unwrap() {
                got.push(h.palette[i].clone());
            }
        }
        assert_eq!(got.len(), 12);
        assert_eq!(got[2], "minecraft:stone");
        assert_eq!(got[3], "minecraft:air");
        assert_eq!(got[5], "");
        assert_eq!(got[4], "minecraft:oak_stairs[facing=north,half=bottom]");
    }
    #[test]
    fn negative_coordinates_survive_the_header() {
        let b = Builder::new([-2576, 52, -716], [-2408, 126, 851]);
        let h = Header::parse(&b.finish(0)).unwrap();
        assert_eq!((h.min, h.max), ([-2576, 52, -716], [-2408, 126, 851]));
    }
    #[test]
    fn bad_snapshots_are_refused() {
        assert!(Header::parse(b"nope").is_err());
        assert!(Header::parse(b"LGS1\x01").is_err());
    }
    #[test]
    fn a_broken_or_missing_block_comes_back() {
        assert_eq!(judge("minecraft:stone_bricks", "minecraft:air"), Verdict::Restore);
        assert_eq!(judge("minecraft:air", "minecraft:fire[age=3]"), Verdict::Restore);
        assert_eq!(judge("minecraft:air", "minecraft:lava[level=0]"), Verdict::Restore);
        assert_eq!(judge("minecraft:stone_bricks", "minecraft:stone_bricks"), Verdict::Same);
        assert_eq!(judge("minecraft:oak_stairs[facing=north,half=bottom,shape=straight]", "minecraft:oak_stairs[facing=east,half=bottom,shape=straight]"), Verdict::Restore);
        assert_eq!(judge("minecraft:oak_slab[type=top]", "minecraft:oak_slab[type=bottom]"), Verdict::Restore);
        assert_eq!(judge("minecraft:air", "minecraft:cave_air"), Verdict::Same);
    }
    #[test]
    fn what_the_game_recomputes_is_not_a_difference() {
        assert_eq!(judge("minecraft:oak_stairs[facing=north,half=bottom,shape=straight]", "minecraft:oak_stairs[facing=north,half=bottom,shape=inner_left]"), Verdict::Same);
        assert_eq!(judge("minecraft:glass_pane[east=true,north=false,south=false,waterlogged=false,west=true]", "minecraft:glass_pane[east=false,north=true,south=false,waterlogged=true,west=false]"), Verdict::Same);
        assert_eq!(judge("minecraft:oak_leaves[distance=1,persistent=true,waterlogged=false]", "minecraft:oak_leaves[distance=3,persistent=true,waterlogged=false]"), Verdict::Same);
        assert_eq!(judge("minecraft:wheat[age=7]", "minecraft:wheat[age=2]"), Verdict::Same);
        assert_eq!(judge("minecraft:water[level=0]", "minecraft:water[level=5]"), Verdict::Same);
        assert_eq!(judge("minecraft:water[level=0]", "minecraft:bubble_column[drag=false]"), Verdict::Same);
        assert_eq!(judge("minecraft:water[level=0]", "minecraft:lava[level=0]"), Verdict::Restore);
        assert_eq!(judge("minecraft:water[level=0]", "minecraft:air"), Verdict::Restore);
        assert_eq!(judge("minecraft:lantern[hanging=true]", "minecraft:lantern[hanging=false]"), Verdict::Restore);
    }
    #[test]
    fn a_container_that_stands_keeps_its_contents_and_a_destroyed_one_comes_back_empty() {
        // same kind, different facing or type: never replaced (replacing drops the items)
        assert_eq!(judge("minecraft:chest[facing=south,type=single]", "minecraft:chest[facing=north,type=left]"), Verdict::Same);
        assert_eq!(judge("minecraft:barrel[facing=up]", "minecraft:barrel[facing=north,open=true]"), Verdict::Same);
        assert_eq!(judge("minecraft:purple_shulker_box[facing=up]", "minecraft:purple_shulker_box[facing=down]"), Verdict::Same);
        assert_eq!(judge("minecraft:chest[facing=south]", "minecraft:air"), Verdict::Restore);
        assert_eq!(judge("minecraft:barrel[facing=up]", "minecraft:fire"), Verdict::Restore);
    }
    #[test]
    fn spawners_vaults_and_signs_are_never_replaced_or_recreated_blank() {
        assert_eq!(judge("minecraft:spawner", "minecraft:spawner"), Verdict::Same);
        assert_eq!(judge("minecraft:spawner", "minecraft:air"), Verdict::Data);
        assert_eq!(judge("minecraft:vault[facing=north,ominous=false,vault_state=inactive]", "minecraft:vault[facing=north,ominous=false,vault_state=active]"), Verdict::Same);
        assert_eq!(judge("minecraft:vault[facing=north]", "minecraft:stone"), Verdict::Data);
        assert_eq!(judge("minecraft:oak_wall_sign[facing=north]", "minecraft:air"), Verdict::Data);
        assert_eq!(judge("minecraft:white_banner[rotation=3]", "minecraft:air"), Verdict::Data);
        assert_eq!(judge("minecraft:player_head[rotation=3]", "minecraft:air"), Verdict::Data);
    }
    #[test]
    fn unknown_cells_are_never_judged() {
        assert_eq!(judge("", "minecraft:tnt"), Verdict::Same);
    }
    #[test]
    fn supported_blocks_go_back_last() {
        for s in ["minecraft:torch", "minecraft:wall_torch[facing=east]", "minecraft:glass_pane[north=true]", "minecraft:oak_door[half=lower]", "minecraft:lantern[hanging=true]", "minecraft:white_carpet", "minecraft:iron_bars"] {
            assert!(dependent(s), "{s}");
        }
        for s in ["minecraft:stone_bricks", "minecraft:oak_stairs[facing=north]", "minecraft:air", "minecraft:glass", "minecraft:oak_planks"] {
            assert!(!dependent(s), "{s}");
        }
    }
    #[test]
    fn the_scan_walks_x_then_z_then_y() {
        let (min, max) = ([0, 0, 0], [1, 1, 1]);
        let mut at = min;
        let mut seen = vec![at];
        for _ in 0..7 {
            step(&mut at, min, max);
            seen.push(at);
        }
        assert_eq!(seen[1], [1, 0, 0]);
        assert_eq!(seen[2], [0, 0, 1]);
        assert_eq!(seen[4], [0, 1, 0]);
        assert_eq!(seen[7], [1, 1, 1]);
    }
}
