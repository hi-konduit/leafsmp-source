//! Leaf SMP item limits: the mace and netherite armor. Nobody can craft or smith them (see
//! `leaf_rules::crafting_blocked`); any found one is removed everywhere (inventories, ender chests,
//! bundles and shulker boxes at any depth, containers, dropped items, item frames, armor stands),
//! except the admin-issued ones: `/leafadmin givemace|givenetherite <player>` tags them with
//! `minecraft:custom_data {leaf_admin_kind, leaf_admin_serial}`, and the issued serials are kept in
//! `<world>/leaf-limits.json`. A tagged item whose serial was never issued, or a second copy of an
//! issued one, is removed like an untagged one.
use super::{Game, dedicated::log, lan::LanHost};
use horizon_client::{containers::BlockEntity, items::ItemStack};
use horizon_protocol::packets::play::{self, Clientbound as C};
use horizon_world::{leaf_rules, nbt::Tag};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

const KIND: &str = "leaf_admin_kind";
const SERIAL: &str = "leaf_admin_serial";
const CUSTOM_DATA: &str = "minecraft:custom_data";
const ARMOR: [&str; 4] = ["helmet", "chestplate", "leggings", "boots"];

/// What `/leafadmin` has issued, saved beside the world.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct IssuedState {
    pub next_serial: u32,
    pub maces: Vec<u32>,
    pub netherite_sets: Vec<u32>,
}
#[derive(Default)]
pub(super) struct LeafLimits {
    pub state: IssuedState,
    loaded: bool,
}

/// The admin tag of a stack: (kind, serial).
fn admin_tag(stack: &ItemStack) -> Option<(String, u32)> {
    let data = stack.data()?;
    let tag = data.other(CUSTOM_DATA)?;
    let Some(Tag::String(kind)) = tag.get(KIND) else { return None };
    let Some(Tag::Int(serial)) = tag.get(SERIAL) else { return None };
    Some((kind.to_string_lossy(), *serial as u32))
}
/// A fresh admin-tagged stack.
pub(super) fn tagged(item: &str, kind: &str, serial: u32, name: &str) -> ItemStack {
    let mut stack = ItemStack::new(item, 1);
    let d = stack.data_mut();
    d.other.push((
        CUSTOM_DATA.into(),
        Tag::compound([(KIND, Tag::String(kind.into())), (SERIAL, Tag::Int(serial as i32))]),
    ));
    d.custom_name = Some(Tag::String(name.into()));
    d.other.sort_by(|a, b| a.0.cmp(&b.0));
    stack
}
fn diamond_of(item: &str) -> Option<String> {
    let piece = item.strip_prefix("minecraft:netherite_")?;
    ARMOR.contains(&piece).then(|| format!("minecraft:diamond_{piece}"))
}

#[derive(PartialEq)]
enum Fix {
    Keep,
    Remove,
    Changed,
}

struct Sweep<'a> {
    state: &'a IssuedState,
    downgrade: bool,
    seen: HashSet<(String, u32, String)>,
    removed: Vec<String>,
}
impl Sweep<'_> {
    fn fix(&mut self, stack: &mut ItemStack) -> Fix {
        let mut changed = self.nested(stack);
        let id = stack.item.to_string();
        if leaf_rules::is_limited_item(&id) {
            let mace = id == "minecraft:mace";
            let valid = admin_tag(stack).filter(|(kind, serial)| {
                if mace {
                    kind == "mace" && self.state.maces.contains(serial)
                } else {
                    kind == "netherite" && self.state.netherite_sets.contains(serial)
                }
            });
            match valid {
                Some((kind, serial)) => {
                    if !self.seen.insert((kind, serial, id.clone())) {
                        self.removed.push(format!("duplicate {id}"));
                        return Fix::Remove;
                    }
                    if stack.count > 1 {
                        stack.count = 1;
                        changed = true;
                    }
                }
                None => {
                    if !mace
                        && self.downgrade
                        && let Some(diamond) = diamond_of(&id)
                    {
                        self.removed.push(format!("{id} -> {diamond}"));
                        stack.item = Arc::from(diamond.as_str());
                        stack.damage = 0;
                        return Fix::Changed;
                    }
                    self.removed.push(id);
                    return Fix::Remove;
                }
            }
        }
        if changed { Fix::Changed } else { Fix::Keep }
    }
    /// Shulker contents, bundles and loaded crossbows, at any depth.
    fn nested(&mut self, stack: &mut ItemStack) -> bool {
        let has = stack.data().is_some_and(|d| !d.container.is_empty() || !d.bundle_contents.is_empty() || !d.charged.is_empty());
        if !has {
            return false;
        }
        let mut changed = false;
        let d = stack.data_mut();
        let before = (d.container.len(), d.bundle_contents.len(), d.charged.len());
        let mut kept = Vec::new();
        for (slot, mut inner) in std::mem::take(&mut d.container) {
            match self.fix(&mut inner) {
                Fix::Remove => changed = true,
                Fix::Changed => {
                    changed = true;
                    kept.push((slot, inner));
                }
                Fix::Keep => kept.push((slot, inner)),
            }
        }
        d.container = kept;
        for list in [&mut d.bundle_contents, &mut d.charged] {
            let mut kept = Vec::new();
            for mut inner in std::mem::take(list) {
                match self.fix(&mut inner) {
                    Fix::Remove => changed = true,
                    Fix::Changed => {
                        changed = true;
                        kept.push(inner);
                    }
                    Fix::Keep => kept.push(inner),
                }
            }
            *list = kept;
        }
        let _ = before;
        changed
    }
    /// One slot; true when it changed.
    fn slot(&mut self, slot: &mut Option<ItemStack>) -> bool {
        let Some(stack) = slot else { return false };
        match self.fix(stack) {
            Fix::Keep => false,
            Fix::Changed => true,
            Fix::Remove => {
                *slot = None;
                true
            }
        }
    }
    fn slots(&mut self, slots: &mut [Option<ItemStack>]) -> bool {
        let mut any = false;
        for s in slots {
            any |= self.slot(s);
        }
        any
    }
}

impl Game<'_> {
    fn limits_path(&self) -> std::path::PathBuf {
        self.world_root.join("leaf-limits.json")
    }
    fn load_limits(&mut self) {
        if self.leaf_limits.loaded {
            return;
        }
        self.leaf_limits.loaded = true;
        if let Ok(bytes) = std::fs::read(self.limits_path()) {
            match serde_json::from_slice::<IssuedState>(&bytes) {
                Ok(s) => self.leaf_limits.state = s,
                Err(e) => log("ERROR", &format!("[leaf-limits] leaf-limits.json unreadable ({e}); nothing counts as issued")),
            }
        }
    }
    fn save_limits(&self) {
        let path = self.limits_path();
        let tmp = path.with_extension("json.tmp");
        match serde_json::to_vec_pretty(&self.leaf_limits.state) {
            Ok(b) => {
                if std::fs::write(&tmp, b).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
                    log("ERROR", "[leaf-limits] could not save leaf-limits.json");
                }
            }
            Err(e) => log("ERROR", &format!("[leaf-limits] {e}")),
        }
    }

    /// Every `item_sweep_ticks`: the whole loaded server, one pass. Called with the host taken out of `self.lan`.
    pub(super) fn leaf_limits_tick(&mut self, host: &mut LanHost) {
        let cfg = leaf_rules::item_limits();
        if !cfg.enabled || self.world_root.as_os_str().is_empty() {
            return;
        }
        if !host.hub.ticks.is_multiple_of(u64::from(cfg.sweep_interval_ticks)) {
            return;
        }
        self.load_limits();
        let state = self.leaf_limits.state.clone();
        let mut sweep = Sweep { state: &state, downgrade: cfg.netherite_mode == "downgrade", seen: HashSet::new(), removed: Vec::new() };
        // Players: inventory, armor, off hand, cursor, crafting grid, ender chest.
        let mut notices: Vec<(u32, String)> = Vec::new();
        let mut resend = Vec::new();
        for (i, g) in host.hub.guests.iter_mut().enumerate() {
            let before = sweep.removed.len();
            let mut dirty = sweep.slots(&mut g.inventory);
            dirty |= sweep.slots(&mut g.armor);
            dirty |= sweep.slot(&mut g.offhand);
            dirty |= sweep.slot(&mut g.carried);
            dirty |= sweep.slots(&mut g.craft_grid);
            let ender = sweep.slots(&mut g.ender_items);
            if dirty || ender {
                if dirty {
                    resend.push(i);
                }
                for what in &sweep.removed[before..] {
                    log("INFO", &format!("[leaf-limits] {} had {what}: removed", g.name));
                }
                notices.push((g.conn, g.name.clone()));
            }
        }
        for i in resend {
            host.hub.send_inventory(i);
        }
        for (conn, _) in notices {
            let text = horizon_client::text::Text::literal("§cMaces and netherite armor are disabled on Leaf SMP; the item was removed.".to_owned());
            let content = horizon_client::lan::data::component_nbt(&text.component());
            host.hub.send_to(conn, &C::SystemChat(play::SystemChat { content, overlay: true }));
        }
        // The world: containers, dropped items, item frames, armor stands.
        let before = sweep.removed.len();
        for entity in self.world.block_entities.values_mut() {
            match entity {
                BlockEntity::Chest(items) => {
                    sweep.slots(items);
                }
                BlockEntity::Furnace(f) => {
                    sweep.slots(&mut f.items);
                }
                BlockEntity::Crafter(c) => {
                    sweep.slots(&mut c.items);
                }
                BlockEntity::Shelf(s) => {
                    sweep.slots(&mut s.items);
                }
                BlockEntity::ChiseledBookshelf(b) => {
                    sweep.slots(&mut b.items);
                }
                _ => {}
            }
        }
        self.dropped.retain_mut(|d| {
            let mut slot = Some(d.stack.clone());
            if sweep.slot(&mut slot) {
                match slot {
                    Some(s) => {
                        d.stack = s;
                        true
                    }
                    None => false,
                }
            } else {
                true
            }
        });
        let mut frames = Vec::new();
        for f in &mut self.item_frames {
            if sweep.slot(&mut f.item) {
                frames.push(f.pos);
            }
        }
        for pos in frames {
            self.frame_output_changed(pos);
        }
        for a in &mut self.armor_stands {
            sweep.slots(&mut a.equipment);
        }
        for what in &sweep.removed[before..] {
            log("INFO", &format!("[leaf-limits] world: {what} removed"));
        }
    }

    /// `/leafadmin ...`; the lines to answer with, or None when `words` is not ours.
    pub(super) fn leafadmin_command(&mut self, host: &mut LanHost, words: &[&str]) -> Vec<String> {
        self.load_limits();
        let cfg = leaf_rules::item_limits();
        let st = &self.leaf_limits.state;
        let usage = "Usage: /leafadmin givemace <player> | givenetherite <player> | limits | temples | alts <player>".to_owned();
        match words {
            ["limits"] => vec![format!(
                "Item limits {}: maces issued {}/{}, netherite sets issued {}/{}, untagged netherite armor: {}",
                if cfg.enabled { "on" } else { "off" },
                st.maces.len(),
                cfg.max_maces,
                st.netherite_sets.len(),
                cfg.max_netherite_sets,
                cfg.netherite_mode
            )],
            ["alts", player] => alts_report(player),
            ["temples"] => {
                let sites = leaf_rules::temple_sites();
                if sites.is_empty() {
                    vec!["No temples planned (temples off, or none generated yet).".into()]
                } else {
                    sites.iter().map(|(n, x, y, z)| format!("{n} temple: {x} {y} {z}")).collect()
                }
            }
            [which @ ("givemace" | "givenetherite"), player] => {
                let mace = *which == "givemace";
                let (issued, max) = if mace { (st.maces.len(), cfg.max_maces) } else { (st.netherite_sets.len(), cfg.max_netherite_sets) };
                if !cfg.enabled {
                    return vec!["Item limits are off (leaf.item_limits = false).".into()];
                }
                if issued as u32 >= max {
                    return vec![format!("Refused: the admin {} is already issued ({issued}/{max}).", if mace { "mace" } else { "netherite set" })];
                }
                let Some(gi) = host.hub.guests.iter().position(|g| g.name.eq_ignore_ascii_case(player)) else {
                    return vec![format!("No player named {player} is online.")];
                };
                let serial = self.leaf_limits.state.next_serial + 1;
                let stacks: Vec<ItemStack> = if mace {
                    vec![tagged("minecraft:mace", "mace", serial, "Admin Mace")]
                } else {
                    ARMOR.iter().map(|p| tagged(&format!("minecraft:netherite_{p}"), "netherite", serial, "Admin Netherite")).collect()
                };
                let g = &mut host.hub.guests[gi];
                let free = g.inventory.iter().take(36).filter(|s| s.is_none()).count();
                if free < stacks.len() {
                    return vec![format!("Refused: {} needs {} free inventory slots.", g.name, stacks.len())];
                }
                for s in stacks {
                    if let Some(slot) = g.inventory.iter_mut().take(36).find(|s| s.is_none()) {
                        *slot = Some(s);
                    }
                }
                let name = g.name.clone();
                host.hub.send_inventory(gi);
                let s = &mut self.leaf_limits.state;
                s.next_serial = serial;
                if mace { s.maces.push(serial) } else { s.netherite_sets.push(serial) }
                self.save_limits();
                log("INFO", &format!("[leaf-limits] issued admin {which} #{serial} to {name}"));
                vec![format!("Gave the admin {} #{serial} to {name}.", if mace { "mace" } else { "netherite set" })]
            }
            _ => vec![usage],
        }
    }

    /// `/leafadmin` typed by a guest (operators only); true when handled.
    pub(super) fn guest_leafadmin_command(&mut self, host: &mut LanHost, conn: u32, command: &str) -> bool {
        let mut words = command.trim_start_matches('/').split_whitespace();
        if words.next() != Some("leafadmin") {
            return false;
        }
        let words: Vec<&str> = words.collect();
        let allowed = host.hub.guest(conn).is_some_and(|g| g.permission >= 2);
        let lines = if allowed { self.leafadmin_command(host, &words) } else { vec!["You need to be an operator to use /leafadmin".to_owned()] };
        for l in lines {
            let text = horizon_client::text::Text::literal(l);
            let content = horizon_client::lan::data::component_nbt(&text.component());
            host.hub.send_to(conn, &C::SystemChat(play::SystemChat { content, overlay: false }));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> IssuedState {
        IssuedState { next_serial: 2, maces: vec![1], netherite_sets: vec![2] }
    }
    fn sweep(state: &IssuedState, downgrade: bool) -> Sweep<'_> {
        Sweep { state, downgrade, seen: HashSet::new(), removed: Vec::new() }
    }

    #[test]
    fn untagged_mace_and_armor_are_removed_tools_stay() {
        let st = state();
        let mut s = sweep(&st, false);
        let mut slots = vec![
            Some(ItemStack::new("minecraft:mace", 1)),
            Some(ItemStack::new("minecraft:netherite_chestplate", 1)),
            Some(ItemStack::new("minecraft:netherite_sword", 1)),
            Some(ItemStack::new("minecraft:diamond_chestplate", 1)),
        ];
        assert!(s.slots(&mut slots));
        assert!(slots[0].is_none() && slots[1].is_none());
        assert!(slots[2].is_some() && slots[3].is_some());
    }
    #[test]
    fn netherite_downgrades_when_configured() {
        let st = state();
        let mut s = sweep(&st, true);
        let mut slot = Some(ItemStack::new("minecraft:netherite_boots", 1));
        assert!(s.slot(&mut slot));
        assert_eq!(&*slot.unwrap().item, "minecraft:diamond_boots");
    }
    #[test]
    fn issued_tagged_items_survive_once() {
        let st = state();
        let mut s = sweep(&st, false);
        let mut mace = Some(tagged("minecraft:mace", "mace", 1, "Admin Mace"));
        assert!(!s.slot(&mut mace));
        assert!(mace.is_some());
        // The same serial a second time (a dupe) goes.
        let mut dupe = Some(tagged("minecraft:mace", "mace", 1, "Admin Mace"));
        assert!(s.slot(&mut dupe));
        assert!(dupe.is_none());
        // A tag nobody issued, or the wrong kind, is just an untagged item.
        let mut forged = Some(tagged("minecraft:mace", "mace", 9, "x"));
        assert!(s.slot(&mut forged) && forged.is_none());
        let mut wrong = Some(tagged("minecraft:mace", "netherite", 2, "x"));
        assert!(s.slot(&mut wrong) && wrong.is_none());
        // One of each armor piece of an issued set is fine.
        let mut helmet = Some(tagged("minecraft:netherite_helmet", "netherite", 2, "x"));
        let mut boots = Some(tagged("minecraft:netherite_boots", "netherite", 2, "x"));
        assert!(!s.slot(&mut helmet) && !s.slot(&mut boots));
    }
    #[test]
    fn maces_hidden_in_bundles_and_shulkers_are_found() {
        let st = state();
        let mut s = sweep(&st, false);
        let mut bundle = ItemStack::new("minecraft:bundle", 1);
        bundle.data_mut().bundle_contents = vec![ItemStack::new("minecraft:mace", 1), ItemStack::new("minecraft:apple", 3)];
        let mut inner = ItemStack::new("minecraft:bundle", 1);
        inner.data_mut().bundle_contents = vec![ItemStack::new("minecraft:netherite_helmet", 1)];
        let mut shulker = ItemStack::new("minecraft:shulker_box", 1);
        shulker.data_mut().container = vec![(0, ItemStack::new("minecraft:mace", 1)), (3, inner)];
        let mut slots = vec![Some(bundle), Some(shulker)];
        assert!(s.slots(&mut slots));
        let b = slots[0].as_ref().unwrap().data().unwrap();
        assert_eq!(b.bundle_contents.len(), 1);
        assert_eq!(&*b.bundle_contents[0].item, "minecraft:apple");
        let sh = slots[1].as_ref().unwrap().data().unwrap();
        assert_eq!(sh.container.len(), 1);
        assert!(sh.container[0].1.data().unwrap().bundle_contents.is_empty());
        assert_eq!(s.removed.len(), 3);
    }
}

/// `/leafadmin alts <player>`: other accounts that joined from the same IPs, from `leaf-alts/ips.json` (written by
/// the leaf-alts service; IPs are stored only as salted hashes, shown as `IP#abcd` tags).
fn alts_report(player: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string("leaf-alts/ips.json") else {
        return vec!["No IP records yet (leaf-alts/ips.json is missing; is the leaf-alts service running?).".into()];
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return vec!["leaf-alts/ips.json is unreadable.".into()];
    };
    let Some(ips) = v["ips"].as_object() else {
        return vec!["leaf-alts/ips.json has no ips table.".into()];
    };
    let me = player.to_lowercase();
    let mut out = Vec::new();
    let mut seen = false;
    for (hash, entry) in ips {
        let Some(accts) = entry["accounts"].as_object() else { continue };
        if !accts.keys().any(|n| n.to_lowercase() == me) {
            continue;
        }
        seen = true;
        let tag = format!("IP#{}", hash.chars().take(4).collect::<String>());
        let others: Vec<String> = accts
            .iter()
            .filter(|(n, _)| n.to_lowercase() != me)
            .map(|(n, a)| format!("{n} ({} joins, last {})", a["n"].as_u64().unwrap_or(0), a["last"].as_str().unwrap_or("?")))
            .collect();
        if others.is_empty() {
            out.push(format!("{tag}: only {player}"));
        } else {
            out.push(format!("{tag}: also {}", others.join(", ")));
        }
    }
    if !seen {
        return vec![format!("No IP record for {player}.")];
    }
    out.push("Shared IPs can be family, a school or a café; this is a hint, not proof.".into());
    out
}
