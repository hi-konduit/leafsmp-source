//! Supporter ranks: cosmetic plus home-slot convenience only (no gear, keys, currency, combat or XP advantage).
//!
//! * Tiers (`Free`, `Ad`, `Sprout`, `Bloom`, `Evergreen`) set the number of home slots and the cosmetics.
//!   The XP cost of a teleport or a home is the same for every rank: nothing here reads the tier when pricing.
//! * A paid rank has an expiry (wall-clock seconds). When it lapses, homes beyond the new cap are *locked*, not
//!   deleted, and unlock again when the player re-subscribes.
//! * The Ad rank is earned by finishing a link-locker ad (LootLabs) and never replaces a paid tier.
//! * The Frostwalk Charm (a Winter vault reward) is an earned, temporary discount on teleport and home cost.
//! * The store backend grants ranks through a file drop (`rank-inbox.jsonl`) with an HMAC per line; results go
//!   to `rank-acks.json` and every decision to `rank-audit.log`. The mod cannot open sockets, so there is no
//!   network listener at all: nothing to bind but the mod's own data folder.
//!
//! Pure rules come first and are unit tested; the host calls are in `impl Leaf` at the bottom.
use super::*;
use crate::hmac::{ct_eq, hex, hmac_sha256};
use crate::waypoint::{Waypoint, clean_name};
use serde_json::{Value, json};

const DAY: u64 = 86_400;
const HOUR: u64 = 3_600;

// ------------------------------------------------------------------ tiers and config

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RankTier {
    Free,
    Ad,
    Sprout,
    Bloom,
    Evergreen,
}
impl RankTier {
    pub fn word(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Ad => "ad",
            Self::Sprout => "sprout",
            Self::Bloom => "bloom",
            Self::Evergreen => "evergreen",
        }
    }
    /// The three tiers an operator or the store may grant for a number of days.
    pub fn paid(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "sprout" => Some(Self::Sprout),
            "bloom" => Some(Self::Bloom),
            "evergreen" => Some(Self::Evergreen),
            _ => None,
        }
    }
    pub fn is_paid(self) -> bool {
        self >= Self::Sprout
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TierCfg {
    pub label: String,
    /// Price per month in US cents (0: not for sale). Shown by `/leaf rank`; the store has its own copy.
    pub price_cents: u32,
    pub homes: u32,
    /// One of the 16 chat colour names.
    pub name_color: String,
    /// Chat prefix text, may be empty.
    pub prefix: String,
    /// May set a custom join message.
    pub custom_join: bool,
    /// Seasonal particle trail (cosmetic only).
    pub trail: bool,
}
impl TierCfg {
    fn new(label: &str, price_cents: u32, homes: u32, color: &str, prefix: &str, custom_join: bool, trail: bool) -> Self {
        Self { label: label.into(), price_cents, homes, name_color: color.into(), prefix: prefix.into(), custom_join, trail }
    }
}
impl Default for TierCfg {
    fn default() -> Self {
        Self::new("Free", 0, 2, "white", "", false, false)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tiers {
    pub free: TierCfg,
    pub ad: TierCfg,
    pub sprout: TierCfg,
    pub bloom: TierCfg,
    pub evergreen: TierCfg,
}
impl Default for Tiers {
    fn default() -> Self {
        Self {
            free: TierCfg::new("Free", 0, 2, "white", "", false, false),
            ad: TierCfg::new("Ad", 0, 3, "yellow", "[Ad]", false, false),
            sprout: TierCfg::new("Sprout", 499, 6, "green", "[Sprout]", false, false),
            bloom: TierCfg::new("Bloom", 999, 8, "light_purple", "[Bloom]", true, false),
            evergreen: TierCfg::new("Evergreen", 1499, 12, "dark_green", "[Evergreen]", true, true),
        }
    }
}
impl Tiers {
    pub fn get(&self, t: RankTier) -> &TierCfg {
        match t {
            RankTier::Free => &self.free,
            RankTier::Ad => &self.ad,
            RankTier::Sprout => &self.sprout,
            RankTier::Bloom => &self.bloom,
            RankTier::Evergreen => &self.evergreen,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharmCfg {
    /// Item the Winter vault gives; the `leaf_charm` tag, not the item, makes it a charm.
    pub item: String,
    pub duration_days: u64,
    /// Percent off the XP level cost of /tpa and home teleports while the buff lasts.
    pub discount_percent: u32,
    /// Redeeming more charms stacks time, up to this many days from now.
    pub max_stack_days: u64,
}
impl Default for CharmCfg {
    fn default() -> Self {
        Self { item: "minecraft:heart_of_the_sea".into(), duration_days: 7, discount_percent: 50, max_stack_days: 30 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AdCfg {
    pub enabled: bool,
    /// The LootLabs link (or similar link-locker) players open; `&puid=<token>` is appended.
    pub link_url: String,
    pub token_ttl_minutes: u64,
    /// One redemption per player per this many hours.
    pub cooldown_hours: u64,
    /// How long the Ad rank lasts.
    pub duration_hours: u64,
}
impl Default for AdCfg {
    fn default() -> Self {
        Self { enabled: true, link_url: String::new(), token_ttl_minutes: 30, cooldown_hours: 20, duration_hours: 24 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HookCfg {
    pub enabled: bool,
    /// HMAC shared secret. Empty: read it from the mod data file `rank-hook.secret` instead.
    pub secret: String,
    pub poll_seconds: u64,
    /// A drop line older than this (or from the future) is refused. 0 turns the check off.
    pub max_age_seconds: u64,
}
impl Default for HookCfg {
    fn default() -> Self {
        Self { enabled: true, secret: String::new(), poll_seconds: 5, max_age_seconds: 30 * DAY }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ranks {
    pub enabled: bool,
    /// Where the "how to get a rank" line sends players.
    pub store_url: String,
    /// Levels a new home costs to set. Same for every rank. 0: free.
    pub home_set_cost: u32,
    pub tiers: Tiers,
    pub charm: CharmCfg,
    pub ad: AdCfg,
    pub hook: HookCfg,
}
impl Default for Ranks {
    fn default() -> Self {
        Self { enabled: false, store_url: "http://localhost:8099".into(), home_set_cost: 0, tiers: Tiers::default(), charm: CharmCfg::default(), ad: AdCfg::default(), hook: HookCfg::default() }
    }
}
const COLORS: [&str; 16] = [
    "black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red",
    "light_purple", "yellow", "white",
];
impl Ranks {
    pub(super) fn valid(&self) -> Result<(), String> {
        for t in [RankTier::Free, RankTier::Ad, RankTier::Sprout, RankTier::Bloom, RankTier::Evergreen] {
            let c = self.tiers.get(t);
            if c.homes > 100 || !COLORS.contains(&c.name_color.as_str()) || c.prefix.len() > 24 || c.label.is_empty() || c.label.len() > 16 {
                return Err(format!("[ranks.tiers.{}] needs homes <= 100, a chat colour name, a prefix up to 24 characters and a label", t.word()));
            }
            if c.prefix.chars().any(|ch| ch.is_control() || ch == '§') {
                return Err(format!("[ranks.tiers.{}] prefix may not contain § or control characters", t.word()));
            }
        }
        if self.charm.discount_percent > 100 || self.charm.duration_days == 0 || self.charm.duration_days > 365 || self.charm.max_stack_days < self.charm.duration_days || !self.charm.item.contains(':') {
            return Err("[ranks.charm] needs discount_percent <= 100, duration_days 1..=365, max_stack_days >= duration_days and an item id".into());
        }
        let a = &self.ad;
        if a.token_ttl_minutes == 0 || a.token_ttl_minutes > 1440 || a.duration_hours == 0 || a.duration_hours > 24 * 31 || a.cooldown_hours > 24 * 31 {
            return Err("[ranks.ad] needs token_ttl_minutes 1..=1440, duration_hours 1..=744 and cooldown_hours <= 744".into());
        }
        if !a.link_url.is_empty() && !(a.link_url.starts_with("https://") || a.link_url.starts_with("http://")) {
            return Err("[ranks.ad] link_url must start with http:// or https://".into());
        }
        if !(1..=3600).contains(&self.hook.poll_seconds) {
            return Err("[ranks.hook] poll_seconds must be 1..=3600".into());
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ stored state

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct PlayerRank {
    /// The paid tier and when it lapses (unix seconds).
    #[serde(default)]
    pub tier: Option<RankTier>,
    #[serde(default)]
    pub paid_until: u64,
    /// The earned Ad rank's expiry and the time of the last redemption.
    #[serde(default)]
    pub ad_until: u64,
    #[serde(default)]
    pub ad_last: u64,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Home {
    pub name: String,
    pub at: Waypoint,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct AdToken {
    pub player: String,
    pub expires: u64,
}
#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct CharmBuff {
    pub until: u64,
    /// Thousandths of a level carried to the next teleport (50% of 1 level is charged every second time).
    pub frac: u32,
}
#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct RankStore {
    #[serde(default)]
    pub players: BTreeMap<String, PlayerRank>,
    /// Homes per player UUID, oldest first: the first `cap` are unlocked.
    #[serde(default)]
    pub homes: BTreeMap<String, Vec<Home>>,
    /// Lowercase name to UUID, filled when a player joins.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Store orders already applied: order id to the status they ended with.
    #[serde(default)]
    pub done: BTreeMap<String, String>,
    #[serde(default)]
    pub tokens: BTreeMap<String, AdToken>,
    #[serde(default)]
    pub charm: BTreeMap<String, CharmBuff>,
    #[serde(default)]
    pub join_msg: BTreeMap<String, String>,
    /// Bytes of `rank-inbox.jsonl` already handled.
    #[serde(default)]
    pub inbox_offset: u64,
    /// Entropy for ad tokens.
    #[serde(default)]
    pub counter: u64,
}

// ------------------------------------------------------------------ pure rules

/// The tier a player has right now: the better of the unexpired paid tier and the unexpired Ad rank.
pub fn effective(r: Option<&PlayerRank>, now: u64) -> RankTier {
    let Some(r) = r else { return RankTier::Free };
    let paid = match r.tier {
        Some(t) if r.paid_until > now => t,
        _ => RankTier::Free,
    };
    let ad = if r.ad_until > now { RankTier::Ad } else { RankTier::Free };
    paid.max(ad)
}

/// Give `days` of `tier`: the same active tier is extended, anything else starts now. Returns a note for the admin.
pub fn give(r: &mut PlayerRank, tier: RankTier, days: u64, now: u64) -> String {
    let span = days * DAY;
    if r.tier == Some(tier) && r.paid_until > now {
        r.paid_until += span;
        return format!("extended {} by {days}d", tier.word());
    }
    let note = match r.tier {
        Some(old) if r.paid_until > now => format!("replaced {} ({}d left) with {}", old.word(), (r.paid_until - now) / DAY, tier.word()),
        _ => format!("started {} for {days}d", tier.word()),
    };
    r.tier = Some(tier);
    r.paid_until = now + span;
    note
}

pub fn take(r: &mut PlayerRank) {
    r.tier = None;
    r.paid_until = 0;
    r.ad_until = 0;
}

/// Home slots of a tier.
pub fn home_cap(t: &Tiers, tier: RankTier) -> usize {
    t.get(tier).homes as usize
}

#[derive(Debug, PartialEq)]
pub enum AdError {
    /// A paid tier is active: the Ad rank is never granted over it.
    Better(RankTier),
    /// Seconds until the next redemption is allowed.
    Cooldown(u64),
    Unknown,
    Expired,
}
impl AdError {
    pub fn text(&self) -> String {
        match self {
            Self::Better(t) => format!("You already have a better rank ({}); the Ad rank is not needed.", t.word()),
            Self::Cooldown(s) => format!("You can earn the Ad rank again in {}.", span_text(*s)),
            Self::Unknown => "That ad code is not valid (already used or never issued).".into(),
            Self::Expired => "That ad code expired. Run /leaf adrank for a new one.".into(),
        }
    }
}
pub fn span_text(secs: u64) -> String {
    if secs >= DAY {
        format!("{}d {}h", secs / DAY, secs % DAY / HOUR)
    } else if secs >= HOUR {
        format!("{}h {}m", secs / HOUR, secs % HOUR / 60)
    } else {
        format!("{}m", secs.div_ceil(60).max(1))
    }
}

/// May `uuid` earn the Ad rank now? Does not change anything.
pub fn ad_check(r: Option<&PlayerRank>, now: u64, cfg: &AdCfg) -> Result<(), AdError> {
    let tier = effective(r, now);
    if tier.is_paid() {
        return Err(AdError::Better(tier));
    }
    if let Some(r) = r {
        let next = r.ad_last + cfg.cooldown_hours * HOUR;
        if r.ad_last > 0 && now < next {
            return Err(AdError::Cooldown(next - now));
        }
    }
    Ok(())
}

/// A one-time token for `uuid`, replacing any earlier one of theirs. `entropy` is secret to players.
pub fn mint_token(s: &mut RankStore, uuid: &str, now: u64, ttl_minutes: u64, entropy: &[u8]) -> String {
    s.tokens.retain(|_, t| t.expires > now && t.player != uuid);
    s.counter += 1;
    let msg = format!("{uuid}|{now}|{}", s.counter);
    let token = hex(&hmac_sha256(entropy, msg.as_bytes()))[..20].to_owned();
    s.tokens.insert(token.clone(), AdToken { player: uuid.to_owned(), expires: now + ttl_minutes * 60 });
    token
}

/// Spend `token`: single use, bounded life, one redemption per cooldown, never over a paid tier.
/// Returns the player's UUID and the Ad rank's expiry.
pub fn redeem_token(s: &mut RankStore, token: &str, now: u64, cfg: &AdCfg) -> Result<(String, u64), AdError> {
    let t = s.tokens.get(token).cloned().ok_or(AdError::Unknown)?;
    if now >= t.expires {
        s.tokens.remove(token);
        return Err(AdError::Expired);
    }
    match ad_check(s.players.get(&t.player), now, cfg) {
        Err(e @ AdError::Better(_)) => {
            s.tokens.remove(token);
            return Err(e);
        }
        Err(e) => return Err(e), // a rate-limited token stays valid until it expires
        Ok(()) => {}
    }
    s.tokens.remove(token);
    let r = s.players.entry(t.player.clone()).or_default();
    r.ad_until = now + cfg.duration_hours * HOUR;
    r.ad_last = now;
    Ok((t.player, r.ad_until))
}

/// Levels to charge now for a teleport that costs `base` levels with `pct` percent off, and the thousandths
/// carried to the next one. A 50% buff on 1 level charges 0 then 1 then 0 ...: exactly half over time.
pub fn discounted(base: u32, pct: u32, frac: u32) -> (u32, u32) {
    if pct == 0 {
        return (base, frac);
    }
    let total = u64::from(base) * 10 * u64::from(100 - pct.min(100)) + u64::from(frac);
    ((total / 1000) as u32, (total % 1000) as u32)
}

pub fn charm_pct(s: &RankStore, uuid: &str, now: u64, cfg: &CharmCfg) -> u32 {
    match s.charm.get(uuid) {
        Some(b) if b.until > now => cfg.discount_percent,
        _ => 0,
    }
}

/// Redeem a charm: add the duration, never past `max_stack_days` from now. Returns the new expiry.
pub fn charm_grant(s: &mut RankStore, uuid: &str, now: u64, cfg: &CharmCfg) -> u64 {
    let b = s.charm.entry(uuid.to_owned()).or_default();
    b.until = (b.until.max(now) + cfg.duration_days * DAY).min(now + cfg.max_stack_days * DAY);
    b.until
}

/// Homes of `uuid` are unlocked up to `cap`, oldest first.
pub fn home_set(s: &mut RankStore, uuid: &str, name: &str, at: Waypoint, cap: usize) -> Result<String, String> {
    let name = clean_name(name).map_err(|e| e.replace("Waypoint", "Home").replace("waypoint", "home"))?;
    let mine = s.homes.entry(uuid.to_owned()).or_default();
    if let Some(i) = mine.iter().position(|h| h.name == name) {
        if i >= cap {
            return Err(format!("Home {name} is locked (your rank has {cap} home slots). Renew your rank to use it, or delete it."));
        }
        mine[i].at = at;
        return Ok(name);
    }
    if mine.len() >= cap {
        return Err(format!("You have {} of {cap} home slots in use. Delete a home or get a higher rank: /leaf rank", mine.len()));
    }
    mine.push(Home { name: name.clone(), at });
    Ok(name)
}
pub fn home_del(s: &mut RankStore, uuid: &str, name: &str) -> Result<String, String> {
    let name = clean_name(name).map_err(|_| "Bad home name.".to_owned())?;
    let mine = s.homes.entry(uuid.to_owned()).or_default();
    match mine.iter().position(|h| h.name == name) {
        Some(i) => {
            mine.remove(i);
            Ok(name)
        }
        None => Err(format!("You have no home called {name}.")),
    }
}
pub fn home_get<'a>(s: &'a RankStore, uuid: &str, name: &str, cap: usize) -> Result<(String, &'a Waypoint), String> {
    let name = clean_name(name).map_err(|_| "Bad home name.".to_owned())?;
    let mine = s.homes.get(uuid).map(Vec::as_slice).unwrap_or(&[]);
    match mine.iter().position(|h| h.name == name) {
        None => Err(format!("You have no home called {name}. {}", home_list(s, uuid, cap))),
        Some(i) if i >= cap => Err(format!("Home {name} is locked: your rank has {cap} home slots. It comes back when you renew your rank.")),
        Some(i) => Ok((name, &mine[i].at)),
    }
}
pub fn home_list(s: &RankStore, uuid: &str, cap: usize) -> String {
    let mine = s.homes.get(uuid).map(Vec::as_slice).unwrap_or(&[]);
    if mine.is_empty() {
        return format!("You have no homes (0 of {cap} slots). Set one with /home set <name>.");
    }
    let items: Vec<String> = mine.iter().enumerate().map(|(i, h)| if i < cap { h.name.clone() } else { format!("{} (locked)", h.name) }).collect();
    format!("Homes {} of {cap} slots: {}.", mine.len(), items.join(", "))
}

// ------------------------------------------------------------------ the store hook

#[derive(Deserialize, Default)]
#[serde(default)]
struct DropLine {
    action: String,
    order: String,
    /// UUID of the player (grant). Empty for an ad redemption: the token knows its player.
    player: String,
    tier: String,
    days: u64,
    token: String,
    ts: u64,
    sig: String,
}
impl DropLine {
    /// What the signature covers. Every field the mod acts on is in it.
    fn message(&self) -> String {
        format!("v1|{}|{}|{}|{}|{}|{}|{}", self.action, self.order, self.player, self.tier, self.days, self.token, self.ts)
    }
}
/// The signature a store must put on a drop line (used by tests and documented for the store).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn sign(secret: &str, action: &str, order: &str, player: &str, tier: &str, days: u64, token: &str, ts: u64) -> String {
    let d = DropLine { action: action.into(), order: order.into(), player: player.into(), tier: tier.into(), days, token: token.into(), ts, sig: String::new() };
    hex(&hmac_sha256(secret.as_bytes(), d.message().as_bytes()))
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub order: String,
    /// `granted`, `ad-granted`, `ad-refused`, `duplicate`, `rejected`.
    pub status: String,
    pub detail: String,
    /// The player whose rank changed, to tell them.
    pub player: Option<String>,
}
fn out(order: &str, status: &str, detail: impl Into<String>, player: Option<String>) -> Outcome {
    Outcome { order: order.to_owned(), status: status.to_owned(), detail: detail.into(), player }
}
fn order_ok(o: &str) -> bool {
    (1..=64).contains(&o.len()) && o.chars().all(|c| c.is_ascii_alphanumeric() || "_.:-".contains(c))
}
fn uuid_ok(s: &str) -> bool {
    s.len() == 36 && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() && !c.is_ascii_uppercase() })
}

/// Apply one drop line. Authentication first; only authenticated lines are remembered, so a forger cannot burn order ids.
pub fn apply_drop(s: &mut RankStore, line: &str, secret: &str, now: u64, cfg: &Ranks) -> Outcome {
    let Ok(d) = serde_json::from_str::<DropLine>(line) else {
        return out("", "rejected", "unreadable line", None);
    };
    if !order_ok(&d.order) {
        return out("", "rejected", "bad order id", None);
    }
    if secret.is_empty() {
        return out(&d.order, "rejected", "no secret configured", None);
    }
    let want = hex(&hmac_sha256(secret.as_bytes(), d.message().as_bytes()));
    if !ct_eq(&want, &d.sig.to_ascii_lowercase()) {
        return out(&d.order, "rejected", "bad signature", None);
    }
    let max = cfg.hook.max_age_seconds;
    if max > 0 && (now > d.ts + max || d.ts > now + 300) {
        return out(&d.order, "rejected", "stale timestamp", None);
    }
    if let Some(prev) = s.done.get(&d.order) {
        return out(&d.order, "duplicate", format!("already handled ({prev})"), None);
    }
    match d.action.as_str() {
        "grant" => {
            let Some(tier) = RankTier::paid(&d.tier) else { return out(&d.order, "rejected", "unknown tier", None) };
            if !(1..=3650).contains(&d.days) {
                return out(&d.order, "rejected", "days out of range", None);
            }
            let id = if uuid_ok(&d.player) { d.player.clone() } else { s.names.get(&d.player.to_ascii_lowercase()).cloned().unwrap_or_default() };
            if id.is_empty() {
                return out(&d.order, "rejected", "unknown player", None);
            }
            let note = give(s.players.entry(id.clone()).or_default(), tier, d.days, now);
            s.done.insert(d.order.clone(), "granted".into());
            out(&d.order, "granted", note, Some(id))
        }
        "ad_redeem" => {
            let result = redeem_token(s, &d.token, now, &cfg.ad);
            let o = match result {
                Ok((id, until)) => out(&d.order, "ad-granted", format!("ad rank until {until}"), Some(id)),
                Err(e) => out(&d.order, "ad-refused", e.text(), None),
            };
            s.done.insert(d.order.clone(), o.status.clone());
            o
        }
        _ => out(&d.order, "rejected", "unknown action", None),
    }
}

/// The complete lines past `offset` and the new offset. A torn last line waits for its newline.
pub fn new_lines(file: &[u8], offset: u64) -> (Vec<String>, u64) {
    let off = if offset as usize > file.len() { 0 } else { offset as usize };
    let rest = &file[off..];
    let Some(end) = rest.iter().rposition(|b| *b == b'\n') else { return (Vec::new(), off as u64) };
    let lines = String::from_utf8_lossy(&rest[..end]).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
    (lines, (off + end + 1) as u64)
}

/// Strip what a player-written join message must not carry.
pub fn clean_join_msg(text: &str) -> Option<String> {
    let t: String = text.chars().filter(|c| !c.is_control() && *c != '§' && *c != '&').collect();
    let t = t.trim();
    (!t.is_empty() && t.chars().count() <= 64).then(|| t.to_owned())
}

fn color_code(name: &str) -> &'static str {
    ["§0", "§1", "§2", "§3", "§4", "§5", "§6", "§7", "§8", "§9", "§a", "§b", "§c", "§d", "§e", "§f"][COLORS.iter().position(|c| *c == name).unwrap_or(15)]
}

// ------------------------------------------------------------------ host side

#[derive(Default)]
pub(super) struct RankRuntime {
    /// The tier last announced to each online player, to tell them when it drops.
    last_tier: BTreeMap<String, RankTier>,
    /// Tick of each player's last charm use, so one click that fires two hooks spends one charm.
    charm_tick: BTreeMap<String, u64>,
}

impl Leaf {
    pub(super) fn load_ranks() -> RankStore {
        match storage::get("ranks.json") {
            None => RankStore::default(),
            Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let _ = storage::set("ranks.json.corrupt", &bytes);
                RankStore::default()
            }),
        }
    }
    pub(super) fn save_ranks(&self) {
        match serde_json::to_vec(&self.rank_store) {
            Ok(b) => {
                if let Err(e) = storage::set("ranks.json", &b) {
                    eprintln!("[leafsmp] ranks.json not saved: {e}");
                }
            }
            Err(e) => eprintln!("[leafsmp] ranks.json not saved: {e}"),
        }
    }
    fn unix() -> u64 {
        level::unix_seconds()
    }
    fn rank_secret(&self) -> String {
        let c = &self.config.ranks.hook.secret;
        if !c.is_empty() {
            return c.clone();
        }
        storage::get("rank-hook.secret").map(|b| String::from_utf8_lossy(&b).trim().to_owned()).unwrap_or_default()
    }
    pub(super) fn rank_of(&self, id: &str) -> RankTier {
        if !self.config.ranks.enabled {
            return RankTier::Free;
        }
        effective(self.rank_store.players.get(id), Self::unix())
    }
    fn home_cap_of(&self, id: &str) -> usize {
        home_cap(&self.config.ranks.tiers, self.rank_of(id))
    }
    /// Levels the next teleport or home trip costs `id`. The price is the same for every rank; only an earned
    /// Frostwalk buff lowers it.
    pub(super) fn tp_cost(&self, id: &str) -> u32 {
        self.tp_charge(id).0
    }
    /// (levels charged now, thousandths carried over).
    pub(super) fn tp_charge(&self, id: &str) -> (u32, u32) {
        let base = self.config.teleport.level_cost;
        let pct = charm_pct(&self.rank_store, id, Self::unix(), &self.config.ranks.charm);
        discounted(base, pct, self.rank_store.charm.get(id).map_or(0, |b| b.frac))
    }
    /// After a paid teleport: remember the carried fraction.
    pub(super) fn tp_commit_frac(&mut self, id: &str, frac: u32) {
        if let Some(b) = self.rank_store.charm.get_mut(id)
            && b.frac != frac
        {
            b.frac = frac;
            self.save_ranks();
        }
    }
    fn tag(&self, id: &str) -> String {
        let c = self.config.ranks.tiers.get(self.rank_of(id));
        if c.prefix.is_empty() { String::new() } else { format!("{}{} ", color_code(&c.name_color), c.prefix) }
    }
    fn resolve_player(&self, who: &str) -> Result<(String, String), String> {
        if let Some(q) = players::online().into_iter().find(|q| q.name.eq_ignore_ascii_case(who)) {
            return Ok((q.id, q.name));
        }
        if uuid_ok(&who.to_ascii_lowercase()) {
            return Ok((who.to_ascii_lowercase(), who.to_owned()));
        }
        match self.rank_store.names.get(&who.to_ascii_lowercase()) {
            Some(id) => Ok((id.clone(), who.to_owned())),
            None => Err(format!("{who} is not online and has never joined; use their UUID.")),
        }
    }
    fn name_of(&self, id: &str) -> String {
        self.rank_store.names.iter().find(|(_, v)| *v == id).map(|(k, _)| k.clone()).unwrap_or_else(|| id.to_owned())
    }

    fn rank_text(&self, id: &str) -> String {
        let now = Self::unix();
        let cfg = &self.config.ranks;
        let tier = self.rank_of(id);
        let rec = self.rank_store.players.get(id);
        let mut s = format!("Your rank: {}", cfg.tiers.get(tier).label);
        if tier.is_paid() {
            s += &format!(" (expires in {})", span_text(rec.map_or(0, |r| r.paid_until).saturating_sub(now)));
        } else if tier == RankTier::Ad {
            s += &format!(" (ends in {})", span_text(rec.map_or(0, |r| r.ad_until).saturating_sub(now)));
        }
        let c = cfg.tiers.get(tier);
        let mut perks = vec![format!("{} home slots", c.homes)];
        if !c.prefix.is_empty() {
            perks.push(format!("coloured name and chat prefix {}", c.prefix));
        }
        if c.custom_join {
            perks.push("custom join message (/leaf rank joinmsg <text>)".into());
        }
        if c.trail {
            perks.push("seasonal particle trail".into());
        }
        s += &format!(". Perks: {}.", perks.join(", "));
        let used = self.rank_store.homes.get(id).map_or(0, Vec::len);
        s += &format!(" Homes used: {used}.");
        if let Some(b) = self.rank_store.charm.get(id).filter(|b| b.until > now) {
            s += &format!(" Frostwalk buff: {}% off teleports for {}.", cfg.charm.discount_percent, span_text(b.until - now));
        }
        s += " Ranks are cosmetic and convenience only; teleport costs are the same for everyone.";
        let paid_tiers = [RankTier::Sprout, RankTier::Bloom, RankTier::Evergreen]
            .iter()
            .map(|t| {
                let c = cfg.tiers.get(*t);
                format!("{} ${}.{:02}/mo {} homes", c.label, c.price_cents / 100, c.price_cents % 100, c.homes)
            })
            .collect::<Vec<_>>()
            .join("; ");
        s + &format!(" Get one: {} ({paid_tiers}). Free Ad rank: /leaf adrank", cfg.store_url)
    }

    pub(super) fn rank_command(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        if !self.config.ranks.enabled {
            return Err("Ranks are turned off on this server.".into());
        }
        let admin = self.is_admin(&p.id);
        let now = Self::unix();
        match words {
            [] => Ok(Some(self.rank_text(&p.id))),
            ["joinmsg", rest @ ..] => {
                if !self.config.ranks.tiers.get(self.rank_of(&p.id)).custom_join {
                    return Err("A custom join message comes with the Bloom rank and above.".into());
                }
                let text = rest.join(" ");
                if text == "off" || text.is_empty() {
                    self.rank_store.join_msg.remove(&p.id);
                    self.save_ranks();
                    return Ok(Some("Custom join message removed.".into()));
                }
                let msg = clean_join_msg(&text).ok_or("A join message is 1 to 64 characters, no colour codes.")?;
                self.rank_store.join_msg.insert(p.id.clone(), msg.clone());
                self.save_ranks();
                Ok(Some(format!("Join message set: {msg}")))
            }
            _ if !admin => Err("usage: /leaf rank (your rank) | /leaf rank joinmsg <text|off>. Admin commands need operator.".into()),
            ["give", who, tier, days] => {
                let tier = RankTier::paid(tier).ok_or("tier is sprout, bloom or evergreen")?;
                let days: u64 = days.parse().ok().filter(|d| (1..=3650).contains(d)).ok_or("days is 1 to 3650")?;
                let (id, name) = self.resolve_player(who)?;
                let note = give(self.rank_store.players.entry(id.clone()).or_default(), tier, days, now);
                self.rank_store.names.insert(name.to_ascii_lowercase(), id.clone());
                self.save_ranks();
                self.rank_audit(&format!("admin-give by={} player={id} {note}", p.name));
                self.rank_notify(&id);
                Ok(Some(format!("{name}: {note}.")))
            }
            ["take", who] => {
                let (id, name) = self.resolve_player(who)?;
                take(self.rank_store.players.entry(id.clone()).or_default());
                self.save_ranks();
                self.rank_audit(&format!("admin-take by={} player={id}", p.name));
                self.rank_notify(&id);
                Ok(Some(format!("{name}: rank removed (extra homes are locked, not deleted).")))
            }
            ["info", who] => {
                let (id, name) = self.resolve_player(who)?;
                let r = self.rank_store.players.get(&id);
                let tier = effective(r, now);
                let homes = self.rank_store.homes.get(&id).map_or(0, Vec::len);
                let cap = home_cap(&self.config.ranks.tiers, tier);
                Ok(Some(format!(
                    "{name} ({id}): effective {}; paid {:?} until {}; ad until {}; ad last {}; homes {homes}/{cap}; charm until {}.",
                    tier.word(),
                    r.and_then(|r| r.tier).map(RankTier::word),
                    r.map_or(0, |r| r.paid_until),
                    r.map_or(0, |r| r.ad_until),
                    r.map_or(0, |r| r.ad_last),
                    self.rank_store.charm.get(&id).map_or(0, |b| b.until),
                )))
            }
            ["list"] => {
                let mut rows: Vec<String> = self
                    .rank_store
                    .players
                    .iter()
                    .filter(|(id, _)| effective(self.rank_store.players.get(*id), now) != RankTier::Free)
                    .map(|(id, r)| {
                        let t = effective(Some(r), now);
                        format!("{} {} until {}", self.name_of(id), t.word(), r.paid_until.max(r.ad_until))
                    })
                    .collect();
                rows.sort();
                Ok(Some(if rows.is_empty() { "No active ranks.".into() } else { format!("Active ranks ({}): {}", rows.len(), rows.join("; ")) }))
            }
            _ => Err("usage: /leaf rank give <player> <sprout|bloom|evergreen> <days> | take <player> | info <player> | list".into()),
        }
    }

    /// `/leaf adrank`: a one-time token and a clickable LootLabs link.
    pub(super) fn adrank(&mut self, p: &Player) -> Result<Option<String>, String> {
        let cfg = self.config.ranks.clone();
        if !cfg.enabled || !cfg.ad.enabled {
            return Err("The Ad rank is turned off.".into());
        }
        let now = Self::unix();
        ad_check(self.rank_store.players.get(&p.id), now, &cfg.ad).map_err(|e| e.text())?;
        let secret = self.rank_secret();
        if cfg.ad.link_url.is_empty() || secret.is_empty() {
            return Err("The Ad rank is not set up on this server yet.".into());
        }
        let token = mint_token(&mut self.rank_store, &p.id, now, cfg.ad.token_ttl_minutes, secret.as_bytes());
        self.save_ranks();
        let url = format!("{}{}puid={token}", cfg.ad.link_url, if cfg.ad.link_url.contains('?') { "&" } else { "?" });
        let line = json!({"text": "", "extra": [
            {"text": "[Leaf SMP] ", "color": "gray"},
            {"text": format!("Finish the ad link within {} minutes for {}h of the Ad rank ({} homes, coloured name, prefix): ", cfg.ad.token_ttl_minutes, cfg.ad.duration_hours, cfg.tiers.ad.homes), "color": "yellow"},
            {"text": "[Open the link]", "color": "green", "bold": true, "underlined": true,
             "click_event": {"action": "open_url", "url": url}, "hover_event": {"action": "show_text", "value": "Opens the LootLabs page in your browser"}},
            {"text": format!(" Your code (if the page asks): {token}"), "color": "gray"},
        ]});
        players::tell_json(&p.id, &line.to_string());
        Ok(None)
    }

    // ---- homes

    pub(super) fn home_command(&mut self, p: &Player, words: &[&str]) -> Result<Option<String>, String> {
        if !self.config.ranks.enabled {
            return Err("Homes are turned off on this server.".into());
        }
        let cap = self.home_cap_of(&p.id);
        match words {
            [] => self.home_go(p, "home"),
            ["list"] => Ok(Some(home_list(&self.rank_store, &p.id, cap))),
            ["set"] => self.home_set_cmd(p, "home"),
            ["set", name] => self.home_set_cmd(p, name),
            ["del" | "delete" | "remove", name] => {
                let n = home_del(&mut self.rank_store, &p.id, name)?;
                self.save_ranks();
                Ok(Some(format!("Home {n} deleted.")))
            }
            [name] => self.home_go(p, name),
            _ => Err("usage: /home <name> | /home set <name> | /home del <name> | /home list".into()),
        }
    }
    fn home_set_cmd(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let cap = self.home_cap_of(&p.id);
        let cost = self.config.ranks.home_set_cost;
        let have = Self::tp_levels_of(&p.id);
        if have < cost {
            return Err(format!("A new home costs {cost} levels. You have {have}."));
        }
        let at = Waypoint { dimension: p.dimension.clone(), x: p.x, y: p.y, z: p.z, yaw: 0.0, pitch: 0.0 };
        let existed = self.rank_store.homes.get(&p.id).is_some_and(|h| clean_name(name).is_ok_and(|n| h.iter().any(|x| x.name == n)));
        let n = home_set(&mut self.rank_store, &p.id, name, at, cap)?;
        self.save_ranks();
        if cost > 0 && !existed {
            players::add_xp_levels(&p.id, -(cost as i32));
        }
        Ok(Some(format!("Home {n} set. {}", home_list(&self.rank_store, &p.id, cap))))
    }
    fn home_go(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let cap = self.home_cap_of(&p.id);
        let (n, at) = home_get(&self.rank_store, &p.id, name, cap)?;
        let at = at.clone();
        // "home <name>" can never equal "spawn", the one free destination.
        self.tp_warp(p, format!("home {n}"), at)
    }

    // ---- Frostwalk Charm

    /// A right-click with a Frostwalk Charm in hand: spend it, start the buff. True when it was a charm.
    pub(super) fn rank_charm_use(&mut self, p: &Player, hand: Option<&str>) -> bool {
        let cfg = self.config.ranks.charm.clone();
        let slots: Vec<InventorySlot> = match hand {
            Some("off") => vec![InventorySlot::Offhand],
            Some(_) => players::selected_slot(&p.id).map(InventorySlot::Main).into_iter().collect(),
            None => players::selected_slot(&p.id).map(InventorySlot::Main).into_iter().chain([InventorySlot::Offhand]).collect(),
        };
        for slot in slots {
            let Some(st) = players::get_slot(&p.id, slot) else { continue };
            if st.item != cfg.item || st.custom_data.as_deref().and_then(|c| scalar(c, "leaf_charm")) != Some("frostwalk") {
                continue;
            }
            if self.rank_rt.charm_tick.get(&p.id).is_some_and(|t| self.now < t + 6) {
                return true; // the same click, seen by a second hook
            }
            self.rank_rt.charm_tick.insert(p.id.clone(), self.now);
            if players::take_item(&p.id, slot, 1).is_none() {
                return true;
            }
            let until = charm_grant(&mut self.rank_store, &p.id, Self::unix(), &cfg);
            self.save_ranks();
            players::tell(
                &p.id,
                &format!("§bFrostwalk Charm redeemed: {}% off teleports and homes for {}.", cfg.discount_percent, span_text(until - Self::unix())),
            );
            players::send_action_bar(&p.id, "Frostwalk active");
            return true;
        }
        false
    }

    // ---- hook, audit, tick

    fn rank_audit(&self, line: &str) {
        let mut log = storage::get("rank-audit.log").unwrap_or_default();
        if log.len() > 200_000 {
            let _ = storage::set("rank-audit.old.log", &log);
            log.clear();
        }
        log.extend_from_slice(format!("{} {line}\n", Self::unix()).as_bytes());
        let _ = storage::set("rank-audit.log", &log);
    }
    fn rank_poll(&mut self) {
        let Some(file) = storage::get("rank-inbox.jsonl") else { return };
        let (lines, offset) = new_lines(&file, self.rank_store.inbox_offset);
        if lines.is_empty() && offset == self.rank_store.inbox_offset {
            return;
        }
        let secret = self.rank_secret();
        let now = Self::unix();
        let cfg = self.config.ranks.clone();
        let mut acks: BTreeMap<String, Value> = storage::get("rank-acks.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for line in lines {
            let o = apply_drop(&mut self.rank_store, &line, &secret, now, &cfg);
            self.rank_audit(&format!("{} order={} {}", o.status, o.order, o.detail));
            if !o.order.is_empty() && o.status != "duplicate" {
                acks.insert(o.order.clone(), json!({"status": o.status, "detail": o.detail, "at": now}));
            }
            if let Some(id) = &o.player {
                self.rank_notify(id);
            }
        }
        self.rank_store.inbox_offset = offset;
        self.save_ranks();
        while acks.len() > 300 {
            let oldest = acks.iter().min_by_key(|(_, v)| v["at"].as_u64().unwrap_or(0)).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => acks.remove(&k),
                None => break,
            };
        }
        let _ = storage::set("rank-acks.json", &serde_json::to_vec(&acks).unwrap_or_default());
    }
    /// Tell an online player what their rank is now.
    fn rank_notify(&mut self, id: &str) {
        let tier = self.rank_of(id);
        let before = self.rank_rt.last_tier.insert(id.to_owned(), tier);
        if before == Some(tier) || (before.is_none() && tier == RankTier::Free) || !players::online().iter().any(|q| q.id == id) {
            return;
        }
        let c = self.config.ranks.tiers.get(tier);
        let used = self.rank_store.homes.get(id).map_or(0, Vec::len);
        let locked = if used > c.homes as usize { format!(" {} of your homes are locked until you renew.", used - c.homes as usize) } else { String::new() };
        players::tell(id, &format!("Your rank is now {} ({} home slots).{locked}", c.label, c.homes));
    }

    pub(super) fn rank_tick(&mut self) {
        if !self.config.ranks.enabled {
            return;
        }
        if self.config.ranks.hook.enabled && self.now.is_multiple_of(self.config.ranks.hook.poll_seconds * TICKS_PER_SECOND) {
            self.rank_poll();
        }
        if self.now.is_multiple_of(100) {
            let ids: Vec<String> = players::online().into_iter().map(|q| q.id).collect();
            for id in ids {
                self.rank_notify(&id);
            }
        }
        if self.now.is_multiple_of(10) {
            for q in players::online() {
                let tier = self.rank_of(&q.id);
                if self.config.ranks.tiers.get(tier).trail {
                    let color = self.config.altar_visuals.seasons[self.season(&q.id)].color;
                    level::dust(&q.dimension, q.x, q.y + 0.1, q.z, color, 0.8, 3, 0.3);
                }
            }
        }
    }

    pub(super) fn rank_joined(&mut self, p: &Player) {
        if !self.config.ranks.enabled {
            return;
        }
        self.rank_store.names.insert(p.name.to_ascii_lowercase(), p.id.clone());
        self.save_ranks();
        let tier = self.rank_of(&p.id);
        self.rank_rt.last_tier.insert(p.id.clone(), tier);
        if self.config.ranks.tiers.get(tier).custom_join
            && let Some(msg) = self.rank_store.join_msg.get(&p.id)
        {
            let c = self.config.ranks.tiers.get(tier);
            players::broadcast(&format!("{}{}{}§r: {msg}", self.tag(&p.id), color_code(&c.name_color), p.name));
        }
        if tier != RankTier::Free {
            players::tell(&p.id, &format!("Your rank: {}. /leaf rank for perks.", self.config.ranks.tiers.get(tier).label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    fn wp() -> Waypoint {
        Waypoint { dimension: "minecraft:overworld".into(), x: 1.0, y: 64.0, z: 2.0, yaw: 0.0, pitch: 0.0 }
    }

    #[test]
    fn default_tiers_match_the_owner_spec() {
        let t = Tiers::default();
        let homes: Vec<u32> = [RankTier::Free, RankTier::Ad, RankTier::Sprout, RankTier::Bloom, RankTier::Evergreen].iter().map(|x| t.get(*x).homes).collect();
        assert_eq!(homes, vec![2, 3, 6, 8, 12]);
        let prices: Vec<u32> = [RankTier::Sprout, RankTier::Bloom, RankTier::Evergreen].iter().map(|x| t.get(*x).price_cents).collect();
        assert_eq!(prices, vec![499, 999, 1499]);
        assert!(!t.sprout.custom_join && t.bloom.custom_join && t.evergreen.custom_join);
        assert!(t.evergreen.trail && !t.bloom.trail);
        assert!(!t.ad.prefix.is_empty() && t.ad.price_cents == 0 && !t.ad.custom_join && !t.ad.trail);
        Ranks::default().valid().unwrap();
    }

    #[test]
    fn the_bundled_config_has_the_ranks_section_and_it_is_valid() {
        #[derive(Deserialize)]
        struct W {
            ranks: Ranks,
        }
        let w: W = toml::from_str(include_str!("../config.toml")).unwrap();
        w.ranks.valid().unwrap();
        assert_eq!(w.ranks.tiers.evergreen.homes, 12);
        assert_eq!(w.ranks.tiers.free.homes, 2);
        assert_eq!(w.ranks.charm.discount_percent, 50);
        assert_eq!(w.ranks.charm.duration_days, 7);
        assert_eq!((w.ranks.ad.token_ttl_minutes, w.ranks.ad.cooldown_hours, w.ranks.ad.duration_hours), (30, 20, 24));
    }

    #[test]
    fn the_home_cap_follows_the_tier_and_slots_never_exceed_it() {
        let t = Tiers::default();
        for (tier, cap) in [(RankTier::Free, 2), (RankTier::Ad, 3), (RankTier::Sprout, 6), (RankTier::Bloom, 8), (RankTier::Evergreen, 12)] {
            let mut s = RankStore::default();
            let cap_n = home_cap(&t, tier);
            assert_eq!(cap_n, cap);
            for i in 0..cap {
                home_set(&mut s, "u", &format!("h{i}"), wp(), cap_n).unwrap();
            }
            let e = home_set(&mut s, "u", "extra", wp(), cap_n).unwrap_err();
            assert!(e.contains(&format!("{cap} of {cap}")), "{e}");
            // Moving an existing home is not a new slot.
            home_set(&mut s, "u", "H0", Waypoint { x: 9.0, ..wp() }, cap_n).unwrap();
        }
    }

    #[test]
    fn expiry_locks_extra_homes_and_renewing_brings_them_back() {
        let t = Tiers::default();
        let mut r = PlayerRank::default();
        give(&mut r, RankTier::Bloom, 30, NOW);
        assert_eq!(effective(Some(&r), NOW + 10), RankTier::Bloom);
        let mut s = RankStore::default();
        for i in 0..8 {
            home_set(&mut s, "u", &format!("h{i}"), wp(), home_cap(&t, RankTier::Bloom)).unwrap();
        }
        // 31 days later the rank lapsed: back to the free cap.
        let after = NOW + 31 * DAY;
        assert_eq!(effective(Some(&r), after), RankTier::Free);
        let cap = home_cap(&t, effective(Some(&r), after));
        assert_eq!(cap, 2);
        assert_eq!(s.homes["u"].len(), 8, "nothing is deleted");
        assert!(home_get(&s, "u", "h1", cap).is_ok());
        assert!(home_get(&s, "u", "h2", cap).unwrap_err().contains("locked"));
        assert!(home_list(&s, "u", cap).contains("h2 (locked)"));
        assert!(home_set(&mut s, "u", "h5", wp(), cap).unwrap_err().contains("locked"));
        assert!(home_set(&mut s, "u", "new", wp(), cap).is_err());
        // Re-subscribing unlocks them again.
        give(&mut r, RankTier::Sprout, 30, after);
        let cap = home_cap(&t, effective(Some(&r), after + 1));
        assert_eq!(cap, 6);
        assert!(home_get(&s, "u", "h5", cap).is_ok());
        assert!(home_get(&s, "u", "h6", cap).unwrap_err().contains("locked"));
        // Deleting works while locked.
        assert!(home_del(&mut s, "u", "h7").is_ok());
    }

    #[test]
    fn give_extends_the_same_tier_and_replaces_another() {
        let mut r = PlayerRank::default();
        assert!(give(&mut r, RankTier::Sprout, 10, NOW).starts_with("started"));
        assert!(give(&mut r, RankTier::Sprout, 5, NOW + DAY).starts_with("extended"));
        assert_eq!(r.paid_until, NOW + 15 * DAY);
        assert!(give(&mut r, RankTier::Evergreen, 30, NOW + DAY).contains("replaced sprout"));
        assert_eq!(r.tier, Some(RankTier::Evergreen));
        assert_eq!(r.paid_until, NOW + DAY + 30 * DAY);
        take(&mut r);
        assert_eq!(effective(Some(&r), NOW), RankTier::Free);
    }

    #[test]
    fn teleport_cost_is_the_same_for_every_rank() {
        // `discounted` and `charm_pct` have no tier input at all; only the earned charm changes the price.
        assert_eq!(discounted(1, 0, 0), (1, 0));
        assert_eq!(discounted(3, 0, 0), (3, 0));
        let mut s = RankStore::default();
        give(s.players.entry("u".into()).or_default(), RankTier::Evergreen, 30, NOW);
        assert_eq!(charm_pct(&s, "u", NOW + 1, &CharmCfg::default()), 0, "a paid rank is not a discount");
    }

    #[test]
    fn the_frostwalk_buff_halves_the_cost_over_time_and_expires() {
        let cfg = CharmCfg::default();
        let mut s = RankStore::default();
        assert_eq!(charm_pct(&s, "u", NOW, &cfg), 0);
        let until = charm_grant(&mut s, "u", NOW, &cfg);
        assert_eq!(until, NOW + 7 * DAY);
        assert_eq!(charm_pct(&s, "u", NOW + DAY, &cfg), 50);
        assert_eq!(charm_pct(&s, "u", NOW + 7 * DAY, &cfg), 0);
        // 1 level at 50%: 0, 1, 0, 1 ... exactly half.
        let (mut frac, mut paid) = (0, 0);
        for _ in 0..10 {
            let (c, f) = discounted(1, 50, frac);
            paid += c;
            frac = f;
        }
        assert_eq!(paid, 5);
        assert_eq!(discounted(4, 50, 0), (2, 0));
        assert_eq!(discounted(4, 100, 0), (0, 0));
        // Stacking is capped at max_stack_days from now.
        for _ in 0..10 {
            charm_grant(&mut s, "u", NOW, &cfg);
        }
        assert_eq!(s.charm["u"].until, NOW + 30 * DAY);
    }

    fn adcfg() -> AdCfg {
        AdCfg { link_url: "https://loot-link.example/s?abc".into(), ..AdCfg::default() }
    }

    #[test]
    fn an_ad_token_is_single_use_and_grants_the_ad_rank() {
        let mut s = RankStore::default();
        let t = mint_token(&mut s, "u", NOW, 30, b"secret");
        assert_eq!(t.len(), 20);
        let (id, until) = redeem_token(&mut s, &t, NOW + 60, &adcfg()).unwrap();
        assert_eq!((id.as_str(), until), ("u", NOW + 60 + 24 * HOUR));
        assert_eq!(effective(s.players.get("u"), NOW + 61), RankTier::Ad);
        assert_eq!(redeem_token(&mut s, &t, NOW + 61, &adcfg()), Err(AdError::Unknown));
        assert_eq!(effective(s.players.get("u"), NOW + 25 * HOUR), RankTier::Free, "the Ad rank lapses after 24h");
    }

    #[test]
    fn an_ad_token_expires() {
        let mut s = RankStore::default();
        let t = mint_token(&mut s, "u", NOW, 30, b"secret");
        assert_eq!(redeem_token(&mut s, &t, NOW + 30 * 60, &adcfg()), Err(AdError::Expired));
        assert_eq!(redeem_token(&mut s, &t, NOW + 1, &adcfg()), Err(AdError::Unknown), "an expired token is gone");
        assert!(!s.players.contains_key("u"));
    }

    #[test]
    fn a_new_token_replaces_the_old_one_and_tokens_are_per_player() {
        let mut s = RankStore::default();
        let a = mint_token(&mut s, "u", NOW, 30, b"secret");
        let b = mint_token(&mut s, "u", NOW + 5, 30, b"secret");
        assert_ne!(a, b);
        assert_eq!(redeem_token(&mut s, &a, NOW + 6, &adcfg()), Err(AdError::Unknown));
        let c = mint_token(&mut s, "v", NOW + 5, 30, b"secret");
        assert_eq!(redeem_token(&mut s, &c, NOW + 6, &adcfg()).unwrap().0, "v");
        assert_eq!(redeem_token(&mut s, &b, NOW + 7, &adcfg()).unwrap().0, "u");
    }

    #[test]
    fn the_ad_rank_is_rate_limited_per_player() {
        let mut s = RankStore::default();
        let t = mint_token(&mut s, "u", NOW, 30, b"secret");
        redeem_token(&mut s, &t, NOW, &adcfg()).unwrap();
        // 10 hours later (the Ad rank still runs): a second redemption is refused with the time left.
        let t2 = mint_token(&mut s, "u", NOW + 10 * HOUR, 30, b"secret");
        match redeem_token(&mut s, &t2, NOW + 10 * HOUR, &adcfg()) {
            Err(AdError::Cooldown(left)) => assert_eq!(left, 10 * HOUR),
            other => panic!("{other:?}"),
        }
        // The refused token was not spent: after the cooldown it works if still valid.
        assert!(s.tokens.contains_key(&t2));
        assert!(ad_check(s.players.get("u"), NOW + 20 * HOUR, &adcfg()).is_ok());
        assert!(ad_check(s.players.get("u"), NOW + 20 * HOUR - 1, &adcfg()).is_err());
        // Another player is not affected.
        let tv = mint_token(&mut s, "v", NOW + 10 * HOUR, 30, b"secret");
        assert!(redeem_token(&mut s, &tv, NOW + 10 * HOUR, &adcfg()).is_ok());
    }

    #[test]
    fn the_ad_rank_never_downgrades_or_overrides_a_paid_tier() {
        let mut s = RankStore::default();
        give(s.players.entry("u".into()).or_default(), RankTier::Sprout, 30, NOW);
        let t = mint_token(&mut s, "u", NOW, 30, b"secret");
        assert_eq!(ad_check(s.players.get("u"), NOW, &adcfg()), Err(AdError::Better(RankTier::Sprout)));
        assert_eq!(redeem_token(&mut s, &t, NOW, &adcfg()), Err(AdError::Better(RankTier::Sprout)));
        assert!(AdError::Better(RankTier::Sprout).text().contains("already have a better rank"));
        let r = &s.players["u"];
        assert_eq!((r.tier, r.ad_until, r.ad_last), (Some(RankTier::Sprout), 0, 0));
        assert_eq!(effective(Some(r), NOW + 1), RankTier::Sprout);
        // A lapsed paid tier does not block it.
        assert!(ad_check(s.players.get("u"), NOW + 31 * DAY, &adcfg()).is_ok());
        // And a live Ad rank never hides a paid one, in either order.
        let mut r = PlayerRank { ad_until: NOW + DAY, ..Default::default() };
        give(&mut r, RankTier::Evergreen, 5, NOW);
        assert_eq!(effective(Some(&r), NOW + 1), RankTier::Evergreen);
        assert_eq!(effective(Some(&r), NOW + 6 * DAY), RankTier::Free);
    }

    #[allow(clippy::too_many_arguments)]
    fn line(secret: &str, action: &str, order: &str, player: &str, tier: &str, days: u64, token: &str, ts: u64) -> String {
        let sig = sign(secret, action, order, player, tier, days, token, ts);
        json!({"action": action, "order": order, "player": player, "tier": tier, "days": days, "token": token, "ts": ts, "sig": sig}).to_string()
    }
    const U: &str = "6d1f90ea-dfb8-39b6-8b78-87a5f0df9138";

    #[test]
    fn the_hook_grants_once_and_a_duplicate_order_is_a_no_op() {
        let (mut s, cfg) = (RankStore::default(), Ranks::default());
        let l = line("s3cret", "grant", "ord_1", U, "bloom", 30, "", NOW);
        let o = apply_drop(&mut s, &l, "s3cret", NOW, &cfg);
        assert_eq!((o.status.as_str(), o.player.as_deref()), ("granted", Some(U)));
        let until = s.players[U].paid_until;
        assert_eq!(until, NOW + 30 * DAY);
        let again = apply_drop(&mut s, &l, "s3cret", NOW + 5, &cfg);
        assert_eq!(again.status, "duplicate");
        assert_eq!(s.players[U].paid_until, until, "a replay does not extend the rank");
        // A different order for the same tier extends it (a renewal).
        let o = apply_drop(&mut s, &line("s3cret", "grant", "ord_2", U, "bloom", 30, "", NOW), "s3cret", NOW, &cfg);
        assert_eq!(o.status, "granted");
        assert_eq!(s.players[U].paid_until, NOW + 60 * DAY);
    }

    #[test]
    fn the_hook_rejects_a_bad_signature_and_does_not_burn_the_order() {
        let (mut s, cfg) = (RankStore::default(), Ranks::default());
        let forged = line("wrong", "grant", "ord_9", U, "evergreen", 30, "", NOW);
        let o = apply_drop(&mut s, &forged, "s3cret", NOW, &cfg);
        assert_eq!((o.status.as_str(), o.detail.as_str()), ("rejected", "bad signature"));
        assert!(s.players.is_empty() && s.done.is_empty());
        // Tampering with a signed field breaks the signature.
        let good = line("s3cret", "grant", "ord_9", U, "sprout", 30, "", NOW);
        let tampered = good.replace("sprout", "evergreen");
        assert_eq!(apply_drop(&mut s, &tampered, "s3cret", NOW, &cfg).detail, "bad signature");
        // The real order still goes through afterwards.
        assert_eq!(apply_drop(&mut s, &good, "s3cret", NOW, &cfg).status, "granted");
        assert_eq!(apply_drop(&mut s, &good, "", NOW, &cfg).detail, "no secret configured");
        assert_eq!(apply_drop(&mut s, "{nope", "s3cret", NOW, &cfg).status, "rejected");
    }

    #[test]
    fn the_hook_checks_age_tier_days_and_player() {
        let (mut s, cfg) = (RankStore::default(), Ranks::default());
        let old = line("k", "grant", "o1", U, "bloom", 30, "", NOW - 31 * DAY);
        assert_eq!(apply_drop(&mut s, &old, "k", NOW, &cfg).detail, "stale timestamp");
        assert_eq!(apply_drop(&mut s, &line("k", "grant", "o2", U, "gold", 30, "", NOW), "k", NOW, &cfg).detail, "unknown tier");
        assert_eq!(apply_drop(&mut s, &line("k", "grant", "o3", U, "bloom", 0, "", NOW), "k", NOW, &cfg).detail, "days out of range");
        assert_eq!(apply_drop(&mut s, &line("k", "grant", "o4", "nobody", "bloom", 5, "", NOW), "k", NOW, &cfg).detail, "unknown player");
        s.names.insert("steve".into(), U.into());
        assert_eq!(apply_drop(&mut s, &line("k", "grant", "o4", "Steve", "bloom", 5, "", NOW), "k", NOW, &cfg).status, "granted");
        assert_eq!(apply_drop(&mut s, &line("k", "grant", "bad order!", U, "bloom", 5, "", NOW), "k", NOW, &cfg).detail, "bad order id");
        assert_eq!(apply_drop(&mut s, &line("k", "ad_redeem", "x", "", "", 0, "", NOW), "k", NOW, &cfg).status, "ad-refused");
        assert_eq!(apply_drop(&mut s, &line("k", "nuke", "y", "", "", 0, "", NOW), "k", NOW, &cfg).detail, "unknown action");
    }

    #[test]
    fn the_hook_redeems_an_ad_token_once_even_when_the_order_repeats() {
        let (mut s, cfg) = (RankStore::default(), Ranks::default());
        let t = mint_token(&mut s, U, NOW, 30, b"e");
        let l = line("k", "ad_redeem", "ll-1", "", "", 0, &t, NOW + 5);
        assert_eq!(apply_drop(&mut s, &l, "k", NOW + 5, &cfg).status, "ad-granted");
        assert_eq!(apply_drop(&mut s, &l, "k", NOW + 6, &cfg).status, "duplicate");
        // A different order id with the spent token is refused.
        let l2 = line("k", "ad_redeem", "ll-2", "", "", 0, &t, NOW + 7);
        let o = apply_drop(&mut s, &l2, "k", NOW + 7, &cfg);
        assert_eq!(o.status, "ad-refused");
        assert!(o.detail.contains("not valid"));
    }

    #[test]
    fn the_hook_ad_redeem_never_overrides_a_paid_tier() {
        let (mut s, cfg) = (RankStore::default(), Ranks::default());
        apply_drop(&mut s, &line("k", "grant", "p1", U, "sprout", 30, "", NOW), "k", NOW, &cfg);
        let t = mint_token(&mut s, U, NOW, 30, b"e");
        let o = apply_drop(&mut s, &line("k", "ad_redeem", "ll-3", "", "", 0, &t, NOW), "k", NOW, &cfg);
        assert_eq!(o.status, "ad-refused");
        assert!(o.detail.contains("better rank"));
        assert_eq!(s.players[U].ad_until, 0);
    }

    #[test]
    fn inbox_lines_are_read_once_and_a_torn_line_waits() {
        let f = b"a\nb\nc";
        let (l, off) = new_lines(f, 0);
        assert_eq!((l, off), (vec!["a".to_owned(), "b".to_owned()], 4));
        let f2 = b"a\nb\nc\n\nd\n";
        let (l, off) = new_lines(f2, off);
        assert_eq!((l, off), (vec!["c".to_owned(), "d".to_owned()], 9));
        assert_eq!(new_lines(f2, 9), (vec![], 9));
        // A rotated (shorter) file restarts from the top.
        assert_eq!(new_lines(b"z\n", 99).0, vec!["z".to_owned()]);
    }

    #[test]
    fn join_messages_lose_colour_codes_and_are_bounded() {
        assert_eq!(clean_join_msg("  hi §4there &c "), Some("hi 4there c".into()));
        assert_eq!(clean_join_msg(""), None);
        assert_eq!(clean_join_msg(&"x".repeat(65)), None);
    }

    #[test]
    fn perks_are_cosmetic_or_home_slots_only() {
        // The config has no field that could carry gear, keys, currency, XP or combat effects.
        let t = Tiers::default();
        for tier in [RankTier::Free, RankTier::Ad, RankTier::Sprout, RankTier::Bloom, RankTier::Evergreen] {
            let c = t.get(tier);
            let _ = (&c.label, c.price_cents, c.homes, &c.name_color, &c.prefix, c.custom_join, c.trail);
        }
        assert!(toml::from_str::<Ranks>("[tiers.sprout]\nxp_bonus = 5").is_err());
    }
}
