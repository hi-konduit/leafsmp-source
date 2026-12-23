//! `[temples]` in config.toml and the saved temple state.
use super::keys::{Exclusive, Keys, Netherite, VaultLoot};
use super::rules::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BUNDLED: &str = include_str!("defaults.toml");

/// The wave director (`[temples.director]`): how a POI with `[[temples.wave]]` rows runs its always-on waves.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Director {
    /// After the last wave is cleared the POI rests a random time in this range, then starts again at wave 1.
    pub break_min_seconds: u64,
    pub break_max_seconds: u64,
    /// Pause between a cleared wave and the next one.
    pub wave_gap_seconds: u64,
    /// With nobody inside this long the wave mobs are removed and the POI goes back to wave 1.
    pub empty_reset_seconds: u64,
    /// Never more than this many wave mobs alive at once (the rest of a wave waits in a queue).
    pub max_alive: u32,
    /// Each player beyond the first adds this percent of every wave's mobs.
    pub extra_player_percent: u32,
    /// Most mobs spawned per spawn attempt.
    pub burst: u32,
    /// A wave still not cleared after this long has its stragglers removed and counts as cleared.
    pub wave_timeout_seconds: u64,
    /// Spawn points nearer than this to every player, or further than `max_distance` from all, are not used.
    pub min_distance: f64,
    pub max_distance: f64,
    /// While the POI's gem altar is active its waves are this percent as big (still capped by `max_alive`).
    pub overcharge_percent: u32,
    /// Wave mobs hunt: they get a long follow range and, when stuck or idle and far away, are nudged or warped nearer.
    pub hunt: bool,
    /// The `follow_range` attribute wave mobs spawn with (vanilla zombies use 35). Mobs notice players this far away.
    pub follow_range: f64,
    /// Seconds between a mob's re-targeting (the nearest player inside the POI) and its stuck check.
    pub retarget_seconds: u64,
    /// A mob that got less than `stuck_move` blocks closer to the nearest player since its last check counts as stuck or idle.
    pub stuck_move: f64,
    /// Stuck mobs nearer than this to a player are left to fight; farther ones are nudged toward the player.
    pub hunt_near: f64,
    /// A nudge puts the mob this many blocks closer to its target (onto a free floor cell inside the region).
    pub nudge_blocks: f64,
    /// A stuck mob farther than this from its target (or one a nudge cannot move) is put at a valid spawn point near players.
    pub warp_distance: f64,
    /// Ranged mobs and witches stop being hunted once they are within `ranged_range` of a player.
    pub ranged_kinds: Vec<String>,
    pub ranged_range: f64,
    /// Flying kinds are nudged through the air (same height) when no floor is found under the nudge.
    pub flying_kinds: Vec<String>,
    /// Every this many seconds all living wave mobs glow for `glow_seconds`, so stragglers can be found. 0 = off.
    pub glow_every_seconds: u64,
    pub glow_seconds: u64,
}
impl Default for Director {
    fn default() -> Self {
        Self { break_min_seconds: 30, break_max_seconds: 60, wave_gap_seconds: 4, empty_reset_seconds: 10, max_alive: 30, extra_player_percent: 50, burst: 4, wave_timeout_seconds: 360, min_distance: 9.0, max_distance: 48.0, overcharge_percent: 150,
            hunt: true,
            follow_range: 48.0,
            retarget_seconds: 3,
            stuck_move: 1.0,
            hunt_near: 6.0,
            nudge_blocks: 8.0,
            warp_distance: 40.0,
            ranged_kinds: ["minecraft:skeleton", "minecraft:stray", "minecraft:bogged", "minecraft:witch", "minecraft:pillager", "minecraft:evoker", "minecraft:blaze", "minecraft:ghast", "minecraft:breeze"].map(String::from).to_vec(),
            ranged_range: 14.0,
            flying_kinds: ["minecraft:vex", "minecraft:blaze", "minecraft:ghast", "minecraft:phantom", "minecraft:breeze"].map(String::from).to_vec(),
            glow_every_seconds: 30,
            glow_seconds: 5,
        }
    }
}

/// One mob group of a wave.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveMob {
    /// A roster key of the wave's POI.
    pub key: String,
    pub count: u32,
    /// A boss or other one-of-a-kind group: it spawns `count` mobs (at least 1, at most `count`) however many
    /// players are inside and whatever the altar overcharge, so a group never brings two Rime Kings.
    #[serde(default)]
    pub unique: bool,
}
/// One wave of a POI: `[[temples.wave]]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WaveDef {
    pub temple: String,
    /// 1, 2, 3 ... without gaps.
    pub number: u32,
    pub title: String,
    pub mobs: Vec<WaveMob>,
}
impl Default for WaveDef {
    fn default() -> Self {
        Self { temple: String::new(), number: 1, title: String::new(), mobs: Vec::new() }
    }
}

/// The tiered loot chests (`[temples.chests]`).
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChestCfg {
    /// Minutes between restocks; every chest of the POI is refilled at once. 0 turns the chests off.
    pub restock_minutes: u64,
    /// Said to players inside the POI, and broadcast to the server, at each restock.
    pub restock_message: String,
    pub restock_broadcast: String,
    /// Item rolls per chest: [min, max] for each tier.
    pub common_rolls: [u32; 2],
    pub uncommon_rolls: [u32; 2],
    pub rare_rolls: [u32; 2],
    /// Floating labels above the loot chests (text on an invisible marker armor stand).
    pub labels: bool,
    /// How long "Empty" shows after a chest is looted, before the refill countdown takes over.
    pub empty_seconds: u64,
    /// Label texts (legacy `§` colors). `{time}` is mm:ss to the restock.
    pub label_ready: String,
    pub label_empty: String,
    pub label_refill: String,
    /// Height of the label above the chest block's floor, in blocks.
    pub label_height: f64,
    /// Labels are put up again this often while someone is inside the POI (6x as long when nobody is), even when
    /// their text did not change, so one an admin killed or a chunk lost comes back.
    pub label_refresh_seconds: u64,
}
impl Default for ChestCfg {
    fn default() -> Self {
        Self {
            restock_minutes: 25,
            restock_message: "{poi} has restocked!".into(),
            restock_broadcast: "{poi} has restocked its hidden chests!".into(),
            common_rolls: [2, 3],
            uncommon_rolls: [2, 4],
            rare_rolls: [3, 4],
            labels: true,
            empty_seconds: 4,
            label_ready: "§aLoot me!".into(),
            label_empty: "§7Empty".into(),
            label_refill: "§eRefills in {time}".into(),
            label_height: 1.1,
            label_refresh_seconds: 10,
        }
    }
}

/// One POI: its mob base, what it is for and what the entry hint says.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Poi {
    /// The layout's temple id (`spring`, `summer`, `autumn`, `winter`).
    pub id: String,
    /// Mobs for one player; each extra player adds half of it, up to `cap_ceiling` times the base.
    pub base: u32,
    pub difficulty: String,
    pub resource: String,
    /// Shown after the POI's name when a player steps in.
    pub hint: String,
    /// What it drops, for the guide page.
    pub loot: String,
    /// Hours between loot-chest restocks; 0 means the POI has no vault.
    pub restock_hours: u64,
    /// Players may place the `combat_items` here and they are cleaned up after a while.
    pub combat: bool,
    /// Entity kind that spawns once for each vault restock (none when empty).
    pub restock_boss: String,
}
impl Default for Poi {
    fn default() -> Self {
        Self { id: String::new(), base: 10, difficulty: String::new(), resource: String::new(), hint: String::new(), loot: String::new(), restock_hours: 0, combat: false, restock_boss: String::new() }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Temples {
    pub enabled: bool,
    /// Ticks between scans of players.
    pub scan_ticks: u64,
    /// Ticks between polls of the spawned mobs (kills, leash).
    pub poll_ticks: u64,
    /// Ticks between spawn attempts of a POI with a player inside, and the most mobs per attempt.
    pub spawn_ticks: u64,
    pub spawn_burst: u32,
    /// A POI's mobs go once nobody has been inside this many seconds.
    pub empty_despawn_seconds: u64,
    /// The cap never exceeds this many times the POI's base.
    pub cap_ceiling: u32,
    pub spawn_inset: f64,
    /// A mob this many blocks outside the arena circle is teleported back to where it spawned.
    pub leash_margin: f64,
    /// Blocks above and below the arena center a spawn point looks for solid ground.
    pub spawn_search_up: i32,
    pub spawn_search_down: i32,
    /// A kill credited to a player is good for this many seconds for the missing mob of that kind.
    pub kill_credit_seconds: u64,
    /// A mob unseen this many seconds with a player within `vanish_radius` of where it was last seen is dead
    /// (it blew up or died to another mob): no drops.
    pub vanish_seconds: u64,
    pub vanish_radius: f64,
    /// A mob unseen this many seconds with nobody near is written off: no drops.
    pub lost_seconds: u64,
    pub xp_percent: u8,
    /// Seconds after the first combat block or item is used until they are cleared.
    pub combat_cleanup_seconds: u64,
    /// A `restock_boss` goes once its POI has been empty this many seconds.
    pub boss_empty_seconds: u64,
    /// Minutes between auto-repair passes that put the structure back as built; 0 turns it off.
    pub repair_minutes: u64,
    /// Blocks checked per tick during a repair pass.
    pub repair_per_tick: u32,
    /// Self-repair from the saved "golden" snapshots (`/leaf poi snapshot`): minutes between passes that put back
    /// every block that differs from the snapshot; 0 turns it off.
    pub mend_minutes: u64,
    /// Blocks compared per tick during a self-repair pass (and while a snapshot is taken).
    pub mend_per_tick: u32,
    /// Blocks put back per tick; the rest wait for the next tick.
    pub mend_sets_per_tick: u32,
    /// Players within this many blocks of a POI's mended blocks get a short message (0 = none).
    pub mend_notify_radius: f64,
    /// Short item ids a player may place or use in a POI with `combat = true`.
    pub combat_items: Vec<String>,
    pub poi: Vec<Poi>,
    pub roster: Vec<RosterEntry>,
    pub drops: Vec<DropEntry>,
    /// Key drops (30% regular, 2% rare by default).
    pub keys: Keys,
    /// Items, enchantments and blocks only one POI may give.
    pub exclusive: Exclusive,
    /// The Summer netherite event.
    pub netherite: Netherite,
    /// What the Regular and Rare Vaults of each POI roll.
    pub vault_loot: Vec<VaultLoot>,
    pub director: Director,
    /// The waves of the POIs that run the director.
    pub wave: Vec<WaveDef>,
    pub chests: ChestCfg,
    /// What the hidden loot chests roll (tier `common`, `uncommon` or `rare`).
    pub chest_loot: Vec<VaultLoot>,
}
impl Default for Temples {
    fn default() -> Self {
        Self {
            enabled: true,
            scan_ticks: 10,
            poll_ticks: 10,
            spawn_ticks: 20,
            spawn_burst: 2,
            empty_despawn_seconds: 60,
            cap_ceiling: 3,
            spawn_inset: 3.0,
            leash_margin: 2.0,
            spawn_search_up: 4,
            spawn_search_down: 10,
            kill_credit_seconds: 20,
            vanish_seconds: 10,
            vanish_radius: 32.0,
            lost_seconds: 60,
            xp_percent: 25,
            combat_cleanup_seconds: 180,
            boss_empty_seconds: 1800,
            repair_minutes: 3,
            repair_per_tick: 4000,
            mend_minutes: 15,
            mend_per_tick: 4000,
            mend_sets_per_tick: 64,
            mend_notify_radius: 48.0,
            combat_items: Vec::new(),
            poi: Vec::new(),
            roster: Vec::new(),
            drops: Vec::new(),
            keys: Keys::default(),
            exclusive: Exclusive::default(),
            netherite: Netherite::default(),
            vault_loot: Vec::new(),
            director: Director::default(),
            wave: Vec::new(),
            chests: ChestCfg::default(),
            chest_loot: Vec::new(),
        }
    }
}
#[derive(Deserialize)]
struct Wrapper {
    temples: Temples,
}
impl Temples {
    /// The values a config without `[temples]` gets.
    pub fn bundled() -> Self {
        toml::from_str::<Wrapper>(BUNDLED).expect("bundled temples defaults parse").temples
    }
    /// A section that leaves the lists out keeps the bundled ones.
    pub fn fill_defaults(&mut self) {
        let b = Self::bundled();
        if self.poi.is_empty() {
            self.poi = b.poi;
        }
        if self.roster.is_empty() {
            self.roster = b.roster;
        }
        if self.drops.is_empty() {
            self.drops = b.drops;
        }
        if self.combat_items.is_empty() {
            self.combat_items = b.combat_items;
        }
        if self.vault_loot.is_empty() {
            self.vault_loot = b.vault_loot;
        }
        if self.wave.is_empty() {
            self.wave = b.wave;
        }
        if self.chest_loot.is_empty() {
            self.chest_loot = b.chest_loot;
        }
    }
    /// Mistakes that `valid()` lets through on purpose: they do nothing wrong at runtime (an orphan drop is never
    /// rolled), so refusing them would stop the whole mod over a typo. They are logged at startup and the unit tests
    /// require the bundled files to have none. `layout` adds the checks that compare the config with the geometry.
    pub fn audit(&self, layout: Option<&super::layout::Layout>) -> Vec<String> {
        let mut out = Vec::new();
        let pois: Vec<&str> = self.poi.iter().map(|p| p.id.as_str()).collect();
        for d in &self.drops {
            if !pois.contains(&d.temple.as_str()) {
                out.push(format!("drop {} is for the unknown poi {}", d.item, d.temple));
            } else if d.from != "*" && d.from != "vault" && !self.roster.iter().any(|r| r.temple == d.temple && r.key == d.from) {
                out.push(format!("drop {} of {} comes from the unknown roster key {}", d.item, d.temple, d.from));
            }
        }
        for (i, d) in self.drops.iter().enumerate() {
            // An exact copy of an earlier row. Same item with different numbers is a second roll, which may be on purpose.
            if self.drops[..i].iter().any(|e| (&e.temple, &e.from, &e.item, &e.components, e.min, e.max, e.chance) == (&d.temple, &d.from, &d.item, &d.components, d.min, d.max, d.chance)) {
                out.push(format!("drop {} of {} from {} is listed twice", d.item, d.temple, d.from));
            }
        }
        for l in &self.chest_loot {
            if l.temple != "*" && !pois.contains(&l.temple.as_str()) {
                out.push(format!("chest_loot {} is for the unknown poi {}", l.item, l.temple));
            }
        }
        for w in &self.wave {
            for m in &w.mobs {
                if self.roster.iter().any(|r| r.temple == w.temple && r.key == m.key && r.guard > 0) {
                    out.push(format!("wave {} {} lists the guard {}: guards are never spawned by a wave", w.temple, w.number, m.key));
                }
            }
        }
        let Some(layout) = layout else { return out };
        for id in &pois {
            if !layout.temples.contains_key(*id) {
                out.push(format!("poi {id} has no region in the layout"));
            }
        }
        for (id, t) in &layout.temples {
            if !pois.contains(&id.as_str()) {
                out.push(format!("the layout has a region {id} that [[temples.poi]] does not list"));
            }
            let has = |tier: &str| self.chest_loot.iter().any(|l| l.tier == tier && (l.temple == *id || l.temple == "*"));
            for tier in ["common", "uncommon", "rare"] {
                if t.waves.loot_chests.iter().any(|c| c.tier == tier) && !has(tier) {
                    out.push(format!("{id} has {tier} loot chests but chest_loot has no {tier} rows for it"));
                }
            }
            if !t.waves.loot_chests.is_empty() && self.chests.restock_minutes == 0 {
                out.push(format!("{id} has loot chests but chests.restock_minutes is 0 (they never refill)"));
            }
            out.extend(t.waves.audit().into_iter().map(|m| format!("layout {id}: {m}")));
        }
        out
    }
    pub fn poi_of(&self, id: &str) -> Option<&Poi> {
        self.poi.iter().find(|p| p.id == id)
    }
    pub fn valid(&self) -> Result<(), String> {
        let bad = |m: &str| Err(format!("[temples] {m}"));
        if !(1..=40).contains(&self.scan_ticks) || !(1..=40).contains(&self.poll_ticks) || !(1..=200).contains(&self.spawn_ticks) {
            return bad("scan_ticks and poll_ticks 1 to 40, spawn_ticks 1 to 200");
        }
        if !(1..=8).contains(&self.spawn_burst) || !(1..=10).contains(&self.cap_ceiling) {
            return bad("spawn_burst 1 to 8, cap_ceiling 1 to 10");
        }
        if !self.spawn_inset.is_finite() || !(0.0..=50.0).contains(&self.spawn_inset) || !self.leash_margin.is_finite() || self.leash_margin < 0.0 {
            return bad("spawn_inset 0 to 50, leash_margin 0 or more");
        }
        if self.spawn_search_up < 0 || self.spawn_search_down < 0 {
            return bad("spawn_search_up/down 0 or more");
        }
        if self.vanish_seconds == 0 || self.lost_seconds < self.vanish_seconds || self.kill_credit_seconds == 0 || !self.vanish_radius.is_finite() || self.vanish_radius <= 0.0 {
            return bad("vanish_seconds above 0, lost_seconds >= vanish_seconds, kill_credit_seconds above 0, vanish_radius above 0");
        }
        if !(1..=99).contains(&self.xp_percent) || self.combat_cleanup_seconds == 0 || self.empty_despawn_seconds == 0 {
            return bad("xp_percent 1 to 99, combat_cleanup_seconds and empty_despawn_seconds above 0");
        }
        if self.boss_empty_seconds == 0 || self.repair_minutes > 1440 || !(1..=100_000).contains(&self.repair_per_tick) {
            return bad("boss_empty_seconds above 0, repair_minutes 0 to 1440, repair_per_tick 1 to 100000");
        }
        if self.mend_minutes > 1440 || !(1..=100_000).contains(&self.mend_per_tick) || !(1..=4096).contains(&self.mend_sets_per_tick) || !self.mend_notify_radius.is_finite() || self.mend_notify_radius < 0.0 {
            return bad("mend_minutes 0 to 1440, mend_per_tick 1 to 100000, mend_sets_per_tick 1 to 4096, mend_notify_radius 0 or more");
        }
        for p in &self.poi {
            if !p.restock_boss.is_empty() && (!p.restock_boss.contains(':') || p.restock_hours == 0) {
                return bad(&format!("poi {}: restock_boss needs an entity id and a vault", p.id));
            }
            if p.id.is_empty() || p.base == 0 || p.base > 100 {
                return bad("every poi needs an id and a base from 1 to 100");
            }
            if self.poi.iter().filter(|q| q.id == p.id).count() != 1 {
                return bad(&format!("poi {} is listed twice", p.id));
            }
            if p.restock_hours > 24 * 30 {
                return bad("restock_hours at most 720");
            }
        }
        for d in &self.drops {
            if d.max < d.min || !(0.0..=1.0).contains(&d.chance) || !d.item.contains(':') {
                return bad(&format!("drop {} has a bad range, chance or item", d.item));
            }
        }
        for r in &self.roster {
            if r.key.is_empty() || !r.kind.contains(':') {
                return bad("every roster entry needs a key and a kind");
            }
            if self.roster.iter().filter(|q| q.temple == r.temple && q.key == r.key).count() != 1 {
                return bad(&format!("roster {} of poi {} is listed twice", r.key, r.temple));
            }
            if ![r.health, r.damage, r.scale].iter().all(|v| v.is_finite() && *v >= 0.0) || !r.spread.is_finite() || r.spread < 0.0 || r.scale <= 0.0 || r.speed > 2 {
                return bad(&format!("roster {}: health, damage and spread 0 or more, scale above 0, speed 0 to 2", r.key));
            }
            if r.guard > 0 && r.respawn_seconds == 0 {
                return bad(&format!("guard {} needs respawn_seconds above 0", r.key));
            }
            if !self.poi.iter().any(|p| p.id == r.temple) {
                return bad(&format!("roster {} is for the unknown poi {}", r.key, r.temple));
            }
        }
        for p in &self.poi {
            if !self.roster.iter().any(|r| r.temple == p.id && r.guard == 0 && r.weight > 0) {
                return bad(&format!("poi {} has no ordinary mob in the roster", p.id));
            }
            if p.restock_hours > 0 && !self.drops.iter().any(|d| d.temple == p.id && d.from == "vault") {
                return bad(&format!("poi {} restocks a vault but has no `vault` drops", p.id));
            }
        }
        let d = &self.director;
        if d.break_min_seconds > d.break_max_seconds || d.max_alive == 0 || d.max_alive > 80 || !(1..=16).contains(&d.burst) || d.wave_timeout_seconds < 30 || d.empty_reset_seconds == 0 || d.extra_player_percent > 300 || !(50..=400).contains(&d.overcharge_percent) {
            return bad("director: break_min <= break_max, max_alive 1 to 80, burst 1 to 16, wave_timeout_seconds >= 30, empty_reset_seconds above 0, extra_player_percent <= 300, overcharge_percent 50 to 400");
        }
        if !d.min_distance.is_finite() || !d.max_distance.is_finite() || d.min_distance < 0.0 || d.max_distance <= d.min_distance {
            return bad("director: 0 <= min_distance < max_distance");
        }
        // NaN and infinity pass every `<` and `>=` test, so they are refused first.
        if ![d.follow_range, d.nudge_blocks, d.stuck_move, d.hunt_near, d.warp_distance, d.ranged_range].iter().all(|v| v.is_finite()) {
            return bad("director: follow_range, nudge_blocks, stuck_move, hunt_near, warp_distance and ranged_range must be finite numbers");
        }
        if !(4.0..=128.0).contains(&d.follow_range) || !(1..=60).contains(&d.retarget_seconds) || d.nudge_blocks < 1.0 || d.stuck_move < 0.0 || d.hunt_near < 0.0 || d.warp_distance < d.hunt_near || d.ranged_range < 1.0 || d.glow_seconds > 600 || d.glow_every_seconds > 0 && d.glow_seconds >= d.glow_every_seconds {
            return bad("director: follow_range 4 to 128, retarget_seconds 1 to 60, nudge_blocks >= 1, hunt_near <= warp_distance, ranged_range >= 1, glow_seconds below glow_every_seconds");
        }
        for w in &self.wave {
            if !self.poi.iter().any(|p| p.id == w.temple) || w.number == 0 || w.mobs.is_empty() || w.mobs.iter().any(|m| m.count == 0 || m.count > 60) {
                return bad(&format!("wave {} {}: needs a known poi, a number from 1, and mobs with counts 1 to 60", w.temple, w.number));
            }
            for m in &w.mobs {
                if !self.roster.iter().any(|r| r.temple == w.temple && r.key == m.key) {
                    return bad(&format!("wave {} {}: unknown roster key {}", w.temple, w.number, m.key));
                }
            }
            if self.wave.iter().filter(|x| x.temple == w.temple && x.number == w.number).count() != 1 {
                return bad(&format!("wave {} {} is listed twice", w.temple, w.number));
            }
        }
        for p in &self.poi {
            let n = self.wave.iter().filter(|w| w.temple == p.id).count() as u32;
            if (1..=n).any(|i| !self.wave.iter().any(|w| w.temple == p.id && w.number == i)) {
                return bad(&format!("poi {}: wave numbers must run 1 to {n} without gaps", p.id));
            }
        }
        let c = &self.chests;
        if c.restock_minutes > 1440 || [c.common_rolls, c.uncommon_rolls, c.rare_rolls].iter().any(|r| r[0] > r[1] || r[1] == 0 || r[1] > 12) {
            return bad("chests: restock_minutes 0 to 1440, rolls [min, max] with min <= max <= 12");
        }
        if ![&c.label_ready, &c.label_empty, &c.label_refill].iter().all(|t| !t.is_empty() && t.chars().count() <= 100) || !(0.0..=8.0).contains(&c.label_height) || c.empty_seconds > 600 || !(1..=3600).contains(&c.label_refresh_seconds) {
            return bad("chests: label_ready, label_empty and label_refill 1 to 100 characters, label_height 0 to 8, empty_seconds <= 600");
        }
        for l in &self.chest_loot {
            if !["common", "uncommon", "rare"].contains(&l.tier.as_str()) || l.max < l.min || !l.item.contains(':') || l.max > 64 {
                return bad(&format!("chest_loot {}: tier common|uncommon|rare, a range and an item id", l.item));
            }
        }
        super::keys::check(self)
    }
}

/// What persists: each vault's next restock (unix seconds) and whether it is full.
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct TempleState {
    #[serde(default)]
    pub vaults: BTreeMap<String, Vault>,
    /// Netherite an admin stocked in the Summer vaults and nobody has opened yet.
    #[serde(default)]
    pub netherite: u32,
    /// The hidden loot chests of each POI.
    #[serde(default)]
    pub loot: BTreeMap<String, LootState>,
    /// Chest labels the mod put up: (dimension, marker id), so a changed layout can still clean up the old ones.
    #[serde(default)]
    pub labels: Vec<(String, String)>,
}

/// One POI's loot-chest clock and which chests stand looted ("x,y,z").
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct LootState {
    /// Unix seconds of the next restock.
    pub next: u64,
    pub opened: Vec<String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Vault {
    /// Unix seconds of the next restock.
    pub next: u64,
    /// Whether the loot is waiting in the chest.
    pub stocked: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_defaults_are_valid() {
        let b = Temples::bundled();
        b.valid().unwrap();
        assert_eq!(b.poi.iter().map(|p| (p.id.as_str(), p.base)).collect::<Vec<_>>(), vec![("spring", 12), ("summer", 10), ("autumn", 10), ("winter", 8)]);
        assert_eq!(b.cap_ceiling, 3);
    }
    #[test]
    fn every_poi_has_a_layout_mobs_drops_and_a_hint() {
        let b = Temples::bundled();
        let layout = crate::temples::Layout::parse(include_str!("../../temples-layout.toml")).unwrap();
        for p in &b.poi {
            let t = &layout.temples[&p.id];
            assert!(!p.hint.is_empty() && !p.difficulty.is_empty() && !p.loot.is_empty(), "{} texts", p.id);
            assert!(b.roster.iter().any(|r| r.temple == p.id && r.guard == 0), "{} mobs", p.id);
            assert_eq!(p.restock_hours > 0, t.waves.chest.is_some(), "{}: a vault needs a chest and a chest a schedule", p.id);
            assert!(b.drops.iter().any(|d| d.temple == p.id && d.from != "vault"), "{} mob drops", p.id);
        }
        assert_eq!(b.poi_of("summer").unwrap().restock_hours, 48);
        assert!(b.poi_of("summer").unwrap().combat && !b.poi_of("spring").unwrap().combat);
    }
    #[test]
    fn spring_has_iron_zombies_and_defenders_and_winter_one_warden() {
        let b = Temples::bundled();
        let z = b.roster.iter().find(|r| r.key == "iron_zombie").unwrap();
        assert_eq!((z.kind.as_str(), z.health), ("minecraft:zombie", 30.0));
        let ingot = b.drops.iter().find(|d| d.from == "iron_zombie" && d.item == "minecraft:iron_ingot").unwrap();
        assert_eq!((ingot.min, ingot.max, ingot.chance), (1, 3, 1.0));
        assert!(b.drops.iter().any(|d| d.from == "iron_zombie" && d.item == "minecraft:iron_block" && d.chance < 0.1));
        assert!(b.roster.iter().any(|r| r.temple == "spring" && r.kind == "minecraft:iron_golem" && r.guard > 0));
        assert!(b.roster.iter().any(|r| r.temple == "spring" && r.kind == "minecraft:villager" && r.guard > 0));
        let wardens: Vec<_> = b.roster.iter().filter(|r| r.kind == "minecraft:warden").collect();
        assert_eq!(wardens.len(), 1);
        assert_eq!(wardens[0].guard, 1);
        assert!(wardens[0].respawn_seconds >= 600, "slow respawn");
    }
    #[test]
    fn the_vault_holds_what_the_plan_says() {
        let b = Temples::bundled();
        let vault = |t: &str| b.drops.iter().filter(|d| d.temple == t && d.from == "vault").map(|d| d.item.as_str()).collect::<Vec<_>>();
        let summer = vault("summer");
        for item in ["golden_apple", "wind_charge", "diamond", "glowstone", "ghast_tear", "blaze_rod", "tnt", "rail"] {
            assert!(summer.contains(&format!("minecraft:{item}").as_str()), "summer vault lacks {item}");
        }
        assert!(b.drops.iter().filter(|d| d.temple == "autumn" && d.item == "minecraft:enchanted_book" && d.from == "*").count() == 3);
    }
    #[test]
    fn temple_vault_loot_has_no_crystals_anchors_or_netherite_and_keeps_the_revive_token() {
        let w: Wrapper = toml::from_str(include_str!("../../config.toml")).unwrap();
        for (name, cfg) in [("config.toml", w.temples), ("defaults.toml", Temples::bundled())] {
            let mut items: Vec<&str> = cfg.drops.iter().filter(|d| d.from == "vault").map(|d| d.item.as_str()).collect();
            items.extend(cfg.vault_loot.iter().map(|l| l.item.as_str()));
            assert!(!items.is_empty(), "{name}");
            for i in &items {
                assert!(!i.contains("end_crystal"), "{name}: {i}");
                assert!(!i.contains("respawn_anchor"), "{name}: {i}");
                assert!(!i.contains("netherite_"), "{name}: {i}");
            }
            let revive: Vec<_> = cfg.vault_loot.iter().filter(|l| l.components.contains("leafsmp_revive")).collect();
            assert!(!revive.is_empty(), "{name}: no revive token");
            assert!(revive.iter().all(|l| l.weight <= 2), "{name}: revive token must stay rare");
            let totem = cfg.drops.iter().find(|d| d.from == "vault" && d.item == "minecraft:totem_of_undying").expect("vault totem");
            assert!(totem.chance <= 0.1, "{name}: totems stay rare");
        }
    }
    #[test]
    fn only_summer_has_a_restock_extra_and_no_player_text_names_it() {
        let b = Temples::bundled();
        assert_eq!(b.poi.iter().filter(|p| !p.restock_boss.is_empty()).map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["summer"]);
        assert_eq!(b.boss_empty_seconds, 1800);
        for p in &b.poi {
            for t in [&p.hint, &p.loot, &p.resource, &p.difficulty] {
                assert!(!t.to_lowercase().contains("wither"), "{} text names it: {t}", p.id);
            }
        }
        assert!(!crate::temples::GUIDE_LINE.to_lowercase().contains("wither"));
        for (name, text) in [("config.toml", include_str!("../../config.toml")), ("defaults.toml", BUNDLED)] {
            let temples = &text[text.find("[temples]").unwrap()..];
            for l in temples.lines().filter(|l| l.trim_start().starts_with('#')) {
                assert!(!l.to_lowercase().contains("wither"), "{name} comment names it: {l}");
            }
        }
        let mut bad = Temples::bundled();
        bad.poi[0].restock_boss = "minecraft:wither".into();
        assert!(bad.valid().is_err(), "a boss needs a vault");
    }
    #[test]
    fn autumn_runs_six_growing_waves_and_three_chest_tiers() {
        let b = Temples::bundled();
        let waves: Vec<&WaveDef> = b.wave.iter().filter(|w| w.temple == "autumn").collect();
        assert_eq!(waves.len(), 6);
        let size = |w: &WaveDef| w.mobs.iter().map(|m| m.count).sum::<u32>();
        assert!(size(waves[0]) < size(waves[1]) && size(waves[1]) < size(waves[2]), "waves grow");
        assert!(size(waves[5]) >= 15 && waves[5].mobs.iter().any(|m| m.key == "harvest_king"), "the last wave has the boss");
        assert!(b.director.break_min_seconds == 30 && b.director.break_max_seconds == 60);
        assert_eq!(b.chests.restock_minutes, 25);
        assert_eq!(b.chests.restock_message, "{poi} has restocked!");
        for t in ["common", "uncommon", "rare"] {
            assert!(b.chest_loot.iter().any(|l| l.tier == t && l.temple == "autumn"), "{t} loot");
        }
        // Economy: no chest tier hands out netherite or totems, and level 3 speed books only come from mobs and vaults.
        for l in &b.chest_loot {
            assert!(!l.item.contains("netherite") && !l.item.contains("totem") && !l.item.contains("elytra"), "{}", l.item);
            assert!(!l.components.contains(":3}") && !l.components.contains(":2}"), "chest books are level 1 only");
        }
        let mut bad = Temples::bundled();
        bad.wave.retain(|w| !(w.temple == "autumn" && w.number == 3));
        assert!(bad.valid().unwrap_err().contains("without gaps"));
        let mut bad = Temples::bundled();
        bad.wave[0].mobs[0].key = "nope".into();
        assert!(bad.valid().unwrap_err().contains("unknown roster key"));
        let mut bad = Temples::bundled();
        bad.director.break_min_seconds = 90;
        assert!(bad.valid().is_err());
    }
    #[test]
    fn scalar_defaults_match_the_bundled_file() {
        let mut b = Temples::bundled();
        let d = Temples::default();
        b.roster.clear();
        b.drops.clear();
        b.poi.clear();
        b.combat_items.clear();
        b.vault_loot.clear();
        b.wave.clear();
        b.chest_loot.clear();
        assert_eq!(format!("{b:?}"), format!("{d:?}"));
    }
    #[test]
    fn config_toml_section_equals_the_bundled_defaults() {
        let w: Wrapper = toml::from_str(include_str!("../../config.toml")).unwrap();
        assert_eq!(format!("{:?}", w.temples), format!("{:?}", Temples::bundled()));
    }
    #[test]
    fn partial_sections_keep_the_lists_and_validate() {
        let mut t: Wrapper = toml::from_str("[temples]\nxp_percent = 10").unwrap();
        assert_eq!(t.temples.xp_percent, 10);
        assert!(t.temples.valid().is_ok(), "no pois, no roster: nothing to check yet");
        t.temples.fill_defaults();
        t.temples.valid().unwrap();
        assert!(!t.temples.roster.is_empty() && t.temples.poi.len() == 4);
        assert!(toml::from_str::<Wrapper>("[temples]\nbogus = 1").is_err());
    }
    #[test]
    fn bad_values_are_refused() {
        let mut t = Temples::bundled();
        t.cap_ceiling = 0;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.poi[0].base = 0;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.drops[0].chance = 1.5;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.drops.retain(|d| !(d.temple == "summer" && d.from == "vault"));
        assert!(t.valid().unwrap_err().contains("vault"));
        let mut t = Temples::bundled();
        t.roster.push(RosterEntry { temple: "nowhere".into(), key: "x".into(), kind: "minecraft:zombie".into(), ..RosterEntry::default() });
        assert!(t.valid().is_err());
    }
    fn layout_files() -> Vec<(&'static str, &'static str)> {
        vec![
            ("temples-layout.toml", include_str!("../../temples-layout.toml")),
            ("layouts/slot17-temples-layout.toml", include_str!("../../layouts/slot17-temples-layout.toml")),
            ("layouts/autowaves-test-layout.toml", include_str!("../../layouts/autowaves-test-layout.toml")),
        ]
    }
    #[test]
    fn the_bundled_config_and_every_layout_file_have_no_orphans_or_duplicates() {
        let w: Wrapper = toml::from_str(include_str!("../../config.toml")).unwrap();
        for (name, cfg) in [("config.toml", w.temples), ("defaults.toml", Temples::bundled())] {
            assert_eq!(cfg.audit(None), Vec::<String>::new(), "{name}");
            for (file, text) in layout_files() {
                let l = super::super::layout::Layout::parse(text).unwrap_or_else(|e| panic!("{file}: {e}"));
                // The test layout is a different map: only the geometry and the cross-checks that name no chests.
                for (id, t) in &l.temples {
                    assert_eq!(t.waves.audit(), Vec::<String>::new(), "{file} {id}");
                }
                if file != "layouts/autowaves-test-layout.toml" {
                    assert_eq!(cfg.audit(Some(&l)), Vec::<String>::new(), "{name} against {file}");
                }
            }
        }
    }
    #[test]
    fn the_only_item_rolled_by_two_different_drop_rows_is_winter_creeper_gunpowder() {
        // Two rows with the same temple, source and item both roll, so the item drops twice as often as either row says.
        // This one (1-3 at 50% and 1-2 at 50%) is in the shipped data; a new one should be a decision, not an accident.
        let b = Temples::bundled();
        let mut twice: Vec<(&str, &str, &str)> = Vec::new();
        for (i, d) in b.drops.iter().enumerate() {
            if b.drops[..i].iter().any(|e| (&e.temple, &e.from, &e.item, &e.components) == (&d.temple, &d.from, &d.item, &d.components)) {
                twice.push((&d.temple, &d.from, &d.item));
            }
        }
        assert_eq!(twice, vec![("winter", "creeper", "minecraft:gunpowder")]);
    }
    #[test]
    fn audit_reports_orphans_duplicates_and_layout_gaps_but_valid_still_passes() {
        let mut t = Temples::bundled();
        t.drops.push(DropEntry { temple: "nowhere".into(), item: "minecraft:stick".into(), ..DropEntry::default() });
        t.drops.push(DropEntry { temple: "spring".into(), from: "no_such_mob".into(), item: "minecraft:stick".into(), ..DropEntry::default() });
        let dup = t.drops[0].clone();
        t.drops.push(dup);
        t.chest_loot.push(VaultLoot { temple: "nowhere".into(), tier: "common".into(), item: "minecraft:stick".into(), ..VaultLoot::default() });
        assert!(t.valid().is_ok(), "a typo in a drop must not stop the mod from loading");
        let a = t.audit(None).join("\n");
        for want in ["unknown poi nowhere", "unknown roster key no_such_mob", "listed twice", "chest_loot minecraft:stick is for the unknown poi nowhere"] {
            assert!(a.contains(want), "{want} missing from:\n{a}");
        }
        let layout = super::super::layout::Layout::parse(include_str!("../../layouts/slot17-temples-layout.toml")).unwrap();
        let mut t = Temples::bundled();
        t.chest_loot.retain(|l| !(l.temple == "autumn" && l.tier == "rare"));
        t.poi.retain(|p| p.id != "winter");
        t.roster.retain(|r| r.temple != "winter");
        t.drops.retain(|d| d.temple != "winter");
        t.wave.retain(|w| w.temple != "winter");
        t.chests.restock_minutes = 0;
        let a = t.audit(Some(&layout)).join("\n");
        for want in ["autumn has rare loot chests", "region winter that [[temples.poi]] does not list", "never refill"] {
            assert!(a.contains(want), "{want} missing from:\n{a}");
        }
    }
    #[test]
    fn nan_and_infinite_director_numbers_are_refused() {
        // NaN is a valid TOML float, and `nan < 1.0` is false, so these used to pass the range checks.
        let set: [fn(&mut Temples, f64); 6] = [
            |t, v| t.director.follow_range = v,
            |t, v| t.director.nudge_blocks = v,
            |t, v| t.director.stuck_move = v,
            |t, v| t.director.hunt_near = v,
            |t, v| t.director.warp_distance = v,
            |t, v| t.director.ranged_range = v,
        ];
        for (i, f) in set.iter().enumerate() {
            for v in [f64::NAN, f64::INFINITY] {
                let mut t = Temples::bundled();
                f(&mut t, v);
                assert!(t.valid().is_err(), "director field {i} = {v}");
            }
        }
        let w: Wrapper = toml::from_str("[temples.director]\nnudge_blocks = nan").unwrap();
        let mut t = w.temples;
        t.fill_defaults();
        assert!(t.valid().unwrap_err().contains("finite"));
    }
    #[test]
    fn roster_entries_with_nonsense_numbers_or_a_repeated_key_are_refused() {
        let mut t = Temples::bundled();
        t.roster[0].scale = 0.0;
        assert!(t.valid().is_err(), "scale 0 would hide the mob");
        let mut t = Temples::bundled();
        t.roster[0].health = -5.0;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.roster[0].health = f32::NAN;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.roster[0].speed = 3;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        t.roster[0].spread = f64::INFINITY;
        assert!(t.valid().is_err());
        let mut t = Temples::bundled();
        let again = t.roster[0].clone();
        t.roster.push(again);
        assert!(t.valid().unwrap_err().contains("listed twice"));
    }
    #[test]
    fn state_round_trips_and_old_state_loads() {
        let mut s = TempleState::default();
        s.vaults.insert("summer".into(), Vault { next: 1_700_000_000, stocked: true });
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<TempleState>(&j).unwrap(), s);
        assert_eq!(serde_json::from_str::<TempleState>("{}").unwrap(), TempleState::default());
        // State saved by the wave-event version still loads: its fields are ignored.
        assert!(serde_json::from_str::<TempleState>(r#"{"serial":4,"players":{},"best":{},"rush_wins":{},"cooldowns":{}}"#).is_ok());
    }
}
