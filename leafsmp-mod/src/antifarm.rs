//! Simple heart-farm guard. Every player-on-player kill is counted per (killer, victim) pair inside a
//! rolling window. The `farm_flag_kills`-th kill stops paying hearts and tells the admins; the
//! `farm_ban_kills`-th removes the killer (out, no Revive Token works) until an admin runs
//! `/leaf pardon`. The older `shard_drop_allowed` rule (new accounts and a per-pair cooldown) stays.
//!
//! Host API caveat: a server mod cannot ban an account, so "remove" is the same ghost state as 0 hearts.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct KillRec {
    pub count: u32,
    /// Unix seconds of the first kill in this window.
    pub since: u64,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Farm {
    Clean,
    Flagged,
    Banned,
}
/// Pure verdict for the `count`-th kill of one victim by one killer.
pub(super) fn verdict(count: u32, flag: u32, ban: u32) -> Farm {
    if count >= ban {
        Farm::Banned
    } else if count >= flag {
        Farm::Flagged
    } else {
        Farm::Clean
    }
}

impl Leaf {
    /// Count a death caused by a player. Returns the verdict for this kill.
    pub(super) fn farm_kill(&mut self, victim: &Player, killer: Option<&Killer>) -> Farm {
        let Some(kid) = killer.and_then(|k| k.player_id.as_deref()) else { return Farm::Clean };
        if kid == victim.id {
            return Farm::Clean;
        }
        let h = &self.config.hearts;
        let (flag, ban, window) = (h.farm_flag_kills, h.farm_ban_kills, h.farm_window_hours.saturating_mul(3600));
        let now = level::unix_seconds();
        self.state.kills.retain(|_, r| now < r.since.saturating_add(window));
        let rec = self.state.kills.entry(format!("{kid}|{}", victim.id)).or_insert(KillRec { count: 0, since: now });
        rec.count = rec.count.saturating_add(1);
        let count = rec.count;
        let verdict = verdict(count, flag, ban);
        if verdict != Farm::Clean {
            let name = killer.map(|k| k.name.clone()).unwrap_or_default();
            let note = format!("[Leaf] {name} killed {} {count} times in {}h.", victim.name, self.config.hearts.farm_window_hours);
            horizon_mod_sdk::warn(&note);
            self.tell_admins(&note);
        }
        verdict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_kills_are_clean_then_flagged_then_banned() {
        assert_eq!(verdict(1, 3, 5), Farm::Clean);
        assert_eq!(verdict(2, 3, 5), Farm::Clean);
        assert_eq!(verdict(3, 3, 5), Farm::Flagged);
        assert_eq!(verdict(4, 3, 5), Farm::Flagged);
        assert_eq!(verdict(5, 3, 5), Farm::Banned);
        assert_eq!(verdict(u32::MAX, 3, 5), Farm::Banned);
    }
}
