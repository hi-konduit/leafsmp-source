//! The Journeyman: a wandering trader who turns up somewhere in the wild for a while.
//!
//! He appears every couple of hours (`[journeyman]` in config.toml), stays half an hour and leaves.
//! One line goes out when he shows up, with a direction and nothing else. A player talks to him,
//! gets one short job, brings the items (or walks the distance) and earns a Journeyman Mark. Marks
//! buy a few rare trades. Everything that decides something is a pure function on `JState` so it is
//! unit tested; the host calls (spawning, taking items, chat) are thin wrappers at the bottom.
use super::*;
use temples::rules::Rng;

/// Settings of `[journeyman]` in config.toml.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Cfg {
    pub enabled: bool,
    /// Minutes between the start of one visit and the start of the next.
    pub interval_minutes: u64,
    /// Minutes he stays.
    pub stay_minutes: u64,
    pub dimension: String,
    /// He never appears closer than this to the world origin (spawn).
    pub min_spawn_distance: f64,
    /// He never appears farther than this from the origin on either axis (the border is 2000 out).
    pub world_radius: f64,
    /// How close a player has to stand to talk or trade, in blocks.
    pub reach: f64,
    /// How far a travel job sends a player, in blocks.
    pub travel_blocks: u32,
    /// Percent chance (0 to 100) that a due natural visit really happens. A miss waits a full interval.
    #[serde(default = "default_spawn_chance_percent")]
    pub spawn_chance_percent: u8,
}
pub(super) fn default_spawn_chance_percent() -> u8 {
    10
}
impl Default for Cfg {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_minutes: 120,
            stay_minutes: 30,
            dimension: "minecraft:overworld".into(),
            min_spawn_distance: 600.0,
            world_radius: 1900.0,
            reach: 6.0,
            travel_blocks: 1000,
            spawn_chance_percent: 10,
        }
    }
}

/// A Journeyman standing in the world.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Active {
    pub uuid: String,
    pub dimension: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Unix seconds when he leaves.
    pub expires_at: u64,
}

/// The job a player carries.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Quest {
    pub id: String,
    /// north, south, east or west, for the travel job (empty for the others).
    pub dir: String,
    /// Where the player stood when they took the job.
    pub ox: f64,
    pub oz: f64,
    /// The walk is done.
    pub reached: bool,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct JState {
    pub active: Option<Active>,
    /// Unix seconds of the next visit (0 until it is first scheduled).
    pub next_spawn: u64,
    /// Marks per player UUID.
    pub marks: BTreeMap<String, u32>,
    /// Current job per player UUID.
    pub quests: BTreeMap<String, Quest>,
    /// Journeymen that left but could not be removed yet (chunk not loaded).
    pub leftovers: Vec<Active>,
}

pub(super) struct QuestDef {
    pub id: &'static str,
    pub item: &'static str,
    pub count: u32,
    pub travel: bool,
    pub text: &'static str,
}
pub(super) const QUESTS: [QuestDef; 6] = [
    QuestDef { id: "blaze", item: "minecraft:blaze_rod", count: 16, travel: false, text: "Bring me 16 blaze rods." },
    QuestDef { id: "crying", item: "minecraft:crying_obsidian", count: 8, travel: false, text: "Bring me 8 crying obsidian." },
    QuestDef { id: "heart", item: "minecraft:heart_of_the_sea", count: 1, travel: false, text: "Bring me a heart of the sea." },
    QuestDef { id: "breeze", item: "minecraft:breeze_rod", count: 32, travel: false, text: "Bring me 32 breeze rods." },
    QuestDef { id: "pearls", item: "minecraft:ender_pearl", count: 16, travel: false, text: "Bring me 16 ender pearls." },
    QuestDef { id: "walk", item: "minecraft:obsidian", count: 16, travel: true, text: "" },
];
pub(super) const DIRS: [&str; 4] = ["north", "east", "south", "west"];

#[derive(Debug)]
pub(super) struct Trade {
    pub id: &'static str,
    pub marks: u32,
    pub name: &'static str,
    pub items: &'static [(&'static str, u32)],
}
pub(super) const TRADES: [Trade; 9] = [
    Trade {
        id: "traps",
        marks: 1,
        name: "Redstone & Trap Kit",
        items: &[("minecraft:sticky_piston", 4), ("minecraft:slime_block", 8), ("minecraft:observer", 4), ("minecraft:tnt", 8)],
    },
    Trade { id: "anchor", marks: 2, name: "Respawn Anchor and 4 glowstone", items: &[("minecraft:respawn_anchor", 1), ("minecraft:glowstone", 4)] },
    Trade { id: "breeze_egg", marks: 3, name: "Breeze Spawn Egg", items: &[("minecraft:breeze_spawn_egg", 1)] },
    Trade { id: "villager_egg", marks: 2, name: "Villager Spawn Egg", items: &[("minecraft:villager_spawn_egg", 1)] },
    Trade { id: "horse_egg", marks: 1, name: "Horse Spawn Egg and a saddle", items: &[("minecraft:horse_spawn_egg", 1), ("minecraft:saddle", 1)] },
    Trade { id: "blaze_egg", marks: 3, name: "Blaze Spawn Egg", items: &[("minecraft:blaze_spawn_egg", 1)] },
    Trade { id: "allay_egg", marks: 1, name: "Allay Spawn Egg", items: &[("minecraft:allay_spawn_egg", 1)] },
    Trade { id: "sniffer_egg", marks: 2, name: "Sniffer Spawn Egg", items: &[("minecraft:sniffer_spawn_egg", 1)] },
    Trade { id: "wolf_egg", marks: 1, name: "Wolf Spawn Egg and 8 bones", items: &[("minecraft:wolf_spawn_egg", 1), ("minecraft:bone", 8)] },
];

/// What the clock says to do this second.
#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    Nothing,
    /// First run: pick the time of the first visit.
    Schedule,
    Spawn,
    Despawn,
}

/// One roll for a due natural visit: 0 never, 100 or more always, else that many chances in 100.
pub(super) fn roll_spawn(rng: &mut Rng, chance_percent: u8) -> bool {
    match chance_percent {
        0 => false,
        100.. => true,
        c => (rng.next_u64() % 100) < u64::from(c),
    }
}
pub(super) fn find_trade(id: &str) -> Option<&'static Trade> {
    TRADES.iter().find(|t| t.id == id)
}
pub(super) fn find_quest(id: &str) -> Option<&'static QuestDef> {
    QUESTS.iter().find(|q| q.id == id)
}
/// Where the world's four corners lie as a word: 8 directions around the origin. Close to the origin there is no direction.
pub(super) fn compass(x: f64, z: f64) -> &'static str {
    if x.abs() < 200.0 && z.abs() < 200.0 {
        return "near spawn";
    }
    // North is negative z.
    let (ax, az) = (x.abs(), z.abs());
    let ns = if z < 0.0 { "north" } else { "south" };
    let ew = if x < 0.0 { "west" } else { "east" };
    if ax > 2.0 * az {
        return if x < 0.0 { "out west" } else { "out east" };
    }
    if az > 2.0 * ax {
        return if z < 0.0 { "out north" } else { "out south" };
    }
    match (ns, ew) {
        ("north", "east") => "out northeast",
        ("north", _) => "out northwest",
        (_, "east") => "out southeast",
        _ => "out southwest",
    }
}
/// The one line everybody sees. A direction, never a coordinate.
pub(super) fn rumor(x: f64, z: f64) -> String {
    format!("A Journeyman was spotted {}.", compass(x, z))
}
/// Quest text a player reads.
pub(super) fn quest_text(q: &Quest, travel_blocks: u32) -> String {
    match find_quest(&q.id) {
        Some(d) if d.travel => format!("Walk {travel_blocks} blocks {} from here, then bring me {} {}.", q.dir, d.count, "obsidian"),
        Some(d) => d.text.to_owned(),
        None => "I have no job for you.".to_owned(),
    }
}
/// The player stands far enough along the chosen direction from where they took the job.
pub(super) fn travelled(dir: &str, ox: f64, oz: f64, x: f64, z: f64, need: f64) -> bool {
    match dir {
        "east" => x - ox >= need,
        "west" => ox - x >= need,
        "south" => z - oz >= need,
        "north" => oz - z >= need,
        _ => false,
    }
}
/// The slots to take from, as (slot, count to take), or none when the player holds too little.
pub(super) fn plan_take(slots: &[(u32, u32)], need: u32) -> Option<Vec<(u32, u32)>> {
    let mut left = need;
    let mut out = Vec::new();
    for &(slot, count) in slots {
        if left == 0 {
            break;
        }
        let take = count.min(left);
        if take > 0 {
            out.push((slot, take));
            left -= take;
        }
    }
    (left == 0).then_some(out)
}
/// True when `x`, `z` is a place he may appear.
pub(super) fn spot_ok(cfg: &Cfg, x: f64, z: f64) -> bool {
    x.abs() <= cfg.world_radius && z.abs() <= cfg.world_radius && (x * x + z * z).sqrt() >= cfg.min_spawn_distance
}
/// A point 48 to 96 blocks from an anchor player (close enough that the host will spawn there) or none when it is not a legal spot.
pub(super) fn candidate(rng: &mut Rng, cfg: &Cfg, ax: f64, az: f64) -> Option<(f64, f64)> {
    let angle = rng.unit() * std::f64::consts::TAU;
    let dist = 48.0 + rng.unit() * 48.0;
    let (x, z) = ((ax + angle.cos() * dist).floor(), (az + angle.sin() * dist).floor());
    spot_ok(cfg, x, z).then_some((x, z))
}
/// The entity data of the trader. No trades of his own: the mod does the trading.
pub(super) fn snbt(uuid: [i32; 4], despawn_ticks: u64) -> String {
    let [a, b, c, d] = uuid;
    format!(
        r#"{{id:"minecraft:wandering_trader",UUID:[I;{a},{b},{c},{d}],CustomName:{{text:"Journeyman"}},CustomNameVisible:1b,NoAI:1b,Invulnerable:1b,Silent:1b,PersistenceRequired:1b,DespawnDelay:{despawn_ticks},Offers:{{Recipes:[]}}}}"#
    )
}

impl JState {
    pub(super) fn plan(&self, now: u64, cfg: &Cfg, someone_online: bool) -> Plan {
        if let Some(a) = &self.active {
            return if !cfg.enabled || now >= a.expires_at { Plan::Despawn } else { Plan::Nothing };
        }
        if !cfg.enabled {
            return Plan::Nothing;
        }
        if self.next_spawn == 0 {
            return Plan::Schedule;
        }
        if now >= self.next_spawn && someone_online { Plan::Spawn } else { Plan::Nothing }
    }
    /// A natural visit is due: roll the dice. A miss waits one full interval, so the next tick does not roll again.
    /// True when he may appear. Admin spawns never call this.
    pub(super) fn resolve_natural_spawn(&mut self, now: u64, cfg: &Cfg, rng: &mut Rng) -> bool {
        if roll_spawn(rng, cfg.spawn_chance_percent) {
            return true;
        }
        self.schedule(now, cfg);
        false
    }
    pub(super) fn schedule(&mut self, now: u64, cfg: &Cfg) {
        self.next_spawn = now + cfg.interval_minutes * 60;
    }
    /// A visit starts. `natural` visits set the next one; an admin's test spawn leaves the clock alone.
    pub(super) fn begin(&mut self, a: Active, now: u64, cfg: &Cfg, natural: bool) {
        if natural {
            self.next_spawn = now + cfg.interval_minutes.max(cfg.stay_minutes) * 60;
        }
        self.active = Some(a);
    }
    /// The visit ends: he is queued for removal (the caller drops him from `leftovers` once he is gone).
    pub(super) fn retire(&mut self) -> Option<Active> {
        let a = self.active.take()?;
        self.leftovers.push(a.clone());
        // A handful at most: vanilla's own despawn timer covers the rest.
        while self.leftovers.len() > 8 {
            self.leftovers.remove(0);
        }
        Some(a)
    }
    pub(super) fn cleared(&mut self, uuid: &str) {
        self.leftovers.retain(|l| l.uuid != uuid);
    }
    pub(super) fn prune(&mut self, now: u64) {
        self.leftovers.retain(|l| now < l.expires_at.saturating_add(86_400));
    }
    pub(super) fn is_active(&self, uuid: &str) -> bool {
        self.active.as_ref().is_some_and(|a| a.uuid == uuid)
    }
    pub(super) fn is_leftover(&self, uuid: &str) -> bool {
        self.leftovers.iter().any(|l| l.uuid == uuid)
    }
    pub(super) fn marks_of(&self, id: &str) -> u32 {
        self.marks.get(id).copied().unwrap_or(0)
    }
    /// A player stands close enough to the active Journeyman to talk to him.
    pub(super) fn near(&self, cfg: &Cfg, dim: &str, x: f64, y: f64, z: f64) -> bool {
        self.active.as_ref().is_some_and(|a| {
            a.dimension == dim && (a.x - x).powi(2) + (a.y - y).powi(2) + (a.z - z).powi(2) <= cfg.reach * cfg.reach
        })
    }
    /// Hand a player a new job (`pick` and `dir` index the tables, wrapped).
    pub(super) fn assign(&mut self, id: &str, pick: usize, dir: usize, ox: f64, oz: f64) -> &Quest {
        let def = &QUESTS[pick % QUESTS.len()];
        let q = Quest {
            id: def.id.to_owned(),
            dir: if def.travel { DIRS[dir % DIRS.len()].to_owned() } else { String::new() },
            ox,
            oz,
            reached: false,
        };
        self.quests.insert(id.to_owned(), q);
        &self.quests[id]
    }
    /// The job is done: the quest goes and a mark comes. Returns the new balance.
    pub(super) fn finish(&mut self, id: &str) -> u32 {
        self.quests.remove(id);
        let m = self.marks.entry(id.to_owned()).or_default();
        *m = m.saturating_add(1);
        *m
    }
    /// Spend marks on a trade. Nothing changes when it fails.
    pub(super) fn redeem(&mut self, id: &str, trade: &str) -> Result<&'static Trade, String> {
        let t = find_trade(trade).ok_or_else(|| format!("I do not sell \"{trade}\". Try /leaf trade."))?;
        let have = self.marks_of(id);
        if have < t.marks {
            return Err(format!("{} costs {} {}. You have {have}.", t.name, t.marks, marks_word(t.marks)));
        }
        self.marks.insert(id.to_owned(), have - t.marks);
        Ok(t)
    }
}
pub(super) fn marks_word(n: u32) -> &'static str {
    if n == 1 { "Mark" } else { "Marks" }
}
/// What he sells, one trade per line.
pub(super) fn trade_list(marks: u32) -> String {
    let mut s = format!("You have {marks} {}.", marks_word(marks));
    for t in &TRADES {
        s.push_str(&format!("\n{} ({} {}): {}", t.id, t.marks, marks_word(t.marks), t.name));
    }
    s
}

impl Leaf {
    fn j_rng(&self, salt: u64) -> Rng {
        Rng(level::unix_seconds() ^ self.now.rotate_left(32) ^ salt.rotate_left(17) ^ self.state.random_counter)
    }
    /// Takes the active Journeyman out of the world if he can be reached. True when he is gone.
    fn j_remove(a: &Active) -> bool {
        match players::mobs_near(&a.dimension, a.x, a.y, a.z, 64.0).into_iter().find(|m| m.uuid == a.uuid) {
            Some(m) => players::remove_mob(m.id),
            None => false,
        }
    }
    fn j_retire(&mut self) {
        if let Some(a) = self.state.journeyman.retire()
            && Self::j_remove(&a)
        {
            self.state.journeyman.cleared(&a.uuid);
        }
        self.persist();
    }
    /// Spawns him at a point and records him. None when the host refused.
    fn j_place(&mut self, dim: &str, x: f64, y: f64, z: f64, natural: bool) -> Option<Active> {
        let now = level::unix_seconds();
        let stay = self.config.journeyman.stay_minutes * 60;
        let mut rng = self.j_rng(x.to_bits() ^ z.to_bits().rotate_left(29));
        let data = snbt(temples::rules::uuid_ints(&mut rng), stay * TICKS_PER_SECOND + 1200);
        let uuid = players::spawn_mob(dim, x, y, z, &data)?;
        let a = Active { uuid, dimension: dim.to_owned(), x, y, z, expires_at: now + stay };
        self.state.journeyman.begin(a.clone(), now, &self.config.journeyman, natural);
        self.state.random_counter = self.state.random_counter.wrapping_add(1);
        self.persist();
        Some(a)
    }
    /// Once a second: leave, arrive, or tidy up.
    pub(super) fn journeyman_second(&mut self, tick: u64) {
        let now = level::unix_seconds();
        let cfg = self.config.journeyman.clone();
        let online = players::online();
        let anchors: Vec<Player> = online.iter().filter(|p| p.dimension == cfg.dimension).cloned().collect();
        match self.state.journeyman.plan(now, &cfg, !anchors.is_empty()) {
            Plan::Nothing => {}
            Plan::Schedule => {
                self.state.journeyman.schedule(now, &cfg);
                self.persist();
            }
            Plan::Despawn => self.j_retire(),
            Plan::Spawn => {
                let mut rng = self.j_rng(now ^ 0x4A52_4F4C);
                let hit = self.state.journeyman.resolve_natural_spawn(now, &cfg, &mut rng);
                self.state.random_counter = self.state.random_counter.wrapping_add(1);
                if hit {
                    self.j_arrive(&cfg, &anchors, now);
                } else {
                    self.persist();
                }
            }
        }
        if tick.is_multiple_of(60 * TICKS_PER_SECOND) {
            self.state.journeyman.prune(now);
            for a in self.state.journeyman.leftovers.clone() {
                if Self::j_remove(&a) {
                    self.state.journeyman.cleared(&a.uuid);
                    self.persist();
                }
            }
        }
        if tick.is_multiple_of(5 * TICKS_PER_SECOND) {
            self.j_travellers(&online, &cfg);
        }
    }
    fn j_arrive(&mut self, cfg: &Cfg, anchors: &[Player], now: u64) {
        let mut rng = self.j_rng(now);
        for _ in 0..12 {
            let anchor = &anchors[rng.range(0, anchors.len() as u32 - 1) as usize];
            let Some((x, z)) = candidate(&mut rng, cfg, anchor.x, anchor.z) else { continue };
            let Some(exitspawn::Column::Safe(y)) = exitspawn::surface(&cfg.dimension, x as i32, z as i32) else { continue };
            if let Some(a) = self.j_place(&cfg.dimension, x + 0.5, f64::from(y), z + 0.5, true) {
                players::broadcast(&rumor(a.x, a.z));
                return;
            }
        }
        // Nobody had a good spot nearby: look again in five minutes.
        self.state.journeyman.next_spawn = now + 300;
        self.persist();
    }
    /// Marks the walk done for players who got far enough.
    fn j_travellers(&mut self, online: &[Player], cfg: &Cfg) {
        let mut changed = false;
        for p in online {
            if let Some(q) = self.state.journeyman.quests.get_mut(&p.id)
                && !q.reached
                && !q.dir.is_empty()
                && travelled(&q.dir, q.ox, q.oz, p.x, p.z, f64::from(cfg.travel_blocks))
            {
                q.reached = true;
                changed = true;
                players::tell(&p.id, "Journeyman: That is far enough. Now bring me the obsidian.");
            }
        }
        if changed {
            self.persist();
        }
    }
    fn j_need_near(&self, p: &Player) -> Result<(), String> {
        if self.state.journeyman.active.is_none() {
            return Err("There is no Journeyman around right now.".into());
        }
        if !self.state.journeyman.near(&self.config.journeyman, &p.dimension, p.x, p.y, p.z) {
            return Err("Walk up to the Journeyman first.".into());
        }
        Ok(())
    }
    /// Right-click or `/leaf journey`: take a job, or hand one in.
    pub(super) fn journey_talk(&mut self, p: &Player) -> Result<String, String> {
        self.j_need_near(p)?;
        if self.is_out(&p.id) {
            return Err("Only a Revive Token brings you back.".into());
        }
        let travel_blocks = self.config.journeyman.travel_blocks;
        let Some(q) = self.state.journeyman.quests.get(&p.id).cloned() else {
            let mut rng = self.j_rng(p.x.to_bits() ^ p.z.to_bits().rotate_left(11));
            let pick = rng.range(0, QUESTS.len() as u32 - 1) as usize;
            let dir = rng.range(0, DIRS.len() as u32 - 1) as usize;
            let q = self.state.journeyman.assign(&p.id, pick, dir, p.x, p.z).clone();
            self.state.random_counter = self.state.random_counter.wrapping_add(1);
            self.persist();
            let mut text = quest_text(&q, travel_blocks);
            let marks = self.state.journeyman.marks_of(&p.id);
            if marks > 0 {
                text.push_str(&format!(" You have {marks} {}. /leaf trade shows what I sell.", marks_word(marks)));
            }
            return Ok(text);
        };
        let def = find_quest(&q.id).ok_or("I have no job for you.")?;
        if def.travel && !q.reached {
            return Err(format!("Not yet. {}", quest_text(&q, travel_blocks)));
        }
        let slots: Vec<(u32, u32)> = (0..36u32)
            .filter_map(|n| players::get_slot(&p.id, InventorySlot::Main(n)).filter(|s| plain_is(s, def.item)).map(|s| (n, s.count)))
            .collect();
        let Some(take) = plan_take(&slots, def.count) else {
            return Err(format!("You are still short. {}", quest_text(&q, travel_blocks)));
        };
        let mut paid: Vec<ItemStack> = Vec::new();
        for (n, c) in take {
            match players::take_item(&p.id, InventorySlot::Main(n), c) {
                Some(s) if s.count > 0 => paid.push(s),
                _ => break,
            }
        }
        if paid.iter().map(|s| s.count).sum::<u32>() < def.count {
            for s in &paid {
                players::give_item(&p.id, s);
            }
            return Err("Something changed in your inventory. Try again.".into());
        }
        let marks = self.state.journeyman.finish(&p.id);
        self.persist();
        Ok(format!("That will do. Journeyman Mark earned, you have {marks}. /leaf trade shows what I sell."))
    }
    /// `/leaf trade` lists, `/leaf trade <id>` buys.
    pub(super) fn trade_command(&mut self, p: &Player, id: Option<&str>) -> Result<Option<String>, String> {
        let Some(id) = id else {
            return Ok(Some(trade_list(self.state.journeyman.marks_of(&p.id))));
        };
        self.j_need_near(p)?;
        if self.is_out(&p.id) {
            return Err("Only a Revive Token brings you back.".into());
        }
        let t = self.state.journeyman.redeem(&p.id, id)?;
        self.persist();
        for &(item, count) in t.items {
            players::give_item(&p.id, &kit::plain(item, count));
        }
        let left = self.state.journeyman.marks_of(&p.id);
        Ok(Some(format!("{} is yours. {left} {} left.", t.name, marks_word(left))))
    }
    /// A right-click on a mob. True when it was a Journeyman (the vanilla trade is cancelled).
    pub(super) fn journeyman_interact(&mut self, p: &Player, mob: u32, hand: &str) -> bool {
        let Some(uuid) = players::mob_uuid(mob) else { return false };
        if self.state.journeyman.is_leftover(&uuid) {
            // One that should have left already.
            if players::remove_mob(mob) {
                self.state.journeyman.cleared(&uuid);
                self.persist();
            }
            return true;
        }
        if !self.state.journeyman.is_active(&uuid) {
            return false;
        }
        if hand == "main" {
            let (Ok(text) | Err(text)) = self.journey_talk(p);
            players::tell(&p.id, &format!("Journeyman: {text}"));
        }
        true
    }
    /// `/leaf journeyman spawn|info|despawn`, admins only.
    pub(super) fn journeyman_command(&mut self, p: &Player, rest: &[&str]) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can do that".into());
        }
        match rest {
            ["spawn"] => {
                if self.state.journeyman.active.is_some() {
                    self.j_retire();
                }
                let a = self.j_place(&p.dimension.clone(), p.x, p.y, p.z, false).ok_or("Could not place him here.")?;
                Ok(Some(format!("The Journeyman is here for {} min. Everyone else would read: {}", self.config.journeyman.stay_minutes, rumor(a.x, a.z))))
            }
            ["despawn"] => {
                if self.state.journeyman.active.is_none() {
                    return Err("No Journeyman is out.".into());
                }
                self.j_retire();
                Ok(Some("The Journeyman left.".into()))
            }
            ["info"] => {
                let now = level::unix_seconds();
                let j = &self.state.journeyman;
                let next = j.next_spawn.saturating_sub(now);
                Ok(Some(match &j.active {
                    Some(a) => format!(
                        "Journeyman at {} {:.0} {:.0} {:.0} ({}), leaves in {}. Next visit in {}.",
                        a.dimension,
                        a.x,
                        a.y,
                        a.z,
                        compass(a.x, a.z),
                        span(a.expires_at.saturating_sub(now)),
                        span(next)
                    ),
                    None if !self.config.journeyman.enabled => "The Journeyman is switched off in the config.".to_owned(),
                    None => format!("No Journeyman out. Next visit in {}.", span(next)),
                }))
            }
            _ => Err("usage: /leaf journeyman spawn|despawn|info".into()),
        }
    }
}
/// A plain stack of one item: named or tagged stacks never count.
fn plain_is(s: &ItemStack, item: &str) -> bool {
    s.item == item && s.custom_name.is_none() && s.custom_data.is_none() && s.lore.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;
    fn cfg() -> Cfg {
        Cfg::default()
    }
    fn at(uuid: &str, expires: u64) -> Active {
        Active { uuid: uuid.into(), dimension: "minecraft:overworld".into(), x: 1000.0, y: 70.0, z: -900.0, expires_at: expires }
    }

    // spawning and despawning
    #[test]
    fn first_run_schedules_a_visit_instead_of_spawning_at_once() {
        let st = JState::default();
        assert_eq!(st.plan(1_000, &cfg(), true), Plan::Schedule);
        let mut st = st;
        st.schedule(1_000, &cfg());
        assert_eq!(st.next_spawn, 1_000 + 120 * MIN);
        assert_eq!(st.plan(1_001, &cfg(), true), Plan::Nothing);
    }
    #[test]
    fn he_spawns_when_the_time_comes_and_someone_is_online() {
        let st = JState { next_spawn: 5_000, ..Default::default() };
        assert_eq!(st.plan(4_999, &cfg(), true), Plan::Nothing);
        assert_eq!(st.plan(5_000, &cfg(), true), Plan::Spawn);
        assert_eq!(st.plan(9_000, &cfg(), false), Plan::Nothing);
    }
    #[test]
    fn only_one_journeyman_at_a_time() {
        let mut st = JState { next_spawn: 1, ..Default::default() };
        st.begin(at("a", 100_000), 10, &cfg(), true);
        assert_eq!(st.plan(50_000, &cfg(), true), Plan::Nothing);
        st.next_spawn = 1;
        assert_eq!(st.plan(50_000, &cfg(), true), Plan::Nothing, "never Spawn while one is out");
    }
    #[test]
    fn he_stays_thirty_minutes_then_leaves() {
        let mut st = JState::default();
        let start = 10_000;
        st.begin(at("a", start + 30 * MIN), start, &cfg(), true);
        assert_eq!(st.next_spawn, start + 120 * MIN);
        assert_eq!(st.plan(start + 30 * MIN - 1, &cfg(), true), Plan::Nothing);
        assert_eq!(st.plan(start + 30 * MIN, &cfg(), true), Plan::Despawn);
    }
    #[test]
    fn retiring_queues_him_for_removal_and_frees_the_slot() {
        let mut st = JState::default();
        st.begin(at("a", 100), 0, &cfg(), true);
        let gone = st.retire().unwrap();
        assert_eq!(gone.uuid, "a");
        assert!(st.active.is_none());
        assert!(st.is_leftover("a"));
        st.cleared("a");
        assert!(!st.is_leftover("a"));
        assert!(st.retire().is_none());
    }
    #[test]
    fn an_admin_test_spawn_leaves_the_schedule_alone() {
        let mut st = JState { next_spawn: 777, ..Default::default() };
        st.begin(at("t", 5_000), 100, &cfg(), false);
        assert_eq!(st.next_spawn, 777);
        assert!(st.is_active("t"));
        assert!(!st.is_active("other"));
    }
    #[test]
    fn switching_him_off_sends_him_home() {
        let mut st = JState::default();
        st.begin(at("a", 99_999), 0, &cfg(), true);
        let off = Cfg { enabled: false, ..cfg() };
        assert_eq!(st.plan(10, &off, true), Plan::Despawn);
        assert_eq!(JState::default().plan(10, &off, true), Plan::Nothing);
    }
    #[test]
    fn old_leftovers_are_dropped_and_the_list_stays_short() {
        let mut st = JState::default();
        for i in 0..12 {
            st.begin(at(&format!("j{i}"), 1_000), 0, &cfg(), true);
            st.retire();
        }
        assert_eq!(st.leftovers.len(), 8);
        st.prune(1_000 + 86_399);
        assert_eq!(st.leftovers.len(), 8);
        st.prune(1_000 + 86_400);
        assert!(st.leftovers.is_empty());
    }
    #[test]
    fn he_only_appears_in_the_far_wild() {
        let c = cfg();
        assert!(!spot_ok(&c, 0.0, 0.0));
        assert!(!spot_ok(&c, 300.0, 300.0));
        assert!(spot_ok(&c, 1200.0, -800.0));
        assert!(!spot_ok(&c, 2100.0, 0.0), "outside the 4000 by 4000 world");
        assert!(!spot_ok(&c, 0.0, -2001.0));
    }
    #[test]
    fn a_candidate_is_near_the_anchor_and_legal() {
        let c = cfg();
        let mut rng = Rng(42);
        let mut found = 0;
        for _ in 0..200 {
            if let Some((x, z)) = candidate(&mut rng, &c, 1000.0, 1000.0) {
                let d = ((x - 1000.0).powi(2) + (z - 1000.0).powi(2)).sqrt();
                assert!((46.0..=98.0).contains(&d), "{d}");
                assert!(spot_ok(&c, x, z));
                found += 1;
            }
        }
        assert!(found > 150);
        // Anchored at spawn nothing is legal.
        let mut rng = Rng(7);
        assert!((0..50).all(|_| candidate(&mut rng, &c, 0.0, 0.0).is_none()));
    }
    #[test]
    fn the_entity_data_is_a_persistent_named_wandering_trader_with_a_uuid() {
        let s = snbt([1, -2, 3, -4], 38_400);
        assert!(s.contains(r#"id:"minecraft:wandering_trader""#));
        assert!(s.contains("UUID:[I;1,-2,3,-4]"));
        assert!(s.contains("PersistenceRequired:1b"));
        assert!(s.contains(r#"CustomName:{text:"Journeyman"}"#));
        assert!(s.contains("NoAI:1b") && s.contains("Invulnerable:1b"));
        assert!(s.contains("DespawnDelay:38400"));
        assert!(s.contains("Recipes:[]"));
    }

    // the rumor
    #[test]
    fn the_rumor_names_a_direction_and_no_coordinates() {
        assert_eq!(rumor(1500.0, 100.0), "A Journeyman was spotted out east.");
        assert_eq!(rumor(-1500.0, 100.0), "A Journeyman was spotted out west.");
        assert_eq!(rumor(100.0, -1500.0), "A Journeyman was spotted out north.");
        assert_eq!(rumor(100.0, 1500.0), "A Journeyman was spotted out south.");
        assert_eq!(rumor(1200.0, -1000.0), "A Journeyman was spotted out northeast.");
        assert_eq!(rumor(-1200.0, -1000.0), "A Journeyman was spotted out northwest.");
        assert_eq!(rumor(1200.0, 1000.0), "A Journeyman was spotted out southeast.");
        assert_eq!(rumor(-1200.0, 1000.0), "A Journeyman was spotted out southwest.");
    }
    #[test]
    fn the_rumor_has_no_digits_and_no_ai_tells() {
        for (x, z) in [(1500.0, 100.0), (-1234.0, -1777.0), (900.0, -950.0), (-10.0, 5.0), (1999.0, 1999.0)] {
            let r = rumor(x, z);
            assert!(!r.chars().any(|c| c.is_ascii_digit()), "{r}");
            for bad in ["\u{2014}", "–", "!", "...", "…", "mysterious", "legendary", "ancient", "whisper", "adventurer", "brave", "tapestry", "journey of"] {
                assert!(!r.contains(bad), "{r} contains {bad}");
            }
            assert!(r.starts_with("A Journeyman was spotted ") && r.ends_with('.'));
            assert_eq!(r.lines().count(), 1);
        }
    }
    #[test]
    fn near_spawn_has_no_direction_to_give() {
        assert_eq!(rumor(10.0, -20.0), "A Journeyman was spotted near spawn.");
    }

    // quests
    #[test]
    fn the_pool_is_real_minecraft_items_and_plain_sentences() {
        assert!((4..=6).contains(&QUESTS.len()));
        for q in &QUESTS {
            assert!(q.item.starts_with("minecraft:") && q.count > 0);
            if !q.travel {
                assert!(q.text.ends_with('.') && q.text.starts_with("Bring me "));
                assert_eq!(q.text.matches('.').count(), 1, "one sentence: {}", q.text);
            }
        }
        let ids: BTreeSet<_> = QUESTS.iter().map(|q| q.id).collect();
        assert_eq!(ids.len(), QUESTS.len());
        for item in ["blaze_rod", "crying_obsidian", "heart_of_the_sea", "breeze_rod", "ender_pearl"] {
            assert!(QUESTS.iter().any(|q| q.item.ends_with(item)), "{item}");
        }
        let get = |id: &str| find_quest(id).unwrap();
        assert_eq!((get("blaze").item, get("blaze").count), ("minecraft:blaze_rod", 16));
        assert_eq!((get("crying").count, get("heart").count, get("breeze").count, get("pearls").count), (8, 1, 32, 16));
        assert_eq!((get("walk").item, get("walk").count), ("minecraft:obsidian", 16));
    }
    #[test]
    fn a_player_without_a_job_gets_one_and_a_second_visit_keeps_it() {
        let mut st = JState::default();
        assert!(!st.quests.contains_key("p1"));
        let q = st.assign("p1", 0, 0, 10.0, 20.0).clone();
        assert_eq!(q.id, "blaze");
        assert!(q.dir.is_empty() && !q.reached);
        assert_eq!(st.quests["p1"], q);
        assert!(!st.quests.contains_key("p2"));
    }
    #[test]
    fn the_travel_job_picks_a_direction_and_the_others_do_not() {
        let mut st = JState::default();
        let walk = QUESTS.iter().position(|q| q.travel).unwrap();
        let q = st.assign("p", walk, 1, 100.0, 200.0).clone();
        assert_eq!(q.dir, "east");
        assert_eq!((q.ox, q.oz), (100.0, 200.0));
        assert_eq!(quest_text(&q, 1000), "Walk 1000 blocks east from here, then bring me 16 obsidian.");
        let q = st.assign("p", 2, 3, 0.0, 0.0).clone();
        assert!(q.dir.is_empty());
        assert_eq!(quest_text(&q, 1000), "Bring me a heart of the sea.");
        // Out-of-range picks wrap instead of panicking.
        assert!(!st.assign("p", usize::MAX, usize::MAX, 0.0, 0.0).id.is_empty());
    }
    #[test]
    fn quest_text_is_one_plain_sentence_with_no_ai_tells() {
        for (i, d) in QUESTS.iter().enumerate() {
            let mut st = JState::default();
            let q = st.assign("p", i, 0, 0.0, 0.0).clone();
            let t = quest_text(&q, 1000);
            assert_eq!(t.matches('.').count(), 1, "one sentence: {t}");
            for bad in ["\u{2014}", "–", "!", "…", "quest", "adventurer", "destiny", "legend", "brave", "seeker", "tapestry"] {
                assert!(!t.to_lowercase().contains(bad), "{t} contains {bad}");
            }
            assert!(t.contains(&d.count.to_string()) || d.count == 1);
        }
    }
    #[test]
    fn the_walk_counts_only_in_the_chosen_direction() {
        assert!(travelled("east", 0.0, 0.0, 1000.0, 5.0, 1000.0));
        assert!(!travelled("east", 0.0, 0.0, 999.0, 5.0, 1000.0));
        assert!(!travelled("east", 0.0, 0.0, -1500.0, 0.0, 1000.0));
        assert!(travelled("west", 100.0, 0.0, -900.0, 0.0, 1000.0));
        assert!(travelled("south", 0.0, -50.0, 0.0, 950.0, 1000.0));
        assert!(travelled("north", 0.0, 400.0, 0.0, -600.0, 1000.0));
        assert!(!travelled("", 0.0, 0.0, 5000.0, 5000.0, 1000.0));
        assert!(!travelled("up", 0.0, 0.0, 5000.0, 5000.0, 1000.0));
    }
    #[test]
    fn handing_in_takes_exactly_what_the_job_asks_across_stacks() {
        assert_eq!(plan_take(&[(0, 10), (5, 10)], 16), Some(vec![(0, 10), (5, 6)]));
        assert_eq!(plan_take(&[(3, 64)], 16), Some(vec![(3, 16)]));
        assert_eq!(plan_take(&[(0, 16)], 16), Some(vec![(0, 16)]));
    }
    #[test]
    fn handing_in_too_little_takes_nothing() {
        assert_eq!(plan_take(&[(0, 10), (5, 5)], 16), None);
        assert_eq!(plan_take(&[], 1), None);
        assert_eq!(plan_take(&[(0, 0)], 1), None);
    }
    #[test]
    fn only_plain_stacks_count_for_a_job() {
        let mut s = kit::plain("minecraft:blaze_rod", 16);
        assert!(plain_is(&s, "minecraft:blaze_rod"));
        assert!(!plain_is(&s, "minecraft:breeze_rod"));
        s.custom_name = Some("Named".into());
        assert!(!plain_is(&s, "minecraft:blaze_rod"));
        let mut s = kit::plain("minecraft:blaze_rod", 16);
        s.custom_data = Some("{leafsmp_gem:\"winter\"}".into());
        assert!(!plain_is(&s, "minecraft:blaze_rod"));
    }

    // marks
    #[test]
    fn finishing_a_job_pays_one_mark_and_clears_the_job() {
        let mut st = JState::default();
        st.assign("p", 0, 0, 0.0, 0.0);
        assert_eq!(st.marks_of("p"), 0);
        assert_eq!(st.finish("p"), 1);
        assert!(!st.quests.contains_key("p"));
        st.assign("p", 1, 0, 0.0, 0.0);
        assert_eq!(st.finish("p"), 2);
        assert_eq!(st.marks_of("p"), 2);
        assert_eq!(st.marks_of("someone else"), 0);
    }
    #[test]
    fn marks_belong_to_one_player() {
        let mut st = JState::default();
        st.finish("a");
        st.finish("a");
        st.finish("b");
        assert_eq!((st.marks_of("a"), st.marks_of("b")), (2, 1));
    }
    #[test]
    fn the_mark_counter_never_overflows() {
        let mut st = JState::default();
        st.marks.insert("p".into(), u32::MAX);
        assert_eq!(st.finish("p"), u32::MAX);
    }

    // trades
    #[test]
    fn the_nine_trades_cost_what_the_design_says() {
        let cost = |id: &str| find_trade(id).unwrap().marks;
        assert_eq!(cost("traps"), 1);
        assert_eq!(cost("anchor"), 2);
        assert_eq!(cost("breeze_egg"), 3);
        assert_eq!(cost("villager_egg"), 2);
        assert_eq!(cost("horse_egg"), 1);
        assert_eq!(cost("blaze_egg"), 3);
        assert_eq!(cost("allay_egg"), 1);
        assert_eq!(cost("sniffer_egg"), 2);
        assert_eq!(cost("wolf_egg"), 1);
        assert_eq!(TRADES.len(), 9);
        let ids: BTreeSet<_> = TRADES.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 9);
    }
    #[test]
    fn the_trades_hand_out_the_right_items() {
        let items = |id: &str| find_trade(id).unwrap().items.to_vec();
        assert_eq!(
            items("traps"),
            vec![("minecraft:sticky_piston", 4), ("minecraft:slime_block", 8), ("minecraft:observer", 4), ("minecraft:tnt", 8)]
        );
        assert_eq!(items("anchor"), vec![("minecraft:respawn_anchor", 1), ("minecraft:glowstone", 4)]);
        assert_eq!(items("breeze_egg"), vec![("minecraft:breeze_spawn_egg", 1)]);
        assert_eq!(items("villager_egg"), vec![("minecraft:villager_spawn_egg", 1)]);
        assert_eq!(items("horse_egg"), vec![("minecraft:horse_spawn_egg", 1), ("minecraft:saddle", 1)]);
    }
    #[test]
    fn a_trade_spends_marks_and_keeps_the_rest() {
        let mut st = JState::default();
        st.marks.insert("p".into(), 5);
        assert_eq!(st.redeem("p", "anchor").unwrap().id, "anchor");
        assert_eq!(st.marks_of("p"), 3);
        assert_eq!(st.redeem("p", "breeze_egg").unwrap().id, "breeze_egg");
        assert_eq!(st.marks_of("p"), 0);
    }
    #[test]
    fn a_trade_with_too_few_marks_fails_and_changes_nothing() {
        let mut st = JState::default();
        st.marks.insert("p".into(), 2);
        let before = st.clone();
        let err = st.redeem("p", "breeze_egg").unwrap_err();
        assert!(err.contains("3 Marks") && err.contains("You have 2"), "{err}");
        assert_eq!(st, before);
        // A stranger with none.
        let err = st.redeem("nobody", "traps").unwrap_err();
        assert!(err.contains("1 Mark.") || err.contains("1 Mark "), "{err}");
        assert_eq!(st.marks_of("nobody"), 0);
    }
    #[test]
    fn an_unknown_trade_is_refused() {
        let mut st = JState::default();
        st.marks.insert("p".into(), 9);
        assert!(st.redeem("p", "elytra").is_err());
        assert!(st.redeem("p", "").is_err());
        assert_eq!(st.marks_of("p"), 9);
    }
    #[test]
    fn a_player_cannot_buy_the_same_trade_twice_on_one_mark() {
        let mut st = JState::default();
        st.marks.insert("p".into(), 1);
        assert!(st.redeem("p", "horse_egg").is_ok());
        assert!(st.redeem("p", "horse_egg").is_err());
        assert_eq!(st.marks_of("p"), 0);
    }
    #[test]
    fn the_trade_list_shows_marks_and_every_id() {
        let s = trade_list(2);
        assert!(s.starts_with("You have 2 Marks."));
        for t in &TRADES {
            assert!(s.contains(t.id) && s.contains(t.name), "{s}");
        }
        assert!(trade_list(1).starts_with("You have 1 Mark."));
        assert!(!s.contains('\u{2014}') && !s.contains('!'));
    }

    // anti-exploit
    #[test]
    fn nobody_can_talk_or_trade_from_far_away() {
        let mut st = JState::default();
        st.begin(at("a", 9_999), 0, &cfg(), true);
        let c = cfg();
        assert!(st.near(&c, "minecraft:overworld", 1000.0, 70.0, -900.0));
        assert!(st.near(&c, "minecraft:overworld", 1005.0, 70.0, -900.0));
        assert!(!st.near(&c, "minecraft:overworld", 1007.0, 70.0, -900.0), "just past 6 blocks");
        assert!(!st.near(&c, "minecraft:overworld", 0.0, 70.0, 0.0));
        assert!(!st.near(&c, "minecraft:overworld", 1000.0, 90.0, -900.0), "far above counts as far");
    }
    #[test]
    fn the_wrong_dimension_is_never_near() {
        let mut st = JState::default();
        st.begin(at("a", 9_999), 0, &cfg(), true);
        assert!(!st.near(&cfg(), "minecraft:the_nether", 1000.0, 70.0, -900.0));
    }
    #[test]
    fn nobody_is_near_when_he_is_gone() {
        let st = JState::default();
        assert!(!st.near(&cfg(), "minecraft:overworld", 0.0, 0.0, 0.0));
        let mut st = JState::default();
        st.begin(at("a", 9_999), 0, &cfg(), true);
        st.retire();
        assert!(!st.near(&cfg(), "minecraft:overworld", 1000.0, 70.0, -900.0));
        assert!(!st.is_active("a"));
    }
    #[test]
    fn a_stranger_cannot_be_mistaken_for_him() {
        let mut st = JState::default();
        st.begin(at("real", 9_999), 0, &cfg(), true);
        assert!(st.is_active("real"));
        assert!(!st.is_active("a villager"));
        assert!(!st.is_leftover("real"));
    }
    #[test]
    fn the_state_survives_a_restart() {
        let mut st = JState::default();
        st.begin(at("a", 9_999), 5, &cfg(), true);
        st.assign("p", 5, 2, 1.0, 2.0);
        st.finish("q");
        let json = serde_json::to_string(&st).unwrap();
        let back: JState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, st);
        let old: JState = serde_json::from_str("{}").unwrap();
        assert_eq!(old, JState::default());
    }
    #[test]
    fn config_defaults_and_unknown_keys() {
        let c: Cfg = toml::from_str("").unwrap();
        assert!(c.enabled && c.interval_minutes == 120 && c.stay_minutes == 30 && c.reach == 6.0 && c.travel_blocks == 1000);
        let c: Cfg = toml::from_str("interval_minutes = 60\nstay_minutes = 10").unwrap();
        assert_eq!((c.interval_minutes, c.stay_minutes), (60, 10));
        assert!(toml::from_str::<Cfg>("intervall = 1").is_err());
    }

    // LS-29B: rarity and expanded trades
    #[test]
    fn default_chance_is_ten_and_legacy_toml_gets_it() {
        assert_eq!(Cfg::default().spawn_chance_percent, 10);
        let legacy: Cfg = toml::from_str("enabled = true\ninterval_minutes = 90\nstay_minutes = 20").unwrap();
        assert_eq!(legacy.spawn_chance_percent, 10);
        assert_eq!(legacy.interval_minutes, 90);
        let set: Cfg = toml::from_str("spawn_chance_percent = 25").unwrap();
        assert_eq!(set.spawn_chance_percent, 25);
    }
    #[test]
    fn roll_spawn_zero_never_hundred_always_ten_is_about_ten_percent() {
        let mut rng = Rng(12345);
        assert_eq!((0..1000).filter(|_| roll_spawn(&mut rng, 0)).count(), 0);
        assert_eq!((0..1000).filter(|_| roll_spawn(&mut rng, 100)).count(), 1000);
        assert_eq!((0..1000).filter(|_| roll_spawn(&mut rng, 255)).count(), 1000);
        let hits = (0..10_000).filter(|_| roll_spawn(&mut rng, 10)).count();
        assert!((800..=1200).contains(&hits), "hits {hits}");
    }
    #[test]
    fn a_missed_natural_roll_reschedules_a_full_interval() {
        let mut c = cfg();
        c.spawn_chance_percent = 0;
        let mut st = JState { next_spawn: 5_000, ..Default::default() };
        let mut rng = Rng(1);
        assert_eq!(st.plan(5_000, &c, true), Plan::Spawn);
        assert!(!st.resolve_natural_spawn(5_000, &c, &mut rng));
        assert_eq!(st.next_spawn, 5_000 + c.interval_minutes * 60);
        assert_eq!(st.plan(5_001, &c, true), Plan::Nothing);
        assert_eq!(st.plan(5_000 + c.interval_minutes * 60 - 1, &c, true), Plan::Nothing);
        assert_eq!(st.plan(5_000 + c.interval_minutes * 60, &c, true), Plan::Spawn);
    }
    #[test]
    fn a_winning_natural_roll_leaves_the_clock_for_begin() {
        let mut c = cfg();
        c.spawn_chance_percent = 100;
        let mut st = JState { next_spawn: 5_000, ..Default::default() };
        assert!(st.resolve_natural_spawn(5_000, &c, &mut Rng(1)));
        assert_eq!(st.next_spawn, 5_000);
    }
    #[test]
    fn admin_spawn_ignores_the_roll() {
        // An admin spawn calls begin(natural = false) and never resolve_natural_spawn: the clock stays put.
        let mut c = cfg();
        c.spawn_chance_percent = 0;
        let mut st = JState { next_spawn: 7_777, ..Default::default() };
        st.begin(at("admin", 9_999), 100, &c, false);
        assert!(st.active.is_some());
        assert_eq!(st.next_spawn, 7_777);
    }
    #[test]
    fn all_nine_trades_are_sane_and_week_one_safe() {
        assert_eq!(TRADES.len(), 9);
        let ids: BTreeSet<_> = TRADES.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 9);
        for t in &TRADES {
            assert!(t.marks > 0, "{}", t.id);
            assert!(!t.items.is_empty(), "{}", t.id);
            for &(item, n) in t.items {
                assert!(item.starts_with("minecraft:") && n > 0, "{item}");
                for banned in ["netherite", "mace", "heavy_core", "elytra"] {
                    assert!(!item.contains(banned), "{item}");
                }
            }
        }
        let items = |id: &str| find_trade(id).unwrap().items.to_vec();
        assert_eq!(items("blaze_egg"), vec![("minecraft:blaze_spawn_egg", 1)]);
        assert_eq!(items("allay_egg"), vec![("minecraft:allay_spawn_egg", 1)]);
        assert_eq!(items("sniffer_egg"), vec![("minecraft:sniffer_spawn_egg", 1)]);
        assert_eq!(items("wolf_egg"), vec![("minecraft:wolf_spawn_egg", 1), ("minecraft:bone", 8)]);
    }
}
