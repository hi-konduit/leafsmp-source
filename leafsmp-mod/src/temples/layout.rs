//! The temple layout file (`temples-layout.toml`): one region per season with an arena
//! (center plus radius), its dimension and an optional loot chest. Schema owned by the mod, numbers owned by
//! whoever builds the structure. Pure geometry, no host calls.
use serde::Deserialize;
use std::collections::BTreeMap;

pub type Pt = [i32; 3];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Bx {
    pub min: Pt,
    pub max: Pt,
}
impl Bx {
    pub fn contains(&self, p: Pt) -> bool {
        (0..3).all(|i| self.min[i] <= p[i] && p[i] <= self.max[i])
    }
    pub fn contains_pos(&self, x: f64, y: f64, z: f64) -> bool {
        x.is_finite() && y.is_finite() && z.is_finite() && self.contains([x.floor() as i32, y.floor() as i32, z.floor() as i32])
    }
    #[cfg(test)]
    pub fn overlaps(&self, o: &Bx) -> bool {
        (0..3).all(|i| self.min[i] <= o.max[i] && o.min[i] <= self.max[i])
    }
    pub fn valid(&self) -> bool {
        (0..3).all(|i| self.min[i] <= self.max[i])
    }
}

/// One POI's geometry: the circle mobs live in, the whole region, and the optional vault chest and altar spot.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveLayout {
    pub arena_center: Pt,
    pub arena_radius: f64,
    /// The loot vault chest (the mod places a chest there if the block is air).
    #[serde(default, alias = "vault")]
    pub chest: Option<Pt>,
    /// Where the seasonal gem altar stands, when the season has one.
    #[serde(default)]
    pub altar: Option<Pt>,
    /// The Regular and Rare Vault blocks (vanilla vaults the mod places and opens with keys).
    #[serde(default)]
    pub regular_vault: Option<Pt>,
    #[serde(default)]
    pub rare_vault: Option<Pt>,
    /// The enchanting table, for the one POI that has one.
    #[serde(default)]
    pub enchant_table: Option<Pt>,
    /// Where the wave director may put mobs: feet cells (air with solid floor below) spread through the build.
    #[serde(default)]
    pub spawn_points: Vec<Pt>,
    /// Hidden loot chests (virtual: a click loots them, they refill on a clock).
    #[serde(default)]
    pub loot_chests: Vec<LootChest>,
    pub region_min: Pt,
    pub region_max: Pt,
}

/// One tiered loot chest.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LootChest {
    pub pos: Pt,
    /// `common`, `uncommon` or `rare`.
    pub tier: String,
    #[serde(default = "LootChest::south")]
    pub facing: String,
}
impl LootChest {
    fn south() -> String {
        "south".into()
    }
}
impl WaveLayout {
    /// Geometry mistakes the loader accepts (they do not crash anything): repeated cells and shared blocks.
    pub fn audit(&self) -> Vec<String> {
        fn dup(cells: &[Pt]) -> Option<Pt> {
            cells.iter().enumerate().find(|(i, c)| cells[..*i].contains(c)).map(|(_, c)| *c)
        }
        let mut out = Vec::new();
        if let Some(c) = dup(&self.spawn_points) {
            out.push(format!("spawn point {c:?} is listed twice"));
        }
        let chests: Vec<Pt> = self.loot_chests.iter().map(|c| c.pos).collect();
        if let Some(c) = dup(&chests) {
            out.push(format!("loot chest {c:?} is listed twice"));
        }
        let singles: Vec<(&str, Pt)> = [("chest", self.chest), ("altar", self.altar), ("regular_vault", self.regular_vault), ("rare_vault", self.rare_vault), ("enchant_table", self.enchant_table)]
            .into_iter()
            .filter_map(|(n, p)| p.map(|p| (n, p)))
            .collect();
        for (i, (n, p)) in singles.iter().enumerate() {
            if let Some((m, _)) = singles[..i].iter().find(|(_, q)| q == p) {
                out.push(format!("{n} and {m} are on the same block {p:?}"));
            }
            if chests.contains(p) {
                out.push(format!("{n} {p:?} is also a loot chest"));
            }
        }
        out
    }
    pub fn region(&self) -> Bx {
        Bx { min: self.region_min, max: self.region_max }
    }
    #[cfg(test)]
    pub fn contains(&self, x: f64, y: f64, z: f64) -> bool {
        self.contains_with(x, y, z, 0.0)
    }
    /// Inside the arena circle widened by `margin` blocks (and inside the region).
    #[cfg(test)]
    pub fn contains_with(&self, x: f64, y: f64, z: f64, margin: f64) -> bool {
        let (cx, _, cz) = Temple::point(self.arena_center);
        self.region().contains_pos(x, y, z) && (x - cx).powi(2) + (z - cz).powi(2) <= (self.arena_radius + margin).powi(2)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Temple {
    pub season: String,
    pub name: String,
    pub dimension: String,
    pub waves: WaveLayout,
}
impl Temple {
    pub fn point(p: Pt) -> (f64, f64, f64) {
        (f64::from(p[0]) + 0.5, f64::from(p[1]), f64::from(p[2]) + 0.5)
    }
    pub fn region(&self) -> Bx {
        self.waves.region()
    }
    pub fn validate(&self, id: &str) -> Result<(), String> {
        let w = format!("temples.{id}");
        let bad = |m: &str| Err(format!("{w}: {m}"));
        let g = &self.waves;
        let region = g.region();
        if !self.dimension.contains(':') {
            return bad("dimension must look like minecraft:overworld");
        }
        if !region.valid() {
            return bad("region_min must be below region_max");
        }
        if !g.arena_radius.is_finite() || g.arena_radius <= 0.0 {
            return bad("arena_radius must be a positive number");
        }
        if !region.contains(g.arena_center) {
            return bad("arena_center must be inside the region");
        }
        if let Some(c) = g.chest
            && !region.contains(c)
        {
            return bad("chest must be inside the region");
        }
        if let Some(a) = g.altar
            && !region.contains(a)
        {
            return bad("altar must be inside the region");
        }
        for (what, p) in [("regular_vault", g.regular_vault), ("rare_vault", g.rare_vault), ("enchant_table", g.enchant_table)] {
            if let Some(p) = p
                && !region.contains(p)
            {
                return bad(&format!("{what} must be inside the region"));
            }
        }
        for p in &g.spawn_points {
            if !region.contains(*p) {
                return bad(&format!("spawn point {p:?} must be inside the region"));
            }
        }
        for c in &g.loot_chests {
            if !region.contains(c.pos) {
                return bad(&format!("loot chest {:?} must be inside the region", c.pos));
            }
            if !["common", "uncommon", "rare"].contains(&c.tier.as_str()) || !["north", "south", "east", "west"].contains(&c.facing.as_str()) {
                return bad(&format!("loot chest {:?}: tier common|uncommon|rare, facing north|south|east|west", c.pos));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Layout {
    pub schema: u32,
    pub temples: BTreeMap<String, Temple>,
}
impl Layout {
    pub fn parse(text: &str) -> Result<Self, String> {
        let l: Layout = toml::from_str(text).map_err(|e| format!("temples-layout.toml: {e}"))?;
        if l.schema != 1 {
            return Err("temples-layout.toml: schema must be 1".into());
        }
        for (id, t) in &l.temples {
            t.validate(id)?;
        }
        Ok(l)
    }
    /// The temple whose region holds the position.
    pub fn at(&self, dimension: &str, x: f64, y: f64, z: f64) -> Option<(&str, &Temple)> {
        self.temples
            .iter()
            .find(|(_, t)| t.dimension == dimension && t.region().contains_pos(x, y, z))
            .map(|(id, t)| (id.as_str(), t))
    }
    /// The temple of a season. The altar seasons say "fall"; the layout says "autumn".
    pub fn of_season(&self, season: &str) -> Option<(&str, &Temple)> {
        let key = |s: &str| if s == "fall" { "autumn".to_owned() } else { s.to_owned() };
        let want = key(season);
        self.temples.iter().find(|(_, t)| key(&t.season) == want).map(|(id, t)| (id.as_str(), t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn bundled() -> Layout {
        Layout::parse(include_str!("../../temples-layout.toml")).unwrap()
    }
    #[test]
    fn the_slot_17_layout_is_valid_and_gives_every_poi_two_vaults_and_autumn_the_table() {
        let l = Layout::parse(include_str!("../../layouts/slot17-temples-layout.toml")).unwrap();
        assert_eq!(l.temples.len(), 4);
        for (id, t) in &l.temples {
            let w = &t.waves;
            assert!(w.regular_vault.is_some() && w.rare_vault.is_some() && w.regular_vault != w.rare_vault, "{id} vaults");
            assert_eq!(w.enchant_table.is_some(), id == "autumn", "{id} table");
        }
        assert_eq!(l.temples["summer"].dimension, "minecraft:the_nether");
    }
    #[test]
    fn autumn_in_slot_17_has_spawn_points_tiered_chests_and_split_vaults() {
        let l = Layout::parse(include_str!("../../layouts/slot17-temples-layout.toml")).unwrap();
        let w = &l.temples["autumn"].waves;
        assert!(w.spawn_points.len() >= 24, "spread spawn points");
        let tiers = |t: &str| w.loot_chests.iter().filter(|c| c.tier == t).count();
        assert_eq!(w.loot_chests.len(), 13);
        assert_eq!((tiers("common"), tiers("uncommon"), tiers("rare")), (5, 5, 3));
        let mut cells: Vec<_> = w.loot_chests.iter().map(|c| c.pos).collect();
        cells.sort();
        cells.dedup();
        assert_eq!(cells.len(), 13, "no two chests on one cell");
        for c in &w.loot_chests {
            assert!(!w.spawn_points.contains(&c.pos), "a chest sits on a spawn point");
        }
        assert!(w.chest.is_none(), "the legacy daily chest is gone");
        let (rv, gv) = (w.rare_vault.unwrap(), w.regular_vault.unwrap());
        let d = |a: [i32; 3], b: [i32; 3]| (((a[0] - b[0]).pow(2) + (a[2] - b[2]).pow(2)) as f64).sqrt();
        assert!(d(rv, gv) > 60.0, "the vaults are far apart");
        assert!(d(rv, w.arena_center) < 40.0 && d(gv, w.arena_center) > 40.0, "rare past the arena, regular deep in the build");
    }
    #[test]
    fn spawn_points_and_chests_must_lie_in_the_region() {
        let base = include_str!("../../layouts/slot17-temples-layout.toml");
        let bad = base.replacen("spawn_points = [", "spawn_points = [\n    [0, 0, 0],", 1);
        assert!(Layout::parse(&bad).unwrap_err().contains("spawn point"));
        let bad = base.replacen("tier = \"rare\"", "tier = \"epic\"", 1);
        assert!(Layout::parse(&bad).unwrap_err().contains("tier"));
        let bad = base.replacen("[temples.autumn.waves]", "[temples.autumn.waves]\nbogus = 1", 1);
        assert!(Layout::parse(&bad).is_err());
    }
    #[test]
    fn bundled_layout_is_valid_and_has_four_disjoint_temples() {
        let l = bundled();
        for id in ["winter", "spring", "summer", "autumn"] {
            let t = &l.temples[id];
            assert_eq!(l.of_season(id).map(|(i, _)| i), Some(id));
            assert!(t.waves.arena_radius >= 10.0, "{id} arena radius");
        }
        assert_eq!(l.of_season("fall").map(|(i, _)| i), Some("autumn"), "the altar season name for autumn");
        let ids: Vec<&String> = l.temples.keys().collect();
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                let (ta, tb) = (&l.temples[*a], &l.temples[*b]);
                assert!(ta.dimension != tb.dimension || !ta.region().overlaps(&tb.region()), "{a} and {b} overlap");
            }
        }
    }
    #[test]
    fn summer_is_in_the_nether_with_a_vault() {
        let l = bundled();
        let t = &l.temples["summer"];
        assert_eq!(t.dimension, "minecraft:the_nether");
        assert_eq!(t.waves.chest, Some([437, 56, -310]));
        assert_eq!(t.waves.arena_center, [437, 55, -249]);
        assert!(t.waves.altar.is_none());
        assert!(l.temples["autumn"].waves.chest.is_some());
    }
    #[test]
    fn arena_is_a_circle_inside_the_region() {
        let t = &bundled().temples["winter"];
        let w = &t.waves;
        let (cx, cy, cz) = Temple::point(w.arena_center);
        assert!(w.contains(cx, cy, cz));
        assert!(w.contains(cx + w.arena_radius - 0.5, cy, cz));
        assert!(!w.contains(cx + w.arena_radius + 1.0, cy, cz));
        assert!(w.contains_with(cx + w.arena_radius + 1.0, cy, cz, 2.0), "the leash margin widens the circle");
        assert!(!w.contains(cx, f64::from(w.region_max[1]) + 5.0, cz), "above the region is outside");
        assert!(!w.contains(f64::NAN, cy, cz));
    }
    #[test]
    fn layout_lookup_follows_region_and_dimension() {
        let l = bundled();
        let w = &l.temples["winter"].waves;
        let (cx, cy, cz) = Temple::point(w.arena_center);
        assert_eq!(l.at("minecraft:overworld", cx, cy, cz).map(|(i, _)| i), Some("winter"));
        assert!(l.at("minecraft:the_nether", cx, cy, cz).is_none());
        assert!(l.at("minecraft:overworld", cx + 5000.0, cy, cz).is_none());
        let (sx, sy, sz) = Temple::point(l.temples["summer"].waves.arena_center);
        assert_eq!(l.at("minecraft:the_nether", sx, sy, sz).map(|(i, _)| i), Some("summer"));
        assert!(l.at("minecraft:overworld", sx, sy, sz).is_none());
    }
    #[test]
    fn broken_layouts_are_refused() {
        let text = include_str!("../../temples-layout.toml");
        assert!(Layout::parse(&text.replace("schema = 1", "schema = 2")).is_err());
        assert!(Layout::parse(&text.replacen("arena_radius = ", "arena_radius = -", 1)).unwrap_err().contains("arena_radius"));
        assert!(Layout::parse(&text.replacen("chest = [437, 56, -310]", "chest = [0, 56, 0]", 1)).unwrap_err().contains("chest"));
    }
    #[test]
    fn every_bundled_altar_and_temple_point_is_inside_1350_blocks_of_the_origin() {
        // The map is 4000x4000 (border +-2000) with a Farlands ring at 1500..2000: every POI must sit well inside both.
        let l = bundled();
        for (id, t) in &l.temples {
            let w = &t.waves;
            let mut pts: Vec<(&str, Pt)> = vec![("arena_center", w.arena_center), ("region_min", w.region_min), ("region_max", w.region_max)];
            for (n, p) in [("altar", w.altar), ("chest", w.chest), ("regular_vault", w.regular_vault), ("rare_vault", w.rare_vault), ("enchant_table", w.enchant_table)] {
                if let Some(p) = p {
                    pts.push((n, p));
                }
            }
            for (n, p) in pts {
                assert!(p[0].abs() <= 1350 && p[2].abs() <= 1350, "{id}.{n} {p:?} is outside |x|,|z| <= 1350");
            }
        }
    }
    #[test]
    fn every_layout_file_parses_and_has_no_repeated_cells() {
        for (file, text) in [
            ("temples-layout.toml", include_str!("../../temples-layout.toml")),
            ("layouts/slot17-temples-layout.toml", include_str!("../../layouts/slot17-temples-layout.toml")),
            ("layouts/autowaves-test-layout.toml", include_str!("../../layouts/autowaves-test-layout.toml")),
        ] {
            let l = Layout::parse(text).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(l.temples.keys().map(String::as_str).collect::<Vec<_>>(), vec!["autumn", "spring", "summer", "winter"], "{file}");
            for (id, t) in &l.temples {
                assert!(t.waves.audit().is_empty(), "{file} {id}: {:?}", t.waves.audit());
            }
        }
    }
    #[test]
    fn audit_finds_repeated_spawn_points_chests_and_shared_blocks() {
        let base = include_str!("../../layouts/slot17-temples-layout.toml");
        let mut l = Layout::parse(base).unwrap();
        let w = &mut l.temples.get_mut("autumn").unwrap().waves;
        let sp = w.spawn_points[0];
        w.spawn_points.push(sp);
        let c = w.loot_chests[0].clone();
        w.loot_chests.push(c);
        w.rare_vault = w.regular_vault;
        w.altar = Some(w.loot_chests[1].pos);
        let a = w.audit().join("\n");
        for want in ["spawn point", "loot chest", "rare_vault and regular_vault are on the same block", "altar"] {
            assert!(a.contains(want), "{want} missing from:\n{a}");
        }
    }
    #[test]
    fn box_math() {
        let b = Bx { min: [0, 0, 0], max: [3, 3, 3] };
        assert!(b.contains([3, 3, 3]) && !b.contains([4, 0, 0]));
        assert!(b.contains_pos(3.99, 0.0, 0.0) && !b.contains_pos(4.0, 0.0, 0.0));
    }
}
