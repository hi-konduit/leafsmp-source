//! Anti-xray for joined players: an ore block that no open face exposes is
//! sent as the block it is hidden in (its host), so the client never learns
//! where it is. Only what is sent is masked: the world keeps the real block,
//! so mining it still drops the real item. A block changed next to an ore
//! reveals that ore to everyone who has its chunk, with a real block update.
//!
//! "Exposed" is vanilla's cave test in the simple form the brief asks for: one
//! of the six neighbours is not fully opaque (`solid_render`), counting air,
//! fluids, glass, leaves and anything else that is not solid to the eye. A
//! neighbour that is not loaded (or outside the world) counts as opaque until
//! the neighbouring chunk is available for a border recheck.
use std::sync::Arc;

/// The ores hidden by default (`anti-xray-ores` empty), by namespaced name.
pub const DEFAULT_ORES: &[&str] = &[
    "minecraft:coal_ore",
    "minecraft:deepslate_coal_ore",
    "minecraft:iron_ore",
    "minecraft:deepslate_iron_ore",
    "minecraft:copper_ore",
    "minecraft:deepslate_copper_ore",
    "minecraft:gold_ore",
    "minecraft:deepslate_gold_ore",
    "minecraft:redstone_ore",
    "minecraft:deepslate_redstone_ore",
    "minecraft:lapis_ore",
    "minecraft:deepslate_lapis_ore",
    "minecraft:emerald_ore",
    "minecraft:deepslate_emerald_ore",
    "minecraft:diamond_ore",
    "minecraft:deepslate_diamond_ore",
    "minecraft:nether_gold_ore",
    "minecraft:nether_quartz_ore",
    "minecraft:ancient_debris",
    // Ore-like: found underground, shown only where an open face exposes them.
    "minecraft:spawner",
    "minecraft:chest",
    "minecraft:trapped_chest",
];

/// The six neighbours, in the order `Tables::sent` reads them: -x, +x, -y, +y, -z, +z.
pub const FACES: [[i32; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

/// What a hidden ore is sent as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// Stone ores (and the other overworld ores) become stone.
    Stone,
    /// Deepslate ores become deepslate.
    Deepslate,
    /// Nether ores and ancient debris become netherrack.
    Netherrack,
    /// Any other configured ore becomes the most common nearby block.
    Nearby,
    /// A block with a natural fixed form (deepslate and basalt with their
    /// axis up): enclosed, it is sent as that state, so a rotated one (an
    /// old or upgraded chunk, a pre-1.18 generation bug) does not show.
    Fixed(u32),
}

/// The host kind of an ore's name (vanilla's host for each default ore).
pub fn host_of(name: &str) -> Host {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    if n.starts_with("deepslate_") && n.ends_with("_ore") {
        Host::Deepslate
    } else if (n.starts_with("nether_") && n.ends_with("_ore")) || n == "ancient_debris" {
        Host::Netherrack
    } else if matches!(
        n,
        "coal_ore"
            | "iron_ore"
            | "copper_ore"
            | "gold_ore"
            | "redstone_ore"
            | "lapis_ore"
            | "emerald_ore"
            | "diamond_ore"
    ) {
        Host::Stone
    } else {
        Host::Nearby
    }
}

/// Per block state: whether it is fully opaque, and how a hidden ore is sent.
#[derive(Clone)]
pub struct Tables {
    /// Each state's block name, by state id.
    pub names: Vec<String>,
    pub opaque: Vec<bool>,
    pub ore: Vec<Option<Host>>,
    /// The state ids of stone, deepslate and netherrack (`Host` order, the
    /// first three); `Nearby` falls back to stone.
    pub hosts: [u32; 3],
    /// The state every state is sent as when the eye cannot tell the
    /// difference (kelp age, vine age, berry age, honey level); itself for
    /// every other state. Empty (all identity) while `canonical` is off.
    canon: Vec<u32>,
    /// Natural fixed-form blocks: enclosed, the state to send instead.
    fixed: Vec<Option<u32>>,
    ores_cfg: Vec<String>,
    canonical: bool,
}

impl Tables {
    /// `states`: each state's block name and whether it is fully opaque, by
    /// state id. `ores`: the names to hide; empty means `DEFAULT_ORES`.
    pub fn new<'a>(states: impl IntoIterator<Item = (&'a str, bool)>, ores: &[String]) -> Self {
        let mut opaque = Vec::new();
        let mut names = Vec::new();
        for (name, solid) in states {
            names.push(name.to_owned());
            opaque.push(solid);
        }
        let find = |name: &str| names.iter().position(|n| n == name).unwrap_or(0) as u32;
        let hosts = [
            find("minecraft:stone"),
            find("minecraft:deepslate"),
            find("minecraft:netherrack"),
        ];
        let (canon, fixed) = canonical_states(&names);
        let mut tables = Self {
            names,
            opaque,
            ore: Vec::new(),
            hosts,
            canon,
            fixed,
            ores_cfg: Vec::new(),
            canonical: false,
        };
        tables.set_ores(ores);
        tables
    }

    /// Hide `ores` (empty: the default list) from now on.
    pub fn set_ores(&mut self, ores: &[String]) {
        self.ores_cfg = ores.to_vec();
        self.rebuild();
    }

    /// Send canonical states (fixed axes, ages, levels) from now on, or not.
    pub fn set_canonical(&mut self, on: bool) {
        self.canonical = on;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let (ores, on) = (&self.ores_cfg, self.canonical);
        self.ore = self
            .names
            .iter()
            .zip(&self.fixed)
            .map(|(n, f)| match f {
                Some(to) if on => Some(Host::Fixed(*to)),
                _ => is_hidden_ore(n, ores).then(|| host_of(n)),
            })
            .collect();
    }

    /// The state a block is always sent as: its own, or the canonical one for
    /// an age or level the eye cannot see (`set_canonical`).
    pub fn canon(&self, state: u32) -> u32 {
        if !self.canonical {
            return state;
        }
        self.canon.get(state as usize).copied().unwrap_or(state)
    }

    pub fn is_opaque(&self, state: u32) -> bool {
        self.opaque.get(state as usize).copied().unwrap_or(false)
    }

    /// The host kind of a state, when it is an ore that is hidden while unexposed.
    pub fn host(&self, state: u32) -> Option<Host> {
        self.ore.get(state as usize).copied().flatten()
    }

    /// The state a block at `at` is sent as, given the state the world holds
    /// there (`state`) and its neighbours' states (`state_at`; `None` for a
    /// block that is not loaded). Only exposed ores and other blocks are
    /// sent as they are.
    pub fn sent(
        &self,
        at: [i32; 3],
        state: u32,
        state_at: impl Fn([i32; 3]) -> Option<u32>,
    ) -> u32 {
        let Some(host) = self.host(state) else {
            return state;
        };
        let around = FACES.map(|f| state_at([at[0] + f[0], at[1] + f[1], at[2] + f[2]]));
        let enclosed = around.iter().all(|n| n.is_none_or(|s| self.is_opaque(s)));
        if !enclosed {
            return state;
        }
        match host {
            Host::Stone => self.hosts[0],
            Host::Deepslate => self.hosts[1],
            Host::Netherrack => self.hosts[2],
            Host::Nearby => self.nearby(&around).unwrap_or(self.hosts[0]),
            Host::Fixed(to) => to,
        }
    }

    /// The most common of the neighbours that are not hidden ores (the first
    /// one of the most common, in `FACES` order).
    fn nearby(&self, around: &[Option<u32>; 6]) -> Option<u32> {
        let mut best: Option<(u32, usize)> = None;
        for &candidate in around.iter().flatten() {
            if self.host(candidate).is_some() {
                continue;
            }
            let count = around.iter().filter(|n| **n == Some(candidate)).count();
            if best.is_none_or(|(_, n)| count > n) {
                best = Some((candidate, count));
            }
        }
        best.map(|(s, _)| s)
    }
}

/// The canonical and fixed forms by state id. Block states are contiguous per
/// block and ordered by their properties (alphabetical, the last varying
/// fastest), so a state's place in its block's run gives its properties.
fn canonical_states(names: &[String]) -> (Vec<u32>, Vec<Option<u32>>) {
    let mut canon: Vec<u32> = (0..names.len() as u32).collect();
    let mut fixed = vec![None; names.len()];
    let mut first = 0;
    for (i, name) in names.iter().enumerate() {
        if i == 0 || *name != names[i - 1] {
            first = i;
        }
        let off = (i - first) as u32;
        let base = first as u32;
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            // axis x, y, z: only y is natural.
            "deepslate" | "basalt" if off != 1 => fixed[i] = Some(base + 1),
            // age 0..=25.
            "kelp" | "twisting_vines" | "weeping_vines" => canon[i] = base,
            // age 0..=25, then berries: the berries show.
            "cave_vines" => canon[i] = base + off % 2,
            // age 0..=3: a sapling-small bush (0) looks like a planted one;
            // keep 1 to 3 as they are, which the player sees and uses.
            "sweet_berry_bush" if off == 0 => canon[i] = base + 1,
            // facing, then honey_level 0..=5: only a full nest shows honey.
            "beehive" | "bee_nest" if off % 6 < 5 => canon[i] = base + off - off % 6,
            _ => {}
        }
    }
    (canon, fixed)
}

/// Whether `name` is one of `ores` (empty: the default list).
fn is_hidden_ore(name: &str, ores: &[String]) -> bool {
    if ores.is_empty() {
        DEFAULT_ORES.contains(&name)
    } else {
        ores.iter().any(|o| o == name)
    }
}

/// A neighbourhood's sections for one section of a column: the section's six
/// faces, in `FACES` order (`None` outside the world or unloaded).
pub type Faces = [Option<Arc<crate::chunk::Section>>; 6];

/// The state at section-local `p` (each coordinate from -1 to 16), read from
/// the section itself or from the neighbour across the one face it is
/// outside of.
pub fn local_state(section: &crate::chunk::Section, faces: &Faces, p: [i32; 3]) -> Option<u32> {
    if p.iter().any(|v| !(-1..=16).contains(v)) {
        return None;
    }
    let Some(k) = (0..3).find(|&k| !(0..16).contains(&p[k])) else {
        return Some(section.get(crate::chunk::index(p[0], p[1], p[2])));
    };
    let face = faces[2 * k + usize::from(p[k] >= 16)].as_ref()?;
    let mut q = p;
    q[k] = p[k].rem_euclid(16);
    Some(face.get(crate::chunk::index(q[0], q[1], q[2])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Air is 0, stone 1, deepslate 2, netherrack 3, glass 4 (not opaque),
    /// diamond ore 5, deepslate diamond ore 6, dirt 7, ancient debris 8,
    /// nether quartz ore 9, a modded ore 10 (not in the default list).
    fn tables(ores: &[String]) -> Tables {
        Tables::new(
            [
                ("minecraft:air", false),
                ("minecraft:stone", true),
                ("minecraft:deepslate", true),
                ("minecraft:netherrack", true),
                ("minecraft:glass", false),
                ("minecraft:diamond_ore", true),
                ("minecraft:deepslate_diamond_ore", true),
                ("minecraft:dirt", true),
                ("minecraft:ancient_debris", true),
                ("minecraft:nether_quartz_ore", true),
                ("minecraft:modded_ore", true),
            ],
            ores,
        )
    }

    /// The world as a closure over a map of positions; everything else is air.
    fn world(blocks: &[([i32; 3], u32)]) -> impl Fn([i32; 3]) -> Option<u32> + '_ {
        move |p| Some(blocks.iter().find(|b| b.0 == p).map_or(0, |b| b.1))
    }

    /// A table with blocks of several states each: air 0, stone 1, deepslate
    /// 2..=4 (axis x, y, z), kelp 5..=30, cave vines 31..=82, sweet berry
    /// bush 83..=86, beehive 87..=110.
    fn multi_state(on: bool) -> Tables {
        let mut names = vec![("minecraft:air", false), ("minecraft:stone", true)];
        for (n, count) in [
            ("minecraft:deepslate", 3),
            ("minecraft:kelp", 26),
            ("minecraft:cave_vines", 52),
            ("minecraft:sweet_berry_bush", 4),
            ("minecraft:beehive", 24),
        ] {
            names.extend(std::iter::repeat_n((n, n == "minecraft:deepslate"), count));
        }
        let mut t = Tables::new(names, &[]);
        t.set_canonical(on);
        t
    }

    #[test]
    fn canonical_states_collapse_what_the_eye_cannot_see() {
        let t = multi_state(true);
        // Kelp: every age is age 0.
        assert!((5..=30).all(|s| t.canon(s) == 5));
        // Cave vines keep their berries (the last property) and lose the age.
        assert_eq!(t.canon(31 + 2 * 7), 31);
        assert_eq!(t.canon(31 + 2 * 7 + 1), 32);
        assert_eq!(t.canon(31 + 2 * 25 + 1), 32);
        // Sweet berry bush: a planted bush looks like age 1; 1 to 3 stay.
        assert_eq!([83, 84, 85, 86].map(|s| t.canon(s)), [84, 84, 85, 86]);
        // Beehive: facing x honey level 0..=5; only level 5 stays.
        for facing in 0..4 {
            let first = 87 + facing * 6;
            assert!((0..5).all(|level| t.canon(first + level) == first));
            assert_eq!(t.canon(first + 5), first + 5);
        }
        // Everything else is itself; with the switch off, everything is.
        assert_eq!((0..2).map(|s| t.canon(s)).collect::<Vec<_>>(), [0, 1]);
        let off = multi_state(false);
        assert!((0..111).all(|s| off.canon(s) == s));
    }

    #[test]
    fn enclosed_deepslate_is_sent_with_its_natural_axis() {
        let t = multi_state(true);
        let enclosed = |p: [i32; 3]| Some(if p == [0, 0, 0] { 2 } else { 1 });
        assert_eq!(t.sent([0, 0, 0], 2, enclosed), 3, "axis x -> y");
        assert_eq!(t.sent([0, 0, 0], 4, enclosed), 3, "axis z -> y");
        assert_eq!(t.sent([0, 0, 0], 3, enclosed), 3, "axis y stays");
        // Exposed, it is what the player sees, whatever it is.
        let open = |p: [i32; 3]| Some(if p == [1, 0, 0] { 0 } else { 1 });
        assert_eq!(t.sent([0, 0, 0], 2, open), 2);
        // Off: nothing changes.
        let off = multi_state(false);
        assert_eq!(off.sent([0, 0, 0], 2, enclosed), 2);
        assert!(off.host(2).is_none());
    }

    #[test]
    fn hosts_follow_the_ore_family() {
        assert_eq!(host_of("minecraft:diamond_ore"), Host::Stone);
        assert_eq!(host_of("minecraft:deepslate_diamond_ore"), Host::Deepslate);
        assert_eq!(host_of("minecraft:nether_quartz_ore"), Host::Netherrack);
        assert_eq!(host_of("minecraft:ancient_debris"), Host::Netherrack);
        assert_eq!(host_of("minecraft:modded_ore"), Host::Nearby);
    }

    #[test]
    fn an_ore_with_an_open_face_is_sent_as_it_is() {
        let t = tables(&[]);
        // Diamond ore at the origin with air on its +x face.
        let blocks = [
            ([1, 0, 0], 0),
            ([-1, 0, 0], 1),
            ([0, 1, 0], 1),
            ([0, -1, 0], 1),
            ([0, 0, 1], 1),
            ([0, 0, -1], 1),
        ];
        assert_eq!(t.sent([0, 0, 0], 5, world(&blocks)), 5);
    }

    #[test]
    fn an_enclosed_ore_is_sent_as_its_host() {
        let t = tables(&[]);
        let stone_around = [
            ([1, 0, 0], 1),
            ([-1, 0, 0], 1),
            ([0, 1, 0], 1),
            ([0, -1, 0], 1),
            ([0, 0, 1], 1),
            ([0, 0, -1], 1),
        ];
        assert_eq!(t.sent([0, 0, 0], 5, world(&stone_around)), 1);
        let deep = [
            ([1, 0, 0], 2),
            ([-1, 0, 0], 2),
            ([0, 1, 0], 2),
            ([0, -1, 0], 2),
            ([0, 0, 1], 2),
            ([0, 0, -1], 2),
        ];
        assert_eq!(t.sent([0, 0, 0], 6, world(&deep)), 2);
        let nether = [
            ([1, 0, 0], 3),
            ([-1, 0, 0], 3),
            ([0, 1, 0], 3),
            ([0, -1, 0], 3),
            ([0, 0, 1], 3),
            ([0, 0, -1], 3),
        ];
        assert_eq!(t.sent([0, 0, 0], 8, world(&nether)), 3);
    }

    #[test]
    fn a_glass_face_exposes_the_ore_but_an_unloaded_face_does_not() {
        let t = tables(&[]);
        let mut blocks = vec![
            ([1, 0, 0], 1),
            ([-1, 0, 0], 1),
            ([0, 1, 0], 1),
            ([0, -1, 0], 1),
            ([0, 0, 1], 1),
            ([0, 0, -1], 1),
        ];
        blocks[0].1 = 4;
        assert_eq!(t.sent([0, 0, 0], 5, world(&blocks)), 5);
        // A face outside the loaded area is treated as opaque.
        let unloaded = |p: [i32; 3]| if p == [0, 0, 1] { None } else { Some(1) };
        assert_eq!(t.sent([0, 0, 0], 5, unloaded), 1);
    }

    #[test]
    fn an_unlisted_ore_takes_the_most_common_neighbour() {
        let t = tables(&[]);
        // Modded ore is not in the default list, so nothing hides it.
        assert_eq!(t.sent([0, 0, 0], 10, world(&[])), 10);
        let custom = tables(&["minecraft:modded_ore".to_owned()]);
        let around = [
            ([1, 0, 0], 7),
            ([-1, 0, 0], 7),
            ([0, 1, 0], 3),
            ([0, -1, 0], 1),
            ([0, 0, 1], 7),
            ([0, 0, -1], 1),
        ];
        assert_eq!(custom.sent([0, 0, 0], 10, world(&around)), 7);
    }

    #[test]
    fn the_default_list_is_used_when_none_is_given() {
        let t = tables(&[]);
        assert!(t.host(5).is_some());
        assert!(t.host(8).is_some());
        assert!(t.host(7).is_none());
        // A custom list replaces the default one.
        let custom = tables(&["minecraft:dirt".to_owned()]);
        assert!(custom.host(5).is_none());
        assert!(custom.host(7).is_some());
    }

    #[test]
    fn local_state_reads_the_neighbouring_section_across_a_face() {
        let mut below = crate::chunk::Section::default();
        below.set(crate::chunk::index(3, 15, 4), 9);
        let section = crate::chunk::Section::default();
        let mut faces: Faces = Default::default();
        faces[2] = Some(Arc::new(below));
        assert_eq!(local_state(&section, &faces, [3, -1, 4]), Some(9));
        assert_eq!(local_state(&section, &faces, [3, -1, 5]), Some(0));
        assert_eq!(local_state(&section, &faces, [3, -2, 4]), None);
        assert_eq!(local_state(&section, &faces, [3, 16, 4]), None);
    }
}
