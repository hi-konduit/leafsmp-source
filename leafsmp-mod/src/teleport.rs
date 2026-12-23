//! XP teleport: `/leaf tp <player>` asks, the target accepts from a clickable
//! chat line, `/leaf tpaccept` or the menu, and the requester pays levels
//! when the warmup ends. Everything here is session state: a restart clears
//! requests, warmups, cooldowns and the combat clock.
use super::*;
use crate::waypoint::Waypoint;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Teleport {
    pub enabled: bool,
    /// Experience levels taken from the traveller when the teleport happens.
    pub level_cost: u32,
    /// How long a request waits for the target to answer.
    pub request_seconds: u64,
    /// Stand still this long after the request is accepted.
    pub warmup_seconds: u64,
    /// Moving farther than this (blocks) during the warmup cancels it.
    pub move_cancel_distance: f64,
    /// No teleport this long after dealing or taking player damage.
    pub combat_seconds: u64,
    /// Experience levels a personal waypoint costs to create.
    pub waypoint_cost: u32,
    /// Personal waypoints one player may keep.
    pub max_personal_waypoints: u32,
    /// Wait this long after a teleport before the next request.
    pub cooldown_seconds: u64,
    /// A request between teammates starts the warmup without asking.
    pub team_auto_accept: bool,
    /// Bedrock cannot click chat: open the menu page for them on a request.
    pub bedrock_popup: bool,
    pub sound: String,
}
impl Default for Teleport {
    fn default() -> Self {
        Self {
            enabled: true,
            level_cost: 1,
            request_seconds: 60,
            warmup_seconds: 3,
            move_cancel_distance: 0.5,
            combat_seconds: 30,
            waypoint_cost: 10,
            max_personal_waypoints: 10,
            cooldown_seconds: 30,
            team_auto_accept: true,
            bedrock_popup: true,
            sound: "minecraft:entity.enderman.teleport".into(),
        }
    }
}
impl Teleport {
    pub(super) fn valid(&self) -> bool {
        self.level_cost <= 1000
            && (1..=3600).contains(&self.request_seconds)
            && self.warmup_seconds <= 60
            && self.move_cancel_distance.is_finite()
            && (0.1..=16.0).contains(&self.move_cancel_distance)
            && self.combat_seconds <= 3600
            && self.waypoint_cost <= 1000
            && self.max_personal_waypoints <= 100
            && self.cooldown_seconds <= 86_400
            && !self.sound.is_empty()
    }
}

struct Request {
    from: String,
    from_name: String,
    to: String,
    to_name: String,
    expires: u64,
}
struct Warmup {
    /// The player being teleported to; empty for a waypoint (`dest`).
    to: String,
    dest: Option<Waypoint>,
    to_name: String,
    start: [f64; 3],
    ends: u64,
}
#[derive(Default)]
pub(super) struct TpState {
    requests: Vec<Request>,
    warmups: BTreeMap<String, Warmup>,
    /// Per traveller: the tick they may ask again.
    cooldown: BTreeMap<String, u64>,
    /// Per player: the tick of the last player-versus-player damage.
    combat: BTreeMap<String, u64>,
}

impl TpState {
    /// A death ends the fight.
    pub(super) fn clear_combat(&mut self, id: &str) {
        self.combat.remove(id);
    }
}

fn click(label: &str, color: &str, command: &str, hint: &str) -> Value {
    json!({"text": label, "color": color, "bold": true,
        "click_event": {"action": "run_command", "command": command},
        "hover_event": {"action": "show_text", "value": hint}})
}

impl Leaf {
    fn tp_ticks(seconds: u64) -> u64 {
        seconds * TICKS_PER_SECOND
    }
    fn tp_online(id: &str) -> Option<Player> {
        players::online().into_iter().find(|q| q.id == id)
    }
    pub(super) fn tp_levels_of(id: &str) -> u32 {
        Self::tp_levels(id)
    }
    fn tp_levels(id: &str) -> u32 {
        players::get_xp_level(id).unwrap_or(0)
    }
    fn tp_plural(n: u32) -> String {
        format!("{n} level{}", if n == 1 { "" } else { "s" })
    }
    /// Why `id` cannot teleport now, if they cannot.
    fn tp_blocked(&self, id: &str) -> Option<String> {
        self.tp_blocked_costing(id, self.tp_cost(id))
    }
    /// `tp_blocked` for a teleport that costs `cost` levels (the spawn warp is free).
    fn tp_blocked_costing(&self, id: &str, cost: u32) -> Option<String> {
        let cfg = &self.config.teleport;
        if let Some(&until) = self.tp.cooldown.get(id)
            && self.now < until
        {
            return Some(format!(
                "Teleport cooldown: wait {}s.",
                (until - self.now).div_ceil(TICKS_PER_SECOND)
            ));
        }
        if let Some(&at) = self.tp.combat.get(id) {
            let until = at + Self::tp_ticks(cfg.combat_seconds);
            if self.now < until {
                return Some(format!(
                    "You were in a fight. You can teleport in {}s.",
                    (until - self.now).div_ceil(TICKS_PER_SECOND)
                ));
            }
        }
        let have = Self::tp_levels(id);
        if have < cost {
            return Some(format!(
                "A teleport costs {}. You have {have}.",
                Self::tp_plural(cost)
            ));
        }
        None
    }
    fn tp_find_online(name: &str) -> Option<Player> {
        players::online()
            .into_iter()
            .find(|q| q.name.eq_ignore_ascii_case(name))
    }
    pub(super) fn tp_request(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let cfg = &self.config.teleport;
        if !cfg.enabled {
            return Err("Teleporting is turned off on this server.".into());
        }
        if name.is_empty() {
            return Err("Pick a player: /leaf tp <player>, or open /leaf and choose Teleport.".into());
        }
        let Some(target) = Self::tp_find_online(name) else {
            return Err(format!("No online player called {name}."));
        };
        if target.id == p.id {
            return Err("You cannot teleport to yourself.".into());
        }
        if target.dimension != p.dimension {
            return Err(format!(
                "{} is in another dimension. Teleporting only works inside one dimension.",
                target.name
            ));
        }
        if self.tp.warmups.contains_key(&p.id) {
            return Err("You are already teleporting. Stand still.".into());
        }
        if let Some(why) = self.tp_blocked(&p.id) {
            return Err(why);
        }
        let (auto, popup, cost) = (
            cfg.team_auto_accept && self.same_team(&p.id, &target.id),
            cfg.bedrock_popup && target.name.starts_with(&self.config.bedrock_name_prefix),
            self.tp_cost(&p.id),
        );
        let seconds = cfg.request_seconds;
        self.tp.requests.retain(|r| r.from != p.id);
        if auto {
            self.tp_start(p, &target);
            players::tell(
                &target.id,
                &format!("Your teammate {} is teleporting to you.", p.name),
            );
            return Ok(None);
        }
        self.tp.requests.push(Request {
            from: p.id.clone(),
            from_name: p.name.clone(),
            to: target.id.clone(),
            to_name: target.name.clone(),
            expires: self.now + Self::tp_ticks(seconds),
        });
        let line = json!({"text": "", "extra": [
            {"text": "[Leaf SMP] ", "color": "gray"},
            {"text": format!("{} wants to teleport to you (costs them {}). ", p.name, Self::tp_plural(cost)), "color": "yellow"},
            click("[Accept]", "green", &format!("/leaf tpaccept {}", p.name), "Let them teleport to you"),
            {"text": " "},
            click("[Deny]", "red", &format!("/leaf tpdeny {}", p.name), "Refuse the request"),
        ]});
        players::tell_json(&target.id, &line.to_string());
        players::send_action_bar(
            &target.id,
            &format!("{} wants to teleport to you: /leaf tpaccept", p.name),
        );
        self.juice_sound(&target, &self.config.juice.ready_sound, 1.2);
        if popup {
            let _ = self.menu(&target, "teleport");
        }
        Ok(Some(format!(
            "Teleport request sent to {}. It costs {} and they have {seconds}s to accept.",
            target.name,
            Self::tp_plural(cost)
        )))
    }
    /// Requests addressed to `id`, newest last; `name` narrows to one sender.
    fn tp_pick(&mut self, id: &str, name: &str) -> Result<Request, String> {
        let at = self
            .tp
            .requests
            .iter()
            .rposition(|r| r.to == id && (name.is_empty() || r.from_name.eq_ignore_ascii_case(name)));
        match at {
            Some(i) => Ok(self.tp.requests.remove(i)),
            None if name.is_empty() => Err("You have no teleport requests.".into()),
            None => Err(format!("{name} has no teleport request for you.")),
        }
    }
    pub(super) fn tp_accept(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let request = self.tp_pick(&p.id, name)?;
        let Some(traveller) = Self::tp_online(&request.from) else {
            return Err(format!("{} went offline.", request.from_name));
        };
        if let Some(why) = self.tp_blocked(&traveller.id) {
            players::tell(&traveller.id, &format!("Teleport to {} cancelled: {why}", p.name));
            return Err(format!("{} cannot teleport right now: {why}", traveller.name));
        }
        if traveller.dimension != p.dimension {
            players::tell(&traveller.id, &format!("Teleport to {} cancelled: you are in different dimensions.", p.name));
            return Err(format!("{} is in another dimension now.", traveller.name));
        }
        self.tp_start(&traveller, p);
        Ok(Some(format!("Accepted: {} is teleporting to you.", traveller.name)))
    }
    pub(super) fn tp_deny(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let request = self.tp_pick(&p.id, name)?;
        players::tell(&request.from, &format!("{} denied your teleport request.", p.name));
        Ok(Some(format!("Denied {}'s teleport request.", request.from_name)))
    }
    pub(super) fn tp_cancel(&mut self, p: &Player) -> Result<Option<String>, String> {
        let had_request = self.tp.requests.iter().any(|r| r.from == p.id);
        self.tp.requests.retain(|r| r.from != p.id);
        if self.tp.warmups.remove(&p.id).is_some() {
            return Ok(Some("Teleport cancelled. Nothing was charged.".into()));
        }
        if had_request {
            return Ok(Some("Teleport request cancelled.".into()));
        }
        Err("You have no teleport to cancel.".into())
    }
    /// The accepted request: `traveller` waits at the spot, then moves.
    fn tp_start(&mut self, traveller: &Player, target: &Player) {
        let ends = self.now + Self::tp_ticks(self.config.teleport.warmup_seconds);
        self.tp.warmups.insert(
            traveller.id.clone(),
            Warmup {
                to: target.id.clone(),
                dest: None,
                to_name: target.name.clone(),
                start: [traveller.x, traveller.y, traveller.z],
                ends,
            },
        );
        let wait = self.config.teleport.warmup_seconds;
        if wait == 0 {
            self.tp_finish(&traveller.id);
        } else {
            players::tell(
                &traveller.id,
                &format!(
                    "Teleporting to {} in {wait}s. Stand still and avoid fights ({} when it happens).",
                    target.name,
                    Self::tp_plural(self.tp_cost(&traveller.id))
                ),
            );
        }
    }
    /// A warp: the same warmup, cost, cooldown and combat rules as `/tpa`, to a fixed point.
    pub(super) fn tp_warp(&mut self, p: &Player, name: String, dest: Waypoint) -> Result<Option<String>, String> {
        if !self.config.teleport.enabled {
            return Err("Teleporting is turned off on this server.".into());
        }
        if self.tp.warmups.contains_key(&p.id) {
            return Err("You are already teleporting. Stand still.".into());
        }
        let cost = if name == "spawn" { 0 } else { self.tp_cost(&p.id) };
        if let Some(why) = self.tp_blocked_costing(&p.id, cost) {
            return Err(why);
        }
        let wait = self.config.teleport.warmup_seconds;
        self.tp.warmups.insert(
            p.id.clone(),
            Warmup {
                to: String::new(),
                dest: Some(dest),
                to_name: name.clone(),
                start: [p.x, p.y, p.z],
                ends: self.now + Self::tp_ticks(wait),
            },
        );
        if wait == 0 {
            self.tp_finish(&p.id);
            return Ok(None);
        }
        let price = if cost == 0 { "free".to_owned() } else { format!("{} when it happens", Self::tp_plural(cost)) };
        Ok(Some(format!("Warping to {name} in {wait}s. Stand still and avoid fights ({price}).")))
    }
    /// Seconds of combat tag left for `id` (rounded up), 0 when none.
    pub(super) fn tp_combat_left(&self, id: &str) -> u64 {
        combat_left(self.now, self.tp.combat.get(id).copied(), self.config.teleport.combat_seconds)
    }
    /// Once a second, the remaining tag time on the action bar of everyone in a fight.
    fn tp_combat_bar(&mut self) {
        if self.tp.combat.is_empty() || !self.now.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let ids: Vec<String> = self.tp.combat.keys().cloned().collect();
        for id in ids {
            let left = self.tp_combat_left(&id);
            if left > 0 {
                players::send_action_bar(&id, &format!("In combat: {left}s"));
            } else {
                self.tp.combat.remove(&id);
                players::send_action_bar(&id, "You are no longer in combat");
            }
        }
    }
    fn tp_abort(&mut self, id: &str, reason: &str) {
        if self.tp.warmups.remove(id).is_some() {
            players::tell(id, &format!("Teleport cancelled: {reason} Nothing was charged."));
            players::send_action_bar(id, "Teleport cancelled");
        }
    }
    fn tp_finish(&mut self, id: &str) {
        let Some(w) = self.tp.warmups.remove(id) else {
            return;
        };
        let Some(me) = Self::tp_online(id) else {
            return;
        };
        let target = if w.dest.is_some() {
            None
        } else if let Some(t) = Self::tp_online(&w.to) {
            Some(t)
        } else {
            players::tell(id, "Teleport cancelled: the other player left. Nothing was charged.");
            return;
        };
        if target.as_ref().is_some_and(|t| t.dimension != me.dimension) {
            players::tell(id, "Teleport cancelled: you are in different dimensions now. Nothing was charged.");
            return;
        }
        // The price never depends on rank; only an earned Frostwalk buff lowers it.
        let free = w.dest.is_some() && w.to_name == "spawn";
        let (cost, frac) = if free { (0, 0) } else { self.tp_charge(id) };
        if let Some(why) = self.tp_blocked_costing(id, cost) {
            players::tell(id, &format!("Teleport cancelled: {why} Nothing was charged."));
            return;
        }
        if !free {
            self.tp_commit_frac(id, frac);
        }
        if cost > 0 {
            players::add_xp_levels(id, -(cost as i32));
        }
        match (&w.dest, &target) {
            (Some(d), _) => {
                players::teleport(id, &d.dimension, d.x, d.y, d.z, Some(d.yaw), Some(d.pitch));
            }
            (None, Some(t)) => {
                players::teleport(id, &t.dimension, t.x, t.y, t.z, None, None);
            }
            (None, None) => return,
        }
        self.tp.cooldown.insert(
            id.to_owned(),
            self.now + Self::tp_ticks(self.config.teleport.cooldown_seconds),
        );
        let left = Self::tp_levels(id);
        players::tell(
            id,
            &format!(
                "Teleported to {}. {} spent, {left} left.",
                w.to_name,
                Self::tp_plural(cost)
            ),
        );
        players::send_action_bar(id, &format!("Teleported to {}", w.to_name));
        let sound = &self.config.teleport.sound;
        let mut spots = vec![me.clone()];
        if let Some(t) = &target {
            players::tell(&t.id, &format!("{} teleported to you.", me.name));
            spots.push(t.clone());
        }
        for at in &spots {
            level::play_sound(&at.dimension, at.x, at.y, at.z, sound, 0.6, 1.0);
        }
    }
    /// Once per tick: expire requests, run the warmups.
    pub(super) fn tp_tick(&mut self) {
        let now = self.now;
        if self.tp.requests.iter().any(|r| now >= r.expires) {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.tp.requests)
                .into_iter()
                .partition(|r| now >= r.expires);
            self.tp.requests = kept;
            for r in gone {
                players::tell(&r.from, &format!("Your teleport request to {} expired.", r.to_name));
                players::tell(&r.to, &format!("The teleport request from {} expired.", r.from_name));
            }
        }
        self.tp_combat_bar();
        if self.tp.warmups.is_empty() {
            return;
        }
        let online = players::online();
        let limit = self.config.teleport.move_cancel_distance;
        let ids: Vec<String> = self.tp.warmups.keys().cloned().collect();
        for id in ids {
            let Some(w) = self.tp.warmups.get(&id) else {
                continue;
            };
            let (start, ends, to, to_name) = (w.start, w.ends, w.to.clone(), w.to_name.clone());
            let to_player = w.dest.is_none();
            let Some(me) = online.iter().find(|q| q.id == id) else {
                self.tp.warmups.remove(&id);
                continue;
            };
            if to_player && !online.iter().any(|q| q.id == to) {
                self.tp_abort(&id, &format!("{to_name} left."));
                continue;
            }
            let moved = ((me.x - start[0]).powi(2) + (me.y - start[1]).powi(2) + (me.z - start[2]).powi(2)).sqrt();
            if moved > limit {
                self.tp_abort(&id, "you moved.");
            } else if let Some(at) = self.tp.combat.get(&id).copied()
                && now < at + Self::tp_ticks(self.config.teleport.combat_seconds)
            {
                self.tp_abort(&id, "you are in a fight.");
            } else if now >= ends {
                self.tp_finish(&id);
            } else if (ends - now).is_multiple_of(TICKS_PER_SECOND) {
                players::send_action_bar(
                    &id,
                    &format!("Teleporting to {to_name} in {}s - stand still", (ends - now) / TICKS_PER_SECOND),
                );
            }
        }
    }
    /// A hit that reached `victim` (after the team check): `attacker` is the
    /// player who dealt it, if any. Hurt players cancel their own warmup.
    pub(super) fn tp_damage(&mut self, victim: &str, attacker: Option<&str>, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        if let Some(a) = attacker.filter(|a| *a != victim) {
            self.tp.combat.insert(a.to_owned(), self.now);
            self.tp.combat.insert(victim.to_owned(), self.now);
            self.tp_abort(a, "you attacked someone.");
        }
        self.tp_abort(victim, "you took damage.");
    }
    pub(super) fn tp_forget(&mut self, id: &str) {
        self.tp.warmups.remove(id);
        self.tp.requests.retain(|r| r.from != id && r.to != id);
        // The cooldown and combat clocks stay: leaving does not reset them.
    }
    /// The Teleport menu page: the price, requests waiting for the player,
    /// then everyone else online.
    pub(super) fn tp_page(&self, p: &Player, body: &mut Vec<String>, actions: &mut Vec<Value>) {
        let cfg = &self.config.teleport;
        if !cfg.enabled {
            body.push("Teleporting is turned off on this server.".into());
            return;
        }
        body.push(format!(
            "Teleport to a player for {}. You have {}. Warm-up {}s: do not move or fight.",
            Self::tp_plural(self.tp_cost(&p.id)),
            Self::tp_levels(&p.id),
            cfg.warmup_seconds
        ));
        if let Some(why) = self.tp_blocked(&p.id) {
            body.push(why);
        }
        for r in self.tp.requests.iter().filter(|r| r.to == p.id) {
            body.push(format!("{} wants to teleport to you.", r.from_name));
            for (word, verb) in [("Accept", "tpaccept"), ("Deny", "tpdeny")] {
                actions.push(json!({"label": format!("{word} {}", r.from_name), "action": {"type": "minecraft:run_command", "command": format!("/leaf {verb} {}", r.from_name)}}));
            }
        }
        let others: Vec<_> = players::online().into_iter().filter(|q| q.id != p.id).take(40).collect();
        if others.is_empty() {
            body.push("Nobody else is online.".into());
        }
        for q in others {
            let label = if q.dimension == p.dimension {
                q.name.clone()
            } else {
                format!("{} (other dimension)", q.name)
            };
            actions.push(json!({"label": label, "action": {"type": "minecraft:run_command", "command": format!("/leaf tp {}", q.name)}}));
        }
        if self.tp.warmups.contains_key(&p.id) || self.tp.requests.iter().any(|r| r.from == p.id) {
            actions.push(json!({"label": "Cancel teleport", "action": {"type": "minecraft:run_command", "command": "/leaf tpcancel"}}));
        }
    }
}

/// Whole seconds (rounded up) of a tag set at `hit` that lasts `window_seconds`.
pub(super) fn combat_left(now: u64, hit: Option<u64>, window_seconds: u64) -> u64 {
    let Some(hit) = hit else {
        return 0;
    };
    (hit + window_seconds * TICKS_PER_SECOND)
        .saturating_sub(now)
        .div_ceil(TICKS_PER_SECOND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_time_counts_down_in_whole_seconds() {
        assert_eq!(combat_left(100, None, 15), 0);
        assert_eq!(combat_left(100, Some(100), 15), 15);
        assert_eq!(combat_left(101, Some(100), 15), 15);
        assert_eq!(combat_left(100 + 20, Some(100), 15), 14);
        assert_eq!(combat_left(100 + 299, Some(100), 15), 1);
        assert_eq!(combat_left(100 + 300, Some(100), 15), 0);
        assert_eq!(combat_left(100 + 900, Some(100), 15), 0);
    }

    #[test]
    fn defaults_match_the_launch_rules() {
        let t = Teleport::default();
        assert_eq!((t.level_cost, t.request_seconds, t.warmup_seconds, t.combat_seconds), (1, 60, 3, 30));
        assert_eq!((t.waypoint_cost, t.max_personal_waypoints), (10, 10));
        assert!(t.valid());
        assert!(t.enabled, "teleport is on for Leaf v2 Day 1");
    }
}
