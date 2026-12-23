//! Hearts, 0-heart elimination and `/revive`.
//!
//! A player's bank (`state.shards`) is their hearts: `shard_start` at spawn, `shard_max` at most, and
//! `refresh()` turns every heart above or below the start into max health. A player whose bank reaches
//! `shard_min` (0) is out until someone holds a Revive Token and types `/revive <name>`.
//!
//! Host API caveat: a server mod cannot set a game mode or ban (the server-mod world has no `command`
//! import and `players` has no `set-game-mode`). So "out" is a ghost: the player is held inside the
//! locked-down spawn zone, takes and deals no damage, and does nothing the zone allows. See README.
use super::*;

/// The custom-data key of a Revive Token.
pub(super) const REVIVE_TAG: &str = "leafsmp_revive";

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Hearts {
    /// Max health points per heart above or below `shard_start` (2.0 is one vanilla heart).
    pub health_per_heart: f64,
    /// Hearts a revived player comes back with.
    pub revive_hearts: i32,
    /// `/withdraw` never leaves a player below this many hearts.
    pub withdraw_min: i32,
    /// The Spawn Guy tops a player up to this many hearts and no further.
    pub daily_cap: i32,
    /// Hours between two Spawn Guy hearts for one player.
    pub daily_hours: u64,
    /// Kills of the same victim inside the window that stop paying hearts and flag the killer.
    pub farm_flag_kills: u32,
    /// Kills of the same victim inside the window that remove the killer (until an admin pardons them).
    pub farm_ban_kills: u32,
    pub farm_window_hours: u64,
    /// A Season Shrine swap is refused this long after PvP damage.
    pub shrine_combat_seconds: u64,
    /// Blocks around a shrine block inside which the swap works.
    pub shrine_radius: f64,
    /// Minutes between two season swaps.
    pub shrine_cooldown_minutes: u64,
    /// The item a Revive Token is made of.
    pub revive_item: String,
}
impl Default for Hearts {
    fn default() -> Self {
        Self {
            health_per_heart: 2.0,
            revive_hearts: 3,
            withdraw_min: 1,
            daily_cap: 10,
            daily_hours: 24,
            farm_flag_kills: 3,
            farm_ban_kills: 5,
            farm_window_hours: 24,
            shrine_combat_seconds: 15,
            shrine_radius: 6.0,
            shrine_cooldown_minutes: 10,
            revive_item: "minecraft:heart_of_the_sea".into(),
        }
    }
}
impl Hearts {
    pub(super) fn valid(&self, shard_min: i32, shard_max: i32) -> bool {
        self.health_per_heart.is_finite()
            && self.health_per_heart > 0.0
            && (shard_min + 1..=shard_max).contains(&self.revive_hearts)
            && self.withdraw_min >= 1
            && self.withdraw_min <= shard_max
            && (1..=shard_max).contains(&self.daily_cap)
            && self.daily_hours > 0
            && self.farm_flag_kills >= 2
            && self.farm_ban_kills > self.farm_flag_kills
            && self.farm_window_hours > 0
            && self.shrine_radius.is_finite()
            && self.shrine_radius > 0.0
            && self.revive_item.contains(':')
    }
}

/// A player who is out. `farm` is set when the cause was heart farming, which a Revive Token cannot undo.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct Eliminated {
    pub name: String,
    /// Unix seconds.
    pub at: u64,
    #[serde(default)]
    pub farm: bool,
}

/// Max health the bank adds (or takes, below the start): one `health_per_heart` for each heart.
pub(super) fn health_modifier(hearts: i32, start: i32, per_heart: f64) -> f64 {
    f64::from(hearts - start) * per_heart
}

/// How many hearts `/withdraw` may take: the whole ask, or `None` when it would leave less than `min`.
pub(super) fn withdraw_allowed(have: i32, ask: u32, min: i32) -> Option<u32> {
    (ask > 0 && i64::from(have) - i64::from(ask) >= i64::from(min)).then_some(ask)
}

impl Leaf {
    pub(super) fn is_out(&self, id: &str) -> bool {
        self.state.eliminated.contains_key(id)
    }
    pub(super) fn revive_stack(&self) -> ItemStack {
        ItemStack {
            item: self.config.hearts.revive_item.clone(),
            count: 1,
            custom_name: Some("Revive Token".into()),
            lore: vec!["Hold it and type /revive <name>.".into()],
            custom_data: Some(format!("{{{REVIVE_TAG}:1b}}")),
            item_model: None,
            custom_model_data: None,
        }
    }
    /// Tell every online admin (permission level of `admin_permission_level` or more).
    pub(super) fn tell_admins(&self, text: &str) {
        for p in players::online() {
            if self.is_admin(&p.id) {
                players::tell(&p.id, text);
            }
        }
    }
    /// Take a player out. Idempotent. The caller saves.
    pub(super) fn eliminate(&mut self, id: &str, name: &str, farm: bool) {
        if self.is_out(id) {
            return;
        }
        let at = level::unix_seconds();
        self.state.eliminated.insert(id.to_owned(), Eliminated { name: name.to_owned(), at, farm });
        self.state.shards.insert(id.to_owned(), self.config.shard_min);
        if farm {
            players::broadcast(&format!("{name} was removed for farming hearts."));
        } else {
            players::broadcast(&format!("{name} ran out of hearts."));
        }
        if farm {
            self.ghost_message(id);
        }
    }
    /// Keep an online player who is out inside the spawn zone. Once a second and on join.
    pub(super) fn ghost_hold(&self, p: &Player) {
        let z = &self.config.spawn_zone;
        if !should_ghost_hold(self.is_out(&p.id), z, &p.dimension, p.x, p.y, p.z) {
            return;
        }
        let [x, y, zz, yaw] = z.spawn;
        players::teleport(&p.id, &z.dimension, x, y, zz, Some(yaw as f32), Some(0.0));
    }
    pub(super) fn ghost_message(&self, id: &str) {
        let rec = self.state.eliminated.get(id);
        let text = if rec.is_some_and(|r| r.farm) {
            "You were removed for farming hearts. Talk to an admin if that is a mistake."
        } else {
            "You are out of hearts. Someone with a Revive Token can bring you back."
        };
        players::tell(id, text);
    }
    /// Once a second: hold every online ghost at spawn.
    pub(super) fn eliminate_second(&self) {
        if self.state.eliminated.is_empty() {
            return;
        }
        for p in players::online() {
            if self.is_out(&p.id) {
                self.ghost_hold(&p);
            }
        }
    }
    /// Bring a player back with `revive_hearts`. The caller saves.
    fn revive_now(&mut self, id: &str) {
        self.state.eliminated.remove(id);
        self.state.shards.insert(id.to_owned(), self.config.hearts.revive_hearts);
        if let Some(p) = players::online().into_iter().find(|q| q.id == id) {
            self.refresh(&p);
            players::tell(&p.id, &format!("You are back with {} hearts.", self.config.hearts.revive_hearts));
        }
    }
    fn find_out(&self, name: &str) -> Option<(String, Eliminated)> {
        self.state
            .eliminated
            .iter()
            .find(|(_, e)| e.name.eq_ignore_ascii_case(name))
            .map(|(id, e)| (id.clone(), e.clone()))
    }
    /// `/revive <name>`: spend one Revive Token held in the main hand.
    pub(super) fn revive_command(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("usage: /revive <name>".into());
        }
        if self.is_out(&p.id) {
            return Err("You are out. Someone else has to revive you.".into());
        }
        let (id, rec) = self.find_out(name).ok_or_else(|| format!("{name} is not out."))?;
        if rec.farm {
            return Err("That player was removed for farming. Only an admin can undo it.".into());
        }
        let selected = players::selected_slot(&p.id).ok_or_else(|| "Could not read your main hand.".to_owned())?;
        let slot = InventorySlot::Main(selected);
        let mut stack = players::get_slot(&p.id, slot)
            .filter(|s| s.custom_data.as_deref().and_then(|t| scalar(t, REVIVE_TAG)) == Some("1b"))
            .ok_or_else(|| "Hold a Revive Token in your main hand.".to_owned())?;
        stack.count -= 1;
        if !players::set_slot(&p.id, slot, (stack.count > 0).then_some(&stack)) {
            return Err("Could not take the Revive Token.".into());
        }
        self.revive_now(&id);
        self.persist();
        players::broadcast(&format!("{} brought {} back.", p.name, rec.name));
        Ok(None)
    }
    /// Admin: `/leaf pardon <name>` revives without a token and also clears a farming removal.
    pub(super) fn pardon_command(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can do that".into());
        }
        let (id, rec) = self.find_out(name).ok_or_else(|| format!("{name} is not out."))?;
        self.state.kills.retain(|k, _| !k.starts_with(&format!("{id}|")));
        self.revive_now(&id);
        self.persist();
        Ok(Some(format!("{} is back.", rec.name)))
    }
    /// Admin: `/leaf reviveitem [player]` hands out a Revive Token.
    pub(super) fn revive_item_command(&mut self, p: &Player, name: Option<&str>) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can do that".into());
        }
        let target = match name {
            Some(n) => players::online().into_iter().find(|q| q.name.eq_ignore_ascii_case(n)).ok_or("player must be online")?,
            None => p.clone(),
        };
        players::give_item(&target.id, &self.revive_stack());
        Ok(Some(format!("Gave a Revive Token to {}.", target.name)))
    }
    /// Who is out, for admins.
    pub(super) fn out_list(&self) -> String {
        if self.state.eliminated.is_empty() {
            return "Nobody is out.".into();
        }
        self.state
            .eliminated
            .values()
            .map(|e| format!("{}{}", e.name, if e.farm { " (farming)" } else { "" }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Pure decision for `ghost_hold`: only a player who is out, with the spawn zone
/// enabled, and standing outside it, is moved. Anyone else must never be teleported.
pub(super) fn should_ghost_hold(is_out: bool, z: &spawnzone::SpawnZone, dim: &str, x: f64, y: f64, z_pos: f64) -> bool {
    is_out && z.enabled && !z.contains(dim, x, y, z_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_heart_is_one_health_unit_in_both_directions() {
        assert_eq!(health_modifier(10, 10, 2.0), 0.0);
        assert_eq!(health_modifier(11, 10, 2.0), 2.0);
        assert_eq!(health_modifier(20, 10, 2.0), 20.0);
        assert_eq!(health_modifier(1, 10, 2.0), -18.0);
        assert_eq!(health_modifier(0, 10, 2.0), -20.0);
    }
    #[test]
    fn withdraw_always_leaves_the_floor() {
        assert_eq!(withdraw_allowed(10, 3, 1), Some(3));
        assert_eq!(withdraw_allowed(10, 9, 1), Some(9));
        assert_eq!(withdraw_allowed(10, 10, 1), None, "that would leave 0 hearts");
        assert_eq!(withdraw_allowed(1, 1, 1), None);
        assert_eq!(withdraw_allowed(5, 0, 1), None);
        assert_eq!(withdraw_allowed(i32::MIN, 1, 1), None);
    }
    #[test]
    fn the_default_hearts_table_is_valid_and_bad_ones_are_not() {
        assert!(Hearts::default().valid(0, 20));
        let mut h = Hearts::default();
        h.revive_hearts = 0;
        assert!(!h.valid(0, 20), "a revived player must have at least one heart");
        let mut h = Hearts::default();
        h.farm_ban_kills = h.farm_flag_kills;
        assert!(!h.valid(0, 20));
        let mut h = Hearts::default();
        h.daily_cap = 21;
        assert!(!h.valid(0, 20));
        let mut h = Hearts::default();
        h.withdraw_min = 0;
        assert!(!h.valid(0, 20), "withdraw must keep at least one heart");
    }
    #[test]
    fn old_state_without_the_new_fields_still_loads() {
        let s: State = serde_json::from_str(r#"{"shards":{"a":3},"gems":{}}"#).unwrap();
        assert!(s.eliminated.is_empty() && s.daily.is_empty() && s.outstanding.is_empty() && s.spawn_guy.is_none());
    }
    #[test]
    fn an_elimination_record_round_trips() {
        let e = Eliminated { name: "Ann".into(), at: 5, farm: true };
        let back: Eliminated = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        let old: Eliminated = serde_json::from_str(r#"{"name":"Bo","at":1}"#).unwrap();
        assert!(!old.farm);
    }
    #[test]
    fn ghost_hold_never_moves_a_player_who_is_not_out() {
        let z = spawnzone::SpawnZone::default();
        assert!(!should_ghost_hold(false, &z, "minecraft:overworld", 349.0, 77.0, 218.0));
        assert!(!should_ghost_hold(false, &z, "minecraft:overworld", -5.5, 63.0, -5.5));
    }
    #[test]
    fn ghost_hold_moves_an_out_player_who_is_outside_the_zone() {
        let z = spawnzone::SpawnZone::default();
        assert!(should_ghost_hold(true, &z, "minecraft:overworld", 349.0, 77.0, 218.0));
        assert!(should_ghost_hold(true, &z, "minecraft:overworld", -5.5, 63.0, -5.5));
        assert!(should_ghost_hold(true, &z, "minecraft:the_nether", -15.5, 71.0, -39.5));
    }
    #[test]
    fn ghost_hold_leaves_an_out_player_already_inside_the_zone() {
        let z = spawnzone::SpawnZone::default();
        assert!(!should_ghost_hold(true, &z, "minecraft:overworld", -15.5, 71.0, -39.5));
    }
    #[test]
    fn ghost_hold_does_nothing_when_the_zone_is_disabled() {
        let mut z = spawnzone::SpawnZone::default();
        z.enabled = false;
        assert!(!should_ghost_hold(true, &z, "minecraft:overworld", 349.0, 77.0, 218.0));
        assert!(!should_ghost_hold(false, &z, "minecraft:overworld", 349.0, 77.0, 218.0));
    }
}
