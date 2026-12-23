//! Season Shrines: hidden blocks the admins mark. Right-click one, pick a season, and you are that
//! season now. Only out of combat, and only once every `shrine_cooldown_minutes`.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct Shrine {
    pub dimension: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Ticks since the player's last PvP damage are at least `quiet_ticks`.
pub(super) fn out_of_combat(last: Option<u64>, now: u64, quiet_ticks: u64) -> bool {
    last.is_none_or(|l| now >= l.saturating_add(quiet_ticks))
}

impl Leaf {
    pub(super) fn shrine_at(&self, dimension: &str, pos: BlockPos) -> bool {
        self.state.shrines.iter().any(|s| s.dimension == dimension && s.x == pos.x && s.y == pos.y && s.z == pos.z)
    }
    fn near_shrine(&self, p: &Player) -> bool {
        let r2 = self.config.hearts.shrine_radius.powi(2);
        self.state.shrines.iter().any(|s| {
            s.dimension == p.dimension
                && (f64::from(s.x) + 0.5 - p.x).powi(2) + (f64::from(s.y) + 0.5 - p.y).powi(2) + (f64::from(s.z) + 0.5 - p.z).powi(2) <= r2
        })
    }
    /// Right-click on a block: opens the shrine menu when it is a shrine. True cancels the click.
    pub(super) fn shrine_click(&self, p: &Player, hand: &str, pos: BlockPos) -> bool {
        if !self.shrine_at(&p.dimension, pos) {
            return false;
        }
        if hand == "main" {
            let _ = self.menu(p, "shrine");
        }
        true
    }
    /// Note PvP damage to both sides, for the out-of-combat rule.
    pub(super) fn combat_mark(&mut self, a: &str, b: &str) {
        self.last_combat.insert(a.to_owned(), self.now);
        self.last_combat.insert(b.to_owned(), self.now);
    }
    /// `/leaf season <name>`.
    pub(super) fn shrine_swap(&mut self, p: &Player, season: &str) -> Result<Option<String>, String> {
        if !SEASONS.contains(&season) {
            return Err("There is no such season.".into());
        }
        if !self.near_shrine(p) {
            return Err("You have to be at a Season Shrine.".into());
        }
        let quiet = self.config.hearts.shrine_combat_seconds * TICKS_PER_SECOND;
        if !out_of_combat(self.last_combat.get(&p.id).copied(), self.now, quiet) {
            return Err("Not in the middle of a fight.".into());
        }
        if self.season(&p.id) == season {
            return Err(format!("You are already {}.", title(season)));
        }
        let key = format!("{}:shrine", p.id);
        let left = self.remaining_cooldown(&key);
        if left > 0 {
            return Err(format!("The shrine needs {} more to settle.", span(left)));
        }
        self.cooldowns.insert(key, self.now + self.config.hearts.shrine_cooldown_minutes * 60 * TICKS_PER_SECOND);
        self.state.seasons.insert(p.id.clone(), season.to_owned());
        self.persist();
        self.refresh(p);
        Ok(Some(format!("You are {} now.", title(season))))
    }
    /// Admin: `/leaf shrine add|remove|list`.
    pub(super) fn shrine_admin(&mut self, p: &Player, what: &str) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can do that".into());
        }
        let here = Shrine { dimension: p.dimension.clone(), x: p.x.floor() as i32, y: p.y.floor() as i32 - 1, z: p.z.floor() as i32 };
        match what {
            "add" => {
                if !self.state.shrines.contains(&here) {
                    self.state.shrines.push(here.clone());
                    self.persist();
                }
                Ok(Some(format!("Shrine is the block under you: {} {} {}.", here.x, here.y, here.z)))
            }
            "remove" => {
                let before = self.state.shrines.len();
                self.state.shrines.retain(|s| *s != here);
                self.persist();
                Ok(Some(if before == self.state.shrines.len() { "No shrine under you.".into() } else { "Shrine removed.".into() }))
            }
            "list" => Ok(Some(
                self.state.shrines.iter().map(|s| format!("{} {} {} {}", s.dimension, s.x, s.y, s.z)).collect::<Vec<_>>().join("\n"),
            )),
            _ => Err("usage: /leaf shrine add|remove|list".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swap_needs_a_quiet_stretch_after_pvp() {
        assert!(out_of_combat(None, 100, 300));
        assert!(!out_of_combat(Some(90), 100, 300));
        assert!(out_of_combat(Some(90), 390, 300));
        assert!(!out_of_combat(Some(u64::MAX), 5, 300), "a clock that wrapped counts as still in combat");
    }
}
