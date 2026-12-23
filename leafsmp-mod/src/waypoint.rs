//! Admin-defined named waypoints for `/warp`. Saved as one storage value
//! (`waypoints.json` in the mod's data folder), so they survive restarts.
use super::*;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Waypoint {
    pub dimension: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Waypoints {
    /// Public waypoints, set by operators.
    pub points: BTreeMap<String, Waypoint>,
    /// Personal waypoints per player UUID; private to their owner.
    #[serde(default)]
    pub personal: BTreeMap<String, BTreeMap<String, Waypoint>>,
}

const MAX_WAYPOINTS: usize = 200;

/// A waypoint name: 1 to 32 of a-z, 0-9, `_` or `-`, case-insensitive. Returns the stored form.
pub(super) fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || name.len() > 32 {
        return Err("A waypoint name is 1 to 32 characters.".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("Waypoint names use letters, digits, _ and - only.".into());
    }
    Ok(name)
}

impl Waypoints {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }
    pub(super) fn set(&mut self, name: &str, at: Waypoint) -> Result<String, String> {
        let name = clean_name(name)?;
        if !self.points.contains_key(&name) && self.points.len() >= MAX_WAYPOINTS {
            return Err(format!("At most {MAX_WAYPOINTS} waypoints."));
        }
        self.points.insert(name.clone(), at);
        Ok(name)
    }
    pub(super) fn del(&mut self, name: &str) -> Result<String, String> {
        let name = clean_name(name)?;
        self.points
            .remove(&name)
            .map(|_| name.clone())
            .ok_or_else(|| format!("No waypoint called {name}."))
    }
    /// Personal first, then public.
    pub(super) fn resolve(&self, owner: &str, name: &str) -> Option<(&Waypoint, bool)> {
        let name = name.trim().to_ascii_lowercase();
        self.personal
            .get(owner)
            .and_then(|m| m.get(&name))
            .map(|w| (w, true))
            .or_else(|| self.points.get(&name).map(|w| (w, false)))
    }
    /// Add (or move) one of `owner`'s waypoints. `levels` is what they have, `cost` what it
    /// takes; nothing changes unless this returns Ok. The caller then takes the levels.
    pub(super) fn set_personal(
        &mut self,
        owner: &str,
        name: &str,
        at: Waypoint,
        levels: u32,
        cost: u32,
        cap: usize,
    ) -> Result<String, String> {
        let name = clean_name(name)?;
        if levels < cost {
            return Err(format!(
                "A personal waypoint costs {cost} levels. You have {levels}."
            ));
        }
        let mine = self.personal.entry(owner.to_owned()).or_default();
        if !mine.contains_key(&name) && mine.len() >= cap {
            return Err(format!("You already have {cap} waypoints. Delete one first."));
        }
        mine.insert(name.clone(), at);
        Ok(name)
    }
    /// Delete one of `owner`'s waypoints (no refund).
    pub(super) fn del_personal(&mut self, owner: &str, name: &str) -> Result<String, String> {
        let name = clean_name(name)?;
        let mine = self.personal.get_mut(owner);
        match mine.and_then(|m| m.remove(&name)) {
            Some(_) => Ok(name),
            None => Err(format!("You have no waypoint called {name}.")),
        }
    }
    pub(super) fn list_text(&self, owner: &str) -> String {
        let mine: Vec<&str> = self
            .personal
            .get(owner)
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let public: Vec<&str> = self.points.keys().map(String::as_str).collect();
        if mine.is_empty() && public.is_empty() {
            return "There are no waypoints yet.".into();
        }
        let show = |v: &[&str]| if v.is_empty() { "none".to_owned() } else { v.join(", ") };
        format!(
            "Your waypoints ({}): {}. Public ({}): {}. Use /warp <name>.",
            mine.len(),
            show(&mine),
            public.len(),
            show(&public)
        )
    }
}

impl Leaf {
    pub(super) fn load_waypoints() -> Waypoints {
        match storage::get("waypoints.json") {
            None => Waypoints::default(),
            Some(bytes) => Waypoints::parse(&bytes).unwrap_or_else(|_| {
                // Keep the unreadable file for the owner; start empty rather than refuse to run.
                let _ = storage::set("waypoints.json.corrupt", &bytes);
                Waypoints::default()
            }),
        }
    }
    fn save_waypoints(&self) -> Result<(), String> {
        storage::set(
            "waypoints.json",
            &serde_json::to_vec(&self.waypoints).map_err(|e| e.to_string())?,
        )
    }
    pub(super) fn waypoint_command(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let words: Vec<&str> = args.split_whitespace().collect();
        let admin = self.is_admin(&p.id);
        let here = || Waypoint {
            dimension: p.dimension.clone(),
            x: p.x,
            y: p.y,
            z: p.z,
            yaw: 0.0,
            pitch: 0.0,
        };
        match words.as_slice() {
            ["set", name] => {
                let cfg = &self.config.teleport;
                let (cost, cap) = (cfg.waypoint_cost, cfg.max_personal_waypoints as usize);
                let levels = Self::tp_levels_of(&p.id);
                let name = self
                    .waypoints
                    .set_personal(&p.id, name, here(), levels, cost, cap)?;
                if let Err(e) = self.save_waypoints() {
                    // Do not charge for a waypoint that was not saved.
                    let _ = self.waypoints.del_personal(&p.id, &name);
                    return Err(e);
                }
                if cost > 0 {
                    players::add_xp_levels(&p.id, -(cost as i32));
                }
                Ok(Some(format!("Waypoint {name} set at your feet for {cost} levels.")))
            }
            ["del" | "delete" | "remove", name] => {
                let name = self.waypoints.del_personal(&p.id, name)?;
                self.save_waypoints()?;
                Ok(Some(format!("Waypoint {name} deleted (no refund).")))
            }
            ["setpublic", name] if admin => {
                let name = self.waypoints.set(name, here())?;
                self.save_waypoints()?;
                Ok(Some(format!("Public waypoint {name} set at your feet.")))
            }
            ["delpublic", name] if admin => {
                let name = self.waypoints.del(name)?;
                self.save_waypoints()?;
                Ok(Some(format!("Public waypoint {name} deleted.")))
            }
            ["setpublic" | "delpublic", ..] => Err("Only operators can change public waypoints.".into()),
            ["list"] => Ok(Some(self.waypoints.list_text(&p.id))),
            _ => Err("usage: /waypoint set <name> (costs levels) | del <name> | setpublic <name> | delpublic <name> (operators); /waypoints lists".into()),
        }
    }
    pub(super) fn warp_command(&mut self, p: &Player, name: &str) -> Result<Option<String>, String> {
        if name.is_empty() {
            return Ok(Some(self.waypoints.list_text(&p.id)));
        }
        if name.trim().eq_ignore_ascii_case("spawn") {
            return self.warp_spawn(p);
        }
        let Some((point, _)) = self.waypoints.resolve(&p.id, name) else {
            return Err(format!("No waypoint called {name}. {}", self.waypoints.list_text(&p.id)));
        };
        let point = point.clone();
        self.tp_warp(p, name.trim().to_ascii_lowercase(), point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Waypoint {
        Waypoint { dimension: "minecraft:overworld".into(), x: 1.0, y: 64.0, z: -3.5, yaw: 0.0, pitch: 0.0 }
    }

    #[test]
    fn names_are_lowercased_and_validated() {
        assert_eq!(clean_name(" Spawn_1 "), Ok("spawn_1".into()));
        assert!(clean_name("").is_err());
        assert!(clean_name("a b").is_err());
        assert!(clean_name("../x").is_err());
        assert!(clean_name(&"a".repeat(33)).is_err());
    }

    #[test]
    fn set_get_del_round_trip_through_json() {
        let mut w = Waypoints::default();
        assert_eq!(w.set("Market", here()), Ok("market".into()));
        assert_eq!(w.points.get("market"), Some(&here()));
        let back = Waypoints::parse(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(back, w);
        assert_eq!(w.del("market"), Ok("market".into()));
        assert!(w.del("market").is_err());
        assert!(!w.points.contains_key("market"));
    }

    #[test]
    fn public_list_names_every_waypoint_and_the_count_is_capped() {
        let mut w = Waypoints::default();
        assert!(w.list_text("me").contains("no waypoints"));
        w.set("b", here()).unwrap();
        w.set("a", here()).unwrap();
        assert!(w.list_text("me").contains("Public (2): a, b"));
        for i in 0..MAX_WAYPOINTS {
            let _ = w.set(&format!("w{i}"), here());
        }
        assert_eq!(w.points.len(), MAX_WAYPOINTS);
        assert!(w.set("one-more", here()).is_err());
        assert!(w.set("a", here()).is_ok());
    }

    #[test]
    fn a_personal_waypoint_needs_the_levels_and_changes_nothing_without_them() {
        let mut w = Waypoints::default();
        let r = w.set_personal("u1", "home", here(), 9, 10, 10);
        assert!(r.unwrap_err().contains("costs 10 levels. You have 9"));
        assert!(w.personal.get("u1").is_none_or(|m| m.is_empty()));
        assert_eq!(w.set_personal("u1", "Home", here(), 10, 10, 10), Ok("home".into()));
    }

    #[test]
    fn personal_waypoints_cap_at_ten_per_player_but_moving_one_is_allowed() {
        let mut w = Waypoints::default();
        for i in 0..10 {
            w.set_personal("u1", &format!("p{i}"), here(), 10, 10, 10).unwrap();
        }
        let r = w.set_personal("u1", "p10", here(), 99, 10, 10);
        assert!(r.unwrap_err().contains("already have 10"));
        assert!(w.set_personal("u1", "p3", here(), 10, 10, 10).is_ok());
        assert_eq!(w.personal["u1"].len(), 10);
        // The cap is per player.
        assert!(w.set_personal("u2", "p10", here(), 10, 10, 10).is_ok());
    }

    #[test]
    fn personal_waypoints_are_private_and_win_over_public_ones() {
        let mut w = Waypoints::default();
        let mine = Waypoint { x: 5.0, ..here() };
        w.set("base", here()).unwrap();
        w.set_personal("u1", "base", mine.clone(), 10, 10, 10).unwrap();
        w.set_personal("u1", "secret", here(), 10, 10, 10).unwrap();
        assert_eq!(w.resolve("u1", "BASE"), Some((&mine, true)));
        assert_eq!(w.resolve("u2", "base"), Some((&here(), false)));
        assert!(w.resolve("u2", "secret").is_none());
        let t = w.list_text("u2");
        assert!(!t.contains("secret"));
        assert!(w.list_text("u1").contains("Your waypoints (2): base, secret"));
    }

    #[test]
    fn deleting_a_personal_waypoint_only_touches_the_owners_own() {
        let mut w = Waypoints::default();
        w.set("base", here()).unwrap();
        w.set_personal("u1", "mine", here(), 10, 10, 10).unwrap();
        assert!(w.del_personal("u2", "mine").is_err());
        assert!(w.del_personal("u1", "base").is_err());
        assert_eq!(w.del_personal("u1", "mine"), Ok("mine".into()));
        assert!(w.points.contains_key("base"));
    }

    #[test]
    fn old_files_without_personal_waypoints_still_load() {
        let w = Waypoints::parse(br#"{"points":{}}"#).unwrap();
        assert!(w.personal.is_empty());
    }

    #[test]
    fn corrupt_files_do_not_parse() {
        assert!(Waypoints::parse(b"{nope").is_err());
    }
}
