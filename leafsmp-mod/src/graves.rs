//! Death gravestones. A player under `set-death-keep` keeps everything when they die; the death hook takes it all
//! out of the body losslessly (`players.take-death-loot`, `ItemStack.CODEC` SNBT) and puts it in a grave: a
//! reinforced-deepslate block (no inventory, so no hopper can drain it; survival players cannot break it and
//! explosions and pistons leave it alone) with a floating label "<player>'s grave" and the time left. A
//! right-click gives the items and the experience and removes the grave. Graves are saved (`state.json` holds the
//! small record, `grave-<id>.json` the items) and expire after `expire_hours`; their items are then lost, or
//! dropped when `drop_on_expire` is on.
//!
//! The level calls (blocks, labels, item entities) only reach the level a call runs in, so a grave is made and
//! removed by the pass of its own dimension (`grave_dim_pass`). Until then it is only a record plus its items in
//! storage, so nothing is lost when the death was in another level or an unloaded chunk.
//!
//! The POI self-repair (`temples/snapshot.rs`, `temples/repair.rs`) never touches a grave's cell while the grave
//! exists, and graves are never part of a snapshot (they are not written into `poi-snapshot-*.bin`).
use super::*;

/// The custom_data key whose stacks still drop at death. No item has it: everything goes to the grave.
pub(super) const KEEP_KEY: &str = "leafsmp_grave_no_such_key";

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Graves {
    /// Turn graves off: items then drop where the player died (vanilla).
    pub enabled: bool,
    /// Hours a grave lasts, counted in real time (also across restarts). Fractions allowed.
    pub expire_hours: f64,
    /// Whether players other than the owner can loot a grave (it is a PvP server).
    pub others_can_loot: bool,
    /// Minutes at the start of a grave's life during which only the owner can loot it.
    pub owner_only_minutes: f64,
    /// At expiry the items drop on the ground instead of being lost.
    pub drop_on_expire: bool,
    /// The grave block.
    pub block: String,
    /// The floating label; `{player}` and `{time}` are replaced.
    pub label: String,
    /// Label height above the block's bottom.
    pub label_height: f64,
    /// How far from the death spot (blocks) to look for a free cell when it is inside a block or lava.
    pub search_radius: i32,
    /// At most this many graves per dimension get a floating label (the engine limits a mod to 64 markers a
    /// dimension, and the temples use some).
    pub max_labels: usize,
    /// Seconds between label updates of a grave whose text did not change.
    pub label_refresh_seconds: u64,
}
impl Default for Graves {
    fn default() -> Self {
        Self {
            enabled: true,
            expire_hours: 12.0,
            others_can_loot: true,
            owner_only_minutes: 0.0,
            drop_on_expire: false,
            block: "minecraft:reinforced_deepslate".into(),
            label: "§7☠ §f{player}'s grave §e{time}".into(),
            label_height: 1.3,
            search_radius: 4,
            max_labels: 30,
            label_refresh_seconds: 300,
        }
    }
}
impl Graves {
    pub(super) fn valid(&self) -> Result<(), String> {
        if !(self.expire_hours.is_finite() && self.expire_hours > 0.0 && self.expire_hours <= 24.0 * 365.0) {
            return Err("graves.expire_hours must be above 0 and at most 8760".into());
        }
        if !(self.owner_only_minutes.is_finite() && self.owner_only_minutes >= 0.0) {
            return Err("graves.owner_only_minutes must be 0 or more".into());
        }
        if !self.block.starts_with("minecraft:") || self.block.contains(['[', ' ']) || self.block.ends_with("chest") || self.block.ends_with("barrel") || self.block.contains("shulker") || self.block.contains("hopper") {
            return Err("graves.block must be a plain block id without an inventory".into());
        }
        if !(0..=16).contains(&self.search_radius) || !self.label_height.is_finite() {
            return Err("graves.search_radius must be 0 to 16 and label_height a number".into());
        }
        Ok(())
    }
    fn expire_secs(&self) -> u64 {
        ((self.expire_hours * 3600.0).round() as u64).max(1)
    }
    fn owner_only_secs(&self) -> u64 {
        (self.owner_only_minutes * 60.0).round() as u64
    }
}

/// One grave. `pos` is None until the pass of its dimension has found a free cell and put the block there.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Grave {
    pub id: u64,
    pub owner: String,
    pub name: String,
    pub dim: String,
    /// Where the player died.
    pub at: [i32; 3],
    #[serde(default)]
    pub pos: Option<[i32; 3]>,
    /// Unix seconds.
    pub created: u64,
    /// The block the grave replaced (air, water ...), put back when the grave goes.
    #[serde(default)]
    pub replaced: String,
    /// Experience points the grave gives.
    #[serde(default)]
    pub xp: u32,
    #[serde(default)]
    pub tries: u32,
}

/// A grave that is over (looted or expired) whose block and label the pass of its dimension still has to remove.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Gone {
    pub id: u64,
    pub dim: String,
    pub at: [i32; 3],
    #[serde(default)]
    pub pos: Option<[i32; 3]>,
    #[serde(default)]
    pub replaced: String,
    /// Drop the stored items at the grave (expiry with `drop_on_expire`).
    #[serde(default)]
    pub drop_items: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct GraveState {
    #[serde(default)]
    pub next: u64,
    #[serde(default)]
    pub graves: Vec<Grave>,
    #[serde(default)]
    pub gone: Vec<Gone>,
}

/// Not saved.
#[derive(Default)]
pub(super) struct Runtime {
    /// The latest tick seen: a second call with the same tick is another level's pass.
    pub seen: Option<u64>,
    /// Grave id to its label text and the second it was sent; absent until this run made the label.
    pub label: BTreeMap<u64, (String, u64)>,
    pub policy_set: bool,
}

fn items_key(id: u64) -> String {
    format!("grave-{id}.json")
}
pub(super) fn label_id(id: u64) -> String {
    format!("leafsmp:grave:{id}")
}
fn kind(s: &str) -> &str {
    s.split('[').next().unwrap_or(s)
}
/// A cell the grave block may take: nothing there, water, or a plant that is trampled anyway.
fn replaceable(s: &str) -> bool {
    matches!(kind(s), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | "minecraft:water" | "minecraft:short_grass" | "minecraft:fern" | "minecraft:snow")
}
/// A floor that holds the grave up and is not a hazard.
fn floor(s: &str) -> bool {
    let k = kind(s);
    !replaceable(s) && !k.ends_with("lava") && !k.contains("fire") && !k.ends_with("_slab_none") && k != "minecraft:barrier" && k != "minecraft:light"
}
fn pos_of(p: [i32; 3]) -> level::BlockPos {
    level::BlockPos { x: p[0], y: p[1], z: p[2] }
}
/// `11h 59m`, `59m 10s`, `45s`.
pub(super) fn left_text(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

/// Where a grave goes for a death at `at`: the free cell nearest to it (a cell with a floor under it first), or,
/// for a void death or a spot with no free cell near it, the highest free cell with a floor in the column.
/// Err when the chunk is not loaded yet (try again later); Ok(None) when no cell was found.
pub(super) fn find_spot(dim: &str, at: [i32; 3], radius: i32) -> Result<Option<([i32; 3], String)>, ()> {
    let get = |p: [i32; 3]| level::get_block(dim, pos_of(p));
    // The chunk of the death must be loaded; a death below the world is read at the world's bottom.
    let probe = [at[0], at[1].clamp(-60, 300), at[2]];
    if get(probe).is_none() {
        return Err(());
    }
    let void = at[1] < -64;
    if !void {
        let mut cells: Vec<([i32; 3], i32)> = Vec::new();
        for dy in -2..=3 {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    cells.push(([at[0] + dx, at[1] + dy, at[2] + dz], dx * dx + dz * dz + dy * dy * 2));
                }
            }
        }
        cells.sort_by_key(|c| c.1);
        let mut free: Vec<([i32; 3], String, bool)> = Vec::new();
        for (p, _) in &cells {
            if let Some(b) = get(*p)
                && replaceable(&b)
            {
                let below = get([p[0], p[1] - 1, p[2]]).is_some_and(|s| floor(&s));
                if below {
                    return Ok(Some((*p, b)));
                }
                free.push((*p, b, below));
                if free.len() >= 6 {
                    break;
                }
            }
        }
        if let Some((p, b, _)) = free.into_iter().next() {
            return Ok(Some((p, b)));
        }
    }
    // Void or no free cell: the highest cell with a floor, in this column, then the columns around it.
    let top = if dim.contains("nether") { 120 } else { 318 };
    let mut columns = vec![(0, 0)];
    columns.extend([(3, 0), (-3, 0), (0, 3), (0, -3), (3, 3), (-3, -3), (3, -3), (-3, 3)]);
    for (dx, dz) in columns {
        let (x, z) = (at[0] + dx, at[2] + dz);
        let mut y = top;
        while y > -63 {
            match (get([x, y, z]), get([x, y - 1, z])) {
                (Some(here), Some(below)) if replaceable(&here) && floor(&below) => return Ok(Some(([x, y, z], here))),
                (None, _) => break,
                _ => {}
            }
            y -= 1;
        }
    }
    Ok(None)
}

impl Leaf {
    // ------------------------------------------------------------------ queries (the POI repair uses these)

    /// The block cells of this dimension that graves occupy, or are about to be cleared from. The POI self-repair
    /// leaves them alone while the grave exists.
    pub(super) fn grave_cells(&self, dim: &str) -> Vec<[i32; 3]> {
        let g = &self.state.graves;
        g.graves.iter().filter(|x| x.dim == dim).filter_map(|x| x.pos).chain(g.gone.iter().filter(|x| x.dim == dim).filter_map(|x| x.pos)).collect()
    }

    // ------------------------------------------------------------------ death

    /// Every player keeps their items at death and hands them to the death hook (see `KEEP_KEY`).
    pub(super) fn grave_policy(&self, id: &str) {
        let key = self.config.graves.enabled.then(|| KEEP_KEY.to_owned());
        players::set_death_keep(id, key.as_deref());
    }

    /// The death hook: all items and the dropped experience into a grave. `extra` is the Leaf Shard the death
    /// drops (not part of the body); it goes into the grave with the rest. Returns true when the caller must drop
    /// `extra` on the ground itself (graves off, as before).
    pub(super) fn grave_died(&mut self, p: &Player, extra: Option<&str>) -> bool {
        if !self.config.graves.enabled {
            return extra.is_some();
        }
        let mut stacks = players::take_death_loot(&p.id);
        stacks.extend(extra.map(str::to_owned));
        let xp = players::take_death_xp(&p.id);
        if stacks.is_empty() && xp == 0 {
            return false;
        }
        let id = self.state.graves.next + 1;
        let stored = serde_json::to_vec(&stacks).map_err(|e| e.to_string()).and_then(|b| storage::set(&items_key(id), &b));
        if let Err(e) = stored {
            // Never lose them: the player keeps everything, as with keepInventory.
            horizon_mod_sdk::warn(&format!("graves: could not store {}'s items ({e}); returned to the player", p.name));
            for s in &stacks {
                players::give_stack(&p.id, s);
            }
            players::give_experience(&p.id, xp);
            return false;
        }
        self.state.graves.next = id;
        let at = [p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32];
        self.state.graves.graves.push(Grave { id, owner: p.id.clone(), name: p.name.clone(), dim: p.dimension.clone(), at, created: level::unix_seconds(), xp, ..Grave::default() });
        self.persist();
        horizon_mod_sdk::info(&format!("graves: {} died at {} {} {} ({}): {} stacks, {xp} xp -> grave {id}", p.name, at[0], at[1], at[2], p.dimension, stacks.len()));
        false
    }

    // ------------------------------------------------------------------ ticks

    /// Once a second (first call of a tick): expiry, and the death policy for everyone online.
    pub(super) fn grave_second(&mut self, tick: u64) {
        if !self.grave_rt.policy_set || tick.is_multiple_of(1200) {
            self.grave_rt.policy_set = true;
            for p in players::online() {
                self.grave_policy(&p.id);
            }
        }
        if !tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let now = level::unix_seconds();
        let expire = self.config.graves.expire_secs();
        let drop = self.config.graves.drop_on_expire;
        let mut changed = false;
        let mut i = 0;
        while i < self.state.graves.graves.len() {
            let g = &self.state.graves.graves[i];
            if now >= g.created + expire {
                let g = self.state.graves.graves.remove(i);
                horizon_mod_sdk::info(&format!("graves: grave {} of {} expired", g.id, g.name));
                if let Some(owner) = players::online().iter().find(|p| p.id == g.owner) {
                    players::tell(&owner.id, "§7Your grave crumbled to dust; its items are gone.");
                }
                self.grave_end(g, drop);
                changed = true;
            } else {
                i += 1;
            }
        }
        if changed {
            self.persist();
        }
    }

    /// Move a grave to the removal list (its block and label go when its dimension's pass runs). Not saved here.
    fn grave_end(&mut self, g: Grave, drop_items: bool) {
        self.state.graves.gone.push(Gone { id: g.id, dim: g.dim, at: g.at, pos: g.pos, replaced: g.replaced, drop_items });
    }

    /// This level's graves: remove what is over, place and label what is new. Every call (the tick's first, and
    /// the other levels' passes) works only on the graves of the level it runs in.
    pub(super) fn grave_dim_pass(&mut self, tick: u64) {
        if self.state.graves.graves.is_empty() && self.state.graves.gone.is_empty() && self.grave_rt.label.is_empty() {
            return;
        }
        let dim = level::active_dimension();
        let cfg = self.config.graves.clone();
        let mut changed = false;
        // ---- what is over
        let mut keep: Vec<Gone> = Vec::new();
        for g in std::mem::take(&mut self.state.graves.gone) {
            if g.dim != dim {
                keep.push(g);
                continue;
            }
            // A grave that was placed needs its chunk loaded to clear the block and label.
            let probe = g.pos.unwrap_or(g.at);
            if level::get_block(&dim, pos_of([probe[0], probe[1].clamp(-60, 300), probe[2]])).is_none() {
                keep.push(g);
                continue;
            }
            if let Some(pos) = g.pos {
                if level::get_block(&dim, pos_of(pos)).is_some_and(|b| kind(&b) == cfg.block) {
                    let back = if g.replaced.is_empty() { "minecraft:air" } else { &g.replaced };
                    level::set_block(&dim, pos_of(pos), back);
                }
                level::remove_item_marker(&label_id(g.id), &dim);
            }
            if g.drop_items
                && let Some(bytes) = storage::get(&items_key(g.id))
                && let Ok(stacks) = serde_json::from_slice::<Vec<String>>(&bytes)
            {
                let at = g.pos.unwrap_or(g.at);
                for s in &stacks {
                    if !players::drop_stack(&dim, f64::from(at[0]) + 0.5, f64::from(at[1]) + 0.5, f64::from(at[2]) + 0.5, s) {
                        horizon_mod_sdk::warn(&format!("graves: grave {} item could not be dropped: {s}", g.id));
                    }
                }
            }
            storage::delete(&items_key(g.id));
            self.grave_rt.label.remove(&g.id);
            changed = true;
        }
        self.state.graves.gone = keep;
        // ---- what is new or needs its block/label kept
        let now = level::unix_seconds();
        let mut idx: Vec<usize> = (0..self.state.graves.graves.len()).filter(|i| self.state.graves.graves[*i].dim == dim).collect();
        // The newest graves get the labels.
        idx.sort_by_key(|i| std::cmp::Reverse(self.state.graves.graves[*i].id));
        let mut labels = 0;
        let mut giveups: Vec<u64> = Vec::new();
        for i in idx {
            let g = self.state.graves.graves[i].clone();
            let pos = match g.pos {
                Some(p) => p,
                None => {
                    if !tick.is_multiple_of(20) {
                        continue;
                    }
                    match find_spot(&dim, g.at, cfg.search_radius) {
                        Err(()) => continue,
                        Ok(None) => {
                            let gm = &mut self.state.graves.graves[i];
                            gm.tries += 1;
                            if gm.tries >= 30 {
                                giveups.push(gm.id);
                            }
                            continue;
                        }
                        Ok(Some((p, replaced))) => {
                            level::set_block(&dim, pos_of(p), &cfg.block);
                            let gm = &mut self.state.graves.graves[i];
                            gm.pos = Some(p);
                            gm.replaced = replaced;
                            changed = true;
                            if players::online().iter().any(|o| o.id == g.owner) {
                                let nether_end = if dim == "minecraft:overworld" { String::new() } else { format!(" in {}", dim.trim_start_matches("minecraft:")) };
                                players::tell(&g.owner, &format!("§7☠ Your items are in a grave at §f{} {} {}{nether_end}§7. It lasts {}; right-click it to get everything back.", p[0], p[1], p[2], left_text(cfg.expire_secs())));
                            }
                            p
                        }
                    }
                }
            };
            // Keep the block there (something may have overwritten it; the cell is only touched when loaded).
            if tick.is_multiple_of(40)
                && let Some(b) = level::get_block(&dim, pos_of(pos))
                && kind(&b) != cfg.block
            {
                level::set_block(&dim, pos_of(pos), &cfg.block);
            }
            if labels >= cfg.max_labels || level::get_block(&dim, pos_of(pos)).is_none() {
                self.grave_rt.label.remove(&g.id);
                continue;
            }
            labels += 1;
            let left = (g.created + cfg.expire_secs()).saturating_sub(now);
            let text = cfg.label.replace("{player}", &g.name).replace("{time}", &left_text(left));
            let stale = match self.grave_rt.label.get(&g.id) {
                None => true,
                Some((last, at)) => *last != text && now.saturating_sub(*at) >= if left < 3600 { 1 } else { 30 } || now.saturating_sub(*at) >= cfg.label_refresh_seconds,
            };
            if !stale {
                continue;
            }
            let marker = level::ItemMarker { x: f64::from(pos[0]) + 0.5, y: f64::from(pos[1]) + cfg.label_height, z: f64::from(pos[2]) + 0.5, item: "minecraft:air".into(), item_model: None, custom_model_data: None, label: text.clone(), yaw: 0.0 };
            // The first label in this run replaces whatever the world saved for it.
            if !self.grave_rt.label.contains_key(&g.id) {
                level::remove_item_marker(&label_id(g.id), &dim);
            }
            if level::set_item_marker(&label_id(g.id), &dim, &marker) {
                self.grave_rt.label.insert(g.id, (text, now));
            }
        }
        // A grave no free cell was found for in 30 tries: the owner gets everything back instead.
        for id in giveups {
            let Some(at) = self.state.graves.graves.iter().position(|g| g.id == id) else { continue };
            let g = self.state.graves.graves[at].clone();
            if !players::online().iter().any(|o| o.id == g.owner) {
                self.state.graves.graves[at].tries = 0;
                continue;
            }
            self.state.graves.graves.remove(at);
            self.grave_end(Grave { pos: None, ..g.clone() }, false);
            self.persist();
            self.grave_give(&g.owner, &g, "No place was found for your grave, so here is everything back.");
            return;
        }
        if changed {
            self.persist();
        }
    }

    /// Hand a grave's items and experience to a player (the grave's record is already gone or going).
    fn grave_give(&mut self, to: &str, g: &Grave, why: &str) {
        let stacks: Vec<String> = storage::get(&items_key(g.id)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let me = players::online().into_iter().find(|p| p.id == to);
        let mut lost = 0;
        for s in &stacks {
            if !players::give_stack(to, s) {
                let dropped = me.as_ref().is_some_and(|p| players::drop_stack(&p.dimension, p.x, p.y, p.z, s));
                if !dropped {
                    lost += 1;
                    horizon_mod_sdk::warn(&format!("graves: grave {} item could not be given: {s}", g.id));
                }
            }
        }
        if g.xp > 0 {
            players::give_experience(to, g.xp);
        }
        storage::delete(&items_key(g.id));
        players::tell(to, &format!("§a{why}{}", if lost > 0 { format!(" §c{lost} stacks could not be returned (logged for an admin).") } else { String::new() }));
    }

    // ------------------------------------------------------------------ clicks

    /// A right-click on a grave block. True when it was one (the click is used up).
    pub(super) fn grave_click(&mut self, p: &Player, pos: BlockPos) -> bool {
        let at = [pos.x, pos.y, pos.z];
        let Some(i) = self.state.graves.graves.iter().position(|g| g.dim == p.dimension && g.pos == Some(at)) else { return false };
        let cfg = self.config.graves.clone();
        let g = self.state.graves.graves[i].clone();
        if g.owner != p.id {
            let age = level::unix_seconds().saturating_sub(g.created);
            if !cfg.others_can_loot {
                players::send_action_bar(&p.id, &format!("§cThis is {}'s grave. Only they can open it.", g.name));
                return true;
            }
            if age < cfg.owner_only_secs() {
                players::send_action_bar(&p.id, &format!("§cThis is {}'s grave. Only they can open it for another {}.", g.name, left_text(cfg.owner_only_secs() - age)));
                return true;
            }
        }
        // Remove it first (saved), then hand the items over: a crash in between leaves them in storage.
        let g = self.state.graves.graves.remove(i);
        self.grave_end(g.clone(), false);
        self.persist();
        let why = if g.owner == p.id { "You open your grave.".to_owned() } else { format!("You open {}'s grave.", g.name) };
        self.grave_give(&p.id, &g, &why);
        if g.owner != p.id
            && players::online().iter().any(|o| o.id == g.owner)
        {
            players::tell(&g.owner, &format!("§c{} opened your grave.", p.name));
        }
        horizon_mod_sdk::info(&format!("graves: {} opened {}'s grave {}", p.name, g.name, g.id));
        true
    }

    /// A grave block broken (creative or an admin): it comes back; the way to open it is a right-click.
    pub(super) fn grave_block_broken(&mut self, p: &Player, pos: BlockPos, state: &str) {
        let at = [pos.x, pos.y, pos.z];
        if self.state.graves.graves.iter().any(|g| g.dim == p.dimension && g.pos == Some(at)) && kind(state) == self.config.graves.block {
            level::set_block(&p.dimension, pos_of(at), state);
            players::send_action_bar(&p.id, "§7Right-click a grave to open it.");
        }
    }

    /// `/graves`: your graves and where they are.
    pub(super) fn graves_command(&self, p: &Player) -> Result<Option<String>, String> {
        if !self.config.graves.enabled {
            return Ok(Some("Graves are off.".into()));
        }
        let now = level::unix_seconds();
        let expire = self.config.graves.expire_secs();
        let mut out = Vec::new();
        for g in self.state.graves.graves.iter().filter(|g| g.owner == p.id) {
            let left = (g.created + expire).saturating_sub(now);
            let at = g.pos.unwrap_or(g.at);
            let spot = if g.pos.is_some() { "" } else { " (still being placed)" };
            out.push(format!("§7☠ §f{} {} {} §7in {}{spot}, {} left", at[0], at[1], at[2], g.dim.trim_start_matches("minecraft:"), left_text(left)));
        }
        Ok(Some(if out.is_empty() { "You have no graves.".to_owned() } else { out.join("\n") }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_documented_ones_and_old_sections_fill_in() {
        let g = Graves::default();
        assert!(g.enabled && g.others_can_loot && !g.drop_on_expire && g.expire_hours == 12.0 && g.owner_only_minutes == 0.0);
        assert!(g.valid().is_ok());
        let t: Graves = toml::from_str("expire_hours = 1").unwrap();
        assert!(t.others_can_loot && t.expire_hours == 1.0 && t.block == "minecraft:reinforced_deepslate");
        assert!(toml::from_str::<Graves>("nope = 1").is_err());
    }
    #[test]
    fn the_grave_block_cannot_be_a_container() {
        for b in ["minecraft:chest", "minecraft:barrel", "minecraft:white_shulker_box", "minecraft:hopper", "stone"] {
            assert!(Graves { block: b.into(), ..Graves::default() }.valid().is_err(), "{b}");
        }
        assert!(Graves { expire_hours: 0.0, ..Graves::default() }.valid().is_err());
    }
    #[test]
    fn times_read_well() {
        assert_eq!(left_text(45), "45s");
        assert_eq!(left_text(125), "2m 05s");
        assert_eq!(left_text(12 * 3600), "12h 00m");
        assert_eq!(left_text(11 * 3600 + 59 * 60 + 30), "11h 59m");
        assert_eq!(Graves::default().expire_secs(), 43200);
        assert_eq!(Graves { expire_hours: 0.01, ..Graves::default() }.expire_secs(), 36);
    }
    #[test]
    fn cells_and_floors() {
        assert!(replaceable("minecraft:air") && replaceable("minecraft:water[level=0]") && !replaceable("minecraft:lava[level=0]") && !replaceable("minecraft:stone"));
        assert!(floor("minecraft:stone") && !floor("minecraft:lava") && !floor("minecraft:air") && !floor("minecraft:fire[age=1]"));
    }
    #[test]
    fn state_without_graves_loads_and_ids_are_valid_marker_keys() {
        let s: GraveState = serde_json::from_str("{}").unwrap();
        assert!(s.graves.is_empty() && s.next == 0);
        let id = label_id(u64::MAX);
        assert!(id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_:-.".contains(&b)), "{id}");
        assert!(items_key(u64::MAX).len() <= 64);
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    #[test]
    fn time_left_switches_units_at_the_exact_boundaries() {
        assert_eq!(left_text(0), "0s");
        assert_eq!(left_text(59), "59s");
        assert_eq!(left_text(60), "1m 00s");
        assert_eq!(left_text(3_599), "59m 59s");
        assert_eq!(left_text(3_600), "1h 00m");
        assert_eq!(left_text(u64::MAX), format!("{}h {:02}m", u64::MAX / 3600, u64::MAX % 3600 / 60));
    }
    #[test]
    fn a_grave_replaces_only_air_water_and_trampled_plants() {
        for s in ["minecraft:air", "minecraft:cave_air", "minecraft:water[level=0]", "minecraft:short_grass", "minecraft:snow[layers=1]"] {
            assert!(replaceable(s), "{s}");
        }
        for s in ["minecraft:chest[facing=north]", "minecraft:lava[level=0]", "minecraft:reinforced_deepslate", "minecraft:tall_grass[half=lower]"] {
            assert!(!replaceable(s), "{s}");
        }
    }
    #[test]
    fn a_grave_never_stands_on_a_hazard_or_on_nothing() {
        for s in ["minecraft:stone", "minecraft:reinforced_deepslate", "minecraft:oak_slab[type=bottom]"] {
            assert!(floor(s), "{s}");
        }
        for s in ["minecraft:air", "minecraft:water", "minecraft:lava", "minecraft:fire[age=3]", "minecraft:soul_fire", "minecraft:barrier", "minecraft:light[level=15]"] {
            assert!(!floor(s), "{s}");
        }
    }
    #[test]
    fn grave_ids_map_to_distinct_storage_keys_and_labels() {
        assert_ne!(items_key(1), items_key(11));
        assert_eq!(label_id(u64::MAX), format!("leafsmp:grave:{}", u64::MAX));
    }
}
