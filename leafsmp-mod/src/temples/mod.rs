//! Seasonal temples: four always-on resource POIs. While a player is inside one, mobs spawn in its arena up
//! to a cap that grows with the players there; PvP is on; building is protected (Summer lets players place
//! combat blocks, cleaned up after a while); Summer's and Autumn's chests restock on a schedule. The geometry
//! comes from `temples-layout.toml`, every rate from `[temples]` in config.toml. Pure logic is in `rules`.
use super::*;
use std::rc::Rc;

mod chests;
mod hunt;
pub mod config;
pub mod keys;
pub mod layout;
pub mod rules;
mod page;
mod poi;
mod repair;
pub mod snapshot;
mod text;
pub mod waves;

pub use config::*;
pub use keys::KeyRoll;
pub use layout::*;
pub use rules::*;
pub use text::GUIDE_LINE;

pub struct Runtime {
    pub layout: Option<Rc<Layout>>,
    pub error: Option<String>,
    pub cfg: Rc<Temples>,
    /// What each POI is doing (mobs, players inside, combat blocks).
    pub pois: BTreeMap<String, poi::PoiRun>,
    /// Which POI each online player stands in.
    pub at: BTreeMap<String, String>,
    /// Block fixes a hook queued for another level: (dimension, position, state).
    pub fix: Vec<(String, [i32; 3], String)>,
    /// The last tick the global work ran: a second call with the same tick is another level's pass.
    pub last_tick: Option<u64>,
    pub rng: Rng,
    /// Key and vault rolls (seeded from the clock at load, so a restart does not replay the same keys).
    pub key_rng: Rng,
    /// Test hook: the next kills' key roll is forced (outcome, kills left).
    pub force_key: Option<(KeyRoll, u32)>,
    /// What each temple was built as, and where its auto-repair pass is.
    pub blueprints: BTreeMap<String, Rc<repair::Blueprint>>,
    pub repair: BTreeMap<String, repair::RepairRun>,
    /// Golden snapshots: capture jobs, self-repair passes, cells waiting for a player to move.
    pub snap: snapshot::Runtime,
    /// Players who joined and are due the welcome card: (player id, tick it is due).
    pub welcome: Vec<(String, u64)>,
    /// When each player was last shown a POI's entry message: (player id, POI id) -> tick. Walking along a
    /// region edge must not repeat the title and chat line every few steps.
    pub shown: BTreeMap<(String, String), u64>,
    /// Chest labels: marker id -> (text last sent, unix second it was sent), when each chest was looted (unix
    /// seconds, for the "Empty" moment) and whether the load-time cleanup has run. Not saved.
    pub chest_label: BTreeMap<String, (String, u64)>,
    pub looted_at: BTreeMap<String, u64>,
}
impl Runtime {
    pub fn load(cfg: &Temples) -> Self {
        let (layout, error) = load_layout();
        log_audit(cfg, layout.as_deref());
        Self { layout, error, cfg: Rc::new(cfg.clone()), pois: BTreeMap::new(), at: BTreeMap::new(), fix: Vec::new(), last_tick: None, rng: Rng(0x05EE_D7E3_91E5), key_rng: Rng(level::unix_seconds().wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), force_key: None, blueprints: repair::bundled(), repair: BTreeMap::new(), snap: snapshot::Runtime::default(), welcome: Vec::new(), shown: BTreeMap::new(), chest_label: BTreeMap::new(), looted_at: BTreeMap::new() }
    }
}

/// Log what `Temples::audit` finds. Warnings only: a harmless typo must not stop the mod.
pub fn log_audit(cfg: &Temples, layout: Option<&Layout>) {
    for w in cfg.audit(layout) {
        horizon_mod_sdk::warn(&format!("temples config: {w}"));
    }
}

/// The layout: an admin copy in the mod's data wins over the compiled-in one.
pub fn load_layout() -> (Option<Rc<Layout>>, Option<String>) {
    let text = storage::get("temples-layout.toml").and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| include_str!("../../temples-layout.toml").to_owned());
    match Layout::parse(&text) {
        Ok(l) => (Some(Rc::new(l)), None),
        Err(e) => (None, Some(e)),
    }
}

impl Leaf {
    pub(super) fn tm_on(&self) -> bool {
        self.config.temples.enabled && self.tm.layout.is_some()
    }
    /// Spectators and creative admins are not bound by temple rules.
    pub(super) fn tm_exempt(&self, p: &Player) -> bool {
        matches!(p.game_mode, GameMode::Spectator) || (matches!(p.game_mode, GameMode::Creative) && self.is_admin(&p.id))
    }
    /// Is the player standing in a POI region (where PvP is always on, newbie protection included)?
    pub(super) fn tm_pvp_zone(&self, p: &Player) -> bool {
        self.tm_on() && self.tm.layout.as_ref().is_some_and(|l| l.at(&p.dimension, p.x, p.y, p.z).is_some())
    }
    pub(super) fn tm_secs() -> u64 {
        level::unix_seconds()
    }

    // ------------------------------------------------------------------ ticks

    /// Another level's pass of this tick: only that level's POI work. True when this call was one.
    pub(super) fn tm_extra_pass(&mut self, tick: u64) -> bool {
        if !self.tm_on() {
            return false;
        }
        // Asking for the dimension is also what makes the engine call `tick` once per level.
        let dim = level::active_dimension();
        if self.tm.last_tick == Some(tick) {
            self.tm_pass(&dim, tick);
            return true;
        }
        false
    }

    /// The tick's first call: the global work (who is where, vault clocks), then this level's POI pass.
    pub(super) fn tm_tick(&mut self, tick: u64) {
        if !self.tm_on() {
            return;
        }
        self.tm.last_tick = Some(tick);
        self.tm_welcome_send(tick);
        if tick.is_multiple_of(self.tm.cfg.scan_ticks) {
            self.tm_scan(tick);
        }
        if tick.is_multiple_of(TICKS_PER_SECOND) {
            self.tm_loot_clock();
            self.tm_vault_clock();
        }
        let dim = level::active_dimension();
        self.tm_pass(&dim, tick);
    }

    /// Where is everyone: entering and leaving a POI, and how many are inside each.
    fn tm_scan(&mut self, tick: u64) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for p in players::online() {
            let hit = if self.tm_exempt(&p) { None } else { layout.at(&p.dimension, p.x, p.y, p.z).map(|(id, _)| id.to_owned()) };
            let was = self.tm.at.get(&p.id).cloned();
            match (&hit, &was) {
                (Some(tid), None) => self.tm_entered(&p, tid),
                (Some(tid), Some(old)) if tid != old => self.tm_entered(&p, tid),
                _ => {}
            }
            match hit {
                Some(tid) => {
                    *counts.entry(tid.clone()).or_default() += 1;
                    self.tm.at.insert(p.id.clone(), tid);
                }
                None => {
                    self.tm.at.remove(&p.id);
                }
            }
        }
        for tid in layout.temples.keys() {
            let n = counts.get(tid).copied().unwrap_or(0);
            let run = self.tm.pois.entry(tid.clone()).or_default();
            if n == 0 && run.players > 0 {
                run.empty_since = Some(tick);
            }
            if n > 0 {
                run.empty_since = None;
            } else if run.empty_since.is_none() {
                run.empty_since = Some(tick);
            }
            run.players = n;
        }
    }

    /// A join queues the one-line /leaf pointer; it goes out two seconds later in a call of its own, after the join greeting.
    pub(crate) fn tm_welcome(&mut self, p: &Player) {
        if self.tm_on() {
            let due = self.now + 2 * TICKS_PER_SECOND;
            self.tm.welcome.push((p.id.clone(), due));
        }
    }

    fn tm_welcome_send(&mut self, tick: u64) {
        if self.tm.welcome.is_empty() {
            return;
        }
        let (ready, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.tm.welcome).into_iter().partition(|(_, due)| *due <= tick);
        self.tm.welcome = wait;
        for (id, _) in ready {
            players::tell(&id, &format!("§a{}", text::welcome_line()));
        }
    }

    /// The entry message: a title and an action bar saying what the POI is for, and the vault countdown.
    fn tm_entered(&mut self, p: &Player, tid: &str) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let Some(t) = layout.temples.get(tid) else { return };
        let cfg = self.tm.cfg.clone();
        let Some(poi) = cfg.poi_of(tid) else { return };
        let key = (p.id.clone(), tid.to_owned());
        let now = self.now;
        if self.tm.shown.get(&key).is_some_and(|at| now.saturating_sub(*at) < text::ENTRY_QUIET_SECONDS * TICKS_PER_SECOND) {
            return;
        }
        self.tm.shown.insert(key, now);
        let (title, sub, bar) = text::entry_text(&t.name, poi);
        players::send_title(&p.id, &title, Some(&sub), Some(5), Some(60), Some(15));
        let vault = (poi.restock_hours > 0 && t.waves.chest.is_some()).then(|| self.tm_vault_text(tid));
        let bar = match (&vault, self.state.temples.vaults.get(tid)) {
            (Some(_), v) => format!("{bar} §7| §b{}", text::vault_short(v.is_some_and(|v| v.stocked), v.map_or(0, |v| v.next.saturating_sub(Self::tm_secs())))),
            _ => bar,
        };
        players::send_action_bar(&p.id, &bar);
        players::tell(&p.id, &text::entry_chat(&t.name, poi));
        if let Some(v) = vault {
            players::tell(&p.id, &format!("§b{v}"));
        }
    }

    // ------------------------------------------------------------------ vault

    fn tm_vault_text(&self, tid: &str) -> String {
        let v = self.state.temples.vaults.get(tid);
        text::vault_line(v.is_some_and(|v| v.stocked), v.map_or(0, |v| v.next.saturating_sub(Self::tm_secs())))
    }

    /// Once a second: start a vault's clock the first time, restock it when the time comes and tell the server.
    fn tm_vault_clock(&mut self) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let cfg = self.tm.cfg.clone();
        let now = Self::tm_secs();
        let mut changed = false;
        let mut boss_due: Vec<String> = Vec::new();
        for (tid, t) in &layout.temples {
            let Some(poi) = cfg.poi_of(tid) else { continue };
            if poi.restock_hours == 0 || t.waves.chest.is_none() {
                continue;
            }
            let every = poi.restock_hours * 3600;
            let v = self.state.temples.vaults.entry(tid.clone()).or_insert_with(|| {
                changed = true;
                Vault { next: now + every, stocked: true }
            });
            if now >= v.next {
                while v.next <= now {
                    v.next += every;
                }
                v.stocked = true;
                changed = true;
                if !poi.restock_boss.is_empty() {
                    boss_due.push(tid.clone());
                }
                players::broadcast(&format!("§6[Temples] §eThe {} vault has restocked! §7({}, {})", t.name, poi.resource, poi.difficulty));
            }
        }
        for tid in boss_due {
            self.tm.pois.entry(tid).or_default().boss_due = true;
        }
        if changed {
            self.persist();
        }
    }

    /// A click on a vault chest: the first player takes everything in it; otherwise they see the countdown.
    /// The chest never opens, so the loot cannot be left in it for someone else to be robbed of.
    fn tm_vault_click(&mut self, p: &Player, pos: BlockPos) -> bool {
        let Some(layout) = self.tm.layout.clone() else { return false };
        let Some((tid, t)) = layout.temples.iter().find(|(_, t)| t.dimension == p.dimension && t.waves.chest == Some([pos.x, pos.y, pos.z])) else { return false };
        if self.tm_exempt(p) {
            return true;
        }
        let cfg = self.tm.cfg.clone();
        let stocked = self.state.temples.vaults.get(tid).is_some_and(|v| v.stocked);
        if !stocked {
            players::send_action_bar(&p.id, &format!("§b{}", self.tm_vault_text(tid)));
            return true;
        }
        if let Some(v) = self.state.temples.vaults.get_mut(tid) {
            v.stocked = false;
        }
        let mut got = Vec::new();
        for r in roll_drops(&cfg.drops, tid, "vault", &mut self.tm.rng) {
            players::give_stack(&p.id, &stack_snbt(&r));
            got.push(format!("{}x {}", r.count, r.item.trim_start_matches("minecraft:").replace('_', " ")));
        }
        self.persist();
        players::tell(&p.id, &format!("§6You emptied the {} vault: §f{}", t.name, got.join(", ")));
        players::send_action_bar(&p.id, &format!("§b{}", self.tm_vault_text(tid)));
        players::broadcast(&format!("§6[Temples] §e{} emptied the {} vault.", p.name, t.name));
        true
    }

    // ------------------------------------------------------------------ hooks

    pub(super) fn tm_left(&mut self, p: &Player) {
        self.tm.at.remove(&p.id);
    }

    /// The POI whose region holds a block position, with its config.
    fn tm_poi_at(&self, dim: &str, pos: BlockPos) -> Option<(String, bool)> {
        let layout = self.tm.layout.as_ref()?;
        let (tid, _) = layout.temples.iter().find(|(_, t)| t.dimension == dim && t.region().contains([pos.x, pos.y, pos.z]))?;
        Some((tid.clone(), self.tm.cfg.poi_of(tid).is_some_and(|p| p.combat)))
    }
    fn tm_combat_item(&self, stack: &str) -> bool {
        let id = spawnzone::short_id(stack);
        self.tm.cfg.combat_items.iter().any(|c| c == id)
    }
    fn tm_combat_used(&mut self, tid: &str) {
        let now = self.now;
        let run = self.tm.pois.entry(tid.to_owned()).or_default();
        run.combat_since.get_or_insert(now);
    }

    /// One zone per POI region: no breaking or placing, no buckets, fire or grief items inside, and no fluid
    /// or fire items within the buffer around it. Chests, doors and levers still work (no lockdown).
    pub(super) fn tm_zones(&self) -> Vec<SpawnZone> {
        if !self.tm_on() {
            return Vec::new();
        }
        let buffer = self.config.spawn_zone.buffer;
        self.tm.layout.as_ref().map_or_else(Vec::new, |l| {
            l.temples
                .values()
                .map(|t| SpawnZone { enabled: true, dimension: t.dimension.clone(), min: t.region().min, max: t.region().max, buffer, lockdown: false, ..SpawnZone::default() })
                .collect()
        })
    }

    /// A block broken in a POI is put back (after the fact), unless a player placed it as a combat block.
    pub(super) fn tm_block_broken(&mut self, p: &Player, pos: BlockPos, state: &str) {
        if !self.tm_on() || self.is_admin(&p.id) {
            return;
        }
        let Some((tid, _)) = self.tm_poi_at(&p.dimension, pos) else { return };
        if let Some(run) = self.tm.pois.get_mut(&tid)
            && let Some(i) = run.combat_blocks.iter().position(|(q, _)| *q == [pos.x, pos.y, pos.z])
        {
            run.combat_blocks.remove(i);
            return;
        }
        self.tm_set(&p.dimension, [pos.x, pos.y, pos.z], state);
        players::send_action_bar(&p.id, "§cYou can't break blocks in the temple.");
    }
    /// A block placed in a POI is taken away again and refunded, unless it is a combat block of a combat POI.
    pub(super) fn tm_block_placed(&mut self, p: &Player, pos: BlockPos, state: &str) {
        if !self.tm_on() || self.is_admin(&p.id) {
            return;
        }
        let Some((tid, combat)) = self.tm_poi_at(&p.dimension, pos) else { return };
        let item = spawnzone::placed_item(state);
        if combat && item.as_deref().is_some_and(|i| self.tm_combat_item(&format!("id:\"{i}\""))) {
            let id = state.split('[').next().unwrap_or(state).to_owned();
            self.tm.pois.entry(tid.clone()).or_default().combat_blocks.push(([pos.x, pos.y, pos.z], id));
            self.tm_combat_used(&tid);
            return;
        }
        self.tm_set(&p.dimension, [pos.x, pos.y, pos.z], "minecraft:air");
        if let Some(item) = item {
            players::give_item(&p.id, &super::kit::plain(&item, 1));
        }
        players::send_action_bar(&p.id, "§cYou can't build in the temple.");
    }
    /// A click on a vault chest is handled here; buckets, fire and the like never work in a POI or just outside
    /// it, except the combat items of a combat POI.
    pub(super) fn tm_item_use(&mut self, p: &Player, hand: &str, pos: BlockPos, face: &str, stack: &str) -> bool {
        if !self.tm_on() {
            return false;
        }
        if self.tm_vault_click(p, pos) || self.tm_loot_click(p, pos) {
            return true;
        }
        if self.tm_vault_block_click(p, hand, pos) || self.tm_table_refused(p, pos) {
            return true;
        }
        if let Some((tid, true)) = self.tm_poi_at(&p.dimension, pos)
            && self.tm_combat_item(stack)
            && !self.is_admin(&p.id)
        {
            self.tm_combat_used(&tid);
            return false;
        }
        self.tm_zones().iter().any(|z| self.zone_item_use_in(z, "the temple", p, pos, face, stack))
    }
    pub(super) fn tm_action(&mut self, p: &Player, action: &str, stack: &str) -> bool {
        if !self.tm_on() {
            return false;
        }
        if action == "use-item"
            && self.tm_combat_item(stack)
            && let Some(tid) = self.tm.at.get(&p.id).cloned()
            && self.tm.cfg.poi_of(&tid).is_some_and(|x| x.combat)
        {
            return false;
        }
        self.tm_zones().iter().any(|z| self.zone_action_in(z, "the temple", p, action, stack))
    }

    // ------------------------------------------------------------------ altar

    /// Where a season's gem altar goes: the layout's `altar`, when the POI has one.
    pub(super) fn tm_altar_site(&self, season: &str) -> Option<(String, i32, i32, i32)> {
        if !self.tm_on() {
            return None;
        }
        let (_, t) = self.tm.layout.as_ref()?.of_season(season)?;
        let a = t.waves.altar?;
        Some((t.dimension.clone(), a[0], a[1], a[2]))
    }

    // ------------------------------------------------------------------ commands

    pub(super) fn tm_command(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let words: Vec<&str> = args.split_whitespace().collect();
        match words.as_slice() {
            [] | ["menu"] => self.menu(p, "temples"),
            ["status"] => Ok(Some(self.tm_status())),
            ["admin", rest @ ..] => {
                if !self.is_admin(&p.id) {
                    return Err("only admins can use temple admin commands".into());
                }
                self.tm_admin(p, rest)
            }
            _ => Err("usage: /temples [status]".into()),
        }
    }
    fn tm_status(&self) -> String {
        let Some(layout) = &self.tm.layout else {
            return format!("Temples are off ({}).", self.tm.error.as_deref().unwrap_or("disabled"));
        };
        let note = self.config.temples_error.as_ref().map(|e| format!("[config.toml [temples] ignored, defaults in use: {e}]\n")).unwrap_or_default();
        let cfg = &self.tm.cfg;
        let mut out = Vec::new();
        for (id, t) in &layout.temples {
            let Some(poi) = cfg.poi_of(id) else { continue };
            let run = self.tm.pois.get(id);
            let mut line = text::status_line(cfg, poi, run.map_or(0, |r| r.players), run.map_or(0, |r| r.tracked.iter().filter(|m| !m.guard).count()));
            let guards = run.map_or(0, |r| r.tracked.iter().filter(|m| m.guard).count());
            line += &format!(", {guards} guards, {}", t.name);
            if poi.restock_hours > 0 && t.waves.chest.is_some() {
                line += &format!(", {}", self.tm_vault_text(id));
            }
            if self.tm_has_waves(id, t) {
                let n = cfg.wave.iter().filter(|w| w.temple == *id).count();
                let w = run.map(|r| &r.wave);
                line += &format!(", wave {}/{n} {}", w.map_or(0, |w| w.number), w.map_or("idle", |w| waves::phase_word(w.phase)));
            }
            if !t.waves.loot_chests.is_empty() {
                let l = self.state.temples.loot.get(id);
                let secs = l.map_or(0, |l| l.next.saturating_sub(Self::tm_secs()));
                line += &format!(", chests {}/{} looted, refill in {}m{:02}s", l.map_or(0, |l| l.opened.len()), t.waves.loot_chests.len(), secs / 60, secs % 60);
            }
            out.push(line);
        }
        note + &out.join("\n")
    }
    fn tm_admin(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        let layout = self.tm.layout.clone().ok_or("temples are off")?;
        match words {
            ["reload"] => {
                let (l, e) = load_layout();
                log_audit(&self.config.temples, l.as_deref());
                self.tm.layout = l;
                self.tm.error = e.clone();
                Ok(Some(e.map_or("layout reloaded".to_owned(), |e| format!("layout error: {e}"))))
            }
            ["status"] => Ok(Some(self.tm_status())),
            ["keys", rest @ ..] => self.tm_keys_admin(p, rest),
            ["netherite", n] => {
                let n = n.parse::<u32>().map_err(|_| "amount must be a number".to_owned())?;
                self.tm_netherite_event(p, n)
            }
            ["restock", tid] => {
                let every = self.tm.cfg.poi_of(tid).map_or(0, |p| p.restock_hours) * 3600;
                if every == 0 || !layout.temples.contains_key(*tid) {
                    return Err("that temple has no vault".into());
                }
                self.state.temples.vaults.insert((*tid).to_owned(), Vault { next: Self::tm_secs() + every, stocked: true });
                self.persist();
                Ok(Some(format!("{tid} vault restocked by hand.")))
            }
            ["vault", tid, secs] => {
                let secs = secs.parse::<u64>().map_err(|_| "seconds must be a number".to_owned())?;
                if !layout.temples.contains_key(*tid) || self.tm.cfg.poi_of(tid).is_none_or(|p| p.restock_hours == 0) {
                    return Err("that temple has no vault".into());
                }
                self.state.temples.vaults.insert((*tid).to_owned(), Vault { next: Self::tm_secs() + secs, stocked: false });
                self.persist();
                Ok(Some(format!("{tid} vault is empty and restocks in {secs} s.")))
            }
            ["wave", tid, n] => {
                let n = n.parse::<u32>().map_err(|_| "wave must be a number".to_owned())?;
                let t = layout.temples.get(*tid).ok_or("no such temple")?;
                if !self.tm_has_waves(tid, t) || n == 0 || n as usize > self.tm.cfg.wave.iter().filter(|w| w.temple == *tid).count() {
                    return Err("that temple has no such wave".into());
                }
                self.tm_despawn(t, tid);
                let w = &mut self.tm.pois.entry((*tid).to_owned()).or_default().wave;
                w.queue.clear();
                w.phase = if n == 1 { waves::Phase::Idle } else { waves::Phase::Gap(0) };
                w.number = n - 1;
                Ok(Some(format!("{tid}: wave {n} starts at the next pass.")))
            }
            ["loot", tid, secs] => {
                let secs = secs.parse::<u64>().map_err(|_| "seconds must be a number".to_owned())?;
                if !layout.temples.get(*tid).is_some_and(|t| !t.waves.loot_chests.is_empty()) {
                    return Err("that temple has no loot chests".into());
                }
                self.state.temples.loot.entry((*tid).to_owned()).or_default().next = Self::tm_secs() + secs;
                self.persist();
                Ok(Some(format!("{tid}: the loot chests refill in {secs} s.")))
            }
            ["guards", tid] => {
                if !layout.temples.contains_key(*tid) {
                    return Err("no such temple".into());
                }
                let run = self.tm.pois.entry((*tid).to_owned()).or_default();
                let n = run.due.len();
                run.due.clear();
                Ok(Some(format!("{tid}: {n} guard(s) waiting to respawn will come back at the next spawn pass.")))
            }
            _ => Err("usage: /temples admin reload|status|restock <t>|vault <t> <seconds>|wave <t> <n>|loot <t> <seconds>|guards <t>".into()),
        }
    }
}
