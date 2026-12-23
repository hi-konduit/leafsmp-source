//! Hidden tiered loot chests (`loot_chests` in the layout). They are virtual: a click loots a chest for the
//! player who clicked (the chest never opens, so nothing can be left in it or stacked), and every chest of the
//! POI refills at once on a clock. Restocking only clears the "looted" marks, so refills replace, never stack.
use super::*;

/// The marker id of a chest's label (letters, digits and `_:-.` only).
pub fn label_id(tid: &str, pos: [i32; 3]) -> String {
    format!("leafsmp:chest:{tid}:{}_{}_{}", pos[0], pos[1], pos[2])
}

/// The chest position inside a label id (`leafsmp:chest:<poi>:<x>_<y>_<z>`).
pub fn label_pos(id: &str) -> Option<[i32; 3]> {
    let mut it = id.rsplit(':').next()?.split('_').map(|v| v.parse::<i32>());
    Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
}

/// `mm:ss`.
pub fn mmss(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

/// What a chest's label says: ready, just looted ("Empty" for `empty_seconds`), then the refill countdown.
pub fn label_text(c: &ChestCfg, looted: bool, since_loot: Option<u64>, to_restock: u64) -> String {
    if !looted {
        c.label_ready.clone()
    } else if since_loot.is_some_and(|s| s < c.empty_seconds) {
        c.label_empty.clone()
    } else {
        c.label_refill.replace("{time}", &mmss(to_restock))
    }
}

pub fn chest_key(pos: [i32; 3]) -> String {
    format!("{},{},{}", pos[0], pos[1], pos[2])
}

impl Leaf {
    /// Put a chest block where a loot chest stands, if that cell is air (anything else there is left alone).
    pub(super) fn tm_ensure_loot_chests(&self, t: &Temple) {
        for c in &t.waves.loot_chests {
            let at = level::BlockPos { x: c.pos[0], y: c.pos[1], z: c.pos[2] };
            if level::get_block(&t.dimension, at).is_some_and(|b| b.ends_with(":air")) {
                level::set_block(&t.dimension, at, &format!("minecraft:chest[facing={}]", c.facing));
            }
        }
    }

    pub(super) fn tm_loot_text(&self, tid: &str) -> String {
        let secs = self.state.temples.loot.get(tid).map_or(0, |l| l.next.saturating_sub(Self::tm_secs()));
        format!("Empty. The chests refill in {}m {:02}s.", secs / 60, secs % 60)
    }

    /// Once a second: start each POI's chest clock the first time, restock when it is due.
    pub(super) fn tm_loot_clock(&mut self) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let cfg = self.tm.cfg.clone();
        if cfg.chests.restock_minutes == 0 {
            return;
        }
        let every = cfg.chests.restock_minutes * 60;
        let now = Self::tm_secs();
        let mut changed = false;
        let mut restocked: Vec<String> = Vec::new();
        for (tid, t) in &layout.temples {
            if t.waves.loot_chests.is_empty() {
                continue;
            }
            let l = self.state.temples.loot.entry(tid.clone()).or_insert_with(|| {
                changed = true;
                LootState { next: now + every, opened: Vec::new() }
            });
            if now >= l.next {
                while l.next <= now {
                    l.next += every;
                }
                l.opened.clear();
                changed = true;
                restocked.push(tid.clone());
            }
        }
        for tid in restocked {
            let Some(t) = layout.temples.get(&tid) else { continue };
            for (id, at) in self.tm.at.clone() {
                if at == tid {
                    let line = cfg.chests.restock_message.replace("{poi}", &t.name);
                    players::tell(&id, &format!("§6{line}"));
                    players::send_title(&id, "", Some(&format!("§6{line}")), Some(5), Some(40), Some(10));
                }
            }
            players::broadcast(&format!("§6[Temples] §e{}", cfg.chests.restock_broadcast.replace("{poi}", &t.name)));
        }
        if changed {
            self.persist();
        }
    }

    /// Once a second: keep a floating label above every loot chest (an invisible marker armor stand with a name).
    /// The first run after a load removes every label the mod ever put up (the engine saves them) and puts the
    /// current ones back, so a restart or a changed layout never leaves a duplicate or an orphan. A label is only
    /// re-sent when its text changed (once a second while someone is inside the POI, every 30 s otherwise) and as a
    /// heartbeat every `label_refresh_seconds`, so a label something removed comes back.
    /// Armor stands are not blocks, so the self-repair snapshots neither see nor touch them.
    pub(super) fn tm_chest_labels(&mut self, dim: &str) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let cfg = self.tm.cfg.clone();
        let c = &cfg.chests;
        let now = Self::tm_secs();
        let want = c.labels && c.restock_minutes > 0;
        let current: Vec<(String, String)> = if want { layout.temples.iter().flat_map(|(tid, t)| t.waves.loot_chests.iter().map(move |ch| (t.dimension.clone(), label_id(tid, ch.pos)))).collect() } else { Vec::new() };
        // Every label id the mod may have left in the world: the current ones are recorded before they are made, and
        // an old one (changed layout, labels switched off) is removed as soon as its chunk is loaded.
        let mut known = self.state.temples.labels.clone();
        let mut changed = false;
        for c in &current {
            if !known.contains(c) {
                known.push(c.clone());
                changed = true;
            }
        }
        known.retain(|(d, id)| {
            // The mod only sees the blocks of the level it runs in (`level::get_block` is `None` for another
            // dimension), so each level's pass looks after its own labels.
            if d != dim || current.iter().any(|(cd, i)| cd == d && i == id) {
                return true;
            }
            let Some(pos) = label_pos(id) else { return false };
            if level::get_block(d, level::BlockPos { x: pos[0], y: pos[1], z: pos[2] }).is_none() {
                return true;
            }
            level::remove_item_marker(id, d);
            changed = true;
            false
        });
        if changed {
            self.state.temples.labels = known;
            self.persist();
        }
        if !want {
            return;
        }
        for (tid, t) in layout.temples.iter().filter(|(_, t)| t.dimension == dim) {
            if t.waves.loot_chests.is_empty() {
                continue;
            }
            let inside = self.tm.at.values().any(|v| v == tid);
            let loot = self.state.temples.loot.get(tid);
            let to_restock = loot.map_or(0, |l| l.next.saturating_sub(now));
            for ch in &t.waves.loot_chests {
                let id = label_id(tid, ch.pos);
                // A saved label only exists once its chunk is loaded; making one before that would leave two.
                if level::get_block(&t.dimension, level::BlockPos { x: ch.pos[0], y: ch.pos[1], z: ch.pos[2] }).is_none() {
                    self.tm.chest_label.remove(&id);
                    continue;
                }
                let looted = loot.is_some_and(|l| l.opened.contains(&chest_key(ch.pos)));
                if !looted {
                    self.tm.looted_at.remove(&id);
                }
                let since = self.tm.looted_at.get(&id).map(|at| now.saturating_sub(*at));
                let text = label_text(c, looted, since, to_restock);
                let stale = match self.tm.chest_label.get(&id) {
                    None => true,
                    Some((last, at)) => {
                        let age = now.saturating_sub(*at);
                        *last != text && (inside || age >= 30) || age >= if inside { c.label_refresh_seconds } else { c.label_refresh_seconds * 6 }
                    }
                };
                if !stale {
                    continue;
                }
                let marker = level::ItemMarker { x: f64::from(ch.pos[0]) + 0.5, y: f64::from(ch.pos[1]) + c.label_height, z: f64::from(ch.pos[2]) + 0.5, item: "minecraft:air".into(), item_model: None, custom_model_data: None, label: text.clone(), yaw: 0.0 };
                // The first label of a chest in this run replaces whatever the world saved for it.
                if !self.tm.chest_label.contains_key(&id) {
                    level::remove_item_marker(&id, &t.dimension);
                }
                if level::set_item_marker(&id, &t.dimension, &marker) {
                    self.tm.chest_label.insert(id, (text, now));
                }
            }
        }
    }

    /// A click on a loot chest: the first click after a restock loots it; later ones show the countdown.
    pub(super) fn tm_loot_click(&mut self, p: &Player, pos: BlockPos) -> bool {
        let Some(layout) = self.tm.layout.clone() else { return false };
        let at = [pos.x, pos.y, pos.z];
        let Some((tid, t, chest)) = layout.temples.iter().find_map(|(id, t)| (t.dimension == p.dimension).then(|| t.waves.loot_chests.iter().find(|c| c.pos == at).map(|c| (id, t, c))).flatten()) else { return false };
        if self.tm_exempt(p) {
            return true;
        }
        let cfg = self.tm.cfg.clone();
        let key = chest_key(at);
        let looted = self.state.temples.loot.get(tid).is_some_and(|l| l.opened.contains(&key));
        if looted {
            players::send_action_bar(&p.id, &format!("§7{}", self.tm_loot_text(tid)));
            return true;
        }
        let rolls = match chest.tier.as_str() {
            "rare" => cfg.chests.rare_rolls,
            "uncommon" => cfg.chests.uncommon_rolls,
            _ => cfg.chests.common_rolls,
        };
        let loot = keys::roll_tier(&cfg.chest_loot, tid, &chest.tier, rolls, &mut self.tm.rng);
        let l = self.state.temples.loot.entry(tid.clone()).or_insert_with(|| LootState { next: Self::tm_secs() + cfg.chests.restock_minutes * 60, opened: Vec::new() });
        l.opened.push(key);
        self.tm.looted_at.insert(label_id(tid, at), Self::tm_secs());
        let mut got = Vec::new();
        for r in &loot {
            players::give_stack(&p.id, &stack_snbt(r));
            let name = if r.name.is_empty() { r.item.trim_start_matches("minecraft:").replace('_', " ") } else { r.name.clone() };
            got.push(format!("{}x {name}", r.count));
        }
        self.persist();
        self.tm_chest_labels(&level::active_dimension());
        let color = match chest.tier.as_str() {
            "rare" => "§d",
            "uncommon" => "§b",
            _ => "§a",
        };
        players::tell(&p.id, &format!("{color}You open a {} chest in {}: §f{}", chest.tier, t.name, got.join(", ")));
        players::send_action_bar(&p.id, &format!("{color}{} chest looted", chest.tier));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_say_loot_me_then_empty_then_the_countdown() {
        let c = ChestCfg::default();
        assert_eq!(label_text(&c, false, None, 900), "§aLoot me!");
        assert_eq!(label_text(&c, true, Some(1), 1499), "§7Empty");
        assert_eq!(label_text(&c, true, Some(c.empty_seconds), 1495), "§eRefills in 24:55");
        assert_eq!(label_text(&c, true, None, 65), "§eRefills in 01:05", "looted before a restart: straight to the countdown");
        assert_eq!(mmss(0), "00:00");
    }
    #[test]
    fn label_ids_are_valid_marker_keys_and_unique_per_chest() {
        let id = label_id("autumn", [-1842, 71, 2386]);
        assert!(id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_:-.".contains(&b)), "{id}");
        assert_ne!(id, label_id("autumn", [1842, 71, 2386]));
        assert_eq!(label_pos(&id), Some([-1842, 71, 2386]));
        assert_eq!(label_pos("junk"), None);
    }
    #[test]
    fn bundled_hunt_and_label_defaults_load() {
        let t = Temples::bundled();
        assert!(t.director.hunt && t.director.follow_range > 35.0 && t.director.glow_every_seconds == 30 && t.director.glow_seconds == 5);
        assert!(t.director.ranged_kinds.iter().any(|k| k == "minecraft:witch"));
        assert!(t.chests.labels && t.chests.label_ready == "§aLoot me!" && t.chests.restock_minutes == 25);
    }
}
