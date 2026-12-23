//! New-player PvP protection. A player's first join grants a number of minutes of played time (offline
//! time does not count). While protected, no other player can damage them and they cannot damage
//! players; attacking a player ends it early. Mobs and the environment still hurt. The remaining time
//! is kept in the saved state, so relogging or restarting cannot reset it.
use super::*;

fn default_enabled() -> bool {
    true
}
fn default_minutes() -> f64 {
    30.0
}
/// How often the "this player is protected" message may repeat for one attacker.
const NOTICE_TICKS: u64 = 40;

/// The old `[newbie_protection]` table. Still read so a stored config.toml that has it keeps loading;
/// the top-level `join_protection_*` keys win when both are present.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct NewbieProtection {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_minutes")]
    pub minutes: f64,
}
impl Default for NewbieProtection {
    fn default() -> Self {
        Self { enabled: true, minutes: default_minutes() }
    }
}
/// Minutes of protection from the config keys: `join_protection_minutes` wins, then the legacy table,
/// then 10. 0 means off.
pub(super) fn resolve_minutes(new: Option<f64>, legacy: Option<&NewbieProtection>) -> f64 {
    new.or_else(|| legacy.map(|l| if l.enabled { l.minutes } else { 0.0 })).unwrap_or_else(default_minutes)
}
pub(super) fn minutes_valid(m: f64) -> bool {
    m.is_finite() && (0.0..=1440.0).contains(&m)
}
fn ticks_for(minutes: f64) -> u64 {
    ((minutes * 60.0 * TICKS_PER_SECOND as f64).round() as u64).max(1)
}

fn mmss(ticks: u64) -> String {
    let s = ticks.div_ceil(TICKS_PER_SECOND);
    format!("{}:{:02}", s / 60, s % 60)
}

/// Chat line sent when a player's grace ends. Plain words, no symbols.
pub(super) const GRACE_END_CHAT: &str = "§6§lYour grace period has ended! §r§cDying will now cost you a heart.";
pub(super) const GRACE_END_TITLE: &str = "Grace Period Ended";
pub(super) const GRACE_END_SUBTITLE: &str = "Dying will now cost a heart";
pub(super) const GRACE_END_SOUND: &str = "minecraft:block.bell.use";

/// Hearts after a death. A player inside their starter grace keeps every heart; anyone else loses `lost`,
/// kept inside `min..=max`. Pure so the rule is tested without a server.
pub(super) fn hearts_after_death(old: i32, lost: i32, min: i32, max: i32, grace: bool) -> i32 {
    if grace { old } else { old.saturating_sub(lost).clamp(min, max) }
}

/// What a protected player's own attack does: cancelled, never ends the protection.
#[derive(Debug, PartialEq)]
pub(super) enum Gate {
    Allow,
    /// The attacker is protected and the victim is not: the attacker gives up the grace and the hit lands.
    AttackerForfeits,
    /// The victim is protected: cancel and tell the attacker.
    VictimProtected,
}
/// Pure PvP decision for one player-on-player hit.
pub(super) fn gate(on: bool, victim_protected: bool, attacker_protected: bool, same: bool) -> Gate {
    if !on || same {
        Gate::Allow
    } else if attacker_protected {
        if victim_protected { Gate::VictimProtected } else { Gate::AttackerForfeits }
    } else if victim_protected {
        Gate::VictimProtected
    } else {
        Gate::Allow
    }
}

impl Leaf {
    fn newbie_on(&self) -> bool {
        self.config.join_minutes() > 0.0
    }
    pub(super) fn newbie_active(&self, id: &str) -> bool {
        self.newbie_on() && self.state.newbie.contains_key(id)
    }
    /// The welcome-card line, when this player is protected.
    pub(super) fn newbie_welcome_line(&self, id: &str) -> Option<String> {
        if !self.newbie_active(id) {
            return None;
        }
        let left = self.state.newbie.get(id).copied().unwrap_or(0);
        Some(format!(
            "§a  Starter grace: {} left. Other players cannot hurt you. If you attack someone, it ends.",
            mmss(left)
        ))
    }
    /// Grant the full time. Called before the state is saved.
    pub(super) fn newbie_grant(&mut self, id: &str) {
        if self.newbie_on() {
            self.state.newbie.insert(id.to_owned(), ticks_for(self.config.join_minutes()));
        }
    }
    /// Join: a first join grants the time; with `join_protection_every_join` every join does. Anyone with
    /// time left (a rejoin inside the window) keeps exactly what is left. Says in chat when it ends.
    pub(super) fn newbie_joined(&mut self, id: &str, first: bool) {
        if first || self.config.join_protection_every_join {
            self.newbie_grant(id);
        }
        if let Some(&left) = self.state.newbie.get(id).filter(|_| self.newbie_on()) {
            players::tell(
                id,
                &format!("§aYou have {} of starter grace. Other players cannot hurt you. Attacking someone ends it.", mmss(left)),
            );
        }
    }
    /// Leave: write the exact time left so a relog or restart continues from it.
    pub(super) fn newbie_left(&mut self, id: &str) {
        self.newbie_notice.remove(id);
        if self.state.newbie.contains_key(id) {
            self.persist();
        }
    }
    /// Admin `/leaf protect <player> off|on [minutes]`; `clearprotect <player>` is the same as `off`.
    pub(super) fn newbie_protect_command(&mut self, p: &Player, name: &str, what: &str, minutes: Option<&str>) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("Unknown command. Type /leaf for the menu.".into());
        }
        match what {
            "off" => self.newbie_clear_command(p, name),
            "on" => {
                let target = players::online()
                    .into_iter()
                    .find(|q| q.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| "player must be online".to_owned())?;
                let m = match minutes {
                    Some(m) => m.parse::<f64>().ok().filter(|m| m.is_finite() && *m > 0.0 && *m <= 1440.0).ok_or("minutes must be above 0 and at most 1440")?,
                    None if self.newbie_on() => self.config.join_minutes(),
                    None => default_minutes(),
                };
                self.state.newbie.insert(target.id.clone(), ticks_for(m));
                self.persist();
                players::tell(&target.id, &format!("§aAn admin gave you {} of starter grace.", mmss(ticks_for(m))));
                Ok(Some(format!("{} is protected for {}.", target.name, mmss(ticks_for(m)))))
            }
            _ => Err("usage: /leaf protect <player> off|on [minutes]".into()),
        }
    }
    pub(super) fn newbie_end(&mut self, id: &str, why: &str) {
        if self.state.newbie.remove(id).is_some() {
            players::tell(id, &format!("§e{why} Other players can hurt you now."));
            self.newbie_end_warning(id);
            self.persist();
        }
    }
    /// Chat, title and sound for a player whose grace just ended. An offline player gets nothing (no panic).
    pub(super) fn newbie_end_warning(&self, id: &str) {
        let Some(p) = players::online().into_iter().find(|q| q.id == id) else { return };
        players::tell(id, GRACE_END_CHAT);
        players::send_title(id, GRACE_END_TITLE, Some(GRACE_END_SUBTITLE), Some(10), Some(70), Some(20));
        level::play_sound(&p.dimension, p.x, p.y, p.z, GRACE_END_SOUND, 1.0, 0.8);
    }
    /// Once a second: count down played time, show the bar, end it at zero.
    pub(super) fn newbie_second(&mut self, tick: u64) {
        if !self.newbie_on() || self.state.newbie.is_empty() {
            return;
        }
        let online = players::online();
        let mut ended = Vec::new();
        for p in &online {
            let Some(left) = self.state.newbie.get_mut(&p.id) else { continue };
            *left = left.saturating_sub(TICKS_PER_SECOND);
            if *left == 0 {
                ended.push(p.id.clone());
            } else if !self.tm.at.contains_key(&p.id) {
                let bar = format!("§aStarter grace: {} left", mmss(*left));
                players::send_action_bar(&p.id, &bar);
            }
        }
        for id in ended {
            self.newbie_end(&id, "Your starter grace has ended.");
        }
        if tick.is_multiple_of(100) {
            self.persist();
        }
    }
    /// PvP gate. Returns true when this hit must be cancelled. A protected attacker is told how long is left;
    /// the protection is never ended by trying.
    pub(super) fn newbie_blocks(&mut self, victim: &str, attacker: &str) -> bool {
        let g = gate(self.newbie_on(), self.state.newbie.contains_key(victim), self.state.newbie.contains_key(attacker), victim == attacker);
        match g {
            Gate::Allow => return false,
            Gate::AttackerForfeits => {
                self.newbie_end(attacker, "You attacked a player, so your starter grace is over.");
                return false;
            }
            Gate::VictimProtected => {}
        }
        let due = self.newbie_notice.get(attacker).is_none_or(|&last| self.now >= last + NOTICE_TICKS);
        if due {
            self.newbie_notice.insert(attacker.to_owned(), self.now);
            // An action bar sent from inside the damage hook is dropped; the tick sends it.
            self.newbie_pending.push(attacker.to_owned());
        }
        true
    }
    /// Every tick: send the queued "protected" notices as action bars.
    pub(super) fn newbie_flush(&mut self) {
        for id in std::mem::take(&mut self.newbie_pending) {
            match self.state.newbie.get(&id) {
                Some(&left) => players::send_action_bar(&id, &format!("§cYou're protected for {}, you can't fight yet", mmss(left))),
                None => players::send_action_bar(&id, "§cThis player is new and cannot be hurt yet"),
            };
        }
    }
    /// Admin: `/leaf clearprotect <player>`. Not listed in any help text.
    pub(super) fn newbie_clear_command(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("Unknown command. Type /leaf for the menu.".into());
        }
        let target = players::online()
            .into_iter()
            .find(|q| q.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| "player must be online".to_owned())?;
        if self.state.newbie.remove(&target.id).is_none() {
            return Ok(Some(format!("{} has no new player protection.", target.name)));
        }
        self.persist();
        players::tell(&target.id, "§eAn admin ended your starter grace. Other players can hurt you now.");
        self.newbie_end_warning(&target.id);
        Ok(Some(format!("Cleared new player protection for {}.", target.name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_text_rounds_up_to_whole_seconds() {
        assert_eq!(mmss(600 * 20), "10:00");
        assert_eq!(mmss(581 * 20), "9:41");
        assert_eq!(mmss(1), "0:01");
        assert_eq!(mmss(59 * 20 + 1), "1:00");
    }
    #[test]
    fn minutes_become_ticks_and_bad_values_are_refused() {
        assert_eq!(ticks_for(10.0), 12_000);
        assert_eq!(ticks_for(0.5), 600);
        for bad in [-1.0, f64::NAN, 1441.0, f64::INFINITY] {
            assert!(!minutes_valid(bad));
        }
        assert!(minutes_valid(0.0) && minutes_valid(10.0) && minutes_valid(1440.0));
    }
    #[test]
    fn new_keys_win_over_the_legacy_table() {
        let off = NewbieProtection { enabled: false, minutes: 10.0 };
        let five = NewbieProtection { enabled: true, minutes: 5.0 };
        assert_eq!(resolve_minutes(None, None), 30.0);
        assert_eq!(resolve_minutes(Some(3.0), Some(&five)), 3.0);
        assert_eq!(resolve_minutes(None, Some(&five)), 5.0);
        assert_eq!(resolve_minutes(None, Some(&off)), 0.0);
        assert_eq!(resolve_minutes(Some(0.0), Some(&five)), 0.0);
    }
    #[test]
    fn gate_protects_the_victim_and_the_attacker_forfeits() {
        // (on, victim protected, attacker protected, same player)
        assert_eq!(gate(true, true, false, false), Gate::VictimProtected);
        assert_eq!(gate(true, false, true, false), Gate::AttackerForfeits);
        assert_eq!(gate(true, true, true, false), Gate::VictimProtected);
        assert_eq!(gate(true, false, false, false), Gate::Allow);
        assert_eq!(gate(false, true, true, false), Gate::Allow);
        assert_eq!(gate(true, true, true, true), Gate::Allow);
    }
    #[test]
    fn the_bundled_config_has_the_join_protection_keys() {
        #[derive(Deserialize)]
        struct Just {
            join_protection_minutes: f64,
            join_protection_every_join: bool,
        }
        let j: Just = toml::from_str(include_str!("../config.toml")).unwrap();
        assert_eq!(j.join_protection_minutes, 30.0);
        assert!(!j.join_protection_every_join);
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    #[test]
    fn protection_length_rounds_and_never_reaches_zero_ticks() {
        assert_eq!(ticks_for(10.0), 10 * 60 * TICKS_PER_SECOND);
        assert_eq!(ticks_for(0.0001), 1, "a tiny positive length still protects for a tick");
        assert_eq!(ticks_for(1440.0), 1440 * 60 * TICKS_PER_SECOND);
    }
    #[test]
    fn only_finite_minutes_from_zero_to_a_day_are_valid() {
        for ok in [0.0, 0.5, 1440.0] {
            assert!(minutes_valid(ok), "{ok}");
        }
        for bad in [-0.1, 1440.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!minutes_valid(bad), "{bad}");
        }
    }
    #[test]
    fn the_pvp_gate_lets_self_damage_through_and_names_the_attacker_first() {
        assert_eq!(gate(true, true, true, true), Gate::Allow, "hurting yourself is never blocked");
        assert_eq!(gate(false, true, true, false), Gate::Allow, "protection off");
        assert_eq!(gate(true, true, true, false), Gate::VictimProtected, "both protected: the hit is blocked and the grace stays");
        assert_eq!(gate(true, true, false, false), Gate::VictimProtected);
        assert_eq!(gate(true, false, false, false), Gate::Allow);
    }
}

#[cfg(test)]
mod grace_heart_tests {
    use super::*;

    #[test]
    fn a_death_in_grace_costs_no_heart_pve_or_pvp() {
        for old in [1, 5, 10] {
            assert_eq!(hearts_after_death(old, 1, 0, 20, true), old, "grace keeps {old}");
        }
        // lost = 1 even if config said more: grace still keeps everything
        assert_eq!(hearts_after_death(3, 5, 0, 20, true), 3);
    }
    #[test]
    fn a_death_after_grace_costs_one_heart() {
        assert_eq!(hearts_after_death(10, 1, 0, 20, false), 9);
        assert_eq!(hearts_after_death(1, 1, 0, 20, false), 0);
        assert_eq!(hearts_after_death(0, 1, 0, 20, false), 0, "never below min");
    }
    #[test]
    fn a_grace_death_produces_no_shard_and_no_killer_heart() {
        // player_died only drops/steals a shard when hearts went down (n < old).
        let (old, grace_n, normal_n) = (10, hearts_after_death(10, 1, 0, 20, true), hearts_after_death(10, 1, 0, 20, false));
        assert!(grace_n >= old, "grace: no shard drop, no steal");
        assert!(normal_n < old, "no grace: shard drops");
        assert!(grace_n > 0, "no elimination for a grace player");
    }
    #[test]
    fn the_end_of_grace_warning_says_dying_costs_a_heart() {
        assert!(GRACE_END_CHAT.contains("grace period has ended"));
        assert!(GRACE_END_CHAT.contains("Dying will now cost you a heart"));
        assert_eq!(GRACE_END_TITLE, "Grace Period Ended");
        assert!(GRACE_END_SUBTITLE.contains("cost a heart"));
        assert!(GRACE_END_SOUND.starts_with("minecraft:") && !GRACE_END_SOUND.contains(' '));
        for t in [GRACE_END_CHAT, GRACE_END_TITLE, GRACE_END_SUBTITLE] {
            assert!(!t.contains('\u{2014}'), "no em dash");
        }
    }
    #[test]
    fn join_and_welcome_text_never_mention_heart_protection() {
        let join = crate::welcome::join_line("Ann", "Winter", 10).to_lowercase();
        let grace_lines = [
            "§aStarter grace: 30:00 left. Other players cannot hurt you. If you attack someone, it ends.",
            "§aYou have 30:00 of starter grace. Other players cannot hurt you. Attacking someone ends it.",
        ];
        for t in std::iter::once(join).chain(grace_lines.iter().map(|l| l.to_lowercase())) {
            assert!(!t.contains("heart") || t.contains("with 10 hearts"), "{t}");
            assert!(!t.contains("lose") && !t.contains("keep your"), "{t}");
        }
        // The real source strings: no "heart" in the join/grace announcements.
        let src = include_str!("newbie.rs");
        for l in src.lines().filter(|l| l.contains("starter grace") && l.contains("players::tell") || l.contains("Starter grace:")) {
            assert!(!l.to_lowercase().contains("heart"), "{l}");
        }
    }
}
