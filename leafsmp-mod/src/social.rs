//! Per-player settings, the level-for-shard trade, the player market (with
//! escrow and a mailbox) and referrals. All of it lives in `State.social`.
use super::*;
use kit::plain;
use serde_json::{Value, json};

// ---------------------------------------------------------------- config

fn yes() -> bool {
    true
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Market {
    pub enabled: bool,
    /// Open listings one player may have at a time.
    pub max_listings_per_player: usize,
    /// The price item when a seller names none.
    pub default_price_item: String,
    /// The most items a price may ask for.
    pub max_price: u32,
    pub page_size: usize,
    /// Items that cannot be listed: an entry starting with `minecraft:` is an
    /// exact id, any other entry is matched as a suffix of the id. The API cannot
    /// carry enchantments, durability or potion contents through escrow, so
    /// everything that has them is blocked by default.
    pub blocked: Vec<String>,
}
impl Default for Market {
    fn default() -> Self {
        Self {
            enabled: false,
            max_listings_per_player: 5,
            default_price_item: "minecraft:diamond".into(),
            max_price: 576,
            page_size: 6,
            blocked: [
                "_sword", "_axe", "_pickaxe", "_shovel", "_hoe", "_helmet", "_chestplate",
                "_leggings", "_boots", "_horse_armor", "_banner", "_spawn_egg", "shulker_box",
                "_potion", "minecraft:potion", "minecraft:bow", "minecraft:crossbow",
                "minecraft:trident", "minecraft:mace", "minecraft:shield", "minecraft:elytra",
                "minecraft:fishing_rod", "minecraft:shears", "minecraft:flint_and_steel",
                "minecraft:brush", "minecraft:enchanted_book", "minecraft:tipped_arrow",
                "minecraft:bundle", "minecraft:written_book", "minecraft:writable_book",
                "minecraft:filled_map", "minecraft:firework_rocket", "minecraft:firework_star",
                "minecraft:player_head", "minecraft:goat_horn", "minecraft:ominous_bottle",
                "minecraft:suspicious_stew", "minecraft:wolf_armor", "minecraft:carrot_on_a_stick",
                "minecraft:warped_fungus_on_a_stick", "minecraft:spyglass", "minecraft:compass",
                "minecraft:recovery_compass", "minecraft:clock",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}
impl Market {
    pub fn valid(&self) -> bool {
        self.max_listings_per_player > 0
            && (1..=2304).contains(&self.max_price)
            && (1..=12).contains(&self.page_size)
            && valid_item_id(&self.default_price_item)
    }
    fn blocks(&self, item: &str) -> bool {
        self.blocked.iter().any(|b| if b.starts_with("minecraft:") { b == item } else { item.ends_with(b.as_str()) })
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RewardChoice {
    pub key: String,
    pub label: String,
    pub item: String,
    pub count: u32,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TitleTier {
    pub referrals: u32,
    pub name: String,
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Referral {
    pub enabled: bool,
    /// Both players of a referral pick one of these (no shards).
    pub rewards: Vec<RewardChoice>,
    /// Titles by number of referrals a player has received, highest tier wins.
    pub titles: Vec<TitleTier>,
    /// A named player is paid for at most this many referrals (titles keep counting).
    pub max_rewarded_per_named: u32,
}
impl Default for Referral {
    fn default() -> Self {
        let r = |key: &str, label: &str, item: &str, count| RewardChoice { key: key.into(), label: label.into(), item: item.into(), count };
        let t = |referrals, name: &str| TitleTier { referrals, name: name.into() };
        Self {
            enabled: false,
            rewards: vec![
                r("food", "Food", "minecraft:golden_carrot", 16),
                r("armor", "Armor", "minecraft:diamond", 2),
                r("utility", "Utility", "minecraft:wind_charge", 16),
            ],
            titles: vec![t(5, "Friend"), t(10, "Ambassador"), t(25, "Legend")],
            max_rewarded_per_named: 25,
        }
    }
}
impl Referral {
    pub fn valid(&self) -> bool {
        !self.rewards.is_empty()
            && self.rewards.len() <= 8
            && self.rewards.iter().enumerate().all(|(i, r)| {
                !r.key.is_empty()
                    && r.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !r.label.is_empty()
                    && valid_item_id(&r.item)
                    && (1..=64).contains(&r.count)
                    && self.rewards[..i].iter().all(|o| o.key != r.key)
            })
            && self.titles.iter().all(|t| t.referrals > 0 && !t.name.is_empty())
            && self.max_rewarded_per_named > 0
    }
}
fn valid_item_id(id: &str) -> bool {
    id.split_once(':').is_some_and(|(ns, name)| {
        !ns.is_empty()
            && !name.is_empty()
            && id.len() <= 80
            && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_:./-".contains(c))
    })
}

// ----------------------------------------------------------------- state

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct PlayerSettings {
    /// Show the sidebar at all.
    #[serde(default = "yes")]
    pub sidebar: bool,
    /// Show the weekly challenge lines in the sidebar (off by default).
    #[serde(default)]
    pub challenge_lines: bool,
    /// Optional chat messages (challenge, market and referral news).
    #[serde(default = "yes")]
    pub chat: bool,
    /// The long sidebar instead of the compact one.
    #[serde(default)]
    pub full_sidebar: bool,
}
impl Default for PlayerSettings {
    fn default() -> Self {
        Self { sidebar: true, challenge_lines: false, chat: true, full_sidebar: false }
    }
}
/// An item stack in escrow or in a mailbox, serialisable.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Stack {
    item: String,
    count: u32,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    lore: Vec<String>,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    cmd: Option<f32>,
}
impl From<ItemStack> for Stack {
    fn from(s: ItemStack) -> Self {
        Self { item: s.item, count: s.count, name: s.custom_name, lore: s.lore, data: s.custom_data, model: s.item_model, cmd: s.custom_model_data }
    }
}
impl Stack {
    fn to_item(&self) -> ItemStack {
        ItemStack {
            item: self.item.clone(),
            count: self.count,
            custom_name: self.name.clone(),
            lore: self.lore.clone(),
            custom_data: self.data.clone(),
            item_model: self.model.clone(),
            custom_model_data: self.cmd,
        }
    }
    fn label(&self) -> String {
        let base = self.name.clone().unwrap_or_else(|| nice(&self.item));
        format!("{}x {base}", self.count)
    }
}
fn nice(item: &str) -> String {
    item.rsplit(':').next().unwrap_or(item).replace('_', " ")
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Listing {
    id: u64,
    seller: String,
    seller_name: String,
    stack: Stack,
    price_item: String,
    price: u32,
    created: u64,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Social {
    #[serde(default)]
    pub settings: BTreeMap<String, PlayerSettings>,
    /// Playtime (ticks) at each player's last free challenge reroll.
    #[serde(default)]
    pub reroll_at: BTreeMap<String, u64>,
    /// Unix day and number of level-for-shard trades done that day.
    #[serde(default)]
    pub trades: BTreeMap<String, (u64, u32)>,
    /// Per-player challenge replacements this week: slot index to challenge id.
    #[serde(default)]
    pub replaced: BTreeMap<String, BTreeMap<usize, String>>,
    #[serde(default)]
    pub market: Vec<Listing>,
    #[serde(default)]
    next_listing: u64,
    /// Escrowed proceeds and returned items waiting for their (maybe offline) owner.
    #[serde(default)]
    mailbox: BTreeMap<String, Vec<Stack>>,
    /// Referred player UUID to the UUIDs that named them.
    #[serde(default)]
    referred_by: BTreeMap<String, BTreeSet<String>>,
    /// Referrer UUID to the one player they named.
    #[serde(default)]
    referred: BTreeMap<String, String>,
    /// Reward picks each player still has to make.
    #[serde(default)]
    picks: BTreeMap<String, u32>,
    #[serde(default)]
    names: BTreeMap<String, String>,
}

// ------------------------------------------------------------- the mod

/// One line in the server log for the owner to audit (market, referrals, rerolls).
pub(super) fn audit(message: &str) {
    horizon_mod_sdk::info(&format!("[audit] {message}"));
}
fn act(label: impl Into<String>, command: &str) -> Value {
    json!({"label": label.into(), "action": {"type": "minecraft:run_command", "command": command}})
}
fn onoff(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}
impl Leaf {
    // ----- settings
    pub(super) fn settings_of(&self, id: &str) -> PlayerSettings {
        self.state.social.settings.get(id).cloned().unwrap_or_default()
    }
    /// Optional news: only sent to players who left chat notifications on.
    pub(super) fn notify(&self, id: &str, text: &str) {
        if self.settings_of(id).chat {
            players::tell(id, text);
        }
    }
    pub(super) fn settings_command(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        if let [key, rest @ ..] = words {
            let mut s = self.settings_of(&p.id);
            let slot = match *key {
                "sidebar" => &mut s.sidebar,
                "challenges" | "challenge_lines" => &mut s.challenge_lines,
                "notifications" | "chat" => &mut s.chat,
                "full" | "full_sidebar" => &mut s.full_sidebar,
                _ => return Err("usage: /leaf settings [sidebar|challenges|notifications|full] [on|off]".into()),
            };
            *slot = match rest {
                [] => !*slot,
                ["on" | "true"] => true,
                ["off" | "false"] => false,
                _ => return Err("usage: /leaf settings <setting> [on|off]".into()),
            };
            self.state.social.settings.insert(p.id.clone(), s);
            self.persist();
            self.refresh(p);
        }
        self.menu(p, "settings")
    }

    // ----- shards from levels
    pub(super) fn trade_levels(&mut self, p: &Player) -> Result<String, String> {
        let c = &self.config.challenges;
        if !c.enabled || c.level_shard_cost == 0 {
            return Err("The level trade is off.".into());
        }
        if self.is_new_account(&p.id) {
            return Err(format!("New accounts can trade after {} minutes of playtime.", self.config.alt_min_playtime_minutes));
        }
        let day = level::unix_seconds() / 86_400;
        let done = self.state.social.trades.get(&p.id).filter(|t| t.0 == day).map_or(0, |t| t.1);
        if done >= c.level_shard_daily_limit {
            return Err(format!("You can trade levels for a shard {} time(s) per day (UTC). Try again tomorrow.", c.level_shard_daily_limit));
        }
        let cost = c.level_shard_cost;
        if players::get_xp_level(&p.id).unwrap_or(0) < cost {
            return Err(format!("You need {cost} XP levels."));
        }
        players::add_xp_levels(&p.id, -(cost as i32));
        self.state.social.trades.insert(p.id.clone(), (day, done + 1));
        self.grant_shards(p, 1);
        self.persist();
        audit(&format!("trade {} paid {cost} levels for 1 shard", p.name));
        Ok(format!("Traded {cost} XP levels for 1 shard."))
    }

    // ----- mailbox
    fn mail(&mut self, id: &str, stacks: impl IntoIterator<Item = Stack>) {
        self.state.social.mailbox.entry(id.to_owned()).or_default().extend(stacks);
    }
    /// Hand a player their waiting items. An item leaves the mailbox (and the
    /// change is saved) before it is given, so a crash can lose but never copy it.
    pub(super) fn flush_mail(&mut self, id: &str) {
        if !players::online().iter().any(|p| p.id == id) {
            return;
        }
        let Some(stacks) = self.state.social.mailbox.remove(id) else { return };
        self.persist();
        let mut failed = Vec::new();
        let mut given = 0;
        for s in stacks {
            if players::give_item(id, &s.to_item()) {
                given += 1;
            } else {
                failed.push(s);
            }
        }
        if !failed.is_empty() {
            self.mail(id, failed);
            self.persist();
        }
        if given > 0 {
            self.notify(id, &format!("Market delivery: {given} stack(s) added to your inventory."));
        }
    }
    pub(super) fn tick_mail(&mut self) {
        let ids: Vec<String> = self.state.social.mailbox.keys().cloned().collect();
        for id in ids {
            self.flush_mail(&id);
        }
    }

    // ----- market
    fn find_online(name: &str) -> Option<Player> {
        players::online().into_iter().find(|q| q.name.eq_ignore_ascii_case(name))
    }
    pub(super) fn market_command(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        if !self.config.market.enabled {
            return Err("The market is off.".into());
        }
        match words {
            [] | ["list"] => self.menu(p, "market"),
            ["list", page] => self.menu(p, &format!("market {page}")),
            ["sell", rest @ ..] => self.market_sell(p, rest).map(Some),
            ["buy", id] => self.market_buy(p, id).map(Some),
            ["cancel", id] => self.market_cancel(p, id).map(Some),
            _ => Err("usage: /leaf market [list|sell <price> [item]|buy <id>|cancel <id>]".into()),
        }
    }
    fn market_sell(&mut self, p: &Player, words: &[&str]) -> Result<String, String> {
        let usage = || "usage: /leaf market sell <price> [price item], holding the item to sell".to_owned();
        let price: u32 = words.first().and_then(|w| w.parse().ok()).ok_or_else(usage)?;
        if price == 0 || price > self.config.market.max_price {
            return Err(format!("The price must be 1 to {}.", self.config.market.max_price));
        }
        let mut price_item = words.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| self.config.market.default_price_item.clone());
        if !price_item.contains(':') {
            price_item = format!("minecraft:{price_item}");
        }
        if words.len() > 2 || !valid_item_id(&price_item) {
            return Err(usage());
        }
        let mine = self.state.social.market.iter().filter(|l| l.seller == p.id).count();
        if mine >= self.config.market.max_listings_per_player {
            return Err(format!("You already have {mine} listings (max {}). Cancel one first.", self.config.market.max_listings_per_player));
        }
        let slot = InventorySlot::Main(players::selected_slot(&p.id).ok_or("Could not read your main hand.")?);
        let held = players::get_slot(&p.id, slot).ok_or("Hold the item you want to sell in your main hand.")?;
        if self.config.market.blocks(&held.item) || held.custom_data.as_deref().is_some_and(|d| d.contains("leafsmp_gem")) {
            return Err("That item cannot be sold on the market.".into());
        }
        let taken = players::take_item(&p.id, slot, held.count).ok_or("Could not take the item.")?;
        if taken.count != held.count {
            players::give_item(&p.id, &taken);
            return Err("Could not take the whole stack.".into());
        }
        let id = self.state.social.next_listing + 1;
        self.state.social.next_listing = id;
        let stack = Stack::from(taken);
        let what = stack.label();
        self.state.social.market.push(Listing { id, seller: p.id.clone(), seller_name: p.name.clone(), stack, price_item: price_item.clone(), price, created: level::unix_seconds() });
        self.persist();
        audit(&format!("market list #{id} {} ({}) sells {what} for {price}x {price_item}", p.name, p.id));
        Ok(format!("Listed #{id}: {what} for {price}x {}. Cancel with /leaf market cancel {id}.", nice(&price_item)))
    }
    fn listing_index(&self, id: &str) -> Result<usize, String> {
        let id: u64 = id.trim_start_matches('#').parse().map_err(|_| "That is not a listing number.".to_owned())?;
        self.state.social.market.iter().position(|l| l.id == id).ok_or_else(|| "That listing is gone (sold or cancelled).".to_owned())
    }
    fn market_buy(&mut self, p: &Player, id: &str) -> Result<String, String> {
        let i = self.listing_index(id)?;
        let l = self.state.social.market[i].clone();
        if l.seller == p.id {
            return Err("That is your own listing; cancel it instead.".into());
        }
        // Plain stacks of the price item only: named or tagged stacks never pay.
        let is_plain = |s: &ItemStack| s.item == l.price_item && s.custom_name.is_none() && s.custom_data.is_none() && s.lore.is_empty();
        let held: Vec<(u32, u32)> = (0..36u32)
            .filter_map(|n| players::get_slot(&p.id, InventorySlot::Main(n)).filter(&is_plain).map(|s| (n, s.count)))
            .collect();
        if held.iter().map(|h| h.1).sum::<u32>() < l.price {
            return Err(format!("You need {}x {} in your inventory.", l.price, nice(&l.price_item)));
        }
        let mut left = l.price;
        let mut paid: Vec<ItemStack> = Vec::new();
        for (n, count) in held {
            if left == 0 {
                break;
            }
            let want = count.min(left);
            match players::take_item(&p.id, InventorySlot::Main(n), want) {
                Some(s) if s.count > 0 => {
                    left = left.saturating_sub(s.count);
                    paid.push(s);
                }
                _ => break,
            }
        }
        if left > 0 {
            for s in &paid {
                players::give_item(&p.id, s);
            }
            return Err("Payment failed; nothing was taken.".into());
        }
        self.state.social.market.remove(i);
        self.mail(&l.seller, paid.into_iter().map(Stack::from));
        self.mail(&p.id, [l.stack.clone()]);
        self.persist();
        audit(&format!("market sale #{} {} ({}) bought {} from {} for {}x {}", l.id, p.name, p.id, l.stack.label(), l.seller_name, l.price, l.price_item));
        self.notify(&l.seller, &format!("Market: {} bought your {} for {}x {}.", p.name, l.stack.label(), l.price, nice(&l.price_item)));
        self.flush_mail(&l.seller);
        self.flush_mail(&p.id);
        Ok(format!("Bought #{}: {} for {}x {}.", l.id, l.stack.label(), l.price, nice(&l.price_item)))
    }
    fn market_cancel(&mut self, p: &Player, id: &str) -> Result<String, String> {
        let i = self.listing_index(id)?;
        if self.state.social.market[i].seller != p.id && !self.is_admin(&p.id) {
            return Err("That is not your listing.".into());
        }
        let l = self.state.social.market.remove(i);
        self.mail(&l.seller, [l.stack.clone()]);
        self.persist();
        audit(&format!("market cancel #{} by {} ({}) returned {} to {}", l.id, p.name, p.id, l.stack.label(), l.seller_name));
        self.flush_mail(&l.seller);
        Ok(format!("Cancelled #{}; {} returned to {}.", l.id, l.stack.label(), l.seller_name))
    }

    // ----- referrals
    pub(super) fn referrals_received(&self, id: &str) -> u32 {
        self.state.social.referred_by.get(id).map_or(0, |s| s.len() as u32)
    }
    pub(super) fn referral_title(&self, id: &str) -> Option<String> {
        let n = self.referrals_received(id);
        self.config.referral.titles.iter().filter(|t| n >= t.referrals).max_by_key(|t| t.referrals).map(|t| t.name.clone())
    }
    pub(super) fn refer_command(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        if !self.config.referral.enabled {
            return Err("Referrals are off.".into());
        }
        let name = args.trim();
        if name.is_empty() {
            return self.menu(p, "referrals");
        }
        if name.contains(char::is_whitespace) {
            return Err("usage: /refer <player>".into());
        }
        let target = Self::find_online(name).ok_or("That player must be online.")?;
        if target.id == p.id {
            return Err("You cannot refer yourself.".into());
        }
        let s = &self.state.social;
        if s.referred.contains_key(&p.id) {
            return Err("You have already referred someone; a player can refer only one person.".into());
        }
        if s.referred_by.contains_key(&p.id) {
            return Err("You have been referred, so you cannot refer others.".into());
        }
        let min = self.config.alt_min_playtime_minutes;
        if self.is_new_account(&target.id) {
            return Err(format!("{} must play {min} minutes first.", target.name));
        }
        if self.is_new_account(&p.id) {
            return Err(format!("You must play {min} minutes before you can refer."));
        }
        let before = self.referrals_received(&target.id);
        let pays_named = before < self.config.referral.max_rewarded_per_named;
        let s = &mut self.state.social;
        s.referred.insert(p.id.clone(), target.id.clone());
        s.referred_by.entry(target.id.clone()).or_default().insert(p.id.clone());
        s.names.insert(p.id.clone(), p.name.clone());
        s.names.insert(target.id.clone(), target.name.clone());
        *s.picks.entry(p.id.clone()).or_default() += 1;
        if pays_named {
            *s.picks.entry(target.id.clone()).or_default() += 1;
        }
        self.persist();
        audit(&format!("refer {} ({}) referred {} ({})", p.name, p.id, target.name, target.id));
        let after = self.referrals_received(&target.id);
        let old = self.config.referral.titles.iter().filter(|t| before >= t.referrals).count();
        let new = self.config.referral.titles.iter().filter(|t| after >= t.referrals).count();
        if new > old && let Some(t) = self.referral_title(&target.id) {
            players::broadcast(&format!("{} earned the referral title {t}!", target.name));
        }
        players::tell(&target.id, &format!("{} referred you. Pick your reward in /leaf menu referrals.", p.name));
        let _ = self.menu(&target, "referrals");
        let _ = self.menu(p, "referrals");
        Ok(Some(format!("You referred {}. Pick your reward from the menu.", target.name)))
    }
    pub(super) fn refer_claim(&mut self, p: &Player, key: &str) -> Result<String, String> {
        let reward = self.config.referral.rewards.iter().find(|r| r.key == key).cloned().ok_or("Unknown reward.")?;
        let picks = self.state.social.picks.get(&p.id).copied().unwrap_or(0);
        if picks == 0 {
            return Err("You have no referral reward to pick.".into());
        }
        if picks == 1 {
            self.state.social.picks.remove(&p.id);
        } else {
            self.state.social.picks.insert(p.id.clone(), picks - 1);
        }
        self.mail(&p.id, [Stack::from(plain(&reward.item, reward.count))]);
        self.persist();
        audit(&format!("refer reward {} ({}) chose {}", p.name, p.id, reward.key));
        self.flush_mail(&p.id);
        Ok(format!("Reward: {}x {}.", reward.count, nice(&reward.item)))
    }

    // ----- menu pages
    #[allow(clippy::too_many_arguments)]
    pub(super) fn social_page(&self, p: &Player, page: &str, arg: &str, heading: &mut String, body: &mut Vec<String>, actions: &mut Vec<Value>, inputs: &mut Vec<Value>) -> Result<(), String> {
        match page {
            "settings" => {
                *heading = "Settings".into();
                let s = self.settings_of(&p.id);
                body.push("Your personal options. Click one to switch it.".into());
                for (key, label, on) in [("sidebar", "Sidebar", s.sidebar), ("full", "Full sidebar (off = compact)", s.full_sidebar), ("challenges", "Challenge lines in sidebar", s.challenge_lines), ("notifications", "Chat notifications", s.chat)] {
                    actions.push(act(format!("{label}: {}", onoff(on)), &format!("/leaf settings {key}")));
                }
            }
            "kit" => {
                *heading = "Kit".into();
                let left = self.state.kit_cooldown.get(&p.id).copied().unwrap_or(0);
                body.push(if left > 0 { format!("Starter kit ready in {}.", kit::left(left)) } else { "Your starter kit is ready.".into() });
                actions.push(act("Claim starter kit", "/starterkit"));
            }
            "base" => {
                *heading = "Base".into();
                body.push(format!("Base ability of your season ({}). Cooldown left: {}s of {}s. Use it with your trigger ({}).", title(self.season(&p.id)), self.remaining_cooldown(&format!("{}:base", p.id)), self.config.gameplay.base_cooldown_seconds, self.trigger(p)));
            }
            "challenges" => self.challenges_page(p, heading, body, actions),
            "market" => {
                *heading = "Market".into();
                let per = self.config.market.page_size;
                let all = &self.state.social.market;
                let pages = all.len().div_ceil(per).max(1);
                let n = arg.parse::<usize>().unwrap_or(1).clamp(1, pages);
                body.push(format!("{} offer(s). Sell the item in your hand for diamonds or another item. You have {}/{} listings.", all.len(), all.iter().filter(|l| l.seller == p.id).count(), self.config.market.max_listings_per_player));
                for l in all.iter().skip((n - 1) * per).take(per) {
                    let mine = l.seller == p.id;
                    let text = format!("#{} {} for {}x {} ({})", l.id, l.stack.label(), l.price, nice(&l.price_item), if mine { "yours: cancel" } else { l.seller_name.as_str() });
                    actions.push(act(text, &if mine { format!("/leaf market cancel {}", l.id) } else { format!("/leaf menu marketbuy {}", l.id) }));
                }
                if n > 1 {
                    actions.push(act("Previous page", &format!("/leaf menu market {}", n - 1)));
                }
                if n < pages {
                    actions.push(act("Next page", &format!("/leaf menu market {}", n + 1)));
                }
                actions.push(act("Sell item in hand", "/leaf menu marketsell"));
            }
            "marketsell" => {
                *heading = "Sell item".into();
                body.push(format!("Hold the item in your main hand. Price: a number of items (max {}). Leave the item empty for {}, or type another item such as iron_ingot.", self.config.market.max_price, nice(&self.config.market.default_price_item)));
                inputs.push(json!({"key": "price", "type": "minecraft:text", "label": "Price (count)", "max_length": 5}));
                inputs.push(json!({"key": "item", "type": "minecraft:text", "label": "Price item (optional)", "max_length": 64}));
                actions.push(json!({"label": "List it", "action": {"type": "minecraft:dynamic/run_command", "template": "/leaf market sell $(price) $(item)"}}));
            }
            "marketbuy" => {
                *heading = "Buy".into();
                let l = self.state.social.market.iter().find(|l| l.id.to_string() == arg).ok_or("That listing is gone.")?;
                body.push(format!("Buy {} from {} for {}x {}? The payment is taken from your inventory.", l.stack.label(), l.seller_name, l.price, nice(&l.price_item)));
                actions.push(act("Confirm purchase", &format!("/leaf market buy {}", l.id)));
            }
            "referrals" => {
                *heading = "Referrals".into();
                let n = self.referrals_received(&p.id);
                let title = self.referral_title(&p.id);
                let tiers = self.config.referral.titles.iter().map(|t| format!("{}: {}", t.referrals, t.name)).collect::<Vec<_>>().join(", ");
                body.push(format!("Referrals received: {n}. Title: {}. Titles at {tiers}.", title.as_deref().unwrap_or("none yet")));
                let s = &self.state.social;
                let said = s.referred.get(&p.id).and_then(|id| s.names.get(id)).map(|n| format!("You referred {n}.")).unwrap_or_else(|| if s.referred_by.contains_key(&p.id) { "You were referred, so you cannot refer others.".into() } else { "Name a friend who has played enough: you both pick a reward. You can refer one player.".into() });
                body.push(said);
                let picks = s.picks.get(&p.id).copied().unwrap_or(0);
                if picks > 0 {
                    body.push(format!("Pick your reward ({picks} to claim):"));
                    for r in &self.config.referral.rewards {
                        actions.push(act(format!("{}: {}x {}", r.label, r.count, nice(&r.item)), &format!("/leaf refer claim {}", r.key)));
                    }
                } else if !s.referred.contains_key(&p.id) && !s.referred_by.contains_key(&p.id) {
                    inputs.push(json!({"key": "name", "type": "minecraft:text", "label": "Player to refer", "max_length": 32}));
                    actions.push(json!({"label": "Refer", "action": {"type": "minecraft:dynamic/run_command", "template": "/refer $(name)"}}));
                }
            }
            _ => return Err("Unknown menu.".into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_market_blocks_gear_by_suffix_and_exact_ids_only() {
        let m = Market::default();
        for item in ["minecraft:diamond_sword", "minecraft:netherite_pickaxe", "minecraft:red_shulker_box", "minecraft:shulker_box", "minecraft:splash_potion", "minecraft:potion", "minecraft:elytra", "minecraft:turtle_helmet"] {
            assert!(m.blocks(item), "{item}");
        }
        for item in ["minecraft:diamond", "minecraft:oak_log", "minecraft:golden_apple", "minecraft:arrow", "minecraft:book", "minecraft:axolotl_bucket"] {
            assert!(!m.blocks(item), "{item}");
        }
        // An exact entry does not act as a suffix: blocking minecraft:bow leaves other ids ending in "bow" alone.
        assert!(!m.blocks("minecraft:rainbow"));
    }
    #[test]
    fn item_ids_need_a_namespace_a_name_and_safe_characters() {
        for ok in ["minecraft:diamond", "mymod:thing_2", "a:b/c.d-e"] {
            assert!(valid_item_id(ok), "{ok}");
        }
        for bad in ["diamond", ":diamond", "minecraft:", "Minecraft:Diamond", "minecraft:dia mond", "minecraft:\"x\"", &format!("minecraft:{}", "a".repeat(80))] {
            assert!(!valid_item_id(bad), "{bad}");
        }
    }
    #[test]
    fn market_limits_are_checked() {
        assert!(Market::default().valid());
        assert!(!Market { max_listings_per_player: 0, ..Market::default() }.valid());
        assert!(!Market { max_price: 0, ..Market::default() }.valid());
        assert!(!Market { max_price: 2305, ..Market::default() }.valid(), "36 stacks of 64 is the most an inventory holds");
        assert!(Market { max_price: 2304, ..Market::default() }.valid());
        assert!(!Market { page_size: 13, ..Market::default() }.valid());
        assert!(!Market { default_price_item: "diamond".into(), ..Market::default() }.valid());
    }
    #[test]
    fn referral_rewards_need_unique_safe_keys_and_stack_sized_counts() {
        assert!(Referral::default().valid());
        let mut r = Referral::default();
        r.rewards.push(r.rewards[0].clone());
        assert!(!r.valid(), "duplicate key");
        let mut r = Referral::default();
        r.rewards[0].count = 65;
        assert!(!r.valid());
        let mut r = Referral::default();
        r.rewards[0].key = "a b".into();
        assert!(!r.valid());
        let mut r = Referral::default();
        r.rewards.clear();
        assert!(!r.valid());
        let mut r = Referral::default();
        r.titles.push(TitleTier { referrals: 0, name: "Zero".into() });
        assert!(!r.valid());
    }
    #[test]
    fn escrowed_stacks_keep_every_tag_through_a_save() {
        let s = Stack { item: "minecraft:golden_apple".into(), count: 3, name: Some("Leaf Shard".into()), lore: vec!["x".into()], data: Some("{leafsmp_shard:1b}".into()), model: Some("leafsmp:shard".into()), cmd: Some(2.0) };
        let back: Stack = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back == s);
        let item = back.to_item();
        assert_eq!((item.count, item.custom_data.as_deref()), (3, Some("{leafsmp_shard:1b}")));
        assert_eq!(s.label(), "3x Leaf Shard");
        assert_eq!(Stack { name: None, ..s }.label(), "3x golden apple");
    }
}
