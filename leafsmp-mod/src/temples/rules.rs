//! Temple rules that need no host calls: the player-scaled mob cap, drop rolls, kill credit,
//! the sweep verdict and the saved-entity SNBT. All unit tested.
use serde::Deserialize;

/// splitmix64: small, seedable, good enough for loot rolls.
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A float in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// An integer in `lo..=hi`.
    pub fn range(&mut self, lo: u32, hi: u32) -> u32 {
        if hi <= lo {
            return lo;
        }
        // u64: `hi - lo + 1` overflows u32 for the full range (0..=u32::MAX), and a wrapped 0 would divide by zero.
        lo + (self.next_u64() % (u64::from(hi - lo) + 1)) as u32
    }
}

/// What the temple sweep knows about one living mob.
pub struct SweepMob {
    /// Tamed, ridden or a kept kind (villagers, vexes): never swept.
    pub spared: bool,
    /// Spawned by the POI's spawner.
    pub tracked: bool,
    /// Inside the temple region.
    pub in_region: bool,
}
/// What the sweep does with a mob.
#[derive(Debug, PartialEq, Eq)]
pub enum Sweep {
    Keep,
    /// A stray: gone.
    Remove,
}
/// An event's mob is never swept (the wave poll leashes it); any other mob inside the region is a stray.
pub fn sweep_verdict(m: &SweepMob) -> Sweep {
    if m.spared || m.tracked || !m.in_region {
        Sweep::Keep
    } else {
        Sweep::Remove
    }
}

/// Where a wave mob that left the arena goes back to: `Some(home)` when the position is outside the circle
/// of `radius + margin` around `center` (flat distance), else `None`.
pub fn leash_target(center: (f64, f64), radius: f64, margin: f64, pos: (f64, f64), home: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
    let d2 = (pos.0 - center.0).powi(2) + (pos.1 - center.1).powi(2);
    (!d2.is_finite() || d2 > (radius + margin).powi(2)).then_some(home)
}

/// `n` flat positions evenly spaced on a ring `inset` blocks inside the arena edge, starting at angle `phase` (radians).
pub fn ring_points(center: (f64, f64), radius: f64, inset: f64, n: usize, phase: f64) -> Vec<(f64, f64)> {
    let r = (radius - inset).max(1.0);
    (0..n.max(1))
        .map(|i| {
            let a = phase + std::f64::consts::TAU * i as f64 / n.max(1) as f64;
            (center.0 + r * a.cos(), center.1 + r * a.sin())
        })
        .collect()
}

/// A kill a run player was credited with, waiting for the run's mob of that kind to be missed.
/// Kinds compare without their namespace.
pub fn kind_matches(a: &str, b: &str) -> bool {
    a.rsplit(':').next() == b.rsplit(':').next()
}
/// Use one unexpired kill of `kind` (a kill is good for `ttl` ticks). True if one was there.
pub fn take_kill(kills: &mut Vec<(String, u64)>, kind: &str, now: u64, ttl: u64) -> bool {
    kills.retain(|(_, at)| now.saturating_sub(*at) <= ttl);
    match kills.iter().position(|(k, _)| kind_matches(k, kind)) {
        Some(i) => {
            kills.remove(i);
            true
        }
        None => false,
    }
}

/// The mob cap of a POI with `players` in it: `base` for one player, plus half a base for each extra one, never
/// above `ceiling` times the base (a lag guard). Nobody inside: no cap at all.
pub fn mob_cap(base: u32, players: usize, ceiling: u32) -> u32 {
    if players == 0 {
        return 0;
    }
    let extra = u32::try_from(players - 1).unwrap_or(u32::MAX);
    base.saturating_add(extra.saturating_mul(base / 2)).min(base.saturating_mul(ceiling.max(1)))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RosterEntry {
    pub temple: String,
    pub key: String,
    pub kind: String,
    /// Spawn weight among the temple's ordinary mobs (a guard is never picked by weight).
    pub weight: u32,
    /// Max health; 0 keeps the vanilla value.
    pub health: f32,
    /// Melee damage attribute; 0 keeps the vanilla value.
    pub damage: f32,
    /// Speed effect level: 0 none, 1 Speed I, 2 Speed II.
    pub speed: u8,
    pub glow: bool,
    /// Explosions break no blocks and destroy no items (`LeafNoGrief`).
    pub no_grief: bool,
    pub charged: bool,
    pub name: String,
    pub scale: f32,
    /// XP orb value in percent of vanilla (`LeafXpPercent`); 0 uses the global setting.
    pub xp_percent: u8,
    /// Item held in the main hand (strays need a bow).
    pub mainhand: String,
    /// Item worn on the head (a pumpkin for a scarecrow); never dropped. Ignored when `fire_resistant` gives
    /// a zombie or skeleton its sun-proof helmet.
    pub head: String,
    /// Fire Resistance (fire, lava and blaze fireballs do nothing); a zombie also gets a sun-proof helmet.
    pub fire_resistant: bool,
    /// Extra saved-entity SNBT entries, e.g. `RabbitType:99` for a killer rabbit.
    pub extra: String,
    /// Guard mobs: this many stay alive (not counted in the cap) and a dead one comes back after
    /// `respawn_seconds`. 0 is an ordinary mob.
    pub guard: u32,
    pub respawn_seconds: u64,
    /// Blocks around the arena center a guard spawns within.
    pub spread: f64,
    /// Keep the mob's vanilla loot (villagers, iron golems); other mobs drop only the `[[temples.drops]]`.
    pub vanilla_loot: bool,
}
impl Default for RosterEntry {
    fn default() -> Self {
        Self {
            temple: "winter".into(),
            key: String::new(),
            kind: String::new(),
            weight: 1,
            health: 0.0,
            damage: 0.0,
            speed: 0,
            glow: false,
            no_grief: false,
            charged: false,
            name: String::new(),
            scale: 1.0,
            xp_percent: 0,
            mainhand: String::new(),
            head: String::new(),
            fire_resistant: false,
            extra: String::new(),
            guard: 0,
            respawn_seconds: 300,
            spread: 6.0,
            vanilla_loot: false,
        }
    }
}

/// Weighted pick among a temple's ordinary (non-guard) entries.
pub fn pick_roster<'a>(roster: &'a [RosterEntry], temple: &str, rng: &mut Rng) -> Option<&'a RosterEntry> {
    let pool: Vec<&RosterEntry> = roster.iter().filter(|e| e.temple == temple && e.weight > 0 && e.guard == 0).collect();
    let total: u64 = pool.iter().map(|e| u64::from(e.weight)).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.next_u64() % total;
    for e in &pool {
        if roll < u64::from(e.weight) {
            return Some(e);
        }
        roll -= u64::from(e.weight);
    }
    None
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DropEntry {
    pub temple: String,
    /// Roster key the drop belongs to, `vault` for the loot chest, or `*` for every mob of the temple.
    pub from: String,
    pub item: String,
    /// Extra components as SNBT map entries (`"minecraft:enchantments":{"minecraft:power":3}`).
    pub components: String,
    pub name: String,
    pub min: u32,
    pub max: u32,
    pub chance: f64,
}
impl Default for DropEntry {
    fn default() -> Self {
        Self { temple: "winter".into(), from: "*".into(), item: String::new(), components: String::new(), name: String::new(), min: 1, max: 1, chance: 1.0 }
    }
}
/// One rolled drop, ready to build into a stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Rolled {
    pub item: String,
    pub count: u32,
    pub components: String,
    pub name: String,
}
impl From<&DropEntry> for Rolled {
    fn from(d: &DropEntry) -> Self {
        Self { item: d.item.clone(), count: 1, components: d.components.clone(), name: d.name.clone() }
    }
}

/// Roll every entry of a temple that applies to `from` (a roster key, or `vault`); `*` entries apply to mobs only.
pub fn roll_drops(table: &[DropEntry], temple: &str, from: &str, rng: &mut Rng) -> Vec<Rolled> {
    let mut out = Vec::new();
    for d in table.iter().filter(|d| d.temple == temple && (d.from == from || d.from == "*" && from != "vault")) {
        if d.chance >= 1.0 || rng.unit() < d.chance {
            let mut r = Rolled::from(d);
            r.count = rng.range(d.min, d.max).max(1);
            out.push(r);
        }
    }
    out
}

/// ItemStack.CODEC SNBT of a drop. Plain on purpose: no per-stack tag, so drops of one kind stack.
pub fn stack_snbt(r: &Rolled) -> String {
    let mut parts = Vec::new();
    if !r.name.is_empty() {
        parts.push(format!(r#""minecraft:custom_name":{{text:{},italic:0b}}"#, serde_json::to_string(&r.name).expect("string serialization")));
    }
    if !r.components.trim().is_empty() {
        parts.push(r.components.trim().trim_start_matches(',').to_owned());
    }
    if parts.is_empty() {
        format!(r#"{{id:"{}",count:{}}}"#, r.item, r.count)
    } else {
        format!(r#"{{id:"{}",count:{},components:{{{}}}}}"#, r.item, r.count, parts.join(","))
    }
}

/// `H:MM:SS` for a countdown.
pub fn fmt_countdown(s: u64) -> String {
    format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}


/// The four ints of a random UUID (version 4 bits set).
pub fn uuid_ints(rng: &mut Rng) -> [i32; 4] {
    let (a, b) = (rng.next_u64(), rng.next_u64());
    let a = (a & !0xF000) | 0x4000;
    let b = (b & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000;
    [(a >> 32) as u32 as i32, a as u32 as i32, (b >> 32) as u32 as i32, b as u32 as i32]
}
/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` for the ints of a UUID.
/// The ints of a `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` UUID (the inverse of `uuid_text`).
pub fn uuid_parse(t: &str) -> Option<[i32; 4]> {
    let h: String = t.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 || !h.is_ascii() {
        return None;
    }
    let mut out = [0i32; 4];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u32::from_str_radix(&h[i * 8..i * 8 + 8], 16).ok()? as i32;
    }
    Some(out)
}
pub fn uuid_text(u: [i32; 4]) -> String {
    let [a, b, c, d] = u.map(|v| v as u32);
    format!("{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}", b >> 16, b & 0xFFFF, c >> 16, c & 0xFFFF)
}
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '"' | '\\' | '\'' | '\n')).collect()
}
/// Saved-entity SNBT for a temple mob. `attrs` are extra attribute bases
/// (`minecraft:scale`, ...); the entry's own health, damage and scale are added.
pub fn mob_snbt(e: &RosterEntry, uuid: [i32; 4], xp_percent: u8, attrs: &[(&str, f64)]) -> String {
    mob_snbt_ex(e, uuid, xp_percent, attrs, false, None)
}
/// `mob_snbt` with a forced `Glowing` flag and a current health (for putting a living mob back as itself).
pub fn mob_snbt_ex(e: &RosterEntry, uuid: [i32; 4], xp_percent: u8, attrs: &[(&str, f64)], glow: bool, health: Option<f32>) -> String {
    let mut s = format!(
        "{{id:\"{}\",UUID:[I;{},{},{},{}],PersistenceRequired:1b{},LeafXpPercent:{}",
        e.kind,
        uuid[0],
        uuid[1],
        uuid[2],
        uuid[3],
        if e.vanilla_loot { "" } else { ",LeafNoLoot:1b" },
        if e.xp_percent > 0 { e.xp_percent } else { xp_percent }
    );
    if !e.name.is_empty() {
        s += &format!(",CustomName:\"{}\",CustomNameVisible:1b", clean(&e.name));
    }
    if e.glow || glow {
        s += ",Glowing:1b";
    }
    if e.charged {
        s += ",powered:1b";
    }
    if e.fire_resistant {
        s += ",LeafNoBurn:1b";
    }
    if e.no_grief {
        s += ",LeafNoGrief:1b";
    }
    let mut list: Vec<(String, f64)> = attrs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
    if e.health > 0.0 {
        list.push(("minecraft:max_health".into(), f64::from(e.health)));
        s += &format!(",Health:{:.1}f", health.map_or(e.health, |h| h.clamp(0.5, e.health)));
    } else if let Some(h) = health {
        s += &format!(",Health:{:.1}f", h.max(0.5));
    }
    if e.damage > 0.0 {
        list.push(("minecraft:attack_damage".into(), f64::from(e.damage)));
    }
    if (e.scale - 1.0).abs() > f32::EPSILON && e.scale > 0.0 {
        list.push(("minecraft:scale".into(), f64::from(e.scale)));
    }
    if !list.is_empty() {
        let items: Vec<String> = list.iter().map(|(k, v)| format!("{{id:\"{k}\",base:{v:.3}d}}")).collect();
        s += &format!(",attributes:[{}]", items.join(","));
    }
    let mut effects = Vec::new();
    if e.speed > 0 {
        effects.push(format!("{{id:\"minecraft:speed\",amplifier:{}b,duration:2000000,show_particles:0b}}", e.speed - 1));
    }
    if e.fire_resistant {
        effects.push("{id:\"minecraft:fire_resistance\",duration:2000000,show_particles:0b}".to_owned());
    }
    if !effects.is_empty() {
        s += &format!(",active_effects:[{}]", effects.join(","));
    }
    if !e.extra.trim().is_empty() {
        s += &format!(",{}", e.extra.trim().trim_start_matches(','));
    }
    // Fire resistance alone leaves a zombie on fire all day (flames, no damage). An unbreakable helmet that never
    // drops stops the sun from lighting it at all.
    let mut gear = Vec::new();
    if !e.mainhand.is_empty() {
        gear.push(format!("mainhand:{{id:\"{}\",count:1}}", clean(&e.mainhand)));
    }
    let sunburns = e.fire_resistant && ["zombie", "zombie_villager", "skeleton", "drowned"].iter().any(|k| e.kind == format!("minecraft:{k}"));
    if sunburns {
        gear.push("head:{id:\"minecraft:iron_helmet\",count:1,components:{\"minecraft:unbreakable\":{}}}".to_owned());
    } else if !e.head.is_empty() {
        gear.push(format!("head:{{id:\"{}\",count:1}}", clean(&e.head)));
    }
    if !gear.is_empty() {
        s += &format!(",equipment:{{{}}}", gear.join(","));
        if sunburns || !e.head.is_empty() {
            s += ",drop_chances:{head:0.0f}";
        }
    }
    s + "}"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mob(spared: bool, tracked: bool, in_region: bool) -> SweepMob {
        SweepMob { spared, tracked, in_region }
    }
    fn entry(key: &str, kind: &str, weight: u32) -> RosterEntry {
        RosterEntry { key: key.into(), kind: kind.into(), weight, ..RosterEntry::default() }
    }
    #[test]
    fn the_cap_grows_by_half_a_base_per_extra_player_up_to_three_bases() {
        let spring: Vec<u32> = (1..=7).map(|n| mob_cap(12, n, 3)).collect();
        assert_eq!(spring, vec![12, 18, 24, 30, 36, 36, 36]);
        assert_eq!((1..=6).map(|n| mob_cap(10, n, 3)).collect::<Vec<_>>(), vec![10, 15, 20, 25, 30, 30]);
        assert_eq!((1..=7).map(|n| mob_cap(8, n, 3)).collect::<Vec<_>>(), vec![8, 12, 16, 20, 24, 24, 24]);
        assert_eq!(mob_cap(12, 0, 3), 0, "nobody inside: nothing spawns");
        assert_eq!(mob_cap(12, 1000, 3), 36);
    }
    #[test]
    fn sweep_removes_strays_and_spares_the_spawners_mobs() {
        assert_eq!(sweep_verdict(&mob(false, false, true)), Sweep::Remove);
        assert_eq!(sweep_verdict(&mob(false, false, false)), Sweep::Keep);
        assert_eq!(sweep_verdict(&mob(false, true, true)), Sweep::Keep);
        assert_eq!(sweep_verdict(&mob(false, true, false)), Sweep::Keep);
        assert_eq!(sweep_verdict(&mob(true, false, true)), Sweep::Keep);
    }
    #[test]
    fn a_mob_outside_the_arena_circle_goes_home() {
        let home = (10.5, 67.0, 3.5);
        assert_eq!(leash_target((0.0, 0.0), 25.0, 2.0, (26.0, 0.0), home), None, "inside the margin");
        assert_eq!(leash_target((0.0, 0.0), 25.0, 2.0, (27.5, 0.0), home), Some(home));
        assert_eq!(leash_target((0.0, 0.0), 25.0, 2.0, (0.0, -30.0), home), Some(home));
        assert_eq!(leash_target((0.0, 0.0), 25.0, 2.0, (f64::NAN, 0.0), home), Some(home), "a broken position is pulled back");
    }
    #[test]
    fn ring_points_sit_inside_the_edge() {
        let pts = ring_points((100.0, -50.0), 25.0, 3.0, 8, 0.0);
        assert_eq!(pts.len(), 8);
        for (x, z) in pts {
            let d = ((x - 100.0).powi(2) + (z + 50.0).powi(2)).sqrt();
            assert!((d - 22.0).abs() < 1e-9);
        }
    }
    #[test]
    fn kills_are_used_once_and_expire() {
        let mut kills = vec![("minecraft:zombie".to_owned(), 100)];
        assert!(!take_kill(&mut kills, "minecraft:blaze", 110, 400));
        assert!(take_kill(&mut kills, "zombie", 110, 400));
        assert!(!take_kill(&mut kills, "minecraft:zombie", 110, 400), "used once");
        kills.push(("minecraft:zombie".to_owned(), 100));
        assert!(!take_kill(&mut kills, "minecraft:zombie", 1000, 400), "expired");
    }
    #[test]
    fn rng_is_deterministic_and_in_range() {
        let (mut a, mut b) = (Rng(7), Rng(7));
        for _ in 0..50 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut r = Rng(1);
        for _ in 0..200 {
            assert!((1..=3).contains(&r.range(1, 3)));
            assert!((0.0..1.0).contains(&r.unit()));
        }
    }
    #[test]
    fn roster_pick_skips_guards_and_other_temples() {
        let mut guard = entry("golem", "minecraft:iron_golem", 100);
        guard.guard = 2;
        guard.temple = "spring".into();
        let mut other = entry("blaze", "minecraft:blaze", 100);
        other.temple = "summer".into();
        let mut zombie = entry("zombie", "minecraft:zombie", 1);
        zombie.temple = "spring".into();
        let roster = vec![guard, other, zombie];
        let mut rng = Rng(3);
        for _ in 0..50 {
            assert_eq!(pick_roster(&roster, "spring", &mut rng).map(|e| e.key.as_str()), Some("zombie"));
        }
        assert!(pick_roster(&roster, "autumn", &mut rng).is_none());
    }
    #[test]
    fn drops_follow_chance_source_and_the_vault_is_separate() {
        let d = |from: &str, item: &str, min, max, chance| DropEntry { temple: "spring".into(), from: from.into(), item: item.into(), min, max, chance, ..DropEntry::default() };
        let table = vec![d("iron_zombie", "minecraft:iron_ingot", 1, 3, 1.0), d("*", "minecraft:feather", 1, 1, 1.0), d("vault", "minecraft:tnt", 4, 4, 1.0), d("iron_zombie", "minecraft:iron_block", 1, 1, 0.0)];
        let mut rng = Rng(9);
        let mob_drops = roll_drops(&table, "spring", "iron_zombie", &mut rng);
        assert_eq!(mob_drops.iter().map(|r| r.item.as_str()).collect::<Vec<_>>(), vec!["minecraft:iron_ingot", "minecraft:feather"]);
        assert!((1..=3).contains(&mob_drops[0].count));
        let vault = roll_drops(&table, "spring", "vault", &mut rng);
        assert_eq!(vault.len(), 1);
        assert_eq!((vault[0].item.as_str(), vault[0].count), ("minecraft:tnt", 4));
        assert!(roll_drops(&table, "winter", "iron_zombie", &mut rng).is_empty());
    }
    #[test]
    fn rare_drop_rates_converge() {
        let table = vec![DropEntry { temple: "spring".into(), from: "z".into(), item: "minecraft:iron_block".into(), chance: 0.05, ..DropEntry::default() }];
        let mut rng = Rng(42);
        let hits = (0..20_000).filter(|_| !roll_drops(&table, "spring", "z", &mut rng).is_empty()).count();
        assert!((800..1200).contains(&hits), "{hits} hits of 20000 at 5%");
    }
    #[test]
    fn stacks_are_plain_so_drops_stack() {
        let r = Rolled { item: "minecraft:iron_ingot".into(), count: 2, components: String::new(), name: String::new() };
        assert_eq!(stack_snbt(&r), r#"{id:"minecraft:iron_ingot",count:2}"#);
        let book = Rolled { item: "minecraft:enchanted_book".into(), count: 1, components: r#""minecraft:stored_enchantments":{"minecraft:swift_sneak":3}"#.into(), name: String::new() };
        assert!(stack_snbt(&book).contains(r#"components:{"minecraft:stored_enchantments":{"minecraft:swift_sneak":3}}"#));
    }
    #[test]
    fn countdowns_read_hours_minutes_seconds() {
        assert_eq!(fmt_countdown(0), "0:00:00");
        assert_eq!(fmt_countdown(48 * 3600 - 1), "47:59:59");
    }
    #[test]
    fn uuids_are_well_formed() {
        let mut rng = Rng(5);
        let t = uuid_text(uuid_ints(&mut rng));
        assert_eq!(t.len(), 36);
        assert_eq!(t.matches('-').count(), 4);
        assert_eq!(&t[14..15], "4", "version 4");
    }
    #[test]
    fn iron_zombie_snbt_has_health_name_and_no_vanilla_loot() {
        let e = RosterEntry { key: "iron_zombie".into(), kind: "minecraft:zombie".into(), health: 30.0, name: "Iron Zombie".into(), fire_resistant: true, ..RosterEntry::default() };
        let s = mob_snbt(&e, [1, 2, 3, 4], 25, &[]);
        assert!(s.contains("LeafNoLoot:1b") && s.contains("minecraft:max_health") && s.contains("Health:30.0f"), "{s}");
        assert!(s.contains("CustomName:\"Iron Zombie\"") && s.contains("fire_resistance"), "{s}");
        assert!(s.contains("head:{id:\"minecraft:iron_helmet\"") && s.contains("minecraft:unbreakable") && s.contains("drop_chances:{head:0.0f}"), "no sun-proof helmet: {s}");
        let piglin = RosterEntry { kind: "minecraft:piglin".into(), mainhand: "minecraft:golden_sword".into(), fire_resistant: true, ..RosterEntry::default() };
        let t = mob_snbt(&piglin, [1, 2, 3, 4], 25, &[]);
        assert!(t.contains("equipment:{mainhand:{id:\"minecraft:golden_sword\",count:1}}") && !t.contains("helmet"), "{t}");
        assert!(t.contains("LeafNoBurn:1b"), "fire-resistant piglins are also kept extinguished: {t}");
    }
    #[test]
    fn guards_keep_vanilla_loot_and_extras_are_added() {
        let e = RosterEntry { key: "golem".into(), kind: "minecraft:iron_golem".into(), guard: 2, vanilla_loot: true, ..RosterEntry::default() };
        assert!(!mob_snbt(&e, [1, 2, 3, 4], 25, &[]).contains("LeafNoLoot"));
        let rabbit = RosterEntry { kind: "minecraft:rabbit".into(), extra: "RabbitType:99".into(), speed: 2, ..RosterEntry::default() };
        let s = mob_snbt(&rabbit, [1, 2, 3, 4], 25, &[]);
        assert!(s.contains(",RabbitType:99") && s.contains("minecraft:speed"), "{s}");
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    #[test]
    fn range_covers_the_full_u32_span_without_overflow() {
        // `hi - lo + 1` used to overflow u32 here (a panic in debug, a modulo by zero in release).
        let mut rng = Rng(7);
        for _ in 0..64 {
            let _ = rng.range(0, u32::MAX);
            let v = rng.range(u32::MAX - 1, u32::MAX);
            assert!(v >= u32::MAX - 1);
        }
    }
    #[test]
    fn range_with_an_empty_or_reversed_span_gives_lo() {
        let mut rng = Rng(1);
        assert_eq!(rng.range(5, 5), 5);
        assert_eq!(rng.range(9, 3), 9);
        assert_eq!(rng.range(0, 0), 0);
    }
    #[test]
    fn range_hits_both_ends_and_nothing_outside() {
        let mut rng = Rng(42);
        let mut seen = [false; 4];
        for _ in 0..2000 {
            let v = rng.range(3, 6);
            assert!((3..=6).contains(&v));
            seen[(v - 3) as usize] = true;
        }
        assert_eq!(seen, [true; 4]);
    }
    #[test]
    fn unit_stays_in_zero_to_one() {
        let mut rng = Rng(u64::MAX);
        for _ in 0..10_000 {
            let u = rng.unit();
            assert!((0.0..1.0).contains(&u), "{u}");
        }
    }
    #[test]
    fn mob_cap_saturates_for_absurd_player_counts() {
        assert_eq!(mob_cap(10, 0, 3), 0);
        assert_eq!(mob_cap(10, 1, 3), 10);
        assert_eq!(mob_cap(10, usize::MAX, 3), 30);
        assert_eq!(mob_cap(u32::MAX, 5, 10), u32::MAX);
        // A ceiling of 0 is treated as 1: never a cap below the base.
        assert_eq!(mob_cap(8, 4, 0), 8);
    }
    #[test]
    fn take_kill_keeps_a_credit_exactly_ttl_old_and_drops_older_ones() {
        let mut kills = vec![("minecraft:zombie".to_owned(), 100)];
        assert!(take_kill(&mut kills, "minecraft:zombie", 160, 60), "60 ticks old with ttl 60 still counts");
        let mut kills = vec![("minecraft:zombie".to_owned(), 100)];
        assert!(!take_kill(&mut kills, "minecraft:zombie", 161, 60));
        assert!(kills.is_empty(), "expired credits are pruned");
        // Credits are single use.
        let mut kills = vec![("minecraft:zombie".to_owned(), 100)];
        assert!(take_kill(&mut kills, "minecraft:zombie", 100, 60));
        assert!(!take_kill(&mut kills, "minecraft:zombie", 100, 60));
    }
    #[test]
    fn pick_roster_never_picks_guards_or_zero_weights() {
        let mut a = RosterEntry { temple: "winter".into(), key: "a".into(), kind: "minecraft:zombie".into(), weight: 0, ..RosterEntry::default() };
        let b = RosterEntry { temple: "winter".into(), key: "b".into(), kind: "minecraft:zombie".into(), weight: 5, guard: 1, respawn_seconds: 5, ..RosterEntry::default() };
        let mut rng = Rng(3);
        assert!(pick_roster(&[a.clone(), b.clone()], "winter", &mut rng).is_none());
        a.weight = u32::MAX;
        let c = RosterEntry { key: "c".into(), weight: u32::MAX, ..a.clone() };
        // Weights summed in u64: two u32::MAX weights must not overflow.
        let pool = [a.clone(), b.clone(), c];
        for _ in 0..50 {
            let k = &pick_roster(&pool, "winter", &mut rng).unwrap().key;
            assert!(k == "a" || k == "c");
        }
        assert!(pick_roster(&[a], "summer", &mut rng).is_none(), "other temples' rows never count");
    }
    #[test]
    fn roll_drops_counts_are_at_least_one_and_vault_ignores_wildcards() {
        let table = vec![
            DropEntry { item: "minecraft:bone".into(), min: 0, max: 0, ..DropEntry::default() },
            DropEntry { item: "minecraft:stick".into(), from: "vault".into(), ..DropEntry::default() },
            DropEntry { item: "minecraft:arrow".into(), chance: 0.0, ..DropEntry::default() },
        ];
        let mut rng = Rng(9);
        let mob = roll_drops(&table, "winter", "zombie", &mut rng);
        assert_eq!(mob.iter().map(|r| (r.item.as_str(), r.count)).collect::<Vec<_>>(), [("minecraft:bone", 1)]);
        let vault = roll_drops(&table, "winter", "vault", &mut rng);
        assert_eq!(vault.iter().map(|r| r.item.as_str()).collect::<Vec<_>>(), ["minecraft:stick"]);
    }
    #[test]
    fn uuid_text_and_parse_round_trip_including_sign_bits() {
        let mut rng = Rng(11);
        for _ in 0..100 {
            let u = uuid_ints(&mut rng);
            assert_eq!(uuid_parse(&uuid_text(u)), Some(u));
        }
        let edge = [i32::MIN, -1, 0, i32::MAX];
        assert_eq!(uuid_parse(&uuid_text(edge)), Some(edge));
        assert_eq!(uuid_parse("not-a-uuid"), None);
        assert_eq!(uuid_parse("zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz"), None);
        assert_eq!(uuid_parse("éééééééééééééééé"), None, "non-ASCII must not panic on byte slicing");
    }
    #[test]
    fn countdown_formats_hours_past_a_day() {
        assert_eq!(fmt_countdown(0), "0:00:00");
        assert_eq!(fmt_countdown(59), "0:00:59");
        assert_eq!(fmt_countdown(3600), "1:00:00");
        assert_eq!(fmt_countdown(90_061), "25:01:01");
    }
}
