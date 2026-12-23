//! Weekly challenges: three goals drawn from a pool each week (Monday 00:00
//! UTC), one shard per completed goal, once per player per week. A player who
//! has not played `alt_min_playtime_minutes` can finish a goal but is paid only
//! once that playtime is reached, so fresh alts cannot claim.
use super::*;
use social::audit;

/// (id, sidebar name, chat description, default goal)
pub(super) const POOL: &[(&str, &str, &str, u64)] = &[
    ("diamond", "Diamond ore", "Mine diamond ore", 8),
    ("coal", "Coal ore", "Mine coal ore", 64),
    ("iron", "Iron ore", "Mine iron ore", 32),
    ("debris", "Ancient debris", "Mine ancient debris", 4),
    ("logs", "Logs", "Chop logs", 100),
    ("stone", "Stone", "Mine stone-type blocks", 500),
    ("place", "Blocks placed", "Place blocks", 500),
    ("travel", "Distance", "Travel on foot, boat or wing (blocks)", 10000),
    ("eat", "Items eaten", "Eat or drink items", 20),
    ("online", "Minutes online", "Play for minutes", 120),
    ("villager", "Villagers", "Open villager trade menus", 15),
    ("mobs", "Monsters", "Kill hostile monsters", 50),
    ("wither", "Wither", "Kill the Wither", 1),
    ("fish", "Fish", "Catch fish with a fishing rod", 15),
];
/// The Unix week boundary: 1970-01-05 00:00 UTC was a Monday.
const MONDAY_EPOCH: u64 = 4 * 86_400;
const WEEK_SECONDS: u64 = 7 * 86_400;
/// A longer jump between two samples is a teleport, not travel.
const TELEPORT_BLOCKS: f64 = 100.0;

fn default_per_week() -> usize {
    3
}
fn default_shards() -> i32 {
    1
}
fn default_true() -> bool {
    true
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Challenges {
    pub enabled: bool,
    /// How many challenges are active each week.
    pub per_week: usize,
    pub shards_per_challenge: i32,
    /// Show the active challenges under the other sidebar lines.
    pub sidebar: bool,
    /// Goal overrides by challenge id.
    pub goals: BTreeMap<String, u64>,
    /// When not empty, these challenge ids are active instead of the weekly draw.
    pub pinned: Vec<String>,
    /// Minutes of playtime after which a free reroll of one challenge is allowed again.
    pub reroll_free_minutes: u64,
    /// XP levels that buy a reroll at any time.
    pub reroll_level_cost: u32,
    /// XP levels traded for one shard in the menu (0 turns the trade off).
    pub level_shard_cost: u32,
    /// Level-for-shard trades per player per UTC day.
    pub level_shard_daily_limit: u32,
}
impl Default for Challenges {
    fn default() -> Self {
        Self {
            enabled: false,
            per_week: default_per_week(),
            shards_per_challenge: default_shards(),
            sidebar: default_true(),
            goals: BTreeMap::new(),
            pinned: Vec::new(),
            reroll_free_minutes: 15,
            reroll_level_cost: 25,
            level_shard_cost: 25,
            level_shard_daily_limit: 1,
        }
    }
}
impl Challenges {
    pub fn valid(&self) -> bool {
        (1..=POOL.len()).contains(&self.per_week)
            && self.pinned.iter().all(|id| POOL.iter().any(|c| c.0 == id))
            && self.shards_per_challenge > 0
            && self.reroll_free_minutes > 0
            && self.reroll_level_cost > 0
            && self.level_shard_cost <= 1000
            && self.reroll_level_cost <= 1000
            && self.level_shard_daily_limit > 0
            && self
                .goals
                .iter()
                .all(|(id, &goal)| goal > 0 && POOL.iter().any(|c| c.0 == id))
    }
}
/// Saved with `#[serde(default)]`, so older `state.json` files still load.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct ChallengeState {
    /// Weeks since the first Monday of 1970 when `active` was drawn.
    #[serde(default)]
    week: u64,
    #[serde(default)]
    active: Vec<String>,
    /// Player UUID to challenge id to progress this week.
    #[serde(default)]
    progress: BTreeMap<String, BTreeMap<String, u64>>,
    /// Player UUID to the challenges already paid this week.
    #[serde(default)]
    claimed: BTreeMap<String, BTreeSet<String>>,
}
impl ChallengeState {
    pub(super) fn active_ids(&self) -> Vec<String> {
        self.active.clone()
    }
}
/// Session-only bookkeeping, not saved.
#[derive(Default)]
pub(super) struct ChallengeRuntime {
    dirty: bool,
    /// The first second after a start also checks the week, so a changed config applies.
    rotated: bool,
    /// Last sampled (dimension, x, z) per player, for travel.
    last_pos: BTreeMap<String, (String, f64, f64)>,
    /// Travelled distance not yet worth a whole block.
    frac: BTreeMap<String, f64>,
    seconds: BTreeMap<String, u64>,
    last_trade_open: BTreeMap<String, u64>,
    /// Players told that a finished challenge waits for their playtime.
    told_waiting: BTreeSet<String>,
}
/// The week number (weeks since Monday 1970-01-05 00:00 UTC) of a Unix time.
pub(super) fn week_of(unix: u64) -> Option<u64> {
    (unix >= MONDAY_EPOCH).then(|| (unix - MONDAY_EPOCH) / WEEK_SECONDS)
}
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
/// The `count` challenge ids of `week`: the same on every server and restart.
pub(super) fn draw(week: u64, count: usize) -> Vec<String> {
    let mut ids: Vec<&str> = POOL.iter().map(|c| c.0).collect();
    let mut seed = mix(week);
    for i in 0..count.min(ids.len()) {
        seed = mix(seed);
        let j = i + (seed % (ids.len() - i) as u64) as usize;
        ids.swap(i, j);
    }
    ids.into_iter().take(count).map(String::from).collect()
}
/// Hostile mobs that count for the monster challenge (farm animals do not).
const HOSTILE: &[&str] = &[
    "zombie", "zombie_villager", "husk", "drowned", "skeleton", "stray", "bogged", "creeper",
    "spider", "cave_spider", "enderman", "witch", "slime", "magma_cube", "pillager",
    "vindicator", "evoker", "ravager", "blaze", "ghast", "wither_skeleton", "piglin_brute",
    "hoglin", "zoglin", "phantom", "guardian", "elder_guardian", "silverfish", "endermite",
    "shulker", "vex", "breeze", "warden",
];
const FISH: &[&str] = &["cod", "salmon", "tropical_fish", "pufferfish"];
fn block_name(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}
fn block_counts(id: &str, state: &str) -> bool {
    let name = block_name(state);
    match id {
        "diamond" => name.ends_with("diamond_ore"),
        "coal" => name.ends_with("coal_ore"),
        "iron" => name.ends_with("iron_ore"),
        "debris" => name == "minecraft:ancient_debris",
        "logs" => name.ends_with("_log"),
        "stone" => matches!(
            name,
            "minecraft:stone"
                | "minecraft:cobblestone"
                | "minecraft:deepslate"
                | "minecraft:cobbled_deepslate"
                | "minecraft:andesite"
                | "minecraft:diorite"
                | "minecraft:granite"
                | "minecraft:tuff"
                | "minecraft:netherrack"
        ),
        _ => false,
    }
}
impl Leaf {
    pub(super) fn goal(&self, id: &str) -> u64 {
        self.config.challenges.goals.get(id).copied().unwrap_or_else(|| {
            POOL.iter().find(|c| c.0 == id).map_or(1, |c| c.3)
        })
    }
    pub(super) fn progress_of(&self, player: &str, id: &str) -> u64 {
        self.state
            .challenges
            .progress
            .get(player)
            .and_then(|m| m.get(id))
            .copied()
            .unwrap_or(0)
    }
    pub(super) fn is_claimed(&self, player: &str, id: &str) -> bool {
        self.state.challenges.claimed.get(player).is_some_and(|s| s.contains(id))
    }
    pub(super) fn is_new_account(&self, player: &str) -> bool {
        self.state.playtime.get(player).copied().unwrap_or(0)
            < self.config.alt_min_playtime_minutes * 1200
    }
    pub(super) fn current_week() -> Option<u64> {
        week_of(players_clock())
    }
    /// Start a new week when the clock moved to one; announces the new set.
    pub(super) fn challenges_rotate(&mut self) {
        if !self.config.challenges.enabled {
            return;
        }
        let Some(week) = Self::current_week() else { return };
        let want = if self.config.challenges.pinned.is_empty() {
            draw(week, self.config.challenges.per_week)
        } else {
            self.config.challenges.pinned.clone()
        };
        let st = &mut self.state.challenges;
        if st.week == week && st.active == want {
            return;
        }
        let new_week = st.week != week;
        st.week = week;
        st.active = want;
        if new_week {
            st.progress.clear();
            st.claimed.clear();
            self.state.social.replaced.clear();
            self.chal.told_waiting.clear();
        }
        self.persist();
        if new_week {
            for p in players::online() {
                self.notify(&p.id, "New weekly challenges! Type /challenges to see them.");
                self.refresh(&p);
            }
        }
    }
    /// Add `n` to a challenge of a survival-mode player and pay out if it is done.
    fn challenge_add(&mut self, p: &Player, id: &str, n: u64) {
        if !self.config.challenges.enabled
            || n == 0
            || p.game_mode != GameMode::Survival
            || !self.active_for(&p.id).iter().any(|a| a == id)
            || self.is_claimed(&p.id, id)
        {
            return;
        }
        let goal = self.goal(id);
        let entry = self
            .state
            .challenges
            .progress
            .entry(p.id.clone())
            .or_default()
            .entry(id.to_owned())
            .or_default();
        *entry = (*entry + n).min(goal);
        self.chal.dirty = true;
        self.challenge_settle(p);
    }
    /// Pay every finished, unpaid challenge of `p` once the account is old enough.
    pub(super) fn challenge_settle(&mut self, p: &Player) {
        let finished: Vec<String> = self
            .active_for(&p.id)
            .into_iter()
            .filter(|id| !self.is_claimed(&p.id, id) && self.progress_of(&p.id, id) >= self.goal(id))
            .collect();
        if finished.is_empty() {
            return;
        }
        if self.is_new_account(&p.id) {
            if self.chal.told_waiting.insert(p.id.clone()) {
                self.notify(
                    &p.id,
                    &format!(
                        "Challenge complete! New accounts can claim rewards after {} minutes of playtime.",
                        self.config.alt_min_playtime_minutes
                    ),
                );
            }
            return;
        }
        for id in finished {
            self.state.challenges.claimed.entry(p.id.clone()).or_default().insert(id.clone());
            let n = self.config.challenges.shards_per_challenge;
            self.grant_shards(p, n);
            let label = POOL.iter().find(|c| c.0 == id).map_or("", |c| c.2);
            self.notify(&p.id, &format!("Weekly challenge complete: {label}! +{n} shard."));
            eprintln!("[leafsmp] challenge {id} paid to {}", p.name);
            self.chal.dirty = false;
            self.persist();
        }
        self.refresh(p);
    }
    /// The once-a-second work: travel, minutes online, deferred payouts, week change.
    pub(super) fn challenges_second(&mut self, tick: u64) {
        if !self.config.challenges.enabled {
            return;
        }
        if tick.is_multiple_of(60 * TICKS_PER_SECOND) || !self.chal.rotated {
            self.chal.rotated = true;
            self.challenges_rotate();
        }
        for p in players::online() {
            let spot = (p.dimension.clone(), p.x, p.z);
            if let Some((dim, x, z)) = self.chal.last_pos.insert(p.id.clone(), spot) {
                let d = ((p.x - x).powi(2) + (p.z - z).powi(2)).sqrt();
                if dim == p.dimension && d > 0.0 && d <= TELEPORT_BLOCKS {
                    let total = self.chal.frac.entry(p.id.clone()).or_default();
                    *total += d;
                    let whole = total.floor();
                    *total -= whole;
                    self.challenge_add(&p, "travel", whole as u64);
                }
            }
            let secs = self.chal.seconds.entry(p.id.clone()).or_default();
            *secs += 1;
            if (*secs).is_multiple_of(60) {
                self.challenge_add(&p, "online", 1);
            }
            self.challenge_settle(&p);
        }
        if tick.is_multiple_of(30 * TICKS_PER_SECOND) && self.chal.dirty {
            self.chal.dirty = false;
            self.persist();
        }
    }
    pub(super) fn challenge_forget(&mut self, id: &str) {
        self.chal.last_pos.remove(id);
        self.chal.frac.remove(id);
        self.chal.seconds.remove(id);
        self.chal.last_trade_open.remove(id);
        if self.chal.dirty {
            self.chal.dirty = false;
            self.persist();
        }
    }
    fn in_protected_spawn(&self, p: &Player, pos: BlockPos) -> bool {
        self.config.spawn_zone.contains_block(&p.dimension, pos.x, pos.y, pos.z) && !self.is_admin(&p.id)
    }
    pub(super) fn challenge_block_broken(&mut self, p: &Player, pos: BlockPos, state: &str) {
        if self.in_protected_spawn(p, pos) {
            return;
        }
        let hit: Vec<String> = self
            .active_for(&p.id)
            .into_iter()
            .filter(|id| block_counts(id, state))
            .collect();
        for id in hit {
            self.challenge_add(p, &id, 1);
        }
    }
    pub(super) fn challenge_block_placed(&mut self, p: &Player, pos: BlockPos) {
        if !self.in_protected_spawn(p, pos) {
            self.challenge_add(p, "place", 1);
        }
    }
    pub(super) fn challenge_mob_killed(&mut self, p: &Player, kind: &str) {
        let name = kind.strip_prefix("minecraft:").unwrap_or(kind);
        if HOSTILE.contains(&name) {
            self.challenge_add(p, "mobs", 1);
        }
        if name == "wither" {
            self.challenge_add(p, "wither", 1);
        }
    }
    pub(super) fn challenge_fish_caught(&mut self, p: &Player, item: &str) {
        if FISH.contains(&item.strip_prefix("minecraft:").unwrap_or(item)) {
            self.challenge_add(p, "fish", 1);
        }
    }
    pub(super) fn challenge_consumed(&mut self, p: &Player) {
        self.challenge_add(p, "eat", 1);
    }
    pub(super) fn challenge_mob_interacted(&mut self, p: &Player, mob: u32, hand: &str) {
        if hand != "main"
            || !self.active_for(&p.id).iter().any(|a| a == "villager")
            || self.chal.last_trade_open.get(&p.id).is_some_and(|&t| self.now < t + 5 * TICKS_PER_SECOND)
            || !players::mob_data(mob).is_some_and(|d| d.contains("\"minecraft:villager\""))
        {
            return;
        }
        self.chal.last_trade_open.insert(p.id.clone(), self.now);
        self.challenge_add(p, "villager", 1);
    }
    /// This week's challenges for `player`: the shared draw with their rerolls applied.
    pub(super) fn active_for(&self, player: &str) -> Vec<String> {
        let mut list = self.state.challenges.active.clone();
        if let Some(swaps) = self.state.social.replaced.get(player) {
            for (&slot, id) in swaps {
                if let Some(entry) = list.get_mut(slot) {
                    *entry = id.clone();
                }
            }
        }
        list
    }
    /// Add shards to the bank (or hand over items when the bank is full).
    pub(super) fn grant_shards(&mut self, p: &Player, n: i32) {
        let old = self.shards(&p.id);
        if old < self.config.shard_max {
            let new = old.saturating_add(n).clamp(self.config.shard_min, self.config.shard_max);
            self.state.shards.insert(p.id.clone(), new);
            self.juice_shard(p, old, new);
        } else {
            players::give_item(&p.id, &self.shard_stack(n as u32));
        }
        self.refresh(p);
    }
    /// Minutes of playtime until the next free reroll (0 when it is ready).
    fn reroll_wait_minutes(&self, id: &str) -> u64 {
        let played = self.state.playtime.get(id).copied().unwrap_or(0);
        let last = self.state.social.reroll_at.get(id).copied();
        let need = self.config.challenges.reroll_free_minutes * 1200;
        match last {
            None => 0,
            Some(last) => (last + need).saturating_sub(played).div_ceil(1200),
        }
    }
    /// Replace the challenge in 1-based `slot` with another one, free after the
    /// playtime wait or for `reroll_level_cost` XP levels.
    pub(super) fn challenge_reroll(&mut self, p: &Player, slot: usize, pay: bool) -> Result<String, String> {
        let c = &self.config.challenges;
        if !c.enabled {
            return Err("Weekly challenges are off.".into());
        }
        let active = self.active_for(&p.id);
        let idx = slot.checked_sub(1).filter(|&i| i < active.len()).ok_or_else(|| format!("Pick a challenge slot from 1 to {}.", active.len()))?;
        let old = active[idx].clone();
        if self.is_claimed(&p.id, &old) {
            return Err("That challenge is already done.".into());
        }
        let (cost, wait) = (c.reroll_level_cost, self.reroll_wait_minutes(&p.id));
        if pay {
            if players::get_xp_level(&p.id).unwrap_or(0) < cost {
                return Err(format!("You need {cost} XP levels."));
            }
        } else if wait > 0 {
            return Err(format!("Free reroll in {wait} min of playtime, or pay {cost} XP levels."));
        }
        let pool: Vec<&str> = POOL.iter().map(|c| c.0).filter(|id| !active.iter().any(|a| a == id)).collect();
        if pool.is_empty() {
            return Err("No other challenge to roll.".into());
        }
        self.state.random_counter = self.state.random_counter.wrapping_add(1);
        let seed = mix(self.state.random_counter ^ mix(self.now) ^ mix(p.id.bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(u64::from(b)))));
        let new = pool[(seed % pool.len() as u64) as usize].to_owned();
        if pay {
            players::add_xp_levels(&p.id, -(cost as i32));
        } else {
            let played = self.state.playtime.get(&p.id).copied().unwrap_or(0);
            self.state.social.reroll_at.insert(p.id.clone(), played);
        }
        self.state.social.replaced.entry(p.id.clone()).or_default().insert(idx, new.clone());
        self.chal.told_waiting.remove(&p.id);
        self.persist();
        audit(&format!("challenge reroll {} slot {slot}: {old} -> {new} ({})", p.name, if pay { "levels" } else { "free" }));
        self.refresh(p);
        Ok(format!("Challenge {slot} rerolled: {}.", self.challenge_label(&new).1))
    }
    pub(super) fn challenges_page(&self, p: &Player, heading: &mut String, body: &mut Vec<String>, actions: &mut Vec<serde_json::Value>) {
        *heading = "Weekly Challenges".into();
        body.push(self.challenges_text(p));
        let c = &self.config.challenges;
        let wait = self.reroll_wait_minutes(&p.id);
        let act = |text: String, cmd: String| serde_json::json!({"label": text, "action": {"type": "minecraft:run_command", "command": cmd}});
        body.push(if wait == 0 { "Free reroll ready.".into() } else { format!("Next free reroll in {wait} min of playtime.") });
        for (i, id) in self.active_for(&p.id).iter().enumerate() {
            if self.is_claimed(&p.id, id) {
                continue;
            }
            let short = self.challenge_label(id).0;
            let n = i + 1;
            if wait == 0 {
                actions.push(act(format!("Reroll {short} (free)"), format!("/leaf challenge reroll {n}")));
            }
            actions.push(act(format!("Reroll {short} ({} levels)", c.reroll_level_cost), format!("/leaf challenge reroll {n} levels")));
        }
    }
    fn challenge_label(&self, id: &str) -> (&'static str, &'static str) {
        POOL.iter().find(|c| c.0 == id).map_or(("", ""), |c| (c.1, c.2))
    }
    /// The extra sidebar lines for `p`.
    pub(super) fn challenge_sidebar(&self, p: &Player) -> Vec<String> {
        let c = &self.config.challenges;
        let st = &self.state.challenges;
        let active = self.active_for(&p.id);
        if !c.enabled || !c.sidebar || active.is_empty() || !self.settings_of(&p.id).challenge_lines {
            return Vec::new();
        }
        let _ = st;
        let done = active.iter().filter(|id| self.is_claimed(&p.id, id)).count();
        let mut lines = vec![format!("Weekly: {done}/{}", active.len())];
        for id in &active {
            let (short, _) = self.challenge_label(id);
            lines.push(if self.is_claimed(&p.id, id) {
                format!("{short}: DONE")
            } else {
                format!("{short}: {}/{}", self.progress_of(&p.id, id), self.goal(id))
            });
        }
        lines
    }
    /// `/challenges`: this week's goals, progress and time left.
    pub(super) fn challenges_text(&self, p: &Player) -> String {
        let c = &self.config.challenges;
        let st = &self.state.challenges;
        if !c.enabled {
            return "Weekly challenges are off.".into();
        }
        if st.active.is_empty() {
            return "No weekly challenges yet.".into();
        }
        let mut out = format!(
            "Weekly challenges ({} shard each, resets Monday 00:00 UTC):",
            c.shards_per_challenge
        );
        for id in &self.active_for(&p.id) {
            let (_, long) = self.challenge_label(id);
            let goal = self.goal(id);
            let state = if self.is_claimed(&p.id, id) {
                "DONE".to_owned()
            } else if self.progress_of(&p.id, id) >= goal {
                "complete, waiting for playtime".to_owned()
            } else {
                format!("{}/{goal}", self.progress_of(&p.id, id))
            };
            out += &format!("\n- {long} ({goal}): {state}");
        }
        let now = players_clock();
        if now >= MONDAY_EPOCH {
            let left = WEEK_SECONDS - (now - MONDAY_EPOCH) % WEEK_SECONDS;
            out += &format!("\nNew challenges in {}d {}h.", left / 86_400, left % 86_400 / 3600);
        }
        if self.is_new_account(&p.id) {
            out += &format!(
                "\nRewards unlock after {} minutes of playtime.",
                self.config.alt_min_playtime_minutes
            );
        }
        out
    }
}
pub(super) fn unix_now() -> u64 {
    players_clock()
}
fn players_clock() -> u64 {
    horizon_mod_sdk::server::level::unix_seconds()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weeks_start_on_monday_utc() {
        // 2026-11-02 00:00:00 UTC is a Monday.
        let monday = 1_793_577_600;
        assert_eq!((monday - MONDAY_EPOCH) % WEEK_SECONDS, 0);
        assert_eq!(week_of(monday), week_of(monday + WEEK_SECONDS - 1));
        assert_eq!(week_of(monday - 1).map(|w| w + 1), week_of(monday));
        assert_eq!(week_of(0), None);
    }
    #[test]
    fn draw_is_stable_distinct_and_rotates() {
        for week in 0..200 {
            let a = draw(week, 3);
            assert_eq!(a, draw(week, 3));
            assert_eq!(a.len(), 3);
            assert!(a[0] != a[1] && a[1] != a[2] && a[0] != a[2]);
            assert!(a.iter().all(|id| POOL.iter().any(|c| c.0 == id)));
        }
        let distinct: BTreeSet<_> = (0..50).map(|w| draw(w, 3)).collect();
        assert!(distinct.len() > 25);
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    #[test]
    fn a_draw_larger_than_the_pool_gives_the_whole_pool_once() {
        let all = draw(3, POOL.len() + 10);
        assert_eq!(all.len(), POOL.len());
        let set: BTreeSet<_> = all.iter().collect();
        assert_eq!(set.len(), POOL.len(), "no repeats");
        assert!(draw(3, 0).is_empty());
    }
    #[test]
    fn week_boundaries_are_exact_and_far_future_times_do_not_overflow() {
        assert_eq!(week_of(MONDAY_EPOCH - 1), None);
        assert_eq!(week_of(MONDAY_EPOCH), Some(0));
        assert_eq!(week_of(MONDAY_EPOCH + WEEK_SECONDS - 1), Some(0));
        assert_eq!(week_of(MONDAY_EPOCH + WEEK_SECONDS), Some(1));
        assert!(week_of(u64::MAX).is_some());
        let _ = draw(u64::MAX, 3);
    }
    #[test]
    fn mined_blocks_count_by_name_whatever_their_state() {
        assert!(block_counts("diamond", "minecraft:deepslate_diamond_ore"));
        assert!(block_counts("logs", "minecraft:oak_log[axis=y]"));
        assert!(block_counts("debris", "minecraft:ancient_debris"));
        assert!(!block_counts("diamond", "minecraft:diamond_block"));
        assert!(!block_counts("unknown_challenge", "minecraft:stone"));
    }
}
