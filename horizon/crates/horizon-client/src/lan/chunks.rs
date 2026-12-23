//! Encoding resident chunks for the wire: ClientboundLevelChunkWithLightPacket
//! (sections with their paletted containers, block entities and the sky and
//! block DataLayers) and the section block-change batches.
use super::xray::{self, Faces, Tables};
use crate::{
    chunk::{Chunk, ColumnLayout, LevelShape, Light, MIN_Y, SECTIONS, Section},
    containers::{BlockEntity, ModBlockEntity},
    fast_hash::FxHashMap,
    mobs::spawner::{SpawnDataExt, SpawnerExt},
    section_mask::SectionMask,
    world::World,
};
use horizon_protocol::{
    buf::{BitSet, Codec, List, Writer, set_bit},
    chunk::{
        BIOMES, BLOCKS, BlockEntityInfo, ChunkData, Heightmaps, LightData, Paletted, Strategy,
    },
    packets::play::{ChunkBiomeData, LevelChunkWithLight},
    registry::{Builtin, ceil_log2},
};
use horizon_world::nbt::{Compound, Tag};
use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

const NON_AIR: u8 = 1;
const FLUID: u8 = 2;
const ENTITY: u8 = 4;

/// A mod block entity's update tag (`BlockEntity.getUpdateTag`), what
/// clients get of it; none sends no tag.
pub type ModUpdateTag = fn([i32; 3], &ModBlockEntity) -> Option<Compound>;

/// The vanilla block entity type of a block (BlockEntityType.validBlocks).
pub fn block_entity_type(name: &str) -> Option<&'static str> {
    let n = name.strip_prefix("minecraft:")?;
    Some(match n {
        "chest" => "minecraft:chest",
        "trapped_chest" => "minecraft:trapped_chest",
        "ender_chest" => "minecraft:ender_chest",
        "barrel" => "minecraft:barrel",
        "furnace" => "minecraft:furnace",
        "blast_furnace" => "minecraft:blast_furnace",
        "smoker" => "minecraft:smoker",
        "hopper" => "minecraft:hopper",
        "dispenser" => "minecraft:dispenser",
        "dropper" => "minecraft:dropper",
        "brewing_stand" => "minecraft:brewing_stand",
        "beacon" => "minecraft:beacon",
        "bell" => "minecraft:bell",
        "campfire" | "soul_campfire" => "minecraft:campfire",
        "enchanting_table" => "minecraft:enchanting_table",
        "jukebox" => "minecraft:jukebox",
        "lectern" => "minecraft:lectern",
        "spawner" => "minecraft:mob_spawner",
        "comparator" => "minecraft:comparator",
        "daylight_detector" => "minecraft:daylight_detector",
        "conduit" => "minecraft:conduit",
        "decorated_pot" => "minecraft:decorated_pot",
        "moving_piston" => "minecraft:piston",
        "structure_block" => "minecraft:structure_block",
        "jigsaw" => "minecraft:jigsaw",
        "command_block" | "chain_command_block" | "repeating_command_block" => {
            "minecraft:command_block"
        }
        "end_portal" => "minecraft:end_portal",
        "end_gateway" => "minecraft:end_gateway",
        "sculk_sensor" => "minecraft:sculk_sensor",
        "calibrated_sculk_sensor" => "minecraft:calibrated_sculk_sensor",
        "sculk_catalyst" => "minecraft:sculk_catalyst",
        "sculk_shrieker" => "minecraft:sculk_shrieker",
        "crafter" => "minecraft:crafter",
        "potent_sulfur" => "minecraft:potent_sulfur",
        "chiseled_bookshelf" => "minecraft:chiseled_bookshelf",
        "trial_spawner" => "minecraft:trial_spawner",
        "vault" => "minecraft:vault",
        "beehive" | "bee_nest" => "minecraft:beehive",
        "suspicious_sand" | "suspicious_gravel" => "minecraft:brushable_block",
        "creaking_heart" => "minecraft:creaking_heart",
        "test_block" => "minecraft:test_block",
        "test_instance_block" => "minecraft:test_instance_block",
        n if n.ends_with("shulker_box") => "minecraft:shulker_box",
        n if n.ends_with("_wall_hanging_sign") || n.ends_with("_hanging_sign") => {
            "minecraft:hanging_sign"
        }
        n if n.ends_with("_sign") => "minecraft:sign",
        n if n.ends_with("_banner") => "minecraft:banner",
        n if n.ends_with("_head") || n.ends_with("_skull") => "minecraft:skull",
        n if n.ends_with("_shelf") => "minecraft:shelf",
        n if n.ends_with("copper_golem_statue") => "minecraft:copper_golem_statue",
        _ => return None,
    })
}

/// Per-state facts and registry ids for encoding chunks.
pub struct ChunkEncoder {
    /// What encoding a section needs, shared with the warm-up threads.
    coder: Arc<SectionCoder>,
    /// Block entity type id per state (-1 for none).
    entity_types: Vec<i32>,
    /// Whether the state is a mod block's: its type is the block's own, and
    /// it has a block entity only when the mod made one.
    mod_entities: Vec<bool>,
    /// The mods' update tags (`native_block_entity_update_tag`).
    pub mod_update_tag: Option<ModUpdateTag>,
    /// The block registry id of each state's block, for BlockEvent.
    pub block_ids: Vec<i32>,
    /// The save's tables, for the heightmaps.
    pub tables: Option<Arc<crate::save::SaveTables>>,
    /// Sections already looked at, by address (see `Encoded`).
    cache: std::sync::Mutex<FxHashMap<usize, Encoded>>,
    /// Each column's heightmaps, with the sections they were made from.
    heights: std::sync::Mutex<HashMap<(i32, i32), Heights>>,
    /// The level's sections among a column's: all of them in the Overworld,
    /// y 0 to 255 in the Nether and the End (`DimensionType` min_y and height).
    sections: std::ops::Range<usize>,
    /// The column of the level's chunks, which `sections` counts in.
    column: ColumnLayout,
    /// Whether the level has sky light (`DimensionType.hasSkyLight`).
    sky: bool,
    /// Opacity and the ores hidden by anti-xray, per state (`xray`).
    pub xray_tables: Tables,
    /// Whether unexposed ores are sent as their hosts (`anti-xray`).
    pub anti_xray: bool,
    pub anti_xray_block_entities: bool,
    /// Cave hiding (`anti_xray_caves`): the rock hidden sections are sent as,
    /// per level (`None`: off, or a level it does not apply to).
    cave: Option<CaveRock>,
    /// Y-mask: sections whose top is at or below this y are hidden (and
    /// deepslate) in the Overworld.
    mask_y: Option<i32>,
    /// Depth masking (`obscure`): blocks more than this many under a column's top
    /// opaque block are rock in a far column, with the level's rock.
    depth: Option<(i32, CaveRock)>,
    /// Each column's rock limits (`depth_limits`), with the sections they were made from.
    depth_limits: std::sync::Mutex<HashMap<(i32, i32), (Vec<std::sync::Weak<Section>>, Arc<[i32; 256]>)>>,
}

/// Bit 31 of a `hidden` mask: the column is sent far (depth masked).
pub const FAR: u32 = 1 << 31;

/// The rock that hidden sections are sent as in one level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaveRock {
    /// Stone from y 0, deepslate below.
    Overworld,
    Nether,
}

/// Per-state flags and biome ids: all a section's encoding reads.
struct SectionCoder {
    flags: Vec<u8>,
    /// Network biome id per internal biome index.
    biome_ids: Vec<i32>,
    biome_bits: u8,
}

/// A column's client heightmaps, valid while it holds the same sections.
struct Heights {
    sections: Vec<std::sync::Weak<Section>>,
    maps: ColumnHeightmaps,
}

/// Heightmap type ids with their packed long arrays.
type ColumnHeightmaps = Arc<Vec<(i32, Vec<i64>)>>;

/// A column's cached heightmaps, while it holds the sections they were made
/// from.
fn cached_heights(
    heights: &HashMap<(i32, i32), Heights>,
    chunk: &Chunk,
) -> Option<ColumnHeightmaps> {
    let h = heights.get(&(chunk.x, chunk.z))?;
    let same = h.sections.len() == chunk.sections.len()
        && h.sections
            .iter()
            .zip(&chunk.sections)
            .all(|(w, s)| std::ptr::eq(w.as_ptr(), Arc::as_ptr(s)));
    same.then(|| h.maps.clone())
}

/// Cache a column's heightmaps with the sections they were made from,
/// dropping the columns whose sections are gone once there are many.
fn keep_heights(
    heights: &mut HashMap<(i32, i32), Heights>,
    key: (i32, i32),
    sections: &[Arc<Section>],
    maps: &ColumnHeightmaps,
) {
    if heights.len() >= CACHE_SWEEP / 4 {
        heights.retain(|_, h| h.sections.iter().all(|w| w.strong_count() > 0));
        if heights.len() >= CACHE_SWEEP / 8 {
            heights.clear();
        }
    }
    heights.insert(
        key,
        Heights {
            sections: sections.iter().map(Arc::downgrade).collect(),
            maps: maps.clone(),
        },
    );
}

/// What a resident section gives the wire, kept while the section is
/// unchanged. Resident sections are immutable behind `Arc` (edits go through
/// `Arc::make_mut`, which moves an edited section to a new address while a
/// `Weak` points at the old one), and the `Weak` keeps the old address from
/// being reused: the same address is the same, unchanged section.
struct Encoded {
    section: std::sync::Weak<Section>,
    non_air: bool,
    /// LevelChunkSection.write, and its block entity blocks.
    wire: Option<(Arc<[u8]>, Entities)>,
    /// A section with hidden ores: its wire as masked by anti-xray, kept
    /// while the sections around it are the same.
    masked: Option<Masked>,
    /// The section as solid rock (cave hiding), for a section that is hidden.
    cave: Option<(u32, Arc<[u8]>)>,
    entity_exposure: Option<EntityExposure>,
}

struct EntityExposure {
    faces: [Option<std::sync::Weak<Section>>; 6],
    enclosed: Arc<crate::fast_hash::FxHashSet<u16>>,
}

fn same_faces(saved: &[Option<std::sync::Weak<Section>>; 6], faces: &Faces) -> bool {
    saved.iter().zip(faces).all(|(w, a)| match (w, a) {
        (Some(w), Some(a)) => std::ptr::eq(w.as_ptr(), Arc::as_ptr(a)),
        (None, None) => true,
        _ => false,
    })
}

/// A masked section's wire, and the sections around it it was made from.
struct Masked {
    faces: [Option<std::sync::Weak<Section>>; 6],
    wire: (Arc<[u8]>, Entities),
}
impl Masked {
    fn made_from(&self, faces: &Faces) -> bool {
        same_faces(&self.faces, faces)
    }
}

/// A section's blocks that have a block entity type, as (index, state) in
/// index order (y, then z, then x).
type Entities = Arc<[(u16, u32)]>;

/// `Paletted::from_values`' palette (distinct values in first-seen order)
/// and each entry's index in it, from a list palette's stored ids (`raw`
/// indexes `list`), with how many entries use each stored id. A value the
/// stored palette holds twice still gets one network index.
fn network_palette(list: &[u32], raw: &[u16]) -> (Vec<i32>, Vec<u32>, Vec<i16>) {
    let mut map = vec![u32::MAX; list.len()];
    let mut uses = vec![0i16; list.len()];
    let mut palette: Vec<i32> = Vec::with_capacity(list.len());
    let mut ids = Vec::with_capacity(raw.len());
    for &r in raw {
        let r = usize::from(r);
        uses[r] += 1;
        if map[r] == u32::MAX {
            let v = list[r] as i32;
            map[r] = match palette.iter().position(|&p| p == v) {
                Some(i) => i as u32,
                None => {
                    palette.push(v);
                    palette.len() as u32 - 1
                }
            };
        }
        ids.push(map[r]);
    }
    (palette, ids, uses)
}

impl SectionCoder {
    /// LevelChunkSection.write, and its block entity blocks. `replaced`: the
    /// states that differ from the section's own, by index (anti-xray).
    fn wire(&self, section: &Section, replaced: &[(usize, u32)]) -> (Arc<[u8]>, Entities) {
        let (encoded, entities) = self.section(section, replaced);
        let mut w = horizon_protocol::buf::Writer::new();
        encoded.write(&mut w);
        (w.data.into(), entities.into())
    }

    fn section(
        &self,
        section: &Section,
        replaced: &[(usize, u32)],
    ) -> (horizon_protocol::chunk::Section, Vec<(u16, u32)>) {
        let (mut non_empty, mut fluids, mut entities) = (0i16, 0i16, Vec::new());
        let mut count = |state: u32, n: i16| {
            let f = self.flags.get(state as usize).copied().unwrap_or(0);
            if f & NON_AIR != 0 {
                non_empty += n;
                if f & FLUID != 0 {
                    fluids += n;
                }
            }
            f & ENTITY != 0
        };
        let global_bits = crate::chunk::block_strategy().global_bits;
        // One block everywhere (all air, mostly): what from_values would give.
        // (Leaf: anti-xray's `replaced` states need the values, so neither shortcut applies.)
        let uniform = if replaced.is_empty() {
            section.blocks.uniform()
        } else {
            None
        };
        let mut raw = [0u16; BLOCKS];
        let states = if let Some(v) = uniform {
            if count(v, BLOCKS as i16) {
                entities = (0..BLOCKS as u16).map(|i| (i, v)).collect();
            }
            Paletted {
                bits: 0,
                palette: vec![v as i32],
                data: Vec::new(),
            }
        } else if let Some(list) = replaced
            .is_empty()
            .then(|| section.blocks.unpack_ids(&mut raw))
            .flatten()
        {
            // The stored palette's ids, renumbered in first-seen order: the
            // palette from_values would find in the values, without them.
            let (palette, ids, uses) = network_palette(list, &raw);
            let mut any_entity = false;
            for (&v, &n) in list.iter().zip(&uses) {
                if n > 0 {
                    any_entity |= count(v, n);
                }
            }
            if any_entity {
                for (i, &r) in raw.iter().enumerate() {
                    let v = list[usize::from(r)];
                    if self.flags.get(v as usize).copied().unwrap_or(0) & ENTITY != 0 {
                        entities.push((i as u16, v));
                    }
                }
            }
            Paletted::from_palette(palette, &ids, Strategy::Blocks, global_bits)
        } else {
            let mut unpacked = [0u32; BLOCKS];
            section.unpack(&mut unpacked);
            for &(i, v) in replaced {
                unpacked[i] = v;
            }
            let mut values = Vec::with_capacity(BLOCKS);
            for (i, &v) in unpacked.iter().enumerate() {
                if count(v, 1) {
                    entities.push((i as u16, v));
                }
                values.push(v as i32);
            }
            Paletted::from_values(&values, Strategy::Blocks, global_bits)
        };
        (
            horizon_protocol::chunk::Section {
                non_empty,
                fluids,
                states,
                biomes: self.biomes(section),
            },
            entities,
        )
    }

    /// The section's biome container (`PalettedContainerRO.write`'s), in
    /// network biome ids.
    fn biomes(&self, section: &Section) -> Paletted {
        let net = |v: u32| {
            self.biome_ids
                .get(usize::from(v as u16))
                .copied()
                .unwrap_or(0)
        };
        if let Some(v) = section.biomes.uniform() {
            return Paletted {
                bits: 0,
                palette: vec![net(v)],
                data: Vec::new(),
            };
        }
        let values: Vec<i32> = (0..BIOMES).map(|j| net(section.biomes.get(j))).collect();
        Paletted::from_values(&values, Strategy::Biomes, self.biome_bits)
    }
}

/// Sections kept before the ones no longer resident are dropped.
const CACHE_SWEEP: usize = 1 << 15;

/// Listed uncached section occurrences below which a batch is encoded on the tick's thread
/// alone: waking the warm-up threads costs more than a few sections.
const WARM_MIN: usize = 16;

/// The work a batch needs, each piece taken by whichever thread is free
/// first: the heightmaps of its columns not cached yet, then its sections
/// not cached yet, and what each gave (a section: its wire bytes and, with
/// varying light, its layers).
struct Warm {
    coder: Arc<SectionCoder>,
    /// The heightmaps' tables, the column's min_y and the level's (min_y,
    /// height).
    heightmaps: Option<(Arc<crate::save::SaveTables>, i32, i32, i32)>,
    columns: Vec<((i32, i32), Vec<Arc<Section>>)>,
    heights: Vec<OnceLock<ColumnHeightmaps>>,
    sections: Vec<Arc<Section>>,
    next: AtomicUsize,
    done: Vec<OnceLock<Warmed>>,
}
type Warmed = (Arc<[u8]>, Entities);
impl Warm {
    /// Take work until none is left.
    fn run(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if let Some((_, sections)) = self.columns.get(i) {
                if let Some((tables, column_min_y, min_y, height)) = &self.heightmaps {
                    let maps = crate::save::client_heightmaps_in(
                        sections,
                        *column_min_y,
                        tables,
                        *min_y,
                        *height,
                    );
                    let _ = self.heights[i].set(Arc::new(maps));
                }
                continue;
            }
            let i = i - self.columns.len();
            let Some(s) = self.sections.get(i) else {
                return;
            };
            let _ = self.done[i].set(self.coder.wire(s, &[]));
        }
    }
}

/// Columns below which their bodies are written on the tick's thread alone.
const BODIES_MIN: usize = 4;

/// A column's body with what reads the level done: its sections' bytes, its
/// heightmaps and its block entities. What is left, the light layers and the
/// writing, reads only its own sections, so any thread can finish it.
struct Prepared {
    x: i32,
    z: i32,
    heightmaps: ColumnHeightmaps,
    wires: Vec<Arc<[u8]>>,
    /// The block entities as `List<BlockEntityInfo>` writes them.
    tags: Vec<u8>,
    /// The level's sections of the column.
    sections: Vec<Arc<Section>>,
    around: SectionMask,
    sky: bool,
    /// Leaf: the light with the hidden sections dark (cave hiding), when any are.
    dark: Option<Vec<(usize, SectionLight)>>,
}
impl Prepared {
    /// The body as `Clientbound::encode` gives it for LevelChunkWithLight,
    /// written once into a buffer of its final size.
    fn write(&self) -> Vec<u8> {
        let lights = match &self.dark {
            Some(dark) => dark.clone(),
            None => light_sections(&self.sections, self.around, SectionLight::of),
        };
        let buffer: usize = self.wires.iter().map(|w| w.len()).sum();
        // The masks, counts and lengths fit the 64 bytes.
        let size = 64
            + self
                .heightmaps
                .iter()
                .map(|(_, h)| 10 + 8 * h.len())
                .sum::<usize>()
            + buffer
            + self.tags.len()
            + lights.len() * 2 * (2048 + 3);
        let mut w = Writer {
            data: Vec::with_capacity(size),
        };
        w.varint(horizon_protocol::ids::play::clientbound::LEVEL_CHUNK_WITH_LIGHT);
        w.i32(self.x);
        w.i32(self.z);
        Heightmaps::write(&*self.heightmaps, &mut w);
        w.varint(buffer as i32);
        for wire in &self.wires {
            w.bytes(wire);
        }
        w.bytes(&self.tags);
        write_light(&lights, self.sky, &mut w);
        w.data
    }
}

/// Bodies to finish, each taken by whichever thread is free first. A body
/// another thread is still writing is waited for (`OnceLock::get_or_init`).
struct Bodies {
    columns: Vec<Prepared>,
    next: AtomicUsize,
    done: Vec<OnceLock<std::sync::Mutex<Vec<u8>>>>,
}
impl Bodies {
    /// Take work until none is left.
    fn run(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(column) = self.columns.get(i) else {
                return;
            };
            self.done[i].get_or_init(|| std::sync::Mutex::new(column.write()));
        }
    }
}

/// What the warm-up threads take.
#[derive(Clone)]
enum Job {
    Warm(Arc<Warm>),
    Bodies(Arc<Bodies>),
}
impl Job {
    fn run(&self) {
        match self {
            Self::Warm(job) => job.run(),
            Self::Bodies(job) => job.run(),
        }
    }
    /// Whether this is the job behind `ptr`.
    fn is(&self, ptr: *const ()) -> bool {
        match self {
            Self::Warm(job) => Arc::as_ptr(job).cast::<()>() == ptr,
            Self::Bodies(job) => Arc::as_ptr(job).cast::<()>() == ptr,
        }
    }
}

/// The warm-up threads (one per core besides the tick's) and the job they
/// take: its number, and the job while it has work left to take.
struct WarmPool {
    job: std::sync::Mutex<(u64, Option<Job>)>,
    ready: std::sync::Condvar,
}
impl WarmPool {
    /// Hand `job` to the threads.
    fn post(&self, job: Job) {
        {
            let mut slot = self.job.lock().unwrap();
            slot.0 += 1;
            slot.1 = Some(job);
        }
        self.ready.notify_all();
    }
    /// Everything of the job behind `ptr` is claimed: it leaves the slot.
    fn clear(&self, ptr: *const ()) {
        let mut slot = self.job.lock().unwrap();
        if slot.1.as_ref().is_some_and(|j| j.is(ptr)) {
            slot.1 = None;
        }
    }
}

/// The warm-up threads, started the first time; none on a single core or
/// when no thread could start.
fn warm_pool() -> Option<&'static WarmPool> {
    static POOL: OnceLock<Option<Arc<WarmPool>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = horizon_threads::worker_count() - 1;
        let pool = Arc::new(WarmPool {
            job: Default::default(),
            ready: Default::default(),
        });
        let started = (0..threads)
            .filter(|i| {
                let pool = pool.clone();
                std::thread::Builder::new()
                    .name(format!("horizon-chunk-encode-{i}"))
                    .spawn(move || {
                        let mut done = 0;
                        loop {
                            let job = {
                                let mut slot = pool.job.lock().unwrap();
                                while slot.0 == done {
                                    slot = pool.ready.wait(slot).unwrap();
                                }
                                done = slot.0;
                                slot.1.clone()
                            };
                            if let Some(job) = job {
                                job.run();
                            }
                        }
                    })
                    .is_ok()
            })
            .count();
        (started > 0).then_some(pool)
    })
    .as_deref()
}
impl ChunkEncoder {
    /// `biome_names`: the internal biome list in order; `biome_registry`:
    /// the synchronized biome entries in network order.
    /// `states`: each state's block name, whether it has a fluid and whether
    /// it is fully opaque (`solid_render`), by state id.
    pub fn new(
        states: impl IntoIterator<Item = (Arc<str>, bool, bool)>,
        builtin: &Builtin,
        biome_names: &[String],
        biome_registry: &[String],
    ) -> Self {
        Self::with_signs(
            states
                .into_iter()
                .map(|(name, fluid, opaque)| (name, fluid, None, opaque)),
            builtin,
            biome_names,
            biome_registry,
        )
    }

    /// The encoder with each state's sign form from its template's class: mod
    /// signs reuse vanilla's sign block entity types.
    pub fn with_signs(
        states: impl IntoIterator<
            Item = (Arc<str>, bool, Option<crate::blocks::SignForm>, bool),
        >,
        builtin: &Builtin,
        biome_names: &[String],
        biome_registry: &[String],
    ) -> Self {
        let types = builtin.get("minecraft:block_entity_type");
        let blocks = builtin.get("minecraft:block");
        let mut flags = Vec::new();
        let mut entity_types = Vec::new();
        let mut mod_entities = Vec::new();
        let mut block_ids = Vec::new();
        let mut opacity = Vec::new();
        for (name, has_fluid, sign, opaque) in states {
            opacity.push((name.clone(), opaque));
            let air = matches!(
                &*name,
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            );
            let mut f = 0u8;
            if !air {
                f |= NON_AIR;
                if has_fluid {
                    f |= FLUID;
                }
            }
            // A mod block's block entity type is named after the block
            // (`mod_content`: registries.json), unless it is one of vanilla's.
            let vanilla = sign.map(crate::blocks::SignForm::block_entity_type);
            let modded = !name.starts_with("minecraft:") && vanilla.is_none();
            let t = if modded {
                Some(&*name)
            } else {
                vanilla.or_else(|| block_entity_type(&name))
            }
            .and_then(|t| types.and_then(|ids| ids.id(t)))
            .unwrap_or(-1);
            if t >= 0 {
                f |= ENTITY;
            }
            flags.push(f);
            entity_types.push(t);
            mod_entities.push(modded && t >= 0);
            block_ids.push(blocks.and_then(|b| b.id(&name)).unwrap_or(0));
        }
        let biome_ids = biome_names
            .iter()
            .map(|n| {
                biome_registry
                    .iter()
                    .position(|b| b == n)
                    .map_or(0, |i| i as i32)
            })
            .collect();
        Self {
            coder: Arc::new(SectionCoder {
                flags,
                biome_ids,
                biome_bits: ceil_log2(biome_registry.len()),
            }),
            entity_types,
            mod_entities,
            mod_update_tag: None,
            block_ids,
            tables: None,
            cache: Default::default(),
            heights: Default::default(),
            sections: 0..ColumnLayout::VANILLA.sections(),
            column: ColumnLayout::VANILLA,
            sky: true,
            xray_tables: Tables::new(opacity.iter().map(|(n, o)| (&**n, *o)), &[]),
            anti_xray: true,
            anti_xray_block_entities: true,
            cave: None,
            mask_y: None,
            depth: None,
            depth_limits: Default::default(),
        }
    }

    /// Depth masking on or off for the level `dimension` (Overworld and Nether only).
    pub fn set_depth(&mut self, on: bool, keep: i32, dimension: &str) {
        self.depth = match (on, dimension) {
            (true, "minecraft:overworld") => Some((keep.max(0), CaveRock::Overworld)),
            (true, "minecraft:the_nether") => Some((keep.max(0), CaveRock::Nether)),
            _ => None,
        };
    }
    pub fn depth_on(&self) -> bool {
        self.depth.is_some()
    }

    /// For each (x, z) of a column (`x + z * 16`), the y below which a far
    /// viewer is sent rock: `keep` under the top opaque block. Cached while the
    /// column's sections are the same.
    pub fn depth_limits(&self, chunk: &Chunk) -> Arc<[i32; 256]> {
        let keep = self.depth.map_or(0, |d| d.0);
        {
            let cache = self.depth_limits.lock().unwrap();
            if let Some((weak, limits)) = cache.get(&(chunk.x, chunk.z))
                && weak.len() == chunk.sections.len()
                && weak.iter().zip(&chunk.sections).all(|(w, s)| w.as_ptr() == Arc::as_ptr(s))
            {
                return limits.clone();
            }
        }
        let mut tops = [MIN_Y - 1; 256];
        let mut left = 256;
        let mut values = [0u32; BLOCKS];
        for (k, section) in chunk.sections.iter().enumerate().rev() {
            if left == 0 {
                break;
            }
            if section.blocks.uniform().is_some_and(|v| !self.is_opaque(v)) {
                continue;
            }
            section.unpack(&mut values);
            for col in 0..256usize {
                if tops[col] >= MIN_Y {
                    continue;
                }
                let (x, z) = (col & 15, col >> 4);
                for y in (0..16usize).rev() {
                    if self.is_opaque(values[y << 8 | z << 4 | x]) {
                        tops[col] = MIN_Y + 16 * k as i32 + y as i32;
                        left -= 1;
                        break;
                    }
                }
            }
        }
        // A column with nothing opaque in it (void) has no rock.
        let limits: Arc<[i32; 256]> = Arc::new(tops.map(|t| if t < MIN_Y { MIN_Y } else { t - keep }));
        let weak = chunk.sections.iter().map(Arc::downgrade).collect();
        let mut cache = self.depth_limits.lock().unwrap();
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert((chunk.x, chunk.z), (weak, limits.clone()));
        limits
    }

    /// The `hidden` mask of a far column: [`FAR`] and the sections that are all rock
    /// (their light goes dark with them).
    pub fn far_hidden(&self, chunk: &Chunk) -> u32 {
        if self.depth.is_none() {
            return 0;
        }
        let limits = self.depth_limits(chunk);
        let mut bits = FAR;
        for i in self.sections.clone() {
            let lo = MIN_Y + 16 * i as i32;
            if super::obscure::classify(&limits, lo, lo + 15) == super::obscure::Slab::Rock {
                bits |= 1 << i;
            }
        }
        bits
    }

    /// The lowest rock limit of a column: blocks of a far viewer below it are rock.
    pub fn rock_below(&self, chunk: &Chunk) -> i32 {
        self.depth_limits(chunk).iter().copied().min().unwrap_or(MIN_Y)
    }

    /// A section of a far column holding some rock: blocks below their column's
    /// limit are rock, the rest is sent as to a near viewer (ores masked).
    fn depth_partial_wire(&self, chunk: &Chunk, i: usize, limits: &[i32; 256], world: Option<&World>) -> (Arc<[u8]>, Entities) {
        let Some((_, kind)) = self.depth else {
            return self.section_wire(&chunk.sections[i]);
        };
        let section = &chunk.sections[i];
        let faces = faces_of(chunk, i, world);
        let mut values = [0u32; BLOCKS];
        section.unpack(&mut values);
        let base = MIN_Y + 16 * i as i32;
        let mut replaced: Vec<(usize, u32)> = Vec::new();
        let mut rocked = [false; BLOCKS];
        for idx in 0..BLOCKS {
            let (x, y, z) = (idx & 15, idx >> 8, idx >> 4 & 15);
            if base + (y as i32) < limits[x + z * 16] {
                rocked[idx] = true;
                let rock = self.cave_rock(kind, base + y as i32);
                if values[idx] != rock {
                    replaced.push((idx, rock));
                }
            }
        }
        if self.masks(section) {
            replaced.extend(self.replacements(section, &faces).into_iter().filter(|&(idx, _)| !rocked[idx]));
        }
        self.coder.wire(section, &replaced)
    }

    /// Anti-xray on or off, and the ores it hides (empty: the default list).
    pub fn set_anti_xray(&mut self, on: bool, ores: &[String]) {
        self.anti_xray = on;
        self.xray_tables.set_ores(ores);
    }

    /// Chunk-data ESP: send fixed axes and canonical ages and levels.
    pub fn set_canonical_states(&mut self, on: bool) {
        self.xray_tables.set_canonical(on);
    }

    /// Cave hiding on or off for the level `dimension` (it applies to the
    /// Overworld and the Nether; the End is mostly open, so it is a no-op).
    pub fn set_caves(&mut self, on: bool, dimension: &str) {
        self.cave = match (on, dimension) {
            (true, "minecraft:overworld") => Some(CaveRock::Overworld),
            (true, "minecraft:the_nether") => Some(CaveRock::Nether),
            _ => None,
        };
    }

    /// The Y-mask: sections whose top is at or below `y` are always hidden
    /// from a viewer far from them (Overworld only; `None` is off).
    pub fn set_mask_y(&mut self, y: Option<i32>) {
        self.mask_y = y;
    }

    /// The sections (bits of the section index) the Y-mask hides: those of
    /// the Overworld wholly at or below the mask's y.
    pub fn mask_sections(&self) -> u32 {
        let (Some(y), Some(CaveRock::Overworld)) = (self.mask_y, self.cave) else {
            return 0;
        };
        self.sections
            .clone()
            .filter(|&i| MIN_Y + 16 * i as i32 + 15 <= y)
            .fold(0, |m, i| m | 1 << i)
    }

    /// The rock the Y-mask sends section `k` as.
    pub fn mask_rock(&self, k: usize) -> u32 {
        self.cave_rock(self.cave.unwrap_or(CaveRock::Overworld), MIN_Y + 16 * k as i32)
    }

    /// Dark light for section `k`, for a client sent it as rock again.
    pub fn dark_light_update(&self, chunk: &Chunk, k: usize) -> Vec<u8> {
        let b = k + 1 - self.sections.start;
        let lights: Vec<(usize, SectionLight)> = self
            .hidden_light(
                self.light_sections(chunk, SectionMask::ALL)
                    .into_iter()
                    .filter(|&(i, _)| i == b)
                    .collect(),
                1 << k,
            );
        horizon_protocol::packets::play::Clientbound::LightUpdate(
            horizon_protocol::packets::play::LightUpdate {
                x: chunk.x,
                z: chunk.z,
                light: light_data_of(&lights, self.sky),
            },
        )
        .encode()
    }

    pub fn caves_on(&self) -> bool {
        self.cave.is_some()
    }

    /// The level's sections among a column's.
    pub fn level_sections(&self) -> std::ops::Range<usize> {
        self.sections.clone()
    }

    pub fn has_sky(&self) -> bool {
        self.sky
    }

    /// The rock a hidden section is sent as at world height `y`.
    fn cave_rock(&self, rock: CaveRock, y: i32) -> u32 {
        match rock {
            CaveRock::Overworld if y < 0 => self.xray_tables.hosts[1],
            // The Y-mask's sections are all deepslate.
            CaveRock::Overworld if self.mask_y.is_some_and(|m| y + 15 <= m) => {
                self.xray_tables.hosts[1]
            }
            CaveRock::Overworld => self.xray_tables.hosts[0],
            CaveRock::Nether => self.xray_tables.hosts[2],
        }
    }

    /// Section `i` of a column as solid rock, for a section hidden from the
    /// viewer: every block, whatever it is (air, fluids, ores, structure
    /// blocks, block entities), is the rock of its layer, so the wire says
    /// nothing about what the section holds. Cached while the section is the
    /// same.
    fn cave_wire(&self, section: &Arc<Section>, i: usize) -> (Arc<[u8]>, Entities) {
        let Some(rock) = self.cave else {
            return self.section_wire(section);
        };
        self.rock_wire(section, i, rock)
    }

    /// Section `i` as solid rock of `rock`'s layer.
    fn rock_wire(&self, section: &Arc<Section>, i: usize, rock: CaveRock) -> (Arc<[u8]>, Entities) {
        let to = self.cave_rock(rock, MIN_Y + 16 * i as i32);
        if let Some(wire) = self.cached(section, |e| {
            e.cave.as_ref().filter(|c| c.0 == to).map(|c| c.1.clone())
        }) {
            return (wire, Entities::from([]));
        }
        let mut flat = Section::clone(section);
        flat.blocks = horizon_core::paletted::PalettedContainer::new(flat.blocks.strategy(), to);
        let (wire, _) = self.coder.wire(&flat, &[]);
        self.cached(section, |e| e.cave = Some((to, wire.clone())));
        (wire, Entities::from([]))
    }

    /// The blocks of section `i` that differ from the rock a hidden section
    /// is sent as, with the state a viewer who sees the section is sent
    /// (ore masking included), as (index, state). That is what a viewer
    /// holding the section as rock is sent when it is revealed; the rock is
    /// the same whatever the section held, so blocks that changed while it
    /// was hidden need no other bookkeeping.
    pub fn reveal_diff(&self, chunk: &Chunk, i: usize, world: &World) -> Vec<(usize, u32)> {
        let Some(rock) = self.cave else {
            return Vec::new();
        };
        let to = self.cave_rock(rock, MIN_Y + 16 * i as i32);
        let section = &chunk.sections[i];
        let mut target = [0u32; BLOCKS];
        section.unpack(&mut target);
        if self.masks(section) {
            let faces = faces_of(chunk, i, Some(world));
            for (j, state) in self.replacements(section, &faces) {
                target[j] = state;
            }
        }
        target
            .into_iter()
            .enumerate()
            .filter(|&(_, state)| state != to)
            .collect()
    }

    /// The block entity blocks of a section, as (index, state).
    pub fn section_entities(&self, section: &Arc<Section>) -> Entities {
        self.section_wire(section).1
    }

    /// True if a block entity has a non-opaque loaded neighbour.
    pub fn block_entity_exposed(&self, world: &World, at: [i32; 3]) -> bool {
        xray::FACES.iter().any(|f| {
            let p = [at[0] + f[0], at[1] + f[1], at[2] + f[2]];
            world.chunks.contains_key(&(p[0] >> 4, p[2] >> 4))
                && (MIN_Y..MIN_Y + SECTIONS as i32 * 16).contains(&p[1])
                && !self.is_opaque(world.block(p[0], p[1], p[2]).0)
        })
    }

    /// A block entity's update tag whatever its exposure (ray-trace reveal).
    pub fn real_entity_tag(&self, world: &World, at: [i32; 3]) -> Option<Tag> {
        world
            .block_entities
            .get(&(at[0], at[1], at[2]))
            .and_then(entity_tag)
    }

    pub fn block_entity_tag(&self, world: &World, at: [i32; 3]) -> Option<Tag> {
        if self.anti_xray_block_entities && !self.block_entity_exposed(world, at) {
            return None;
        }
        world
            .block_entities
            .get(&(at[0], at[1], at[2]))
            .and_then(entity_tag)
            .or_else(|| {
                world
                    .chunks
                    .get(&(at[0] >> 4, at[2] >> 4))
                    .and_then(|c| pot_tag(c, (at[0], at[1], at[2])))
            })
    }

    /// The hidden ores a change to `changed` exposes: each ore beside a
    /// changed block that nothing encloses any more. They go out as they are.
    pub fn reveals(&self, world: &World, changed: &[(i32, i32, i32)]) -> Vec<(i32, i32, i32)> {
        if !self.anti_xray {
            return Vec::new();
        }
        let mut revealed = Vec::new();
        for &(x, y, z) in changed {
            for f in xray::FACES {
                let n = [x + f[0], y + f[1], z + f[2]];
                let state = world.block(n[0], n[1], n[2]).0;
                if self.xray_tables.host(state).is_some() && self.sent_block(world, n) == state {
                    revealed.push((n[0], n[1], n[2]));
                }
            }
        }
        revealed
    }

    /// Exposed ores on an already-sent column's face bordering a newly sent column.
    pub fn border_reveals(
        &self,
        world: &World,
        new: (i32, i32),
        old: (i32, i32),
    ) -> Vec<(i32, i32, i32)> {
        if !self.anti_xray || !world.chunks.contains_key(&new) || !world.chunks.contains_key(&old) {
            return Vec::new();
        }
        let (dx, dz) = (new.0 - old.0, new.1 - old.1);
        if dx.abs() + dz.abs() != 1 {
            return Vec::new();
        }
        let mut result = Vec::new();
        for y in MIN_Y..MIN_Y + SECTIONS as i32 * 16 {
            for t in 0..16 {
                let (x, z) = if dx != 0 {
                    (old.0 * 16 + if dx > 0 { 15 } else { 0 }, old.1 * 16 + t)
                } else {
                    (old.0 * 16 + t, old.1 * 16 + if dz > 0 { 15 } else { 0 })
                };
                let state = world.block(x, y, z).0;
                if self.xray_tables.host(state).is_some()
                    && self.sent_block(world, [x, y, z]) == state
                {
                    result.push((x, y, z));
                }
            }
        }
        result
    }

    /// Whether a state is fully opaque (for line of sight, `anti-esp`).
    pub fn is_opaque(&self, state: u32) -> bool {
        self.xray_tables.is_opaque(state)
    }

    /// The state a block is sent as to a joined player: its real state, or
    /// the host of an ore nothing exposes (`xray::Tables::sent`).
    pub fn sent_block(&self, world: &World, at: [i32; 3]) -> u32 {
        let state = world.block(at[0], at[1], at[2]).0;
        if !self.anti_xray {
            return state;
        }
        let canon = self.xray_tables.canon(state);
        if canon != state {
            return canon;
        }
        self.xray_tables.sent(at, state, |p| {
            world
                .chunks
                .get(&(p[0] >> 4, p[2] >> 4))
                .filter(|_| (MIN_Y..MIN_Y + (SECTIONS as i32) * 16).contains(&p[1]))
                .map(|_| world.block(p[0], p[1], p[2]).0)
        })
    }

    /// `ClientboundChunksBiomesPacket.ChunkBiomeData`: the column's biome
    /// containers, one per section of the level (`extractChunkData`).
    pub fn biome_data(&self, chunk: &Chunk) -> ChunkBiomeData {
        let biomes: Vec<Paletted> = chunk.sections[self.sections.clone()]
            .iter()
            .map(|s| self.coder.biomes(s))
            .collect();
        ChunkBiomeData::from_biomes([chunk.x, chunk.z], &biomes)
    }

    /// The client heightmaps (Heightmap.prime over the column), from the
    /// cache while the column's sections are unchanged.
    fn heightmaps(&self, chunk: &Chunk, tables: &crate::save::SaveTables) -> ColumnHeightmaps {
        let mut heights = self.heights.lock().unwrap();
        if let Some(maps) = cached_heights(&heights, chunk) {
            return maps;
        }
        let (min_y, height) = self.level();
        let maps = Arc::new(crate::save::client_heightmaps_in(
            &chunk.sections,
            chunk.min_y(),
            tables,
            min_y,
            height,
        ));
        keep_heights(&mut heights, (chunk.x, chunk.z), &chunk.sections, &maps);
        maps
    }

    /// The level's min_y and height (`DimensionType`), the heightmaps' range.
    fn level(&self) -> (i32, i32) {
        (
            self.column.section_y(self.sections.start),
            16 * self.sections.len() as i32,
        )
    }

    /// The cached entry for a section, made with `non_air` when missing.
    fn cached<T>(&self, section: &Arc<Section>, read: impl FnOnce(&mut Encoded) -> T) -> T {
        read(self.entry(&mut self.cache.lock().unwrap(), section))
    }

    /// A section's entry in the locked cache, made with `non_air` when missing.
    fn entry<'a>(
        &self,
        cache: &'a mut FxHashMap<usize, Encoded>,
        section: &Arc<Section>,
    ) -> &'a mut Encoded {
        if cache.len() >= CACHE_SWEEP {
            cache.retain(|_, e| e.section.strong_count() > 0);
            if cache.len() >= CACHE_SWEEP / 2 {
                cache.clear();
            }
        }
        cache
            .entry(Arc::as_ptr(section) as usize)
            .or_insert_with(|| Encoded {
                section: Arc::downgrade(section),
                non_air: self.non_air(section),
                wire: None,
                masked: None,
                cave: None,
                entity_exposure: None,
            })
    }

    /// LevelChunkSection.hasOnlyAir, negated.
    fn non_air(&self, section: &Section) -> bool {
        let non_air =
            |v: u32| self.coder.flags.get(v as usize).copied().unwrap_or(0) & NON_AIR != 0;
        // The palette first: most sections are all air, or one block.
        if !section.blocks.maybe_has(non_air) {
            false
        } else if let Some(v) = section.blocks.uniform() {
            non_air(v)
        } else {
            // Stops at the first block, usually near the bottom.
            (0..BLOCKS).any(|i| non_air(section.blocks.get(i)))
        }
    }

    /// A section on the wire, from the cache or encoded now.
    fn section_wire(&self, section: &Arc<Section>) -> (Arc<[u8]>, Entities) {
        if let Some(wire) = self.cached(section, |e| e.wire.clone()) {
            return wire;
        }
        let wire = self.coder.wire(section, &[]);
        self.cached(section, |e| e.wire = Some(wire.clone()));
        wire
    }
    /// Encode for a level of `shape`: its chunks hold `shape.column()`, of
    /// which the level's own sections go on the wire.
    pub fn set_dimension(&mut self, shape: LevelShape) {
        let column = shape.column();
        let lo = usize::try_from((shape.min_y - column.min_y()) >> 4).unwrap_or(0);
        let n = usize::try_from(shape.height >> 4).unwrap_or(0);
        self.column = column;
        self.sections = lo.min(column.sections())..(lo + n).min(column.sections());
        self.sky = shape.sky_light;
        // The heightmaps depend on the level's height.
        self.heights.get_mut().unwrap().clear();
    }
    pub fn entity_type(&self, state: u32) -> Option<i32> {
        self.entity_types
            .get(state as usize)
            .filter(|t| **t >= 0)
            .copied()
    }
    /// The update tag of the block entity at `pos` (`getUpdateTag`): a
    /// mod's from its hook, a vanilla one's from [`entity_tag`].
    pub fn update_tag(&self, pos: (i32, i32, i32), entity: &BlockEntity) -> Option<Tag> {
        match entity {
            BlockEntity::Mod(m) => self
                .mod_update_tag
                .and_then(|tag| tag([pos.0, pos.1, pos.2], m))
                .map(Tag::Compound),
            _ => entity_tag(entity),
        }
    }
    /// Whether the state holds a fluid (water, lava, or a waterlogged block).
    pub fn has_fluid(&self, state: u32) -> bool {
        self.coder
            .flags
            .get(state as usize)
            .is_some_and(|f| f & FLUID != 0)
    }
    pub fn is_air(&self, state: u32) -> bool {
        self.coder
            .flags
            .get(state as usize)
            .is_none_or(|f| f & NON_AIR == 0)
    }

    /// The chunk column with its light and block entities.
    /// The non-air sections of a column as bits (LevelChunkSection.hasOnlyAir).
    fn occupied(&self, chunk: &Chunk) -> SectionMask {
        let mut bits = SectionMask::EMPTY;
        // One lock for the column: body_in asks for nine columns' sections.
        let mut cache = self.cache.lock().unwrap();
        for (i, s) in chunk.sections[self.sections.clone()].iter().enumerate() {
            let non_air = if s.blocks.bits() == 0 {
                !self.is_air(s.blocks.get(0))
            } else {
                self.entry(&mut cache, s).non_air
            };
            if non_air {
                bits.insert(i);
            }
        }
        bits
    }

    /// The non-air sections of the column and its neighbours, as bits. A
    /// neighbour still a proto chunk counts too, as vanilla's light storage
    /// counts a neighbour at INITIALIZE_LIGHT (#4294).
    fn around(
        &self,
        chunk: &Chunk,
        world: &crate::world::World,
        protos: &dyn Fn(i32, i32) -> Option<SectionMask>,
    ) -> SectionMask {
        let mut around = SectionMask::EMPTY;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (x, z) = (chunk.x + dx, chunk.z + dz);
                if let Some(c) = world.chunks.get(&(x, z)) {
                    around |= self.occupied(c);
                } else if let Some(sections) = protos(x, z) {
                    // Column sections: this level's range from 0.
                    for i in sections.iter() {
                        if self.sections.contains(&i) {
                            around.insert(i - self.sections.start);
                        }
                    }
                }
            }
        }
        around
    }

    /// The chunk column with its light and block entities, as the body
    /// `Clientbound::encode` gives for its LevelChunkWithLight. `world` gives
    /// the neighbouring columns, whose sections decide which light layers
    /// exist. It is written once into a buffer of its final size: the cached
    /// sections and light layers go straight to it, with no packet built and
    /// copied again first.
    pub fn body_in(&self, chunk: &Chunk, world: &crate::world::World) -> Vec<u8> {
        self.body_hidden(chunk, world, 0)
    }

    /// `body_in` with the sections in `hidden` (bits of the section index)
    /// sent as solid rock with dark light (cave hiding).
    pub fn body_hidden(&self, chunk: &Chunk, world: &crate::world::World, hidden: u32) -> Vec<u8> {
        self.body_hidden_with(chunk, world, hidden, &|_, _| None)
    }

    /// [`Self::body_in`], with `protos` giving the non-air sections of a
    /// neighbour that is still a proto chunk.
    pub fn body_with(
        &self,
        chunk: &Chunk,
        world: &crate::world::World,
        protos: &dyn Fn(i32, i32) -> Option<SectionMask>,
    ) -> Vec<u8> {
        self.body_hidden_with(chunk, world, 0, protos)
    }

    /// [`Self::body_hidden`] and [`Self::body_with`] in one.
    pub fn body_hidden_with(
        &self,
        chunk: &Chunk,
        world: &crate::world::World,
        hidden: u32,
        protos: &dyn Fn(i32, i32) -> Option<SectionMask>,
    ) -> Vec<u8> {
        self.body(
            chunk,
            &world.block_entities,
            self.around(chunk, world, protos),
            Some(world),
            hidden,
        )
    }

    /// An encoder of the same level with caches of its own, for threads that encode saved chunks no
    /// level holds (`lan::far`).
    pub fn detached(&self) -> Self {
        Self {
            coder: self.coder.clone(),
            entity_types: self.entity_types.clone(),
            mod_entities: self.mod_entities.clone(),
            mod_update_tag: self.mod_update_tag,
            block_ids: self.block_ids.clone(),
            tables: self.tables.clone(),
            cache: Default::default(),
            heights: Default::default(),
            sections: self.sections.clone(),
            column: self.column,
            sky: self.sky,
            xray_tables: self.xray_tables.clone(),
            anti_xray: self.anti_xray,
            anti_xray_block_entities: self.anti_xray_block_entities,
            cave: self.cave,
            mask_y: self.mask_y,
            depth: self.depth,
            depth_limits: Default::default(),
        }
    }
    /// The body of a column read from the save that no level holds: its own block entities, and every
    /// light section (as `light_update`; no neighbour is at hand to tell which exist). Nothing of it
    /// stays cached: the column is dropped once sent.
    pub fn body_alone(&self, chunk: &Chunk) -> Vec<u8> {
        let entities: HashMap<_, _> = chunk.block_entities.iter().cloned().collect();
        let body = self.body(chunk, &entities, SectionMask::ALL, None, 0);
        let mut cache = self.cache.lock().unwrap();
        for s in &chunk.sections {
            cache.remove(&(Arc::as_ptr(s) as usize));
        }
        drop(cache);
        self.heights.lock().unwrap().remove(&(chunk.x, chunk.z));
        body
    }

    /// Make what these columns need and is not cached yet (their heightmaps
    /// and sections) before their bodies are made, shared out to the warm-up
    /// threads: a batch of new terrain costs mostly its sections' first
    /// encoding. This thread takes work too until none is left, then caches
    /// what is done; it never waits for the other threads (they keep their
    /// results to themselves until then), and what one of them is still on
    /// is made again by `body_in`, the same.
    pub fn warm(&self, columns: &[&Chunk]) {
        let Some(job) = self.job(columns) else {
            return;
        };
        let Some(pool) = warm_pool() else {
            return;
        };
        let job = Arc::new(job);
        pool.post(Job::Warm(job.clone()));
        job.run();
        pool.clear(Arc::as_ptr(&job).cast());
        self.keep(&job);
    }

    /// The work `warm` shares out: the heightmaps of the columns and the
    /// distinct sections not cached yet; none when there is too little to wake the
    /// warm-up threads for.
    fn job(&self, columns: &[&Chunk]) -> Option<Warm> {
        let stale: Vec<((i32, i32), Vec<Arc<Section>>)> = match &self.tables {
            Some(_) => {
                let heights = self.heights.lock().unwrap();
                let mut seen = crate::fast_hash::FxHashSet::default();
                columns
                    .iter()
                    .filter(|c| seen.insert((c.x, c.z)) && cached_heights(&heights, c).is_none())
                    .map(|c| ((c.x, c.z), c.sections.clone()))
                    .collect()
            }
            None => Vec::new(),
        };
        let mut sections: Vec<Arc<Section>> = {
            let cache = self.cache.lock().unwrap();
            columns
                .iter()
                .flat_map(|c| &c.sections[self.sections.clone()])
                .filter(|s| {
                    !self.masks(s)
                        && cache
                            .get(&(Arc::as_ptr(s) as usize))
                            .is_none_or(|e| e.wire.is_none())
                })
                .cloned()
                .collect()
        };
        if sections.len() + stale.len() < WARM_MIN {
            return None;
        }
        let mut seen = crate::fast_hash::FxHashSet::default();
        sections.retain(|s| seen.insert(Arc::as_ptr(s)));
        let (min_y, height) = self.level();
        Some(Warm {
            coder: self.coder.clone(),
            heightmaps: self
                .tables
                .clone()
                .map(|t| (t, self.column.min_y(), min_y, height)),
            heights: stale.iter().map(|_| OnceLock::new()).collect(),
            columns: stale,
            done: sections.iter().map(|_| OnceLock::new()).collect(),
            sections,
            next: AtomicUsize::new(0),
        })
    }

    /// Cache what a job's threads have finished.
    fn keep(&self, job: &Warm) {
        {
            let mut heights = self.heights.lock().unwrap();
            for ((key, sections), done) in job.columns.iter().zip(&job.heights) {
                if let Some(maps) = done.get() {
                    keep_heights(&mut heights, *key, sections, maps);
                }
            }
        }
        let mut cache = self.cache.lock().unwrap();
        for (s, done) in job.sections.iter().zip(&job.done) {
            if let Some(wire) = done.get() {
                self.entry(&mut cache, s).wire = Some(wire.clone());
            }
        }
    }

    fn body(
        &self,
        chunk: &Chunk,
        block_entities: &HashMap<(i32, i32, i32), BlockEntity>,
        around: SectionMask,
        world: Option<&World>,
        hidden: u32,
    ) -> Vec<u8> {
        self.prepare(chunk, block_entities, around, world, hidden).write()
    }

    /// What of a column's body reads the level or the caches.
    fn prepare(
        &self,
        chunk: &Chunk,
        block_entities: &HashMap<(i32, i32, i32), BlockEntity>,
        around: SectionMask,
        world: Option<&World>,
        hidden: u32,
    ) -> Prepared {
        let (wires, entities) = self.blocks(chunk, block_entities, world, hidden);
        let heightmaps = self.heightmaps_of(chunk);
        // Cave hiding darkens the light of hidden sections: made here, where the encoder is at hand.
        let dark = (hidden != 0 && (self.cave.is_some() || self.depth.is_some()))
            .then(|| self.hidden_light(self.light_sections(chunk, around), hidden));
        // Before the light: their tags' size is only known once written.
        let mut tags = Writer::new();
        List::<BlockEntityInfo>::write(&entities, &mut tags);
        Prepared {
            x: chunk.x,
            z: chunk.z,
            heightmaps,
            wires,
            tags: tags.data,
            sections: chunk.sections[self.sections.clone()].to_vec(),
            around,
            sky: self.sky,
            dark,
        }
    }

    /// [`Self::body_with`] for each of `chunks`, in their order. What reads
    /// the level is done here, column by column as `body_with` does; the
    /// light layers and the writing, most of a body's cost, go to the warm-up
    /// threads too when there are enough columns. This thread takes bodies
    /// as well and waits only for the ones still being written.
    pub fn bodies_with(
        &self,
        chunks: &[&Chunk],
        world: &crate::world::World,
        protos: &dyn Fn(i32, i32) -> Option<SectionMask>,
    ) -> Vec<Vec<u8>> {
        let columns: Vec<Prepared> = chunks
            .iter()
            .map(|c| self.prepare(c, &world.block_entities, self.around(c, world, protos), Some(world), 0))
            .collect();
        let pool = if columns.len() >= BODIES_MIN {
            warm_pool()
        } else {
            None
        };
        let Some(pool) = pool else {
            return columns.iter().map(Prepared::write).collect();
        };
        let job = Arc::new(Bodies {
            done: columns.iter().map(|_| OnceLock::new()).collect(),
            columns,
            next: AtomicUsize::new(0),
        });
        pool.post(Job::Bodies(job.clone()));
        job.run();
        pool.clear(Arc::as_ptr(&job).cast());
        job.columns
            .iter()
            .zip(&job.done)
            .map(|(c, done)| {
                let body = done.get_or_init(|| std::sync::Mutex::new(c.write()));
                std::mem::take(&mut *body.lock().unwrap())
            })
            .collect()
    }

    /// ClientboundLightUpdatePacket for the light sections over `changed` (a
    /// bit per section of the column, `sectionLightChanged`), as vanilla's
    /// `ClientboundLightUpdatePacketData` writes them, with both kinds of
    /// each section (Horizon's light engine doesn't tell them apart; the
    /// client keeps the same light either way). A section changed as its
    /// last block went (light dimming around a removed block) is sent too:
    /// a client not tracking the block would otherwise keep its old light.
    pub fn light_update(&self, chunk: &Chunk, changed: SectionMask) -> Vec<u8> {
        let first = self.sections.start;
        // Light section b holds the column's section first + b - 1.
        let lights: Vec<(usize, SectionLight)> = (1..=self.sections.len())
            .filter(|&b| changed.contains(first + b - 1))
            .map(|b| (b, SectionLight::of(&chunk.sections[first + b - 1])))
            .collect();
        horizon_protocol::packets::play::Clientbound::LightUpdate(
            horizon_protocol::packets::play::LightUpdate {
                x: chunk.x,
                z: chunk.z,
                light: light_data_of(&lights, self.sky),
            },
        )
        .encode()
    }

    pub fn encode(
        &self,
        chunk: &Chunk,
        block_entities: &HashMap<(i32, i32, i32), BlockEntity>,
    ) -> LevelChunkWithLight {
        let mut packet = self.encode_blocks(chunk, block_entities);
        packet.light = self.light_data(chunk, SectionMask::ALL);
        packet
    }

    /// The packet without its light (`world`: none, so columns beyond this
    /// one count as opaque for anti-xray).
    fn encode_blocks(
        &self,
        chunk: &Chunk,
        block_entities: &HashMap<(i32, i32, i32), BlockEntity>,
    ) -> LevelChunkWithLight {
        let (wires, block_entities) = self.blocks(chunk, block_entities, None, 0);
        LevelChunkWithLight {
            x: chunk.x,
            z: chunk.z,
            chunk: ChunkData {
                heightmaps: self.heightmaps_of(chunk).to_vec(),
                buffer: wires.concat(),
                block_entities,
            },
            light: LightData {
                sky_mask: Vec::new(),
                block_mask: Vec::new(),
                empty_sky_mask: Vec::new(),
                empty_block_mask: Vec::new(),
                sky: Vec::new(),
                block: Vec::new(),
            },
        }
    }

    /// Whether anti-xray changes what a section sends: it holds an ore it hides.
    fn masks(&self, section: &Section) -> bool {
        self.anti_xray
            && section
                .blocks
                .maybe_has(|v| self.xray_tables.host(v).is_some() || self.xray_tables.canon(v) != v)
    }

    /// A section with hidden ores on the wire: masked, from the cache while
    /// the sections on its faces are the same.
    fn masked_wire(&self, chunk: &Chunk, i: usize, world: Option<&World>) -> (Arc<[u8]>, Entities) {
        let section = &chunk.sections[i];
        let faces = faces_of(chunk, i, world);
        let hit = self.cached(section, |e| {
            e.masked
                .as_ref()
                .filter(|m| m.made_from(&faces))
                .map(|m| m.wire.clone())
        });
        if let Some(wire) = hit {
            return wire;
        }
        let replaced = self.replacements(section, &faces);
        let wire = self.coder.wire(section, &replaced);
        let masked = Masked {
            faces: faces.map(|f| f.as_ref().map(Arc::downgrade)),
            wire: wire.clone(),
        };
        self.cached(section, |e| e.masked = Some(masked));
        wire
    }

    /// The states a section sends other than its own, by index: each hidden
    /// ore's host (`xray::Tables::sent`), read across the section's faces.
    fn replacements(&self, section: &Section, faces: &Faces) -> Vec<(usize, u32)> {
        let mut values = [0u32; BLOCKS];
        section.unpack(&mut values);
        (0..BLOCKS)
            .filter_map(|i| {
                let state = values[i];
                let canon = self.xray_tables.canon(state);
                if canon != state {
                    return Some((i, canon));
                }
                self.xray_tables.host(state)?;
                let at = [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32];
                let sent = self
                    .xray_tables
                    .sent(at, state, |p| xray::local_state(section, faces, p));
                (sent != state).then_some((i, sent))
            })
            .collect()
    }

    /// Cache enclosed block entities using the same immutable section and six
    /// neighbour identities as the ore-mask cache.
    fn enclosed_entities(
        &self,
        chunk: &Chunk,
        i: usize,
        world: &World,
        entities: &Entities,
    ) -> Arc<crate::fast_hash::FxHashSet<u16>> {
        let section = &chunk.sections[i];
        let faces = faces_of(chunk, i, Some(world));
        if let Some(cached) = self.cached(section, |e| {
            e.entity_exposure
                .as_ref()
                .filter(|x| same_faces(&x.faces, &faces))
                .map(|x| x.enclosed.clone())
        }) {
            return cached;
        }
        let enclosed: Arc<crate::fast_hash::FxHashSet<u16>> = Arc::new(
            entities
                .iter()
                .filter_map(|&(index, _)| {
                    let at = [
                        i32::from(index & 15),
                        i32::from(index >> 8),
                        i32::from(index >> 4 & 15),
                    ];
                    xray::FACES
                        .iter()
                        .all(|f| {
                            xray::local_state(
                                section,
                                &faces,
                                [at[0] + f[0], at[1] + f[1], at[2] + f[2]],
                            )
                            .is_none_or(|state| self.is_opaque(state))
                        })
                        .then_some(index)
                })
                .collect(),
        );
        self.cached(section, |e| {
            e.entity_exposure = Some(EntityExposure {
                faces: faces.map(|f| f.as_ref().map(Arc::downgrade)),
                enclosed: enclosed.clone(),
            })
        });
        enclosed
    }

    fn heightmaps_of(&self, chunk: &Chunk) -> ColumnHeightmaps {
        self.tables
            .as_ref()
            .map(|t| self.heightmaps(chunk, t))
            .unwrap_or_default()
    }

    /// The level's sections on the wire, and the column's block entities in
    /// the packet's order.
    fn blocks(
        &self,
        chunk: &Chunk,
        block_entities: &HashMap<(i32, i32, i32), BlockEntity>,
        world: Option<&World>,
        hidden: u32,
    ) -> (Vec<Arc<[u8]>>, Vec<BlockEntityInfo>) {
        let mut wires = Vec::with_capacity(self.sections.len());
        let mut entity_infos = Vec::new();
        let limits = (hidden & FAR != 0 && self.depth.is_some()).then(|| self.depth_limits(chunk));
        for (i, s) in chunk
            .sections
            .iter()
            .enumerate()
            .skip(self.sections.start)
            .take(self.sections.len())
        {
            let far = hidden & FAR != 0 && self.depth.is_some();
            let lo = MIN_Y + 16 * i as i32;
            let slab = limits.as_deref().map(|l| super::obscure::classify(l, lo, lo + 15));
            let (encoded, entities) = if far && slab == Some(super::obscure::Slab::Rock) {
                self.rock_wire(s, i, self.depth.map_or(CaveRock::Overworld, |d| d.1))
            } else if far && slab == Some(super::obscure::Slab::Partial) {
                self.depth_partial_wire(chunk, i, limits.as_deref().unwrap(), world)
            } else if hidden >> i & 1 != 0 && !far && self.cave.is_some() {
                self.cave_wire(s, i)
            } else if self.masks(s) {
                self.masked_wire(chunk, i, world)
            } else {
                self.section_wire(s)
            };
            let enclosed = world
                .filter(|_| self.anti_xray_block_entities && !entities.is_empty())
                .map(|w| self.enclosed_entities(chunk, i, w, &entities));
            // The section's block entity blocks, kept with its bytes, in the
            // order a scan of every block would find them.
            for &(index, state) in entities.iter() {
                let Some(kind) = self.entity_type(state) else {
                    continue;
                };
                let (x, y, z) = (
                    i32::from(index & 15),
                    i32::from(index >> 8),
                    i32::from(index >> 4 & 15),
                );
                let wy = chunk.min_y() + (i as i32) * 16 + y;
                let pos = (chunk.x * 16 + x, wy, chunk.z * 16 + z);
                let entity = block_entities.get(&pos);
                // A mod block whose mod made no block entity has none to send.
                if self.mod_entities[state as usize] && !matches!(entity, Some(BlockEntity::Mod(_)))
                {
                    continue;
                }
                entity_infos.push(BlockEntityInfo {
                    packed_xz: ((x << 4) | z) as i8,
                    y: wy as i16,
                    kind,
                    // BlockEntityInfo.create: an empty update tag is not sent.
                    tag: if enclosed.as_ref().is_some_and(|set| set.contains(&index)) {
                        Tag::End
                    } else {
                        entity
                            .and_then(|e| self.update_tag(pos, e))
                            .or_else(|| pot_tag(chunk, pos))
                            .filter(|t| !matches!(t, Tag::Compound(c) if c.is_empty()))
                            .unwrap_or(Tag::End)
                    },
                });
            }
            wires.push(encoded);
        }
        // A loaded chunk's block entities enter its maps in the save's order
        // (ChunkAccess.pendingBlockEntities, then LevelChunk.blockEntities):
        // keys that share a bucket keep that order. Others follow in scan order.
        if let Some(order) = chunk.saved.as_ref().map(|s| &s.block_entity_order)
            && !order.is_empty()
        {
            let at = |e: &BlockEntityInfo| {
                let pos = (
                    chunk.x * 16 + i32::from(e.packed_xz as u8 >> 4),
                    i32::from(e.y),
                    chunk.z * 16 + i32::from(e.packed_xz as u8 & 15),
                );
                order.iter().position(|p| *p == pos).unwrap_or(usize::MAX)
            };
            entity_infos.sort_by_key(at);
        }
        java_hash_order(&mut entity_infos, |e| {
            (
                chunk.x * 16 + i32::from(e.packed_xz as u8 >> 4),
                i32::from(e.y),
                chunk.z * 16 + i32::from(e.packed_xz as u8 & 15),
            )
        });
        (wires, entity_infos)
    }

    /// ClientboundLightUpdatePacketData: the light layers of the sections
    /// that exist around the column (`around`: the non-air sections of it
    /// and its neighbours), written from the sections' own light.
    fn light_data(&self, chunk: &Chunk, around: SectionMask) -> LightData {
        light_data_of(&self.light_sections(chunk, around), self.sky)
    }

    /// The light of hidden sections is dark: no block light and the sky light
    /// of solid rock underground, so lava, torches and caves do not show in it.
    fn hidden_light(
        &self,
        lights: Vec<(usize, SectionLight)>,
        hidden: u32,
    ) -> Vec<(usize, SectionLight)> {
        if hidden == 0 || (self.cave.is_none() && self.depth.is_none()) {
            return lights;
        }
        let (first, n) = (self.sections.start, self.sections.len());
        lights
            .into_iter()
            .map(|(b, light)| {
                let dark = (1..=n).contains(&b) && hidden >> (first + b - 1) & 1 != 0;
                (b, if dark { SectionLight::Uniform(0) } else { light })
            })
            .collect()
    }

    fn light_sections(&self, chunk: &Chunk, around: SectionMask) -> Vec<(usize, SectionLight)> {
        light_sections(
            &chunk.sections[self.sections.clone()],
            around,
            SectionLight::of,
        )
    }
}

/// The sections on the six faces of section `i` of `chunk`, in `xray::FACES`
/// order: the ones above and below in the column, and the ones at the same
/// height in the four neighbouring columns that `world` holds.
fn faces_of(chunk: &Chunk, i: usize, world: Option<&World>) -> Faces {
    let column = |dx: i32, dz: i32| {
        world
            .and_then(|w| w.chunks.get(&(chunk.x + dx, chunk.z + dz)))
            .and_then(|c| c.sections.get(i).cloned())
    };
    [
        column(-1, 0),
        column(1, 0),
        i.checked_sub(1)
            .and_then(|j| chunk.sections.get(j).cloned()),
        chunk.sections.get(i + 1).cloned(),
        column(0, -1),
        column(0, 1),
    ]
}

/// The order LevelChunk.getBlockEntities() iterates in: a fastutil
/// Object2ObjectOpenHashMap keyed by BlockPos (linear probing from
/// HashCommon.mix(hashCode), grown at 3/4 by reinserting from the top of
/// the table, iterated from the top down), filled in the order of the
/// java.util.HashMap of pending block entities that the loaded chunk's list
/// (`items` in section order) went through.
fn java_hash_order<T>(items: &mut Vec<T>, pos: impl Fn(&T) -> (i32, i32, i32)) {
    // Vec3i.hashCode.
    let hash = |&(x, y, z): &(i32, i32, i32)| {
        y.wrapping_add(z.wrapping_mul(31))
            .wrapping_mul(31)
            .wrapping_add(x)
    };
    let keys: Vec<i32> = items.iter().map(|i| hash(&pos(i))).collect();
    // java.util.HashMap: buckets in index order, insertion order within one.
    let mut capacity = 16usize;
    while keys.len() * 4 > capacity * 3 {
        capacity *= 2;
    }
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by_key(|&i| {
        ((keys[i] ^ ((keys[i] as u32) >> 16) as i32) as u32 as usize) & (capacity - 1)
    });
    // Object2ObjectOpenHashMap.
    let mix = |h: i32| {
        let h = h.wrapping_mul(0x9E37_79B9_u32 as i32) as u32;
        (h ^ (h >> 16)) as usize
    };
    let put = |table: &mut Vec<Option<usize>>, i: usize| {
        let mask = table.len() - 1;
        let mut at = mix(keys[i]) & mask;
        while table[at].is_some() {
            at = (at + 1) & mask;
        }
        table[at] = Some(i);
    };
    // Default expected size 16: HashCommon.arraySize(16, 0.75) = 32 slots.
    let mut table: Vec<Option<usize>> = vec![None; 32];
    for (size, &i) in order.iter().enumerate() {
        put(&mut table, i);
        // insert: `if (size++ >= maxFill) rehash(arraySize(size + 1, f))`.
        let max_fill = (table.len() * 3).div_ceil(4).min(table.len() - 1);
        if size >= max_fill {
            let grown = ((size + 2) * 4).div_ceil(3).next_power_of_two().max(2);
            let old = std::mem::replace(&mut table, vec![None; grown]);
            for &j in old.iter().rev().flatten() {
                put(&mut table, j);
            }
        }
    }
    let iteration: Vec<usize> = table.iter().rev().flatten().copied().collect();
    let mut slots: Vec<Option<T>> = items.drain(..).map(Some).collect();
    items.extend(iteration.into_iter().filter_map(|i| slots[i].take()));
}

/// The update tag of a block entity (getUpdateTag) for what the client shows.
pub fn entity_tag(entity: &BlockEntity) -> Option<Tag> {
    match entity {
        BlockEntity::Sign(sign) => Some(Tag::compound(sign.encode())),
        BlockEntity::Spawner(s) => Some(s.update_tag()),
        BlockEntity::Brushable(b) => {
            let mut entries = Vec::new();
            if let Some(face) = b.hit_direction {
                entries.push(("hit_direction", Tag::Byte(face as i8)));
            }
            if let Some(item) = &b.item {
                entries.push(("item", crate::save::item_to_nbt(item)));
            }
            Some(Tag::compound(entries))
        }
        // StructureBlockEntity.getUpdateTag: saveCustomOnly.
        BlockEntity::StructureBlock(b) => Some(Tag::compound(b.save())),
        // JigsawBlockEntity.getUpdateTag: saveCustomOnly.
        BlockEntity::JigsawBlock(b) => Some(Tag::compound(b.save())),
        // TestBlockEntity.getUpdateTag: saveCustomOnly.
        BlockEntity::TestBlock(b) => Some(Tag::compound(b.save())),
        // TestInstanceBlockEntity.getUpdateTag: saveCustomOnly.
        BlockEntity::TestInstanceBlock(b) => Some(Tag::compound(b.save())),
        BlockEntity::Shelf(s) => Some(Tag::compound([
            ("Items", crate::save::encode_items(&s.items)),
            (
                "align_items_to_bottom",
                Tag::Byte(i8::from(s.align_to_bottom)),
            ),
        ])),
        // BannerBlockEntity.getUpdateTag: saveWithoutMetadata, so the patterns,
        // the custom name and the components.
        BlockEntity::Banner(b) => {
            let mut entries = Vec::new();
            if !b.layers.is_empty() {
                entries.push(("patterns", crate::banner::layers_to_nbt(&b.layers)));
            }
            if let Some(name) = &b.name {
                entries.push(("CustomName", Tag::String(name.as_str().into())));
            }
            entries.push(("components", Tag::Compound(b.components.clone())));
            Some(Tag::compound(entries))
        }
        // VaultBlockEntity.getUpdateTag: the shared data, which holds the display item.
        BlockEntity::Vault(v) => Some(v.update_tag()),
        // TrialSpawnerStateData.getUpdateTag: the spawn data the mob is drawn from.
        // next_mob_spawns_at (ACTIVE only) is left out: nothing in the client
        // reads it, and the block state it depends on is not known here.
        BlockEntity::TrialSpawner(t) => t
            .next_spawn_data
            .as_ref()
            .map(|d| Tag::compound([("spawn_data", d.encode())])),
        // SkullBlockEntity: the profile is the whole reason a head differs.
        BlockEntity::Skull(s) => {
            let mut entries = Vec::new();
            if let Some(profile) = &s.profile {
                entries.push(("profile", profile.clone()));
            }
            if let Some(sound) = &s.note_block_sound {
                entries.push(("note_block_sound", Tag::String(sound.as_str().into())));
            }
            if let Some(name) = &s.custom_name {
                entries.push(("custom_name", name.clone()));
            }
            Some(Tag::compound(entries))
        }
        // BeaconBlockEntity.getUpdateTag: saveCustomOnly, the effects and the
        // levels (no name or lock is kept here).
        BlockEntity::Beacon(b) => {
            let mut entries = Vec::new();
            if let Some(effect) = &b.primary {
                entries.push(("primary_effect", Tag::String(effect.as_str().into())));
            }
            if let Some(effect) = &b.secondary {
                entries.push(("secondary_effect", Tag::String(effect.as_str().into())));
            }
            entries.push(("Levels", Tag::Int(b.levels)));
            Some(Tag::compound(entries))
        }
        // TheEndGatewayBlockEntity.getUpdateTag: saveCustomOnly, so the age the
        // client's beam counts from, the exit and ExactTeleport when set.
        BlockEntity::EndGateway(g) => {
            let mut entries = vec![("Age", Tag::Long(g.age))];
            if let Some(exit) = g.exit_portal {
                entries.push(("exit_portal", Tag::IntArray(exit.to_vec())));
            }
            if g.exact_teleport {
                entries.push(("ExactTeleport", Tag::Byte(1)));
            }
            Some(Tag::compound(entries))
        }
        // CreakingHeartBlockEntity.getUpdateTag: saveCustomOnly, the protector.
        BlockEntity::CreakingHeart(h) => Some(Tag::compound(
            h.creaking
                .map(|(_, uuid)| ("creaking", crate::save::uuid_tag(uuid))),
        )),
        // No getUpdatePacket: these, chests, hives, command blocks and the rest.
        BlockEntity::Jukebox(_) | BlockEntity::Lectern(_) => None,
        // CampfireBlockEntity.getUpdateTag: the items alone.
        BlockEntity::Campfire(c) => Some(Tag::compound([(
            "Items",
            crate::save::encode_items(&c.items),
        )])),
        _ => None,
    }
}

/// The update tag of the decorated pot at `pos` (DecoratedPotBlockEntity.getUpdateTag,
/// saveCustomOnly). A pot is not a block entity here: its tag is the chunk's saved one.
pub fn pot_tag(chunk: &Chunk, pos: (i32, i32, i32)) -> Option<Tag> {
    let at = chunk.saved.as_ref()?.block_entities.iter().find(|t| {
        t.get("id") == Some(&Tag::String("minecraft:decorated_pot".into()))
            && t.get("x") == Some(&Tag::Int(pos.0))
            && t.get("y") == Some(&Tag::Int(pos.1))
            && t.get("z") == Some(&Tag::Int(pos.2))
    })?;
    let entries: Vec<_> = ["sherds", "LootTable", "LootTableSeed", "item"]
        .into_iter()
        .filter_map(|k| Some((k, at.get(k)?.clone())))
        .collect();
    (!entries.is_empty()).then(|| Tag::compound(entries))
}

/// Light sections run from one below the world to one above it. A layer
/// exists where vanilla's light storage keeps one: within one section of a
/// non-air section of this column or a neighbouring one (`around`, index i
/// for section i; LayerLightSectionStorage.updateSectionStatus). An existing
/// layer is sent, or marked empty when all dark; the others are left out.
#[cfg(test)]
fn light_data(sections: &[Arc<Section>], around: SectionMask) -> LightData {
    let lights = light_sections(sections, around, SectionLight::of);
    light_data_of(&lights, true)
}

/// A light section's two DataLayers, written from a resident section's own
/// light (a layer it keeps is already a DataLayer), or one value everywhere.
#[derive(Clone)]
enum SectionLight {
    /// A section, and whether its sky and its block layer hold any light.
    Of(Arc<Section>, bool, bool),
    /// Sky light in the high nibble, block light in the low one.
    Uniform(u8),
}
impl SectionLight {
    fn of(section: &Arc<Section>) -> Self {
        match section.light {
            Light::Uniform(v) => Self::Uniform(v),
            ref light => Self::Of(section.clone(), light.any(0xF0), light.any(15)),
        }
    }
    /// Whether the sky and the block layer hold any light.
    fn any(&self) -> (bool, bool) {
        match self {
            Self::Of(_, sky, block) => (*sky, *block),
            Self::Uniform(v) => (v >> 4 != 0, v & 15 != 0),
        }
    }
    /// Append the sky or the block layer's 2048 bytes.
    fn put(&self, sky: bool, out: &mut Vec<u8>) {
        let fill = |out: &mut Vec<u8>, n: u8| out.resize(out.len() + 2048, n | n << 4);
        match self {
            Self::Uniform(v) => fill(out, if sky { v >> 4 } else { v & 15 }),
            Self::Of(section, ..) => match &section.light {
                Light::Uniform(v) => fill(out, if sky { v >> 4 } else { v & 15 }),
                Light::Sky(layer, _) if sky => out.extend_from_slice(&layer[..]),
                Light::Sky(_, block) => fill(out, *block),
                Light::Block(layer, _) if !sky => out.extend_from_slice(&layer[..]),
                Light::Block(_, sky_light) => fill(out, *sky_light),
                Light::Full(a) => out.extend(a.as_chunks::<2>().0.iter().map(|&[even, odd]| {
                    if sky {
                        even >> 4 | (odd & 0xF0)
                    } else {
                        (even & 15) | odd << 4
                    }
                })),
            },
        }
    }
}

/// The existing light sections, by index from below the world, with their
/// layers (`section` giving a section of the world's).
fn light_sections(
    sections: &[Arc<Section>],
    around: SectionMask,
    section: impl Fn(&Arc<Section>) -> SectionLight,
) -> Vec<(usize, SectionLight)> {
    let n = sections.len();
    // Light section b holds chunk section b - 1.
    let exists =
        |b: usize| (b.saturating_sub(2)..=b.min(n - 1)).any(|s| s + 2 >= b && around.contains(s));
    (0..n + 2)
        .filter(|&b| exists(b))
        .map(|b| {
            let light = match b {
                // Below the world nothing is lit; above it the sky is full.
                0 => SectionLight::Uniform(0),
                _ if b == n + 1 => SectionLight::Uniform(0xF0),
                _ => section(&sections[b - 1]),
            };
            (b, light)
        })
        .collect()
}

/// The four masks of ClientboundLightUpdatePacketData (sky, block, empty
/// sky, empty block); a level without sky light has no sky storage at all.
fn light_masks(lights: &[(usize, SectionLight)], sky: bool) -> [Vec<u8>; 4] {
    let mut masks: [Vec<u8>; 4] = Default::default();
    for (b, light) in lights {
        let (sky_any, block_any) = light.any();
        if sky {
            set_bit(&mut masks[if sky_any { 0 } else { 2 }], *b);
        }
        set_bit(&mut masks[if block_any { 1 } else { 3 }], *b);
    }
    masks
}

/// The layers sent of one kind: those with any light.
fn sent_layers(
    lights: &[(usize, SectionLight)],
    sky: bool,
) -> impl Iterator<Item = &SectionLight> + Clone {
    lights.iter().map(|(_, l)| l).filter(move |l| {
        let (sky_any, block_any) = l.any();
        if sky { sky_any } else { block_any }
    })
}

fn light_data_of(lights: &[(usize, SectionLight)], sky: bool) -> LightData {
    let [sky_mask, block_mask, empty_sky_mask, empty_block_mask] = light_masks(lights, sky);
    let layers = |kind: bool| -> Vec<Vec<u8>> {
        sent_layers(lights, kind)
            .map(|l| {
                let mut layer = Vec::with_capacity(2048);
                l.put(kind, &mut layer);
                layer
            })
            .collect()
    };
    LightData {
        sky_mask,
        block_mask,
        empty_sky_mask,
        empty_block_mask,
        sky: if sky { layers(true) } else { Vec::new() },
        block: layers(false),
    }
}

/// LightData.write, from the layers themselves.
fn write_light(lights: &[(usize, SectionLight)], sky: bool, w: &mut Writer) {
    for mask in light_masks(lights, sky) {
        BitSet::write(&mask, w);
    }
    for kind in [true, false] {
        let layers = sent_layers(lights, kind).filter(|_| sky || !kind);
        w.varint(layers.clone().count() as i32);
        for l in layers {
            w.varint(2048);
            l.put(kind, &mut w.data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{MIN_Y, SECTIONS};
    use horizon_protocol::packets::play;
    use horizon_world::nbt::JavaString;

    #[test]
    fn block_entity_blocks_are_recognised() {
        assert_eq!(
            block_entity_type("minecraft:oak_sign"),
            Some("minecraft:sign")
        );
        assert_eq!(
            block_entity_type("minecraft:oak_wall_hanging_sign"),
            Some("minecraft:hanging_sign")
        );
        assert_eq!(
            block_entity_type("minecraft:red_shulker_box"),
            Some("minecraft:shulker_box")
        );
        assert_eq!(block_entity_type("minecraft:stone"), None);
    }

    #[test]
    fn block_entities_come_from_the_cached_section_in_scan_order() {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type": {"entries": {
                "minecraft:chest": {"protocol_id": 1},
                "minecraft:sign": {"protocol_id": 7}}}}"#,
        )
        .unwrap();
        let states = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:chest",
            "minecraft:oak_sign",
        ]
        .map(|n| (Arc::<str>::from(n), false, false));
        let encoder = ChunkEncoder::new(states, &builtin, &[], &[]);
        let mut chunk = Chunk::empty(2, -3);
        for (x, y, z, state) in [(15, 3, 0, 2), (0, 3, 15, 3), (4, 3, 4, 1), (7, 40, 2, 2)] {
            chunk.set(x, MIN_Y + y, z, state);
        }
        // Every block of a section looked at, as the scan did before the cache.
        let scan = |chunk: &Chunk| {
            let mut found = Vec::new();
            for (i, s) in chunk.sections.iter().enumerate() {
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let state = s.get(crate::chunk::index(x, y, z));
                            if let Some(kind) = encoder.entity_type(state) {
                                found.push((x, MIN_Y + i as i32 * 16 + y, z, kind));
                            }
                        }
                    }
                }
            }
            // Then the order the packet gives them, as encode_blocks does.
            java_hash_order(&mut found, |e| {
                (chunk.x * 16 + e.0, e.1, chunk.z * 16 + e.2)
            });
            found
        };
        let sent = |chunk: &Chunk| {
            let packet = encoder.encode(chunk, &HashMap::new());
            let infos = packet.chunk.block_entities;
            infos
                .iter()
                .map(|e| {
                    let xz = e.packed_xz as u8;
                    (
                        i32::from(xz >> 4),
                        i32::from(e.y),
                        i32::from(xz & 15),
                        e.kind,
                    )
                })
                .collect::<Vec<_>>()
        };
        let expected = scan(&chunk);
        assert_eq!(expected.len(), 3);
        assert_eq!(sent(&chunk), expected);
        // From the cache the second time, and after an edit.
        assert_eq!(sent(&chunk), expected);
        chunk.set(15, MIN_Y + 3, 0, 0);
        chunk.set(9, MIN_Y + 3, 9, 3);
        assert_eq!(sent(&chunk), scan(&chunk));
    }

    /// A mod block's block entity goes out with its block's own type and the
    /// tag its mod gives; a mod block whose mod made none is left out.
    #[test]
    fn mod_block_entities_carry_their_blocks_type_and_the_mods_tag() {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type": {"entries": {
                "minecraft:chest": {"protocol_id": 1},
                "test:machine": {"protocol_id": 49},
                "test:casing": {"protocol_id": 50}}}}"#,
        )
        .unwrap();
        let states =
            ["minecraft:air", "test:machine", "test:casing"].map(|n| (Arc::<str>::from(n), false));
        let mut encoder = ChunkEncoder::new(states, &builtin, &[], &[]);
        encoder.mod_update_tag = Some(|pos, entity| {
            let mut tag = Compound::new();
            tag.insert(
                "active".into(),
                entity.nbt.get(&JavaString::from("active"))?.clone(),
            );
            tag.insert("x".into(), Tag::Int(pos[0]));
            Some(tag)
        });
        let mut chunk = Chunk::empty(0, 0);
        chunk.set(1, MIN_Y + 2, 3, 1);
        chunk.set(5, MIN_Y + 2, 5, 2);
        let mut machine = ModBlockEntity::new(crate::containers::ModBlockEntityFields {
            id: "test:machine".into(),
            ..Default::default()
        });
        machine.nbt.insert("active".into(), Tag::Byte(1));
        machine.nbt.insert("recipe".into(), Tag::Int(7));
        let block_entities =
            HashMap::from([((1, MIN_Y + 2, 3), BlockEntity::Mod(Box::new(machine)))]);
        let infos = encoder.encode(&chunk, &block_entities).chunk.block_entities;
        assert_eq!(infos.len(), 1, "the casing has no block entity");
        assert_eq!((infos[0].kind, infos[0].y), (49, (MIN_Y + 2) as i16));
        let mut expected = Compound::new();
        expected.insert("active".into(), Tag::Byte(1));
        expected.insert("x".into(), Tag::Int(1));
        assert_eq!(infos[0].tag, Tag::Compound(expected));
        // As does an encoder for saved chunks past the view distance (`lan::far`).
        let far = encoder.detached().encode(&chunk, &block_entities);
        assert_eq!(far.chunk.block_entities[0].tag, infos[0].tag);
        // An empty tag is not sent either (BlockEntityInfo.create).
        encoder.mod_update_tag = Some(|_, _| Some(Compound::new()));
        let infos = encoder.encode(&chunk, &block_entities).chunk.block_entities;
        assert_eq!(infos[0].tag, Tag::End);
        // Without the hook, nothing of it is sent.
        encoder.mod_update_tag = None;
        let infos = encoder.encode(&chunk, &block_entities).chunk.block_entities;
        assert_eq!(infos[0].tag, Tag::End);
    }

    /// A mod's sign is of vanilla's block entity type, as its block is on
    /// `BlockEntityType.SIGN`'s list, and goes out with its text. Another mod
    /// block's type stays its own, and a sign block entity on it stays out.
    #[test]
    fn a_mods_sign_goes_out_with_vanillas_type_and_its_text() {
        use crate::blocks::SignForm;

        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type": {"entries": {
                "minecraft:sign": {"protocol_id": 7},
                "minecraft:hanging_sign": {"protocol_id": 8},
                "test:notice": {"protocol_id": 49},
                "test:lantern": {"protocol_id": 50},
                "test:casing": {"protocol_id": 51}}}}"#,
        )
        .unwrap();
        let states = [
            "minecraft:air",
            "test:notice",
            "test:lantern",
            "test:casing",
        ]
        .map(|n| (Arc::<str>::from(n), false));
        let states = states.map(|(name, fluid)| {
            let form = match &*name {
                "test:notice" => Some(SignForm {
                    hanging: false,
                    wall: false,
                }),
                "test:lantern" => Some(SignForm {
                    hanging: true,
                    wall: true,
                }),
                _ => None,
            };
            (name, fluid, form)
        });
        let encoder = ChunkEncoder::with_signs(states, &builtin, &[], &[]);
        let (notice, lantern, casing) = ((1, MIN_Y + 2, 3), (5, MIN_Y + 2, 5), (9, MIN_Y + 2, 9));
        let mut chunk = Chunk::empty(0, 0);
        chunk.set(notice.0, notice.1, notice.2, 1);
        chunk.set(lantern.0, lantern.1, lantern.2, 2);
        chunk.set(casing.0, casing.1, casing.2, 3);
        let mut sign = crate::signs::SignData::default();
        sign.front.lines[0] = "Hello".into();
        let hanging = crate::signs::SignData {
            hanging: true,
            ..Default::default()
        };
        let block_entities = HashMap::from([
            (notice, BlockEntity::Sign(sign.clone())),
            (lantern, BlockEntity::Sign(hanging.clone())),
            (casing, BlockEntity::Sign(sign.clone())),
        ]);
        let infos = encoder.encode(&chunk, &block_entities).chunk.block_entities;
        let sent = |kind: i32| infos.iter().find(|i| i.kind == kind).map(|i| &i.tag);
        assert_eq!(sent(7), Some(&Tag::compound(sign.encode())));
        assert_eq!(sent(8), Some(&Tag::compound(hanging.encode())));
        assert_eq!(infos.len(), 2, "the casing is no sign: {infos:?}");
        // The same encoder supplies the type and fresh tag for incremental
        // BlockEntityData packets, even after the chunk's section was cached.
        sign.back.lines[0] = "Back".into();
        sign.front.color = 9;
        sign.back.glowing = true;
        sign.waxed = true;
        let entity = BlockEntity::Sign(sign);
        assert_eq!(encoder.entity_type(1), Some(7));
        assert_eq!(encoder.entity_type(2), Some(8));
        let tag = encoder.update_tag(notice, &entity).unwrap();
        let mut nbt = match tag {
            Tag::Compound(fields) => fields,
            _ => panic!("sign update is not a compound"),
        };
        nbt.insert("id".into(), Tag::String("minecraft:sign".into()));
        for (axis, value) in ["x", "y", "z"]
            .into_iter()
            .zip([notice.0, notice.1, notice.2])
        {
            nbt.insert(axis.into(), Tag::Int(value));
        }
        let (_, loaded) = crate::save::decode_block_entity(&Tag::Compound(nbt)).unwrap();
        assert!(
            matches!((&loaded, &entity), (BlockEntity::Sign(a), BlockEntity::Sign(b)) if a == b)
        );
        let changed = HashMap::from([(notice, entity)]);
        for encoder in [encoder.detached(), encoder] {
            let sent = encoder.encode(&chunk, &changed).chunk.block_entities;
            assert_eq!(
                sent.iter().find(|i| i.kind == 7).unwrap().tag,
                encoder.update_tag(notice, &changed[&notice]).unwrap()
            );
        }
    }

    fn encoder() -> ChunkEncoder {
        let states = ["minecraft:air", "minecraft:stone", "minecraft:water"]
            .map(|n| (Arc::<str>::from(n), n.ends_with("water"), false));
        ChunkEncoder::new(states, &Builtin::default(), &[], &[])
    }

    /// The bytes on the wire for a section, encoded afresh.
    fn fresh(encoder: &ChunkEncoder, section: &Section) -> Vec<u8> {
        let mut w = horizon_protocol::buf::Writer::new();
        encoder.coder.section(section, &[]).0.write(&mut w);
        w.data
    }

    #[test]
    fn uniform_and_mixed_biomes_keep_the_network_palette() {
        let names = ["minecraft:plains".to_owned(), "minecraft:desert".to_owned()];
        let encoder = ChunkEncoder::new(
            [(Arc::<str>::from("minecraft:air"), false)],
            &Builtin::default(),
            &names,
            &[names[1].clone(), names[0].clone()],
        );
        let mut section = Section::default();
        assert_eq!(
            encoder.coder.biomes(&section),
            Paletted {
                bits: 0,
                palette: vec![1],
                data: Vec::new()
            }
        );
        section.biomes.set(13, 1);
        let mut expected = [1; BIOMES];
        expected[13] = 0;
        assert_eq!(
            encoder.coder.biomes(&section),
            Paletted::from_values(&expected, Strategy::Biomes, 1)
        );
        section.biomes.set(13, 0);
        assert_eq!(
            encoder.coder.biomes(&section),
            Paletted {
                bits: 0,
                palette: vec![1],
                data: Vec::new()
            }
        );
        section.biomes =
            horizon_core::paletted::PalettedContainer::new(section.biomes.strategy(), 99);
        assert_eq!(
            encoder.coder.biomes(&section),
            Paletted {
                bits: 0,
                palette: vec![0],
                data: Vec::new()
            }
        );
    }

    #[test]
    fn a_batch_encodes_each_shared_section_once() {
        let encoder = encoder();
        let air = Arc::new(Section::default());
        let mut stone = Section::default();
        stone.blocks = horizon_core::paletted::PalettedContainer::new(stone.blocks.strategy(), 1);
        let stone = Arc::new(stone);
        let mut edited = Chunk::empty(9, 9);
        edited.set(3, MIN_Y + 40, 5, 2);
        let mixed = edited.sections[2].clone();
        let (mut a, mut b) = (Chunk::empty(0, 0), Chunk::empty(1, 0));
        for (i, s) in a.sections.iter_mut().enumerate() {
            *s = if i % 2 == 0 {
                air.clone()
            } else {
                stone.clone()
            };
        }
        for (i, s) in b.sections.iter_mut().enumerate() {
            *s = if i % 3 == 0 {
                stone.clone()
            } else {
                air.clone()
            };
        }
        a.sections[7] = mixed.clone();
        b.sections[5] = mixed.clone();
        let job = encoder.job(&[&a, &b]).unwrap();
        assert_eq!(job.sections.len(), 3);
        job.run();
        encoder.keep(&job);
        for s in [&air, &stone, &mixed] {
            let kept = encoder
                .cached(s, |e| e.wire.clone())
                .expect("kept by the job");
            assert_eq!(&*kept.0, fresh(&encoder, s));
        }
        for c in [&a, &b] {
            let expected: Vec<u8> = c.sections.iter().flat_map(|s| fresh(&encoder, s)).collect();
            assert_eq!(encoder.encode(c, &HashMap::new()).chunk.buffer, expected);
        }
    }

    #[test]
    fn uniform_and_mixed_sections_report_the_same_occupancy() {
        let encoder = encoder();
        let mut chunk = Chunk::empty(0, 0);
        for (i, state) in [(1, 1), (4, 2), (10, 99)] {
            let section = Arc::make_mut(&mut chunk.sections[i]);
            section.blocks =
                horizon_core::paletted::PalettedContainer::new(section.blocks.strategy(), state);
        }
        chunk.set(1, MIN_Y + 7 * 16, 1, 1);
        assert_eq!(encoder.occupied(&chunk), SectionMask::from_iter([1, 4, 7]));
        chunk.set(1, MIN_Y + 7 * 16, 1, 0);
        assert_eq!(encoder.occupied(&chunk), SectionMask::from_iter([1, 4]));
    }

    #[test]
    fn cached_sections_follow_edits() {
        let encoder = encoder();
        let mut chunk = Chunk::empty(0, 0);
        chunk.set(1, MIN_Y + 2, 3, 1);
        let before = encoder.encode(&chunk, &HashMap::new());
        assert_eq!(encoder.occupied(&chunk), SectionMask::single(0));
        assert_eq!(
            &*encoder.section_wire(&chunk.sections[0]).0,
            fresh(&encoder, &chunk.sections[0])
        );
        // An edit moves the section: the cache sees a new one.
        chunk.set(4, MIN_Y + 20, 4, 2);
        chunk.set(1, MIN_Y + 2, 3, 0);
        assert_eq!(encoder.occupied(&chunk), SectionMask::single(1));
        let after = encoder.encode(&chunk, &HashMap::new());
        assert_ne!(before.chunk.buffer, after.chunk.buffer);
        let mut expected = Vec::new();
        for s in &chunk.sections {
            expected.extend(fresh(&encoder, s));
        }
        assert_eq!(after.chunk.buffer, expected);
    }

    #[test]
    fn light_layers_pack_two_blocks_per_byte() {
        let mut chunk = Chunk::empty(0, 0);
        let mut light = Box::new([0u8; 4096]);
        for (i, v) in light.iter_mut().enumerate() {
            *v = (i * 37 % 251) as u8;
        }
        Arc::make_mut(&mut chunk.sections[3]).light = Light::Full(light.clone());
        let data = light_data(&chunk.sections, SectionMask::ALL);
        // Layer 4 holds section 3. Below the world (layer 0) there is no sky
        // light, so the sky layers listed start at layer 1; section 3 has the
        // only block light.
        let (sky, block) = (&data.sky[3], &data.block[0]);
        for j in 0..4096 {
            let (s, b) = if j & 1 == 0 {
                (sky[j >> 1] & 15, block[j >> 1] & 15)
            } else {
                (sky[j >> 1] >> 4, block[j >> 1] >> 4)
            };
            assert_eq!((s, b), (light[j] >> 4, light[j] & 15), "block {j}");
        }
    }

    #[test]
    fn cached_light_follows_edits() {
        let encoder = encoder();
        let mut chunk = Chunk::empty(0, 0);
        let mut light = Box::new([0x5Au8; 4096]);
        Arc::make_mut(&mut chunk.sections[2]).light = Light::Full(light.clone());
        let first = encoder.encode(&chunk, &HashMap::new()).light;
        assert_eq!(first, light_data(&chunk.sections, SectionMask::ALL));
        // Relighting moves the section, so the cached layers aren't reused.
        light[7] = 0xF3;
        Arc::make_mut(&mut chunk.sections[2]).light = Light::Full(light);
        let second = encoder.encode(&chunk, &HashMap::new()).light;
        assert_ne!(first, second);
        assert_eq!(second, light_data(&chunk.sections, SectionMask::ALL));
        // Sent again unchanged (a player coming back in range), the same light.
        assert_eq!(encoder.encode(&chunk, &HashMap::new()).light, second);
    }

    /// A light update carries the layers of the sections that changed, and
    /// only those.
    #[test]
    fn light_updates_carry_the_changed_sections() {
        let encoder = encoder();
        let mut chunk = Chunk::empty(0, 0);
        // Sky light 5 and block light 10 in section 2, others in section 5.
        Arc::make_mut(&mut chunk.sections[2]).light = Light::Full(Box::new([0x5A; 4096]));
        Arc::make_mut(&mut chunk.sections[5]).light = Light::Full(Box::new([0x21; 4096]));
        let mut changed = SectionMask::EMPTY;
        changed.insert(2);
        let bytes = encoder.light_update(&chunk, changed);
        let mut r = horizon_protocol::buf::Reader::new(&bytes);
        let id = r.varint().unwrap();
        let Ok(play::Clientbound::LightUpdate(update)) = play::Clientbound::decode(id, r.rest())
        else {
            panic!("not a light update");
        };
        let light = update.light;
        // Light section 3 holds section 2, the only one sent.
        let bit = horizon_protocol::buf::bit;
        let sent = |mask: &[u8]| {
            (0..SECTIONS + 2)
                .filter(|&b| bit(mask, b))
                .collect::<Vec<_>>()
        };
        assert_eq!(sent(&light.sky_mask), [3]);
        assert_eq!(sent(&light.block_mask), [3]);
        assert_eq!(light.sky, [vec![0x55; 2048]]);
        assert_eq!(light.block, [vec![0xAA; 2048]]);
    }

    /// A neighbour still a proto chunk counts for the light layers as it
    /// will once loaded (#4294: vanilla counts a neighbour at
    /// INITIALIZE_LIGHT).
    #[test]
    fn a_proto_neighbour_counts_for_the_light_layers() {
        let encoder = encoder();
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        for x in -1..=1 {
            for z in -1..=1 {
                let mut chunk = Chunk::empty(x, z);
                chunk.set(0, MIN_Y, 0, 1);
                world.chunks.insert((x, z), Arc::new(chunk));
            }
        }
        // The neighbour east has a block ten sections up.
        let mut tall = Chunk::empty(1, 0);
        tall.set(0, MIN_Y, 0, 1);
        tall.set(0, MIN_Y + 16 * 10, 0, 1);
        world.chunks.insert((1, 0), Arc::new(tall));
        let centre = world.chunks[&(0, 0)].clone();
        let loaded = encoder.body_in(&centre, &world);
        world.chunks.remove(&(1, 0));
        assert_ne!(encoder.body_in(&centre, &world), loaded);
        let mut sections = SectionMask::EMPTY;
        sections.insert(0);
        sections.insert(10);
        let proto = |x, z| ((x, z) == (1, 0)).then_some(sections);
        assert_eq!(encoder.body_with(&centre, &world, &proto), loaded);
    }

    #[test]
    fn light_masks_cover_the_world_plus_borders() {
        let chunk = Chunk::empty(0, 0);
        // A column with nothing around it has no light layers at all.
        assert!(
            light_data(&chunk.sections, SectionMask::EMPTY)
                .sky
                .is_empty()
        );
        let data = light_data(&chunk.sections, SectionMask::ALL);
        // Default sections are full sky light and no block light.
        assert_eq!(data.sky.len(), SECTIONS + 1);
        assert_eq!(data.block.len(), 0);
        assert_eq!(data.sky[0][0], 0xFF);
        assert!(horizon_protocol::buf::bit(&data.empty_block_mask, 5));
    }

    #[test]
    fn the_body_is_the_packet_encoded() {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type": {"entries": {
                "minecraft:chest": {"protocol_id": 1},
                "minecraft:sign": {"protocol_id": 7}}}}"#,
        )
        .unwrap();
        let states = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:chest",
            "minecraft:oak_sign",
        ]
        .map(|n| (Arc::<str>::from(n), false, false));
        let mut encoder = ChunkEncoder::new(states, &builtin, &[], &[]);
        let mut chunk = Chunk::empty(-7, 12);
        // Every kind of light section: uniform dark, uniform lit, sky and
        // block light varying, none at all.
        let mut light = Box::new([0u8; 4096]);
        for (i, v) in light.iter_mut().enumerate() {
            *v = (i * 53 % 256) as u8;
        }
        Arc::make_mut(&mut chunk.sections[4]).light = Light::Full(light);
        Arc::make_mut(&mut chunk.sections[5]).light = Light::Uniform(0x07);
        Arc::make_mut(&mut chunk.sections[6]).light = Light::Uniform(0);
        Arc::make_mut(&mut chunk.sections[7]).light = Light::Full(Box::new([0x30; 4096]));
        for (x, y, z, state) in [
            (3, 70, 9, 1),
            (5, 70, 5, 2),
            (0, -60, 15, 2),
            (15, 300, 0, 1),
            (8, 64, 1, 3),
        ] {
            chunk.set(x, y, z, state);
        }
        // A sign's update tag goes with the column.
        let mut entities = HashMap::new();
        entities.insert(
            (-7 * 16 + 8, 64, 12 * 16 + 1),
            BlockEntity::Sign(crate::signs::SignData::default()),
        );
        let packet = |encoder: &ChunkEncoder, around: SectionMask| {
            let mut packet = encoder.encode_blocks(&chunk, &entities);
            packet.light = encoder.light_data(&chunk, around);
            horizon_protocol::packets::play::Clientbound::LevelChunkWithLight(packet).encode()
        };
        let sent = encoder
            .encode_blocks(&chunk, &entities)
            .chunk
            .block_entities;
        assert_eq!(sent.len(), 3);
        assert!(sent.iter().any(|e| e.tag != Tag::End));
        for around in [
            SectionMask::EMPTY,
            SectionMask::single(0),
            SectionMask::from_iter([5, 7]),
            SectionMask::single(23),
            SectionMask::ALL,
        ] {
            assert_eq!(
                encoder.body(&chunk, &entities, around, None, 0),
                packet(&encoder, around),
                "around {around:?}"
            );
        }
        encoder.set_dimension(LevelShape::NETHER);
        assert_eq!(
            encoder.body(&chunk, &entities, SectionMask::ALL, None, 0),
            packet(&encoder, SectionMask::ALL)
        );
    }

    /// Columns whose sections and heightmaps the warm-up threads made give
    /// the bytes each gives on its own, also with a column twice and its
    /// neighbours' sections deciding the light layers.
    #[test]
    fn stored_palette_ids_pack_as_the_values_do() {
        // Lists with values held twice and ids no entry uses, as `set` can
        // leave them, at every list width blocks use.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for len in [2usize, 3, 15, 16, 17, 40, 200, 256] {
            let list: Vec<u32> = (0..len).map(|_| next(30_000) as u32).collect();
            let mut list = list;
            list[len - 1] = list[0];
            let used = (len - 1).max(1) as u64;
            let raw: Vec<u16> = (0..BLOCKS).map(|_| next(used) as u16).collect();
            let values: Vec<i32> = raw.iter().map(|&r| list[usize::from(r)] as i32).collect();
            let (palette, ids, uses) = network_palette(&list, &raw);
            assert_eq!(
                Paletted::from_palette(palette, &ids, Strategy::Blocks, 15),
                Paletted::from_values(&values, Strategy::Blocks, 15),
                "{len} stored ids"
            );
            assert_eq!(
                uses.iter().map(|&n| i32::from(n)).sum::<i32>(),
                BLOCKS as i32
            );
        }
    }

    #[test]
    fn warmed_columns_give_the_same_bodies() {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type": {"entries": {
                "minecraft:sign": {"protocol_id": 7}}}}"#,
        )
        .unwrap();
        let states = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:water",
            "minecraft:oak_sign",
        ]
        .map(|n| (Arc::<str>::from(n), n.ends_with("water"), false));
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        for x in -2..2 {
            for z in -2..2 {
                let mut chunk = Chunk::empty(x, z);
                let n = (x * 7 + z * 13).rem_euclid(17);
                for i in 0..40 + n * 30 {
                    let (bx, bz) = ((i * 5 + n) % 16, (i * 11) % 16);
                    chunk.set(bx, MIN_Y + (i * 37 + n * 50) % 384, bz, 1 + (i % 3) as u32);
                }
                let mut light = Box::new([0u8; 4096]);
                for (i, v) in light.iter_mut().enumerate() {
                    *v = (i * 31 + n as usize) as u8;
                }
                Arc::make_mut(&mut chunk.sections[(n % 24) as usize]).light = Light::Full(light);
                world.block_entities.insert(
                    (x * 16 + 2, 70, z * 16 + 3),
                    BlockEntity::Sign(crate::signs::SignData::default()),
                );
                chunk.set(2, 70, 3, 3);
                world.chunks.insert((x, z), Arc::new(chunk));
            }
        }
        let mut keys: Vec<(i32, i32)> =
            (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))).collect();
        keys.push(keys[5]);
        let chunks: Vec<&Chunk> = keys
            .iter()
            .map(|k| &**world.chunks.get(k).unwrap())
            .collect();
        // (air, fluid, blocks motion, blocks motion and is not leaves) per state.
        let tables = Arc::new(crate::save::SaveTables::for_heightmaps(
            crate::assets::Properties::for_tests(&[
                (true, false, false, false),
                (false, false, true, true),
                (false, true, true, true),
                (false, false, false, false),
            ]),
        ));
        let mut alone = ChunkEncoder::new(states.clone(), &builtin, &[], &[]);
        alone.tables = Some(tables.clone());
        let expected: Vec<Vec<u8>> = chunks.iter().map(|c| alone.body_in(c, &world)).collect();
        let mut warmed = ChunkEncoder::new(states.clone(), &builtin, &[], &[]);
        warmed.tables = Some(tables);
        let bodies = |encoder: &ChunkEncoder| -> Vec<Vec<u8>> {
            chunks.iter().map(|c| encoder.body_in(c, &world)).collect()
        };
        assert!(chunks.len() * SECTIONS >= WARM_MIN);
        warmed.warm(&chunks);
        assert_eq!(bodies(&warmed), expected);
        // Run on this thread alone, the job makes every column's heightmaps
        // (once for the column there twice) and sections.
        let mut cold = ChunkEncoder::new(states, &builtin, &[], &[]);
        cold.tables = alone.tables.clone();
        let job = cold.job(&chunks).unwrap();
        assert_eq!((job.columns.len(), job.sections.len()), (16, 16 * SECTIONS));
        job.run();
        cold.keep(&job);
        assert_eq!(cold.heights.lock().unwrap().len(), 16);
        assert_eq!(bodies(&cold), expected);
        // Again, from the cache, with nothing left to warm.
        warmed.warm(&chunks);
        assert_eq!(bodies(&warmed), expected);
        warmed.warm(&[]);
    }

    /// A far chunk's body (`lan::far`) leaves nothing of it cached, and is the same each time.
    #[test]
    fn a_body_alone_leaves_nothing_cached() {
        let encoder = encoder();
        let mut chunk = Chunk::empty(3, -1);
        chunk.set(1, 64, 1, 1);
        let body = encoder.body_alone(&chunk);
        assert!(encoder.cache.lock().unwrap().is_empty());
        assert!(encoder.heights.lock().unwrap().is_empty());
        assert_eq!(encoder.detached().body_alone(&chunk), body);
        assert_eq!(encoder.body_alone(&chunk), body);
    }

    #[test]
    fn a_nether_column_sends_its_sixteen_sections_without_sky_light() {
        let chunk = Chunk::empty(0, 0);
        let mut encoder = ChunkEncoder::new(
            [("minecraft:air".into(), false, false)],
            &Builtin::default(),
            &[],
            &[],
        );
        let overworld = encoder.encode(&chunk, &HashMap::new());
        encoder.set_dimension(LevelShape::NETHER);
        let nether = encoder.encode(&chunk, &HashMap::new());
        // An all-air section is the same bytes wherever it is.
        let per_section = overworld.chunk.buffer.len() / SECTIONS;
        assert_eq!(nether.chunk.buffer.len(), per_section * 16);
        assert!(nether.light.sky.is_empty() && nether.light.sky_mask.is_empty());
        // Block light layers: one below and one above the sixteen sections.
        assert!(horizon_protocol::buf::bit(
            &nether.light.empty_block_mask,
            17
        ));
        assert!(!horizon_protocol::buf::bit(
            &nether.light.empty_block_mask,
            18
        ));
    }

    /// An encoder with the anti-xray states of `xray_world`.
    fn xray_encoder() -> ChunkEncoder {
        let states = [
            ("minecraft:air", false, false),
            ("minecraft:stone", false, true),
            ("minecraft:diamond_ore", false, true),
            ("minecraft:glass", false, false),
            ("minecraft:deepslate", false, true),
        ]
        .map(|(n, f, o)| (Arc::<str>::from(n), f, o));
        let mut encoder = ChunkEncoder::new(states, &Builtin::default(), &[], &[]);
        encoder.set_anti_xray(true, &[]);
        encoder
    }

    /// Two columns at x 0 and 1 of stone from y -60 to -41. Column 0 holds a
    /// diamond at (5, -50, 5) walled in by stone; one at (15, -50, 5) with stone
    /// beside it in column 1; one at (5, -49, 5) under stone that a test can mine;
    /// and one at (5, -45, 9) with air above it, which is exposed.
    fn xray_world() -> crate::world::World {
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        for x in 0..2 {
            let mut chunk = Chunk::empty(x, 0);
            for y in -60..-40 {
                for z in 0..16 {
                    for bx in 0..16 {
                        chunk.set(bx, y, z, 1);
                    }
                }
            }
            world.chunks.insert((x, 0), Arc::new(chunk));
        }
        let set = |world: &mut crate::world::World, p: [i32; 3], s: u32| {
            let key = (p[0].div_euclid(16), p[2].div_euclid(16));
            let chunk = Arc::make_mut(world.chunks.get_mut(&key).unwrap());
            chunk.set(p[0].rem_euclid(16), p[1], p[2].rem_euclid(16), s);
        };
        set(&mut world, [5, -50, 5], 2);
        set(&mut world, [15, -50, 5], 2);
        set(&mut world, [16, -50, 5], 1);
        set(&mut world, [5, -49, 5], 2);
        set(&mut world, [5, -45, 9], 2);
        set(&mut world, [5, -44, 9], 0);
        world
    }

    fn section_of(y: i32) -> usize {
        ((y - MIN_Y) >> 4) as usize
    }

    #[test]
    fn block_entity_exposure_requires_a_loaded_open_neighbour() {
        let encoder = xray_encoder();
        let mut world = xray_world();
        assert!(!encoder.block_entity_exposed(&world, [5, -50, 5]));
        Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap()).set(6, -50, 5, 0);
        assert!(encoder.block_entity_exposed(&world, [5, -50, 5]));
        world.chunks.remove(&(1, 0));
        assert!(!encoder.block_entity_exposed(&world, [15, -50, 5]));
        let mut neighbour = Chunk::empty(1, 0);
        neighbour.set(0, -50, 5, 0);
        world.chunks.insert((1, 0), Arc::new(neighbour));
        assert!(encoder.block_entity_exposed(&world, [15, -50, 5]));
    }

    #[test]
    fn chunk_tags_recheck_after_adjacent_section_changes() {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type":{"entries":{"minecraft:sign":{"protocol_id":7}}}}"#,
        )
        .unwrap();
        let states = [
            ("minecraft:air", false, false),
            ("minecraft:stone", false, true),
            ("minecraft:diamond_ore", false, true),
            ("minecraft:glass", false, false),
            ("minecraft:deepslate", false, true),
            ("minecraft:oak_sign", false, false),
        ]
        .map(|(n, f, o)| (Arc::<str>::from(n), f, o));
        let encoder = ChunkEncoder::new(states, &builtin, &[], &[]);
        let mut world = xray_world();
        Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap()).set(15, -50, 5, 5);
        let mut sign = crate::signs::SignData::default();
        sign.front.lines[0] = "secret".into();
        world
            .block_entities
            .insert((15, -50, 5), BlockEntity::Sign(sign));
        let tag = |world: &crate::world::World| {
            let chunk = world.chunks.get(&(0, 0)).unwrap();
            encoder
                .blocks(chunk, &world.block_entities, Some(world), 0)
                .1
                .into_iter()
                .find(|e| e.y == -50 && e.packed_xz as u8 == 0xf5)
                .unwrap()
                .tag
        };
        assert_eq!(tag(&world), Tag::End);
        // Keep the same section while changing the neighbour: the face cache
        // must invalidate when a block in that neighbour opens.
        Arc::make_mut(world.chunks.get_mut(&(1, 0)).unwrap()).set(0, -50, 5, 0);
        assert_ne!(tag(&world), Tag::End);
        world.chunks.remove(&(1, 0));
        assert_eq!(tag(&world), Tag::End);
    }

    #[test]
    fn hidden_sign_and_spawner_tags_are_revealed_when_exposed() {
        let encoder = xray_encoder();
        let mut world = xray_world();
        let mut sign = crate::signs::SignData::default();
        sign.front.lines[0] = "secret".into();
        world
            .block_entities
            .insert((5, -50, 5), BlockEntity::Sign(sign));
        world
            .block_entities
            .insert((8, -50, 8), BlockEntity::Spawner(Box::default()));
        for at in [[5, -50, 5], [8, -50, 8]] {
            assert!(encoder.block_entity_tag(&world, at).is_none());
            Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap()).set(at[0] + 1, at[1], at[2], 0);
            assert!(encoder.block_entity_tag(&world, at).is_some());
        }
    }

    #[test]
    fn enclosed_ores_are_masked_and_exposed_ones_are_not() {
        let encoder = xray_encoder();
        let world = xray_world();
        let chunk = world.chunks.get(&(0, 0)).unwrap();
        let i = section_of(-50);
        let local = |y: i32| y - (MIN_Y + 16 * i as i32);
        let faces = faces_of(chunk, i, Some(&world));
        let replaced = encoder.replacements(&chunk.sections[i], &faces);
        // The walled-in diamonds become stone (the one at (5, -49, 5) is walled
        // in by stone and by the diamond below it, which is opaque); so does the
        // one at (15, -50, 5), enclosed by stone in column 1. Nothing else.
        assert!(
            replaced.contains(&(crate::chunk::index(5, local(-50), 5), 1)),
            "{replaced:?}"
        );
        assert!(
            replaced.contains(&(crate::chunk::index(5, local(-49), 5), 1)),
            "{replaced:?}"
        );
        assert!(
            replaced.contains(&(crate::chunk::index(15, local(-50), 5), 1)),
            "{replaced:?}"
        );
        assert_eq!(replaced.len(), 3, "{replaced:?}");
        // The diamond with air above it is in section 1 and is exposed: nothing masked there.
        let open = section_of(-45);
        assert!(
            encoder
                .replacements(&chunk.sections[open], &faces_of(chunk, open, Some(&world)))
                .is_empty()
        );
    }

    #[test]
    fn an_ore_on_a_chunk_border_is_decided_by_the_next_chunk() {
        let encoder = xray_encoder();
        let world = xray_world();
        let chunk = world.chunks.get(&(0, 0)).unwrap();
        let i = section_of(-50);
        let edge = crate::chunk::index(15, -50 - (MIN_Y + 16 * i as i32), 5);
        // Column 1 is not loaded: its face counts as opaque.
        let alone = encoder.replacements(&chunk.sections[i], &faces_of(chunk, i, None));
        assert!(alone.iter().any(|(j, _)| *j == edge), "{alone:?}");
        // With column 1 loaded, the stone there encloses it.
        let loaded = encoder.replacements(&chunk.sections[i], &faces_of(chunk, i, Some(&world)));
        assert!(loaded.iter().any(|(j, _)| *j == edge), "{loaded:?}");
    }

    #[test]
    fn loading_a_neighbour_reveals_an_exposed_border_ore() {
        let encoder = xray_encoder();
        let mut world = xray_world();
        let neighbour = world.chunks.remove(&(1, 0)).unwrap();
        assert_eq!(encoder.sent_block(&world, [15, -50, 5]), 1);
        world.chunks.insert((1, 0), neighbour);
        world
            .set(16, -50, 5, horizon_world::registry::BlockStateId(0))
            .unwrap();
        assert!(
            encoder
                .border_reveals(&world, (1, 0), (0, 0))
                .contains(&(15, -50, 5))
        );
    }

    #[test]
    fn a_block_broken_beside_an_ore_reveals_it() {
        let encoder = xray_encoder();
        let mut world = xray_world();
        assert_eq!(
            encoder.sent_block(&world, [5, -50, 5]),
            1,
            "walled in: stone"
        );
        // Mine the stone to the east: the diamond now has a face of air.
        world
            .set(6, -50, 5, horizon_world::registry::BlockStateId(0))
            .unwrap();
        assert_eq!(
            encoder.sent_block(&world, [5, -50, 5]),
            2,
            "exposed: diamond"
        );
        assert_eq!(encoder.reveals(&world, &[(6, -50, 5)]), vec![(5, -50, 5)]);
        // A changed block with no ore beside it reveals nothing.
        assert!(encoder.reveals(&world, &[(6, -48, 5)]).is_empty());
        // With anti-xray off nothing is hidden, so nothing is revealed.
        let mut plain = xray_encoder();
        plain.set_anti_xray(false, &[]);
        assert!(plain.reveals(&world, &[(6, -50, 5)]).is_empty());
    }

    #[test]
    fn cached_masked_sections_follow_a_neighbour_being_mined() {
        let encoder = xray_encoder();
        let mut world = xray_world();
        // The diamond at (5, -49, 5) is in section 0; the stone above it at
        // (5, -48, 5) is in section 1. Mining that changes section 1 only, so
        // section 0's cached masked wire must be made again.
        let column = world.chunks.get(&(0, 0)).unwrap().clone();
        let before = encoder.body_in(&column, &world);
        world
            .set(5, -48, 5, horizon_world::registry::BlockStateId(0))
            .unwrap();
        let column = world.chunks.get(&(0, 0)).unwrap().clone();
        let after = encoder.body_in(&column, &world);
        assert_ne!(before, after);
        assert_eq!(encoder.sent_block(&world, [5, -49, 5]), 2);
        // The same bytes as an encoder that never held the earlier state.
        assert_eq!(after, xray_encoder().body_in(&column, &world));
    }

    #[test]
    fn with_anti_xray_off_the_ores_are_sent_as_they_are() {
        let mut encoder = xray_encoder();
        let world = xray_world();
        let column = world.chunks.get(&(0, 0)).unwrap().clone();
        let masked = encoder.body_in(&column, &world);
        encoder.set_anti_xray(false, &[]);
        let plain = encoder.body_in(&column, &world);
        assert_ne!(masked, plain);
        assert_eq!(encoder.sent_block(&world, [5, -50, 5]), 2);
    }

    /// Chunk sends for anti-xray, timed: `cargo test -p horizon-client --lib
    /// anti_xray_send_time -- --ignored --nocapture`. Prints the time to make
    /// one column's body, cold (no cache) and warm (cached sections).
    #[test]
    #[ignore]
    fn anti_xray_send_time() {
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        let states = [
            ("minecraft:air", false, false),
            ("minecraft:stone", false, true),
            ("minecraft:deepslate", false, true),
            ("minecraft:coal_ore", false, true),
            ("minecraft:iron_ore", false, true),
            ("minecraft:diamond_ore", false, true),
            ("minecraft:water", true, false),
        ]
        .map(|(n, f, o)| (Arc::<str>::from(n), f, o));
        for x in -1..=1 {
            for z in -1..=1 {
                let mut chunk = Chunk::empty(x, z);
                let mut seed = (x * 31 + z * 17) as u32 | 1;
                for y in MIN_Y..MIN_Y + 128 {
                    for bz in 0..16 {
                        for bx in 0..16 {
                            seed ^= seed << 13;
                            seed ^= seed >> 17;
                            seed ^= seed << 5;
                            let s = match seed % 100 {
                                0..=1 => 5,
                                2..=5 => 3,
                                6..=9 => 4,
                                10..=14 => 3,
                                _ => 1,
                            };
                            chunk.set(bx, y, bz, if y < MIN_Y + 6 { 2 } else { s });
                        }
                    }
                }
                world.chunks.insert((x, z), Arc::new(chunk));
            }
        }
        let column = world.chunks.get(&(0, 0)).unwrap().clone();
        let time = |on: bool, warm: bool| {
            let mut encoder = ChunkEncoder::new(states.clone(), &Builtin::default(), &[], &[]);
            encoder.set_anti_xray(on, &[]);
            if warm {
                encoder.body_in(&column, &world);
            }
            let runs = 20;
            let start = std::time::Instant::now();
            for _ in 0..runs {
                if !warm {
                    encoder = ChunkEncoder::new(states.clone(), &Builtin::default(), &[], &[]);
                    encoder.set_anti_xray(on, &[]);
                }
                std::hint::black_box(encoder.body_in(&column, &world));
            }
            start.elapsed() / runs
        };
        for (label, on, warm) in [
            ("cold, anti-xray off", false, false),
            ("cold, anti-xray on", true, false),
            ("warm, anti-xray off", false, true),
            ("warm, anti-xray on", true, true),
        ] {
            eprintln!("body_in {label}: {:?}", time(on, warm));
        }
    }

    // ---- cave hiding ----------------------------------------------------

    const AIR: u32 = 0;
    const STONE: u32 = 1;
    const DEEPSLATE: u32 = 2;
    const NETHERRACK: u32 = 3;
    const WATER: u32 = 4;
    const ORE: u32 = 5;
    const GLASS: u32 = 6;
    const BARREL: u32 = 7;
    const DIRT: u32 = 8;
    const CHEST: u32 = 9;

    fn cave_encoder(dimension: &str) -> ChunkEncoder {
        let builtin = Builtin::parse(
            r#"{"minecraft:block_entity_type":{"entries":{
                "minecraft:chest":{"protocol_id":1},"minecraft:barrel":{"protocol_id":2}}}}"#,
        )
        .unwrap();
        let states = [
            ("minecraft:air", false, false),
            ("minecraft:stone", false, true),
            ("minecraft:deepslate", false, true),
            ("minecraft:netherrack", false, true),
            ("minecraft:water", true, false),
            ("minecraft:diamond_ore", false, true),
            ("minecraft:glass", false, false),
            ("minecraft:barrel", false, true),
            ("minecraft:dirt", false, true),
            ("minecraft:chest", false, false),
        ]
        .map(|(n, f, o)| (Arc::<str>::from(n), f, o));
        let mut encoder = ChunkEncoder::new(states, &builtin, &[], &[]);
        encoder.set_anti_xray(true, &[]);
        encoder.set_caves(true, dimension);
        encoder
    }

    /// The wire of a section holding only `state`.
    fn rock_wire(e: &ChunkEncoder, state: u32) -> Arc<[u8]> {
        let mut s = Section::default();
        for j in 0..BLOCKS {
            s.set(j, state);
        }
        e.coder.wire(&s, &[]).0
    }

    #[test]
    fn far_columns_are_solid_rock_below_the_surface_layer() {
        let mut e = cave_encoder("minecraft:overworld");
        e.set_caves(false, "minecraft:overworld");
        e.set_depth(true, 3, "minecraft:overworld");
        assert!(e.depth_on() && !e.caves_on());
        // Stone from y -64 to 40, a cave (deepslate layer) at y -20, a dirt layer at y 34 (inside the
        // 3 under the top? no: 40 - 3 = 37, so y 34 is rock) and one at y 38 (kept).
        let mut chunk = Chunk::empty(0, 0);
        for y in -64..=40 {
            for z in 0..16 {
                for x in 0..16 {
                    chunk.set(x, y, z, STONE);
                }
            }
        }
        for x in 5..9 {
            chunk.set(x, -20, 6, AIR);
        }
        chunk.set(3, 34, 3, DIRT);
        chunk.set(3, 38, 3, DIRT);
        let limits = e.depth_limits(&chunk);
        assert!(limits.iter().all(|&l| l == 37), "top opaque block is y 40, keep 3");
        let far = e.far_hidden(&chunk);
        assert!(far & FAR != 0);
        // Sections 0..=5 (y -64 to 31) are all rock; section 6 (y 32 to 47) straddles.
        for k in 0..=5 {
            assert!(far >> k & 1 != 0, "section {k} is rock");
        }
        assert!(far >> 6 & 1 == 0 && far >> 7 & 1 == 0);
        let (wires, _) = e.blocks(&chunk, &HashMap::new(), None, far);
        // The cave is solid deepslate (section 2 is y -32 to -17) and y 0 to 15 solid stone.
        assert_eq!(wires[2], rock_wire(&e, DEEPSLATE));
        assert_eq!(wires[4], rock_wire(&e, STONE));
        // The straddling section: the dirt at y 34 is stone, the one at y 38 is kept.
        let mut expect = Section::clone(&chunk.sections[6]);
        expect.set(crate::chunk::index(3, 2, 3), STONE);
        assert_eq!(wires[6], e.coder.wire(&expect, &[]).0);
        assert_ne!(wires[6], e.section_wire(&chunk.sections[6]).0);
        // A near viewer gets everything as it is.
        let (near, _) = e.blocks(&chunk, &HashMap::new(), None, 0);
        assert_eq!(near[2], e.section_wire(&chunk.sections[2]).0);
        assert_ne!(near[2], wires[2]);
    }

    #[test]
    fn hidden_sections_are_the_rock_of_their_layer_whatever_they_hold() {
        let e = cave_encoder("minecraft:overworld");
        let world = cave_world();
        let chunk = &world.chunks[&(0, 0)];
        // Section 0 (y -64) is deepslate, section 4 (y 0) stone.
        let deep = rock_wire(&e, DEEPSLATE);
        let stone = rock_wire(&e, STONE);
        assert_ne!(deep, stone);
        // A section with a cave, ores, a barrel and a chest says nothing of them.
        assert_eq!(e.cave_wire(&chunk.sections[0], 0).0, deep);
        assert!(e.cave_wire(&chunk.sections[0], 0).1.is_empty());
        // Opaque natural blocks and structure blocks go too: dirt, and an
        // all-air section, are rock as well.
        let mut dirt = Section::default();
        for j in 0..BLOCKS {
            dirt.set(j, if j % 7 == 0 { DIRT } else { GLASS });
        }
        let dirt = Arc::new(dirt);
        assert_eq!(e.cave_wire(&dirt, 4).0, stone);
        assert_eq!(e.cave_wire(&chunk.sections[5], 5).0, stone);
        // The cache keeps the section's rock apart by layer.
        assert_eq!(e.cave_wire(&dirt, 0).0, deep);
        assert_eq!(e.cave_wire(&dirt, 4).0, stone);
        let n = cave_encoder("minecraft:the_nether");
        assert_eq!(n.cave_wire(&dirt, 9).0, rock_wire(&n, NETHERRACK));
        // The End and other levels are a no-op.
        assert!(!cave_encoder("minecraft:the_end").caves_on());
        assert!(n.caves_on());
    }

    /// A column at (0, 0) of deepslate from y -64 to -33 with a cave (air
    /// and water), an ore walled in, an ore on the cave's wall, a barrel and
    /// a chest, all in the section at y -64..-49 (index 0).
    fn cave_world() -> crate::world::World {
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        let mut chunk = Chunk::empty(0, 0);
        for y in -64..-32 {
            for z in 0..16 {
                for x in 0..16 {
                    chunk.set(x, y, z, DEEPSLATE);
                }
            }
        }
        for x in 4..9 {
            chunk.set(x, -60, 6, AIR);
        }
        chunk.set(9, -60, 6, WATER);
        chunk.set(8, -61, 6, ORE); // on the cave floor: exposed
        chunk.set(12, -60, 12, ORE); // walled in
        chunk.set(2, -62, 2, BARREL);
        chunk.set(3, -62, 2, CHEST);
        world.chunks.insert((0, 0), Arc::new(chunk));
        world
    }

    #[test]
    fn a_hidden_column_is_the_column_made_of_rock() {
        let e = cave_encoder("minecraft:overworld");
        let world = cave_world();
        let chunk = &world.chunks[&(0, 0)];
        // The same column with the cave section replaced by rock and dark.
        let mut expected = (**chunk).clone();
        {
            let s = Arc::make_mut(&mut expected.sections[0]);
            for j in 0..BLOCKS {
                s.set(j, DEEPSLATE);
            }
            s.light = Light::Uniform(0);
        }
        let around = e.around(chunk, &world);
        let hidden = e.body(chunk, &world.block_entities, around, Some(&world), 1);
        let reference = e.body(&expected, &world.block_entities, around, Some(&world), 0);
        assert_eq!(hidden, reference);
        // And it differs from what a viewer who sees the section gets.
        assert_ne!(hidden, e.body_in(chunk, &world));
    }

    #[test]
    fn hidden_light_is_dark_for_hidden_sections_only() {
        let e = cave_encoder("minecraft:overworld");
        let mut chunk = Chunk::empty(0, 0);
        Arc::make_mut(&mut chunk.sections[1]).light = Light::Full(Box::new([0x9Eu8; 4096]));
        Arc::make_mut(&mut chunk.sections[2]).light = Light::Uniform(0x0F); // lava glow
        let lights = e.light_sections(&chunk, SectionMask::ALL);
        let masked = e.hidden_light(e.light_sections(&chunk, SectionMask::ALL), 0b110);
        let find = |l: &[(usize, SectionLight)], b: usize| {
            l.iter().find(|x| x.0 == b).map(|x| x.1.any()).unwrap()
        };
        // Light section b holds chunk section b - 1.
        assert_eq!(find(&lights, 2), (true, true));
        assert_eq!(find(&masked, 2), (false, false));
        assert_eq!(find(&masked, 3), (false, false));
        assert_eq!(find(&masked, 1).0, find(&lights, 1).0, "section 0 is as it was");
        assert_eq!(find(&masked, 4), find(&lights, 4));
    }

    #[test]
    fn revealing_sends_what_differs_from_the_rock() {
        let e = cave_encoder("minecraft:overworld");
        let world = cave_world();
        let chunk = &world.chunks[&(0, 0)];
        let diff = e.reveal_diff(chunk, 0, &world);
        let at = |x: i32, y: i32, z: i32| diff.iter().find(|d| d.0 == crate::chunk::index(x, y, z));
        // y -60 is local 4.
        for x in 4..9 {
            assert_eq!(at(x, 4, 6).map(|d| d.1), Some(AIR), "cave air at {x}");
        }
        assert_eq!(at(9, 4, 6).map(|d| d.1), Some(WATER));
        assert_eq!(at(8, 3, 6).map(|d| d.1), Some(ORE), "the exposed ore");
        assert_eq!(at(2, 2, 2).map(|d| d.1), Some(BARREL));
        // A chest walled in by rock is hidden like an ore (L22 default list): it is sent
        // as its host, deepslate, which is the rock itself, so it is not in the diff.
        assert_eq!(at(3, 2, 2).map(|d| d.1), None);
        // The walled-in ore is sent as its host (stone in deepslate).
        assert_eq!(at(12, 4, 12).map(|d| d.1), Some(STONE));
        // Plain rock is not in it: the cave, the ore, the barrel and the host-stone ore, and nothing else.
        assert_eq!(diff.len(), 5 + 1 + 1 + 1 + 1);
        // Applying the diff to the rock gives what a viewer who sees the
        // section is sent.
        let mut sent = [DEEPSLATE; BLOCKS];
        for &(j, s) in &diff {
            sent[j] = s;
        }
        let mut real = [0u32; BLOCKS];
        chunk.sections[0].unpack(&mut real);
        for (j, s) in e.replacements(&chunk.sections[0], &faces_of(chunk, 0, Some(&world))) {
            real[j] = s;
        }
        assert_eq!(sent, real);
        // A section of plain air is a diff of every block, unlike the rock.
        assert_eq!(e.reveal_diff(chunk, 5, &world).len(), BLOCKS);
        // Changes while it was hidden are in the diff: it reads the section as it is now.
        let mut world = cave_world();
        Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap()).set(10, -63, 10, GLASS);
        let later = e.reveal_diff(&world.chunks[&(0, 0)], 0, &world);
        assert_eq!(later.len(), diff.len() + 1);
    }

    #[test]
    fn canonical_ages_are_what_a_section_and_a_block_update_send() {
        let mut states = vec![("minecraft:air", false, false), ("minecraft:stone", false, true)];
        states.extend(std::iter::repeat_n(("minecraft:kelp", false, false), 26));
        states.extend(std::iter::repeat_n(("minecraft:deepslate", false, true), 3));
        let states = states.into_iter().map(|(n, f, o)| (Arc::<str>::from(n), f, o));
        let mut encoder = ChunkEncoder::new(states, &Builtin::default(), &[], &[]);
        encoder.set_anti_xray(true, &[]);
        let mut world = crate::world::World::new(horizon_world::registry::BlockStateId(0), 0);
        let mut chunk = Chunk::empty(0, 0);
        chunk.set(3, 5, 3, 2 + 9); // kelp, age 9
        chunk.set(4, 5, 4, 28 + 2); // deepslate, axis z, walled in below
        for (x, z) in [(3, 4), (4, 3), (4, 5), (5, 4), (4, 4)] {
            chunk.set(x, 4, z, 1);
            chunk.set(x, 6, z, 1);
        }
        for (x, y, z) in [(3, 5, 4), (5, 5, 4), (4, 5, 3), (4, 5, 5)] {
            chunk.set(x, y, z, 1);
        }
        world.chunks.insert((0, 0), Arc::new(chunk));
        let chunk = &world.chunks[&(0, 0)];

        // Off: as it is.
        assert_eq!(encoder.sent_block(&world, [3, 5, 3]), 11);
        let plain = encoder.body_in(chunk, &world);
        // On: canonical kelp age, natural deepslate axis.
        encoder.set_canonical_states(true);
        assert_eq!(encoder.sent_block(&world, [3, 5, 3]), 2);
        assert_eq!(encoder.sent_block(&world, [4, 5, 4]), 29);
        assert_ne!(encoder.body_in(chunk, &world), plain);
        // A section that holds none of them is not rebuilt.
        let mut other = Chunk::empty(1, 0);
        other.set(1, 5, 1, 1);
        world.chunks.insert((1, 0), Arc::new(other));
        let other = &world.chunks[&(1, 0)];
        encoder.set_canonical_states(false);
        let before = encoder.body_in(other, &world);
        encoder.set_canonical_states(true);
        assert_eq!(encoder.body_in(other, &world), before);
    }

    #[test]
    fn the_y_mask_hides_sections_wholly_at_or_below_it_as_deepslate() {
        let mut e = cave_encoder("minecraft:overworld");
        assert_eq!(e.mask_sections(), 0);
        e.set_mask_y(Some(16));
        // Sections from y -64: indices 0..=4 are y -64..15, index 5 holds y 16.
        assert_eq!(e.mask_sections(), 0b11111);
        assert_eq!(e.cave_rock(CaveRock::Overworld, 0), e.xray_tables.hosts[1]);
        assert_eq!(e.cave_rock(CaveRock::Overworld, 16), e.xray_tables.hosts[0]);
        e.set_mask_y(Some(-64));
        assert_eq!(e.mask_sections(), 0);
        assert_eq!(e.cave_rock(CaveRock::Overworld, 0), e.xray_tables.hosts[0]);
        let mut n = cave_encoder("minecraft:the_nether");
        n.set_mask_y(Some(16));
        assert_eq!(n.mask_sections(), 0);
    }

    #[test]
    fn hiding_off_changes_nothing() {
        let mut e = cave_encoder("minecraft:overworld");
        e.set_caves(false, "minecraft:overworld");
        let world = cave_world();
        let chunk = &world.chunks[&(0, 0)];
        assert_eq!(e.body_hidden(chunk, &world, 1), e.body_in(chunk, &world));
        assert!(e.reveal_diff(chunk, 0, &world).is_empty());
    }

    #[test]
    fn a_tall_column_sends_its_whole_height() {
        let shape = LevelShape::new(-64, 2096, 2096, true, false).unwrap();
        let mut chunk = Chunk::with_layout(0, 0, shape.column());
        chunk.set(3, 2000, 4, 1);
        let mut encoder = encoder();
        let vanilla = encoder.encode(&Chunk::empty(0, 0), &HashMap::new());
        encoder.set_dimension(shape);
        let tall = encoder.encode(&chunk, &HashMap::new());
        // 131 sections, one of them holding stone instead of air: longer than
        // 131 air sections, and the sky light layers reach one above the top.
        let per_section = vanilla.chunk.buffer.len() / SECTIONS;
        assert!(tall.chunk.buffer.len() > per_section * 131);
        assert_eq!(tall.light.sky.len(), 132);
    }

    #[test]
    fn beacon_gateway_and_heart_update_tags_load_on_the_client() {
        use crate::containers::{Beacon, CreakingHeart, EndGateway};
        // What a client loads from the tag (handleBlockEntityData).
        let load = |id: &str, entity: BlockEntity| {
            let Some(Tag::Compound(mut tag)) = entity_tag(&entity) else {
                panic!("no update tag for {id}");
            };
            tag.insert("id".into(), Tag::String(id.into()));
            for k in ["x", "y", "z"] {
                tag.insert(k.into(), Tag::Int(0));
            }
            crate::save::decode_block_entity(&Tag::Compound(tag))
                .expect("loads")
                .1
        };
        let beacon = Beacon {
            levels: 4,
            primary: Some("minecraft:speed".into()),
            secondary: Some("minecraft:regeneration".into()),
            ..Default::default()
        };
        let BlockEntity::Beacon(b) =
            load("minecraft:beacon", BlockEntity::Beacon(Box::new(beacon)))
        else {
            panic!("not a beacon");
        };
        assert_eq!(b.levels, 4);
        assert_eq!(b.primary.as_deref(), Some("minecraft:speed"));
        assert_eq!(b.secondary.as_deref(), Some("minecraft:regeneration"));
        let gateway = EndGateway {
            age: 150,
            exit_portal: Some([8, 100, 0]),
            exact_teleport: false,
        };
        let tag = entity_tag(&BlockEntity::EndGateway(gateway.clone())).unwrap();
        assert_eq!(tag.get("ExactTeleport"), None);
        let BlockEntity::EndGateway(g) = load(
            "minecraft:end_gateway",
            BlockEntity::EndGateway(gateway.clone()),
        ) else {
            panic!("not a gateway");
        };
        assert_eq!(g, gateway);
        let exact = EndGateway {
            exact_teleport: true,
            ..gateway
        };
        let tag = entity_tag(&BlockEntity::EndGateway(exact.clone())).unwrap();
        assert_eq!(tag.get("ExactTeleport"), Some(&Tag::Byte(1)));
        let BlockEntity::EndGateway(g) = load(
            "minecraft:end_gateway",
            BlockEntity::EndGateway(exact.clone()),
        ) else {
            panic!("not a gateway");
        };
        assert_eq!(g, exact);
        let heart = CreakingHeart {
            creaking: Some((Some(7), [1, 2, 3, 4])),
            ..Default::default()
        };
        let BlockEntity::CreakingHeart(h) = load(
            "minecraft:creaking_heart",
            BlockEntity::CreakingHeart(Box::new(heart)),
        ) else {
            panic!("not a creaking heart");
        };
        assert_eq!(h.creaking, Some((None, [1, 2, 3, 4])));
        // Without a protector the tag is empty.
        let lone = entity_tag(&BlockEntity::CreakingHeart(Box::default()));
        assert_eq!(
            lone,
            Some(Tag::Compound(horizon_world::nbt::Compound::new()))
        );
    }
}
