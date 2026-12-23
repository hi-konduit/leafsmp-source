//! Discord account linking, game side. The engine's Discord bridge writes `linked.json` (player UUID to
//! `{discord_id, name}`) into this mod's storage whenever `/link` or `/unlink` completes; this module
//! pays the one-time link reward to linked players who are online, and publishes `feed.json`, a read-only
//! snapshot (seasons, altars, this week's challenges, per-player stats) that the bridge serves to the bot.
use super::*;
use challenges::POOL;
use serde_json::{Value, json};

/// The one-time link reward: item and count (3 golden apples).
const REWARD_ITEM: &str = "minecraft:golden_apple";
const REWARD_COUNT: u32 = 3;

thread_local! {
    static LAST_FEED: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Leaf {
    /// Linked accounts as the bridge last wrote them: UUID to Discord id.
    fn linked_accounts() -> BTreeMap<String, String> {
        let Some(bytes) = storage::get("linked.json") else {
            return BTreeMap::new();
        };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            return BTreeMap::new();
        };
        v.as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(uuid, e)| {
                        e["discord_id"].as_str().map(|d| (uuid.clone(), d.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every 5 seconds: thanks and rewards each online linked player once (per UUID and per Discord account).
    pub(super) fn tick_linked(&mut self) {
        let online = players::online();
        if online.is_empty() {
            return;
        }
        let linked = Self::linked_accounts();
        for p in online {
            let Some(discord) = linked.get(&p.id) else { continue };
            let dkey = format!("d:{discord}");
            if self.state.linked_rewarded.contains(&p.id) || self.state.linked_rewarded.contains(&dkey) {
                continue;
            }
            let stack = ItemStack {
                item: REWARD_ITEM.into(),
                count: REWARD_COUNT,
                custom_name: None,
                ..Default::default()
            };
            if !players::give_item(&p.id, &stack) {
                continue;
            }
            self.state.linked_rewarded.insert(p.id.clone());
            self.state.linked_rewarded.insert(dkey);
            self.persist();
            players::send_title(&p.id, "Discord Linked", Some("Thanks for linking!"), Some(10), Some(70), Some(20));
            players::tell(
                &p.id,
                &format!("Your Discord account is linked. Here are {REWARD_COUNT} golden apples, a one-time thank you. Try /mystats in Discord."),
            );
        }
    }

    /// Writes `feed.json` when it changed.
    pub(super) fn write_feed(&mut self) {
        let week = Self::current_week().unwrap_or(0);
        let challenges: Vec<Value> = self
            .state
            .challenges
            .active_ids()
            .iter()
            .map(|id| {
                let (name, desc) = POOL.iter().find(|c| c.0 == id).map_or((id.as_str(), ""), |c| (c.1, c.2));
                json!({"id": id, "name": name, "desc": desc, "goal": self.goal(id)})
            })
            .collect();
        let altars: Vec<Value> = self
            .state
            .altars
            .iter()
            .map(|(season, a)| {
                json!({"season": season, "dimension": a.dimension, "x": a.x, "y": a.y, "z": a.z,
                       "remaining_s": a.remaining_ticks / TICKS_PER_SECOND,
                       "total_s": a.total_ticks / TICKS_PER_SECOND})
            })
            .collect();
        let mut ids: BTreeSet<&String> = self.state.seasons.keys().collect();
        ids.extend(self.state.shards.keys());
        let active = self.state.challenges.active_ids();
        let mut players_json = serde_json::Map::new();
        for id in ids {
            let ch: Vec<Value> = active
                .iter()
                .map(|c| json!({"id": c, "progress": self.progress_of(id, c), "goal": self.goal(c),
                                "claimed": self.is_claimed(id, c)}))
                .collect();
            players_json.insert(
                id.clone(),
                json!({"season": self.state.seasons.get(id), "shards": self.shards(id),
                       "playtime_min": self.state.playtime.get(id).copied().unwrap_or(0) / 1200,
                       "challenges": ch}),
            );
        }
        let feed = json!({"updated": challenges::unix_now(), "week": week, "shards_per_challenge":
            self.config.challenges.shards_per_challenge, "challenges": challenges, "altars": altars,
            "players": players_json});
        let Ok(bytes) = serde_json::to_vec(&feed) else { return };
        // `updated` changes every call; compare without it so an idle server writes nothing.
        let mut cmp = feed.clone();
        cmp["updated"] = 0.into();
        let key = serde_json::to_vec(&cmp).unwrap_or_default();
        let same = LAST_FEED.with(|l| *l.borrow() == key);
        if same {
            return;
        }
        if storage::set("feed.json", &bytes).is_ok() {
            LAST_FEED.with(|l| *l.borrow_mut() = key);
        }
    }
}
