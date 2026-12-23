//! /starterkit (once per 4 hours of server time) and the death log. The mace and
//! netherite-armor limits live in the engine ([leaf] item_limits in server.toml),
//! which is the single authority (it deletes untagged items, admin-tagged ones survive).
use super::Leaf;
use horizon_mod_sdk::server::{InventorySlot, ItemStack, Player, players};

/// 4 hours at 20 ticks a second, counted while the server runs.
pub(super) const KIT_COOLDOWN_TICKS: u64 = 4 * 60 * 60 * 20;
const KIT: &[(&str, u32)] = &[
    ("minecraft:stone_sword", 1),
    ("minecraft:stone_pickaxe", 1),
    ("minecraft:stone_axe", 1),
    ("minecraft:stone_shovel", 1),
    ("minecraft:stone_hoe", 1),
    ("minecraft:leather_helmet", 1),
    ("minecraft:leather_chestplate", 1),
    ("minecraft:leather_leggings", 1),
    ("minecraft:leather_boots", 1),
    ("minecraft:bread", 16),
    ("minecraft:shield", 1),
];

pub(super) fn plain(item: &str, count: u32) -> ItemStack {
    ItemStack {
        item: item.into(),
        count,
        custom_name: None,
        lore: Vec::new(),
        custom_data: None,
        item_model: None,
        custom_model_data: None,
    }
}

/// "3h 12m" for a tick count.
pub(super) fn left(ticks: u64) -> String {
    let mins = ticks.div_ceil(20 * 60);
    if mins >= 60 { format!("{}h {}m", mins / 60, mins % 60) } else { format!("{mins}m") }
}

impl Leaf {
    pub(super) fn starter_kit(&mut self, p: &Player) -> Result<String, String> {
        if let Some(&t) = self.state.kit_cooldown.get(&p.id)
            && t > 0
        {
            return Err(format!("You can use /starterkit again in {}.", left(t)));
        }
        for &(item, count) in KIT {
            players::give_item(&p.id, &plain(item, count));
        }
        self.state.kit_cooldown.insert(p.id.clone(), KIT_COOLDOWN_TICKS);
        self.persist();
        Ok("§aStarter kit received! §7(stone tools, leather armor, shield, 16 bread, again in 4h)".into())
    }

    pub(super) fn tick_kit(&mut self, tick: u64) {
        if tick.is_multiple_of(20) && !self.state.kit_cooldown.is_empty() {
            self.state.kit_cooldown.retain(|_, t| {
                *t = t.saturating_sub(20);
                *t > 0
            });
            if tick.is_multiple_of(20 * 60) {
                self.persist();
            }
        }
        if tick.is_multiple_of(100) {
            self.snapshot_inventories();
        }
    }

    /// Every few seconds: what each player carries, so a death can be logged
    /// with the items lost (the death hook may run after the drop).
    pub(super) fn snapshot_inventories(&mut self) {
        for p in players::online() {
            let slots = (0..36).map(InventorySlot::Main).chain([InventorySlot::Offhand]);
            let items: Vec<String> = slots
                .filter_map(|s| players::get_slot(&p.id, s))
                .map(|st| {
                    // Mark the mod's own items so a death log tells a Leaf Shard from a plain golden apple.
                    let tag = if st.custom_data.as_deref().is_some_and(|d| d.contains("leafsmp_shard")) { "[shard]" } else { "" };
                    format!("{}x{}{tag}", st.count, st.item.trim_start_matches("minecraft:"))
                })
                .collect();
            self.inv_snapshot.insert(p.id.clone(), items.join(", "));
        }
    }
    pub(super) fn log_death(&self, p: &Player, killer: Option<&str>) {
        let dim = p.dimension.trim_start_matches("minecraft:");
        let items = self.inv_snapshot.get(&p.id).map_or("(unknown)", String::as_str);
        horizon_mod_sdk::info(&format!(
            "[deathlog] {} died in {} at {:.0} {:.0} {:.0}{} | carried: {}",
            p.name, dim, p.x, p.y, p.z,
            killer.map(|k| format!(" (by {k})")).unwrap_or_default(),
            if items.is_empty() { "nothing" } else { items }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cooldown_text() {
        assert_eq!(left(KIT_COOLDOWN_TICKS), "4h 0m");
        assert_eq!(left(20 * 90), "2m");
    }
    /// Both ways to get the kit, `/starterkit` and the end of the first-join cutscene, hand out `KIT`.
    #[test]
    fn the_starter_kit_includes_one_shield() {
        assert!(KIT.contains(&("minecraft:shield", 1)));
        assert_eq!(KIT.iter().filter(|(i, _)| *i == "minecraft:shield").count(), 1, "one shield, not two");
        assert!(KIT.iter().all(|(i, n)| i.starts_with("minecraft:") && *n >= 1));
    }
}
