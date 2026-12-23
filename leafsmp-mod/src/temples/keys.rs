//! POI keys and vaults. Hostile mobs killed inside a POI can drop that POI's Regular Key (30%) or Rare Key (2%);
//! each POI has a Regular Vault and a Rare Vault block at a fixed spot; a matching key is consumed for a roll of
//! the vault's loot table. The same module owns the "only Autumn has an enchanting table" rule and the Summer
//! netherite pool an admin fills with `/leaf summer netherite <amount>`. Pure rules (rolls, key identity, config
//! checks) come first and are unit tested; the host calls are in `impl Leaf` at the bottom.
use super::*;
use serde::Deserialize;

/// Which key or vault: the two tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Regular,
    Rare,
}
impl Tier {
    pub fn word(self) -> &'static str {
        match self {
            Tier::Regular => "regular",
            Tier::Rare => "rare",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Tier::Regular => "Regular",
            Tier::Rare => "Rare",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "regular" => Some(Tier::Regular),
            "rare" => Some(Tier::Rare),
            _ => None,
        }
    }
}

/// `[temples.keys]`: the key drop rates, the key items and the mobs that count as hostile.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keys {
    pub enabled: bool,
    /// Chance (0 to 1) that a hostile mob killed inside a POI drops a Regular Key.
    pub regular_chance: f64,
    /// Chance (0 to 1) that it drops a Rare Key instead. One roll decides: the rare band comes first.
    pub rare_chance: f64,
    /// A key only opens the vaults of the POI it dropped in.
    pub bound_to_poi: bool,
    pub regular_item: String,
    pub rare_item: String,
    /// Loot rolls (min, max) of one Regular / Rare Vault opening.
    pub regular_rolls: [u32; 2],
    pub rare_rolls: [u32; 2],
    /// Entity kinds that count as hostile for key drops.
    pub hostile: Vec<String>,
    /// Opening a vault plays `vault_sound` and bursts `vault_particles` dust particles (0 = no particles) at the block.
    pub vault_fx: bool,
    pub vault_sound: String,
    pub vault_particles: u32,
    /// A Rare Vault opening is announced to the whole server with `rare_open_message` ({player}, {poi}).
    pub announce_rare_open: bool,
    pub rare_open_message: String,
    /// A Rare Key drop plays `rare_key_sound` for the dropper and shows a title; `announce_rare_key` also tells the server.
    pub rare_key_fx: bool,
    pub rare_key_sound: String,
    pub announce_rare_key: bool,
}
impl Default for Keys {
    fn default() -> Self {
        Self {
            enabled: true,
            regular_chance: 0.05,
            rare_chance: 0.005,
            bound_to_poi: true,
            regular_item: "minecraft:trial_key".into(),
            rare_item: "minecraft:ominous_trial_key".into(),
            regular_rolls: [3, 5],
            rare_rolls: [3, 4],
            hostile: [
                "zombie", "husk", "drowned", "zombie_villager", "skeleton", "stray", "bogged", "wither_skeleton", "creeper", "spider", "cave_spider", "witch", "slime",
                "magma_cube", "blaze", "ghast", "piglin", "piglin_brute", "zombified_piglin", "hoglin", "zoglin", "evoker", "vindicator", "pillager", "ravager", "vex",
                "phantom", "silverfish", "endermite", "guardian", "elder_guardian", "warden", "breeze", "rabbit", "enderman", "shulker", "wither",
            ]
            .iter()
            .map(|k| format!("minecraft:{k}"))
            .collect(),
            vault_fx: true,
            vault_sound: "minecraft:block.vault.open_shutter".into(),
            vault_particles: 40,
            announce_rare_open: true,
            rare_open_message: "§6[Temples] §e{player} cracked a Rare Vault at {poi}!".into(),
            rare_key_fx: true,
            rare_key_sound: "minecraft:ui.toast.challenge_complete".into(),
            announce_rare_key: true,
        }
    }
}
impl Keys {
    pub fn item(&self, tier: Tier) -> &str {
        match tier {
            Tier::Regular => &self.regular_item,
            Tier::Rare => &self.rare_item,
        }
    }
    pub fn rolls(&self, tier: Tier) -> [u32; 2] {
        match tier {
            Tier::Regular => self.regular_rolls,
            Tier::Rare => self.rare_rolls,
        }
    }
    pub fn is_hostile(&self, kind: &str) -> bool {
        self.hostile.iter().any(|k| kind_matches(k, kind))
    }
}

/// `[temples.exclusive]`: what only one POI may give. The datapack generator (`tools/leaf/gen_poi_datapack.py`)
/// reads the same lists, so the server's loot, trades and worldgen follow them.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Exclusive {
    /// Enchantments only the enchanting table of `table_poi` and that POI's vault books give.
    pub enchants: Vec<String>,
    /// The one POI with a working enchanting table.
    pub table_poi: String,
    /// Items only this POI's vaults give.
    pub rare_poi: String,
    pub rare_items: Vec<String>,
    /// Netherite only this POI gives, and only when an admin stocks it.
    pub netherite_poi: String,
    pub netherite_items: Vec<String>,
    /// Items nobody can craft (the datapack replaces their recipes).
    pub blocked_crafts: Vec<String>,
}
impl Default for Exclusive {
    fn default() -> Self {
        let m = |v: &[&str]| v.iter().map(|k| format!("minecraft:{k}")).collect::<Vec<_>>();
        Self {
            enchants: m(&["lunge", "riptide", "swift_sneak", "soul_speed"]),
            table_poi: "autumn".into(),
            rare_poi: "winter".into(),
            rare_items: Vec::new(),
            netherite_poi: "summer".into(),
            netherite_items: m(&["ancient_debris", "netherite_scrap", "netherite_ingot", "netherite_upgrade_smithing_template"]),
            blocked_crafts: m(&["enchanting_table"]),
        }
    }
}

/// `[temples.netherite]`: what the Summer vaults hand out once an admin has stocked the pool.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Netherite {
    pub item: String,
    /// Units taken from the pool by one Regular / Rare Vault opening.
    pub regular_per_open: u32,
    pub rare_per_open: u32,
    /// One of these per `bonus_every` units given (0 turns it off): the smithing template needed for gear.
    pub bonus_item: String,
    pub bonus_every: u32,
    /// Largest amount one admin command may add.
    pub max_per_command: u32,
    /// `/leaf summer netherite <n>` and a netherite find in a Summer vault are announced to the whole server.
    pub announce: bool,
}
impl Default for Netherite {
    fn default() -> Self {
        Self { item: "minecraft:netherite_scrap".into(), regular_per_open: 1, rare_per_open: 4, bonus_item: "minecraft:netherite_upgrade_smithing_template".into(), bonus_every: 8, max_per_command: 256, announce: true }
    }
}

/// One line of a vault's loot table.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VaultLoot {
    /// A POI id, or `*` for every POI.
    pub temple: String,
    /// `regular` or `rare`.
    pub tier: String,
    pub item: String,
    /// Extra components as SNBT map entries, like `[[temples.drops]]`.
    pub components: String,
    pub name: String,
    pub min: u32,
    pub max: u32,
    pub weight: u32,
}
impl Default for VaultLoot {
    fn default() -> Self {
        Self { temple: "*".into(), tier: "regular".into(), item: String::new(), components: String::new(), name: String::new(), min: 1, max: 1, weight: 1 }
    }
}

/// What one kill rolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoll {
    None,
    Key(Tier),
}

/// One roll decides: the rare band `[0, rare)` comes first, the regular band follows, the rest drops nothing.
/// So a kill gives a Rare Key at `rare` and a Regular Key at `regular`, never both.
pub fn roll_key(keys: &Keys, rng: &mut Rng) -> KeyRoll {
    let u = rng.unit();
    if u < keys.rare_chance {
        KeyRoll::Key(Tier::Rare)
    } else if u < keys.rare_chance + keys.regular_chance {
        KeyRoll::Key(Tier::Regular)
    } else {
        KeyRoll::None
    }
}

/// The loot of one vault opening: `rolls` weighted picks from the entries of `poi` (or `*`) and `tier`.
/// A vault opening never repeats a row: every pick is removed from the pool for the rest of the opening.
pub fn roll_vault(table: &[VaultLoot], poi: &str, tier: Tier, rolls: [u32; 2], rng: &mut Rng) -> Vec<Rolled> {
    roll_tier_ex(table, poi, tier.word(), rolls, rng, true)
}
/// The same weighted roll for any tier word (the loot chests use `common`, `uncommon`, `rare`).
pub fn roll_tier(table: &[VaultLoot], poi: &str, tier: &str, rolls: [u32; 2], rng: &mut Rng) -> Vec<Rolled> {
    roll_tier_ex(table, poi, tier, rolls, rng, false)
}
/// `unique`: without replacement, so one opening never gives the same row twice (it stops early if the pool runs out).
pub fn roll_tier_ex(table: &[VaultLoot], poi: &str, tier: &str, rolls: [u32; 2], rng: &mut Rng, unique: bool) -> Vec<Rolled> {
    let mut pool: Vec<&VaultLoot> = table.iter().filter(|v| v.tier == tier && (v.temple == poi || v.temple == "*") && v.weight > 0).collect();
    let mut out = Vec::new();
    for _ in 0..rng.range(rolls[0], rolls[1]) {
        let total: u64 = pool.iter().map(|v| u64::from(v.weight)).sum();
        if total == 0 {
            break;
        }
        let mut pick = rng.next_u64() % total;
        for i in 0..pool.len() {
            let v = pool[i];
            if pick < u64::from(v.weight) {
                out.push(Rolled { item: v.item.clone(), count: rng.range(v.min, v.max).max(1), components: v.components.clone(), name: v.name.clone() });
                if unique {
                    pool.remove(i);
                }
                break;
            }
            pick -= u64::from(v.weight);
        }
    }
    out
}

/// What a stack's `custom_data` says it is: `leaf_key` (the tier) and `leaf_poi`.
pub fn key_tag(custom_data: &str) -> Option<(Tier, String)> {
    let tier = Tier::parse(snbt_text(custom_data, "leaf_key")?)?;
    let poi = snbt_text(custom_data, "leaf_poi")?.to_owned();
    Some((tier, poi))
}
/// The value of `key` in a flat SNBT compound like `{leaf_key:"regular",leaf_poi:"autumn"}`.
fn snbt_text<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let inner = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    for part in inner.split(',') {
        // Another entry's list or compound (`foo:[1,2]`) leaves pieces with no `:`: skip them, keep looking.
        let Some((k, v)) = part.split_once(':') else { continue };
        if k.trim().trim_matches('"') == key {
            return Some(v.trim().trim_matches('"'));
        }
    }
    None
}
/// The `custom_data` SNBT of a key.
pub fn key_data(tier: Tier, poi: &str) -> String {
    format!(r#"{{leaf_key:"{}",leaf_poi:"{poi}"}}"#, tier.word())
}

/// ItemStack.CODEC SNBT of a key: a named, lored, glinting trial key whose `custom_data` marks it. Renaming one
/// changes only the name, so the tag cannot be forged without commands.
pub fn key_snbt(keys: &Keys, tier: Tier, poi_id: &str, poi_name: &str, count: u32) -> String {
    let color = if tier == Tier::Rare { "gold" } else { "green" };
    let title = poi_id.chars().next().map(|c| c.to_uppercase().collect::<String>() + &poi_id[c.len_utf8()..]).unwrap_or_default();
    let name = format!("{title} {} Key", tier.title());
    let lore = format!("Opens the {title} {} Vault in {poi_name}.", tier.title());
    format!(
        r#"{{id:"{}",count:{count},components:{{"minecraft:custom_name":{{text:{},italic:0b,color:"{color}"}},"minecraft:lore":[{{text:{},italic:0b,color:"gray"}}],"minecraft:custom_data":{},"minecraft:enchantment_glint_override":1b}}}}"#,
        keys.item(tier),
        serde_json::to_string(&name).expect("string"),
        serde_json::to_string(&lore).expect("string"),
        key_data(tier, poi_id),
    )
}

/// Whether a held stack is the key a vault wants: right item, right tag, and (when bound) the right POI.
pub fn key_fits(keys: &Keys, item: &str, custom_data: Option<&str>, tier: Tier, poi: &str) -> bool {
    let Some((t, p)) = custom_data.and_then(key_tag) else { return false };
    t == tier && item == keys.item(tier) && (!keys.bound_to_poi || p == poi)
}

/// The block state of a vault: ominous for the Rare one.
pub fn vault_state(tier: Tier) -> String {
    format!("minecraft:vault[facing=north,ominous={},vault_state=inactive]", tier == Tier::Rare)
}

/// Units and bonus items one Summer vault opening takes from the pool: (units, bonus items).
pub fn netherite_take(pool: u32, n: &Netherite, tier: Tier) -> (u32, u32) {
    let per = match tier {
        Tier::Regular => n.regular_per_open,
        Tier::Rare => n.rare_per_open,
    };
    let units = pool.min(per);
    (units, units.checked_div(n.bonus_every).unwrap_or(0))
}

/// Config checks that need the whole `[temples]` section. Exclusive things must come from their POI only.
pub fn check(cfg: &Temples) -> Result<(), String> {
    let bad = |m: String| Err(format!("[temples] {m}"));
    let k = &cfg.keys;
    for (name, v) in [("regular_chance", k.regular_chance), ("rare_chance", k.rare_chance)] {
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return bad(format!("keys.{name} must be between 0 and 1"));
        }
    }
    if k.regular_chance + k.rare_chance > 1.0 {
        return bad("keys.regular_chance + rare_chance must not exceed 1".into());
    }
    for (name, r) in [("regular_rolls", k.regular_rolls), ("rare_rolls", k.rare_rolls)] {
        if r[0] == 0 || r[1] < r[0] || r[1] > 30 {
            return bad(format!("keys.{name} must be [min, max] with 1 <= min <= max <= 30"));
        }
    }
    if !k.regular_item.contains(':') || !k.rare_item.contains(':') || k.regular_item == k.rare_item {
        return bad("keys.regular_item and rare_item must be two different item ids".into());
    }
    if k.vault_particles > 200 || !k.vault_sound.contains(':') || !k.rare_key_sound.contains(':') || !k.rare_open_message.contains("{player}") {
        return bad("keys.vault_particles must be 0 to 200, the sounds need a namespace, and rare_open_message needs {player}".into());
    }
    let ex = &cfg.exclusive;
    for (what, poi) in [("table_poi", &ex.table_poi), ("rare_poi", &ex.rare_poi), ("netherite_poi", &ex.netherite_poi)] {
        if !cfg.poi.is_empty() && !poi.is_empty() && cfg.poi_of(poi).is_none() {
            return bad(format!("exclusive.{what} names the unknown poi {poi}"));
        }
    }
    for v in &cfg.vault_loot {
        if Tier::parse(&v.tier).is_none() || !v.item.contains(':') || v.weight == 0 || v.max < v.min || v.min == 0 {
            return bad(format!("vault_loot {} ({}) needs a regular|rare tier, an item id, weight above 0 and 1 <= min <= max", v.item, v.tier));
        }
        if v.temple != "*" && !cfg.poi.is_empty() && cfg.poi_of(&v.temple).is_none() {
            return bad(format!("vault_loot {} is for the unknown poi {}", v.item, v.temple));
        }
        // An exclusive item may only sit in its own POI's table.
        let only = |items: &[String], poi: &str, what: &str| -> Result<(), String> {
            if items.contains(&v.item) && v.temple != poi {
                return Err(format!("[temples] vault_loot gives {} ({what}) from {}; only {poi} may", v.item, v.temple));
            }
            Ok(())
        };
        only(&ex.rare_items, &ex.rare_poi, "exclusive rare item")?;
        only(&ex.netherite_items, &ex.netherite_poi, "exclusive netherite")?;
        if (v.item == "minecraft:enchanted_book" || v.components.contains("enchantments"))
            && let Some(e) = ex.enchants.iter().find(|e| v.components.contains(e.as_str()))
                && v.temple != ex.table_poi {
                    return bad(format!("vault_loot gives {e} from {}; only {} may", v.temple, ex.table_poi));
                }
    }
    for tier in [Tier::Regular, Tier::Rare] {
        for p in &cfg.poi {
            if !cfg.vault_loot.iter().any(|v| v.tier == tier.word() && (v.temple == p.id || v.temple == "*")) {
                return bad(format!("poi {} has no {} vault loot", p.id, tier.word()));
            }
        }
    }
    if cfg.netherite.item.is_empty() || cfg.netherite.max_per_command == 0 {
        return bad("netherite needs an item and max_per_command above 0".into());
    }
    Ok(())
}

// ------------------------------------------------------------------ host side

impl Leaf {
    /// The POI id a player stands in right now (their position, not the scan: a kill must not lag a scan tick).
    fn tm_poi_of_player(&self, p: &Player) -> Option<String> {
        let layout = self.tm.layout.as_ref()?;
        layout.at(&p.dimension, p.x, p.y, p.z).map(|(id, _)| id.to_owned())
    }

    /// A player was credited with killing `kind`: inside a POI, a hostile one may drop that POI's key.
    pub(crate) fn tm_key_drop(&mut self, p: &Player, kind: &str) {
        if !self.tm_on() || !self.tm.cfg.keys.enabled || self.tm_exempt(p) || !self.tm.cfg.keys.is_hostile(kind) {
            return;
        }
        let Some(tid) = self.tm_poi_of_player(p) else { return };
        if !self.tm_has_vaults(&tid) {
            return;
        }
        let cfg = self.tm.cfg.clone();
        let roll = match self.tm.force_key.take_if(|f| f.1 > 0 && { true }) {
            Some((forced, left)) => {
                if left > 1 {
                    self.tm.force_key = Some((forced, left - 1));
                }
                forced
            }
            None => roll_key(&cfg.keys, &mut self.tm.key_rng),
        };
        if let KeyRoll::Key(tier) = roll
            && self.tm_give_key(p, &tid, tier, 1) && tier == Tier::Rare {
                self.tm_rare_key_fx(p, &tid);
            }
    }

    /// The POI has at least one vault block in the layout.
    fn tm_has_vaults(&self, tid: &str) -> bool {
        self.tm.layout.as_ref().and_then(|l| l.temples.get(tid)).is_some_and(|t| t.waves.regular_vault.is_some() || t.waves.rare_vault.is_some())
    }

    /// Hand a player `count` keys of a POI and tell them.
    pub(crate) fn tm_give_key(&mut self, p: &Player, tid: &str, tier: Tier, count: u32) -> bool {
        let Some(name) = self.tm.layout.as_ref().and_then(|l| l.temples.get(tid)).map(|t| t.name.clone()) else { return false };
        let snbt = key_snbt(&self.tm.cfg.keys, tier, tid, &name, count);
        if !players::give_stack(&p.id, &snbt) {
            return false;
        }
        let word = format!("{} {} Key", tid, tier.title());
        players::send_action_bar(&p.id, &format!("§{}You found a {word}!", if tier == Tier::Rare { "6" } else { "a" }));
        players::tell(&p.id, &format!("§{}You found a {word}. Open the {} vault in {name} with it.", if tier == Tier::Rare { "6" } else { "a" }, tier.word()));
        true
    }

    /// A natural Rare Key drop: a sound and title for the dropper, and (if enabled) a line for the server.
    /// Admin hand-outs (`keys give`) skip this so a test cannot fake a find.
    fn tm_rare_key_fx(&self, p: &Player, tid: &str) {
        let k = &self.tm.cfg.keys;
        let name = self.tm.layout.as_ref().and_then(|l| l.temples.get(tid)).map_or(tid, |t| t.name.as_str());
        if k.rare_key_fx {
            level::play_sound(&p.dimension, p.x, p.y, p.z, &k.rare_key_sound, 1.0, 1.2);
            let sub = format!("§eFrom {name}");
            players::send_title(&p.id, "§6Rare Key!", Some(sub.as_str()), Some(4), Some(40), Some(12));
        }
        if k.announce_rare_key {
            players::broadcast(&format!("§6[Temples] §e{} found a Rare Key in {name}!", p.name));
        }
    }

    /// Which vault (POI id, tier) stands at a block of the player's dimension.
    fn tm_vault_at(&self, dim: &str, pos: BlockPos) -> Option<(String, Tier)> {
        let layout = self.tm.layout.as_ref()?;
        let at = Some([pos.x, pos.y, pos.z]);
        layout.temples.iter().find_map(|(id, t)| {
            if t.dimension != dim {
                return None;
            }
            if t.waves.regular_vault == at {
                Some((id.clone(), Tier::Regular))
            } else if t.waves.rare_vault == at {
                Some((id.clone(), Tier::Rare))
            } else {
                None
            }
        })
    }

    /// A click on a vault block: with the matching key it is consumed and the vault pays out; without, the player
    /// is told what it wants. The vanilla vault never opens. Returns true when the position is a vault.
    pub(super) fn tm_vault_block_click(&mut self, p: &Player, hand: &str, pos: BlockPos) -> bool {
        let Some((tid, tier)) = self.tm_vault_at(&p.dimension, pos) else { return false };
        let cfg = self.tm.cfg.clone();
        let name = self.tm.layout.as_ref().and_then(|l| l.temples.get(&tid)).map(|t| t.name.clone()).unwrap_or_default();
        let slot = if hand == "off" { Some(InventorySlot::Offhand) } else { players::selected_slot(&p.id).map(InventorySlot::Main) };
        let held = slot.and_then(|s| players::get_slot(&p.id, s).map(|st| (s, st)));
        let fits = held.as_ref().is_some_and(|(_, st)| key_fits(&cfg.keys, &st.item, st.custom_data.as_deref(), tier, &tid));
        if !fits {
            let msg = if cfg.keys.bound_to_poi { format!("§cThis vault needs a {} {} Key. Hostile mobs in {name} drop them.", tid, tier.title()) } else { format!("§cThis vault needs a {} Key.", tier.title()) };
            players::send_action_bar(&p.id, &msg);
            return true;
        }
        let (slot, _) = held.expect("a fitting key was held");
        if players::take_item(&p.id, slot, 1).is_none() {
            return true;
        }
        let rolls = cfg.keys.rolls(tier);
        let mut got = Vec::new();
        for r in roll_vault(&cfg.vault_loot, &tid, tier, rolls, &mut self.tm.key_rng) {
            players::give_stack(&p.id, &stack_snbt(&r));
            got.push(format!("{}x {}", r.count, if r.name.is_empty() { r.item.trim_start_matches("minecraft:").replace('_', " ") } else { r.name.clone() }));
        }
        got.extend(self.tm_netherite_grant(p, &tid, tier));
        if cfg.keys.vault_fx {
            let (x, y, z) = (f64::from(pos.x) + 0.5, f64::from(pos.y) + 0.5, f64::from(pos.z) + 0.5);
            level::play_sound(&p.dimension, x, y, z, &cfg.keys.vault_sound, 1.0, if tier == Tier::Rare { 0.8 } else { 1.1 });
            if cfg.keys.vault_particles > 0 {
                // Rare: gold; regular: green. Spread 0.8 blocks around the vault top.
                let color = if tier == Tier::Rare { 0xFFC83C } else { 0x55FF55 };
                level::dust(&p.dimension, x, y + 0.8, z, color, 1.2, cfg.keys.vault_particles, 0.8);
            }
        }
        players::tell(&p.id, &format!("§6You opened the {} {} Vault: §f{}", tid, tier.title(), got.join(", ")));
        if tier == Tier::Rare && cfg.keys.announce_rare_open {
            players::broadcast(&cfg.keys.rare_open_message.replace("{player}", &p.name).replace("{poi}", &name));
        }
        true
    }

    /// Summer only: the admin-stocked netherite pool pays out of the vaults. Returns the lines for the chat message.
    fn tm_netherite_grant(&mut self, p: &Player, tid: &str, tier: Tier) -> Vec<String> {
        let cfg = self.tm.cfg.clone();
        if tid != cfg.exclusive.netherite_poi {
            return Vec::new();
        }
        let pool = self.state.temples.netherite;
        let (units, bonus) = netherite_take(pool, &cfg.netherite, tier);
        let mut out = Vec::new();
        if units == 0 {
            return out;
        }
        self.state.temples.netherite = pool - units;
        self.persist();
        players::give_stack(&p.id, &format!(r#"{{id:"{}",count:{units}}}"#, cfg.netherite.item));
        out.push(format!("{units}x {}", cfg.netherite.item.trim_start_matches("minecraft:").replace('_', " ")));
        if bonus > 0 {
            players::give_stack(&p.id, &format!(r#"{{id:"{}",count:{bonus}}}"#, cfg.netherite.bonus_item));
            out.push(format!("{bonus}x {}", cfg.netherite.bonus_item.trim_start_matches("minecraft:").replace('_', " ")));
        }
        if cfg.netherite.announce {
            players::broadcast(&format!("§6[Temples] §e{} found netherite in the Summer vault! §7({} left)", p.name, self.state.temples.netherite));
        }
        out
    }

    /// `/leaf summer netherite <amount>` (admins): stock the Summer vaults with netherite and tell the server.
    pub(crate) fn tm_netherite_event(&mut self, p: &Player, amount: u32) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can stock netherite".into());
        }
        let cfg = self.tm.cfg.clone();
        if amount == 0 || amount > cfg.netherite.max_per_command {
            return Err(format!("amount must be 1 to {}", cfg.netherite.max_per_command));
        }
        let name = self.tm.layout.as_ref().and_then(|l| l.temples.get(&cfg.exclusive.netherite_poi)).map(|t| t.name.clone()).ok_or("the netherite POI is not in the layout")?;
        self.state.temples.netherite = self.state.temples.netherite.saturating_add(amount);
        self.persist();
        if cfg.netherite.announce {
            players::broadcast(&format!("§6[Temples] §eAn admin hid {amount} netherite in the {name} vaults! Open them with keys from the Summer POI. §7({} stocked)", self.state.temples.netherite));
        }
        Ok(Some(format!("Stocked {amount} netherite in the {name} vaults ({} in the pool).", self.state.temples.netherite)))
    }

    // -------------------------------------------------------------- blocks

    /// Put the vault blocks and the enchanting table where the layout wants them, if that block is air.
    pub(super) fn tm_ensure_blocks(&self, t: &Temple) {
        let w = &t.waves;
        for (pos, state) in [(w.regular_vault, vault_state(Tier::Regular)), (w.rare_vault, vault_state(Tier::Rare)), (w.enchant_table, "minecraft:enchanting_table".to_owned())] {
            let Some(c) = pos else { continue };
            let at = level::BlockPos { x: c[0], y: c[1], z: c[2] };
            if level::get_block(&t.dimension, at).is_some_and(|b| b.ends_with(":air")) {
                level::set_block(&t.dimension, at, &state);
            }
        }
    }

    /// The enchanting table that works: its dimension and block.
    fn tm_table_site(&self) -> Option<(String, [i32; 3])> {
        let t = self.tm.layout.as_ref()?.temples.get(&self.tm.cfg.exclusive.table_poi)?;
        Some((t.dimension.clone(), t.waves.enchant_table?))
    }

    /// A non-admin used an enchanting table that is not the Autumn one: refuse. True when the click is refused.
    pub(super) fn tm_table_refused(&self, p: &Player, pos: BlockPos) -> bool {
        if !self.tm_on() || self.is_admin(&p.id) {
            return false;
        }
        if !level::get_block(&p.dimension, level::BlockPos { x: pos.x, y: pos.y, z: pos.z }).is_some_and(|b| b.starts_with("minecraft:enchanting_table")) {
            return false;
        }
        if self.tm_table_site().is_some_and(|(dim, at)| dim == p.dimension && at == [pos.x, pos.y, pos.z]) {
            return false;
        }
        let poi = self.tm.layout.as_ref().and_then(|l| l.temples.get(&self.tm.cfg.exclusive.table_poi)).map_or("the Autumn POI", |t| t.name.as_str());
        players::send_action_bar(&p.id, &format!("§cOnly the enchanting table in {poi} works."));
        true
    }

    /// A non-admin placed an enchanting table: it goes away and the item comes back. True when it did.
    pub(crate) fn tm_table_placed(&mut self, p: &Player, pos: BlockPos, state: &str) -> bool {
        if !self.tm_on() || self.is_admin(&p.id) || !state.starts_with("minecraft:enchanting_table") {
            return false;
        }
        self.tm_set(&p.dimension, [pos.x, pos.y, pos.z], "minecraft:air");
        players::give_item(&p.id, &super::kit::plain("minecraft:enchanting_table", 1));
        let poi = self.tm.layout.as_ref().and_then(|l| l.temples.get(&self.tm.cfg.exclusive.table_poi)).map_or("the Autumn POI", |t| t.name.as_str());
        players::send_action_bar(&p.id, &format!("§cEnchanting tables only work in {poi}."));
        true
    }

    // -------------------------------------------------------------- admin

    /// `/temples admin keys ...`: test hooks and key hand-outs.
    pub(super) fn tm_keys_admin(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        match words {
            // Simulate n kills with a seeded RNG through the real roll: no items are given.
            ["roll", n, seed] => {
                let n = n.parse::<u32>().map_err(|_| "n must be a number".to_owned())?.min(2_000_000);
                let seed = seed.parse::<u64>().map_err(|_| "seed must be a number".to_owned())?;
                let (mut regular, mut rare) = (0u32, 0u32);
                let mut rng = Rng(seed);
                for _ in 0..n {
                    match roll_key(&self.tm.cfg.keys, &mut rng) {
                        KeyRoll::Key(Tier::Regular) => regular += 1,
                        KeyRoll::Key(Tier::Rare) => rare += 1,
                        KeyRoll::None => {}
                    }
                }
                Ok(Some(format!("keyroll n={n} seed={seed} regular={regular} rare={rare} none={}", n - regular - rare)))
            }
            // Force the next `count` key rolls (kills inside a POI) to one outcome, for tests.
            ["force", what, rest @ ..] => {
                let count = rest.first().map_or(Ok(1), |c| c.parse::<u32>()).map_err(|_| "count must be a number".to_owned())?;
                self.tm.force_key = match *what {
                    "regular" => Some((KeyRoll::Key(Tier::Regular), count)),
                    "rare" => Some((KeyRoll::Key(Tier::Rare), count)),
                    "none" => Some((KeyRoll::None, count)),
                    "off" => None,
                    _ => return Err("usage: keys force regular|rare|none [count] | off".into()),
                };
                Ok(Some(format!("key rolls forced: {what}")))
            }
            ["give", poi, tier, rest @ ..] => {
                let tier = Tier::parse(tier).ok_or("tier is regular or rare")?;
                let count = rest.first().map_or(Ok(1), |c| c.parse::<u32>()).map_err(|_| "count must be a number".to_owned())?.clamp(1, 64);
                if !self.tm_give_key(p, poi, tier, count) {
                    return Err("no such poi".into());
                }
                Ok(Some(format!("gave you {count} {poi} {} key(s)", tier.word())))
            }
            ["place"] => {
                let layout = self.tm.layout.clone().ok_or("temples are off")?;
                let dim = level::active_dimension();
                let n = layout.temples.values().filter(|t| t.dimension == dim).count();
                for t in layout.temples.values().filter(|t| t.dimension == dim) {
                    self.tm_ensure_blocks(t);
                }
                Ok(Some(format!("vault blocks and the enchanting table checked in {n} poi(s) of {dim}")))
            }
            ["rates"] => {
                let k = &self.tm.cfg.keys;
                Ok(Some(format!("keys: regular {:.2}%, rare {:.2}%, rolls {:?}/{:?}, pool {}", k.regular_chance * 100.0, k.rare_chance * 100.0, k.regular_rolls, k.rare_rolls, self.state.temples.netherite)))
            }
            _ => Err("usage: /temples admin keys roll <n> <seed> | force regular|rare|none [count]|off | give <poi> <regular|rare> [n] | place | rates".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Temples {
        Temples::bundled()
    }
    #[test]
    fn one_roll_gives_three_quarters_percent_rare_and_fifteen_percent_regular() {
        let keys = Keys::default();
        let mut rng = Rng(0xC0FFEE);
        let n = 200_000u32;
        let (mut regular, mut rare) = (0u32, 0u32);
        for _ in 0..n {
            match roll_key(&keys, &mut rng) {
                KeyRoll::Key(Tier::Regular) => regular += 1,
                KeyRoll::Key(Tier::Rare) => rare += 1,
                KeyRoll::None => {}
            }
        }
        let (r, g) = (f64::from(regular) / f64::from(n), f64::from(rare) / f64::from(n));
        // Binomial sd at n = 200k: 0.08% for 15%, 0.02% for 0.75%. Allow five sigma.
        assert!((r - 0.05).abs() < 0.004, "regular {r}");
        assert!((g - 0.005).abs() < 0.001, "rare {g}");
    }
    #[test]
    fn the_rare_band_is_first_and_the_bands_never_overlap() {
        let keys = Keys { regular_chance: 0.30, rare_chance: 0.02, ..Keys::default() };
        // splitmix64 is deterministic: scan seeds for the first roll below and above each band edge.
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..2000u64 {
            let u = Rng(seed).unit();
            let want = if u < 0.02 { KeyRoll::Key(Tier::Rare) } else if u < 0.32 { KeyRoll::Key(Tier::Regular) } else { KeyRoll::None };
            assert_eq!(roll_key(&keys, &mut Rng(seed)), want, "seed {seed} u {u}");
            seen.insert(format!("{want:?}"));
        }
        assert_eq!(seen.len(), 3);
        let always = Keys { regular_chance: 1.0, rare_chance: 0.0, ..Keys::default() };
        assert!((0..100).all(|s| roll_key(&always, &mut Rng(s)) == KeyRoll::Key(Tier::Regular)));
        let never = Keys { regular_chance: 0.0, rare_chance: 0.0, ..Keys::default() };
        assert!((0..100).all(|s| roll_key(&never, &mut Rng(s)) == KeyRoll::None));
    }
    #[test]
    fn keys_are_tagged_and_a_rename_cannot_forge_one() {
        let keys = Keys::default();
        let s = key_snbt(&keys, Tier::Rare, "winter", "Rimeheart Refuge", 1);
        assert!(s.starts_with(r#"{id:"minecraft:ominous_trial_key",count:1"#) && s.contains(r#"leaf_key:"rare",leaf_poi:"winter""#) && s.contains("Winter Rare Key"), "{s}");
        let data = key_data(Tier::Rare, "winter");
        assert_eq!(key_tag(&data), Some((Tier::Rare, "winter".to_owned())));
        assert!(key_fits(&keys, "minecraft:ominous_trial_key", Some(&data), Tier::Rare, "winter"));
        assert!(!key_fits(&keys, "minecraft:ominous_trial_key", Some(&data), Tier::Regular, "winter"), "wrong tier");
        assert!(!key_fits(&keys, "minecraft:ominous_trial_key", Some(&data), Tier::Rare, "spring"), "another POI's key");
        assert!(!key_fits(&keys, "minecraft:trial_key", Some(&data), Tier::Rare, "winter"), "right tag, wrong item");
        // A renamed plain trial key has no custom_data at all.
        assert!(!key_fits(&keys, "minecraft:trial_key", None, Tier::Regular, "spring"));
        assert!(!key_fits(&keys, "minecraft:trial_key", Some("{}"), Tier::Regular, "spring"));
        assert!(key_tag(r#"{leaf_key:"regular"}"#).is_none(), "the POI is part of the tag");
        let unbound = Keys { bound_to_poi: false, ..Keys::default() };
        assert!(key_fits(&unbound, "minecraft:trial_key", Some(&key_data(Tier::Regular, "spring")), Tier::Regular, "winter"));
    }
    #[test]
    fn vault_rolls_follow_the_poi_tier_and_weights() {
        let t = |temple: &str, tier: &str, item: &str, weight: u32| VaultLoot { temple: temple.into(), tier: tier.into(), item: item.into(), weight, ..VaultLoot::default() };
        let table = vec![t("*", "regular", "minecraft:diamond", 3), t("winter", "regular", "minecraft:totem_of_undying", 1), t("*", "rare", "minecraft:beacon", 1), t("spring", "rare", "minecraft:spawner", 0)];
        let mut rng = Rng(11);
        let (mut diamonds, mut totems) = (0, 0);
        for _ in 0..4000 {
            for r in roll_vault(&table, "winter", Tier::Regular, [1, 1], &mut rng) {
                match r.item.as_str() {
                    "minecraft:diamond" => diamonds += 1,
                    "minecraft:totem_of_undying" => totems += 1,
                    other => panic!("{other}"),
                }
            }
        }
        assert!(diamonds > 2800 && diamonds < 3200 && totems > 800 && totems < 1200, "{diamonds}/{totems}");
        assert!(roll_vault(&table, "spring", Tier::Regular, [1, 1], &mut rng).iter().all(|r| r.item == "minecraft:diamond"), "totems are Winter's");
        assert!(roll_vault(&table, "spring", Tier::Rare, [3, 3], &mut rng).iter().all(|r| r.item == "minecraft:beacon"), "weight 0 never rolls");
        assert_eq!(roll_vault(&table, "spring", Tier::Rare, [3, 3], &mut rng).len(), 1, "one row, and a row is never repeated in one opening");
        assert_eq!(roll_tier(&table, "spring", "rare", [3, 3], &mut rng).len(), 3, "chests may repeat");
        assert!(roll_vault(&[], "spring", Tier::Rare, [3, 3], &mut rng).is_empty());
    }
    #[test]
    fn a_vault_opening_never_repeats_a_row() {
        let t = |item: &str, weight: u32| VaultLoot { tier: "regular".into(), item: item.into(), weight, ..VaultLoot::default() };
        let table = vec![t("a", 50), t("b", 1), t("c", 1), t("d", 1), t("e", 1)];
        let mut rng = Rng(5);
        for _ in 0..2000 {
            let got = roll_vault(&table, "x", Tier::Regular, [5, 5], &mut rng);
            let mut names: Vec<_> = got.iter().map(|r| r.item.clone()).collect();
            assert_eq!(names.len(), 5);
            names.sort();
            names.dedup();
            assert_eq!(names.len(), 5, "{got:?}");
        }
    }
    #[test]
    fn the_bundled_config_is_consistent() {
        let c = cfg();
        check(&c).unwrap();
        assert_eq!((c.keys.regular_chance, c.keys.rare_chance), (0.05, 0.005));
        assert!(c.keys.is_hostile("minecraft:zombie") && c.keys.is_hostile("zombie") && !c.keys.is_hostile("minecraft:villager") && !c.keys.is_hostile("minecraft:iron_golem"));
    }
    #[test]
    fn exclusive_things_cannot_sit_in_the_wrong_vault() {
        let mut c = cfg();
        assert!(c.exclusive.rare_items.is_empty(), "no exclusive rare items on Leaf v2 (elytra is banned)");
        c.exclusive.rare_items = vec!["minecraft:elytra".into()];
        c.vault_loot.push(VaultLoot { temple: "spring".into(), tier: "rare".into(), item: "minecraft:elytra".into(), ..VaultLoot::default() });
        assert!(check(&c).unwrap_err().contains("elytra"));
        let mut c = cfg();
        c.vault_loot.push(VaultLoot { temple: "*".into(), tier: "regular".into(), item: "minecraft:netherite_scrap".into(), ..VaultLoot::default() });
        assert!(check(&c).unwrap_err().contains("netherite"));
        let mut c = cfg();
        c.vault_loot.push(VaultLoot { temple: "winter".into(), tier: "rare".into(), item: "minecraft:enchanted_book".into(), components: r#""minecraft:stored_enchantments":{"minecraft:riptide":3}"#.into(), ..VaultLoot::default() });
        assert!(check(&c).unwrap_err().contains("riptide"));
        let mut c = cfg();
        c.keys.rare_chance = 0.99;
        assert!(check(&c).is_err());
        let mut c = cfg();
        c.vault_loot.retain(|v| !(v.tier == "rare" && v.temple == "winter"));
        assert!(check(&c).is_ok(), "the * rows cover Winter");
        c.vault_loot.retain(|v| v.tier != "rare");
        assert!(check(&c).unwrap_err().contains("rare vault loot"));
    }
    #[test]
    fn no_vault_gives_elytra_autumn_the_exclusive_books_and_summer_nothing_netherite_by_default() {
        let c = cfg();
        let has = |poi: &str, tier: &str, needle: &str| c.vault_loot.iter().any(|v| v.temple == poi && v.tier == tier && (v.item.contains(needle) || v.components.contains(needle)));
        assert!(c.vault_loot.iter().all(|v| !v.item.contains("elytra")), "elytra was removed from every vault");
        for e in ["lunge", "riptide"] {
            assert!(has("autumn", "rare", e) || has("autumn", "regular", e), "autumn books lack {e}");
        }
        assert!(c.vault_loot.iter().all(|v| !c.exclusive.netherite_items.contains(&v.item)), "netherite comes only from the admin pool");
        assert!(c.vault_loot.iter().any(|v| v.item == "minecraft:spawner" && v.tier == "rare"), "rare vaults give spawners");
    }
    #[test]
    fn the_netherite_pool_pays_out_in_steps() {
        let n = Netherite::default();
        assert_eq!(netherite_take(0, &n, Tier::Rare), (0, 0));
        assert_eq!(netherite_take(100, &n, Tier::Regular), (1, 0));
        assert_eq!(netherite_take(100, &n, Tier::Rare), (4, 0));
        assert_eq!(netherite_take(3, &n, Tier::Rare), (3, 0), "never more than the pool");
        let big = Netherite { rare_per_open: 16, ..Netherite::default() };
        assert_eq!(netherite_take(100, &big, Tier::Rare), (16, 2), "one template per 8 units");
        assert_eq!(netherite_take(100, &Netherite { bonus_every: 0, ..big }, Tier::Rare), (16, 0));
    }
    #[test]
    fn the_fun_settings_default_on_and_are_checked() {
        let c = cfg();
        assert!(c.keys.vault_fx && c.keys.announce_rare_open && c.keys.rare_key_fx && c.keys.announce_rare_key && c.netherite.announce);
        let line = c.keys.rare_open_message.replace("{player}", "Steve").replace("{poi}", "the Winter Lodge");
        assert!(line.contains("Steve cracked a Rare Vault at the Winter Lodge!"), "{line}");
        let mut bad = cfg();
        bad.keys.rare_open_message = "no placeholder".into();
        assert!(check(&bad).is_err());
        let mut bad = cfg();
        bad.keys.vault_particles = 500;
        assert!(check(&bad).is_err());
    }
    #[test]
    fn vault_blocks_are_vanilla_vaults() {
        assert!(vault_state(Tier::Rare).contains("ominous=true") && vault_state(Tier::Regular).contains("ominous=false"));
        assert!(vault_state(Tier::Regular).starts_with("minecraft:vault["));
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    fn row(item: &str, weight: u32) -> VaultLoot {
        VaultLoot { temple: "winter".into(), tier: "regular".into(), item: item.into(), min: 1, max: 1, weight, ..VaultLoot::default() }
    }
    #[test]
    fn a_key_tag_is_found_after_another_entrys_list() {
        // Another mod or a datapack can add its own entries to custom_data; a list used to end the search early.
        let d = r#"{other:[1,2,3],leaf_key:"rare",leaf_poi:"winter"}"#;
        assert_eq!(key_tag(d), Some((Tier::Rare, "winter".to_owned())));
        assert_eq!(key_tag(r#"{leaf_poi:"spring",leaf_key:"regular"}"#), Some((Tier::Regular, "spring".to_owned())), "order does not matter");
    }
    #[test]
    fn malformed_key_tags_are_refused_not_misread() {
        for bad in ["", "{}", "leaf_key:\"rare\"", r#"{leaf_key:"legendary",leaf_poi:"winter"}"#, r#"{leaf_key:"rare"}"#, "{", "}"] {
            assert_eq!(key_tag(bad), None, "{bad}");
        }
    }
    #[test]
    fn a_unique_roll_stops_when_the_pool_runs_out() {
        let table = vec![row("minecraft:a", 1), row("minecraft:b", 1)];
        let got = roll_tier_ex(&table, "winter", "regular", [5, 5], &mut Rng(1), true);
        let mut items: Vec<_> = got.iter().map(|r| r.item.clone()).collect();
        items.sort();
        assert_eq!(items, ["minecraft:a", "minecraft:b"], "two rows, five rolls: each row once");
        // Chests roll with replacement: five rolls give five items.
        assert_eq!(roll_tier_ex(&table, "winter", "regular", [5, 5], &mut Rng(1), false).len(), 5);
    }
    #[test]
    fn zero_rolls_zero_weights_and_other_pois_give_nothing() {
        let table = vec![row("minecraft:a", 0), VaultLoot { temple: "summer".into(), ..row("minecraft:b", 5) }];
        assert!(roll_tier_ex(&table, "winter", "regular", [0, 0], &mut Rng(2), true).is_empty());
        assert!(roll_tier_ex(&table, "winter", "regular", [3, 3], &mut Rng(2), true).is_empty());
        assert!(roll_tier_ex(&table, "winter", "rare", [3, 3], &mut Rng(2), true).is_empty(), "tier filters");
        let star = vec![VaultLoot { temple: "*".into(), ..row("minecraft:c", 1) }];
        assert_eq!(roll_tier_ex(&star, "autumn", "regular", [1, 1], &mut Rng(2), true).len(), 1, "`*` rows serve every POI");
    }
    #[test]
    fn huge_weights_and_counts_do_not_overflow() {
        let table = vec![VaultLoot { min: 0, max: u32::MAX, ..row("minecraft:a", u32::MAX) }, row("minecraft:b", u32::MAX)];
        for seed in 0..50 {
            for r in roll_tier_ex(&table, "winter", "regular", [2, 2], &mut Rng(seed), false) {
                assert!(r.count >= 1);
            }
        }
    }
    #[test]
    fn netherite_takes_what_the_pool_has_and_bonus_every_zero_is_off() {
        let n = Netherite::default();
        assert_eq!(netherite_take(0, &n, Tier::Rare), (0, 0), "an empty pool gives nothing");
        assert_eq!(netherite_take(3, &n, Tier::Rare), (3, 0), "a short pool gives what is left");
        assert_eq!(netherite_take(100, &n, Tier::Rare), (n.rare_per_open, n.rare_per_open / n.bonus_every));
        let off = Netherite { bonus_every: 0, rare_per_open: 16, ..Netherite::default() };
        assert_eq!(netherite_take(100, &off, Tier::Rare), (16, 0), "bonus_every 0 must not divide by zero");
        let every = Netherite { bonus_every: 1, regular_per_open: 3, ..Netherite::default() };
        assert_eq!(netherite_take(100, &every, Tier::Regular), (3, 3));
    }
    #[test]
    fn an_unbound_key_opens_any_pois_vault_of_its_tier() {
        let keys = Keys { bound_to_poi: false, ..Keys::default() };
        let data = key_data(Tier::Regular, "winter");
        assert!(key_fits(&keys, &keys.regular_item, Some(&data), Tier::Regular, "summer"));
        assert!(!key_fits(&keys, &keys.regular_item, Some(&data), Tier::Rare, "summer"));
    }
}
