//! The Leaf SMP Guy at spawn: once every 24 hours a player below the cap talks to him for one heart.
//!
//! The cap is `hearts.daily_cap` (10) and it counts hearts the player withdrew and still holds as
//! theirs (`state.outstanding`). Withdrawing hearts to dip below the cap therefore never makes a
//! player eligible: bank + withdrawn must be under the cap, which only deaths can cause.
use super::*;

/// Where the Guy stands and which mob he is.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct Guy {
    pub uuid: String,
    pub dimension: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Why a player cannot take the heart now, or `Ok` when they can.
#[derive(Debug, PartialEq)]
pub(super) enum Claim {
    Ok,
    Out,
    AtCap,
    /// Bank plus withdrawn hearts already reach the cap.
    Withdrew,
    /// Seconds until the next heart.
    Wait(u64),
}
/// Pure rule of the daily heart. `last` is the unix time of the last claim, if any.
pub(super) fn claim_check(out: bool, bank: i32, withdrawn: u32, cap: i32, now: u64, last: Option<u64>, hours: u64) -> Claim {
    if out {
        return Claim::Out;
    }
    if bank >= cap {
        return Claim::AtCap;
    }
    if i64::from(bank) + i64::from(withdrawn) >= i64::from(cap) {
        return Claim::Withdrew;
    }
    if let Some(last) = last {
        let ready = last.saturating_add(hours.saturating_mul(3600));
        if now < ready {
            return Claim::Wait(ready - now);
        }
    }
    Claim::Ok
}

impl Leaf {
    /// Hearts a player withdrew and has not eaten back.
    pub(super) fn withdrawn(&self, id: &str) -> u32 {
        self.state.outstanding.get(id).copied().unwrap_or(0)
    }
    /// `/leaf daily` and the Guy's right-click: take today's heart.
    pub(super) fn guy_claim(&mut self, p: &Player) -> Result<String, String> {
        let cap = self.config.hearts.daily_cap;
        let bank = self.shards(&p.id);
        let now = level::unix_seconds();
        match claim_check(self.is_out(&p.id), bank, self.withdrawn(&p.id), cap, now, self.state.daily.get(&p.id).copied(), self.config.hearts.daily_hours) {
            Claim::Ok => {}
            Claim::Out => return Err("Only a Revive Token brings you back.".into()),
            Claim::AtCap => return Err(format!("You already have {cap} hearts. Come back after you lose some.")),
            Claim::Withdrew => {
                return Err("Hearts you took out with /withdraw still count as yours. Eat them first.".into());
            }
            Claim::Wait(s) => return Err(format!("Come back in {}.", span(s))),
        }
        self.state.shards.insert(p.id.clone(), bank + 1);
        self.state.daily.insert(p.id.clone(), now);
        self.persist();
        self.refresh(p);
        Ok(format!("Here, one heart. You have {}/{cap}.", bank + 1))
    }
    /// A right-click on a mob. True when it was the Guy (the vanilla trade is cancelled).
    pub(super) fn guy_interact(&mut self, p: &Player, mob: u32, hand: &str) -> bool {
        let Some(guy) = self.state.spawn_guy.as_ref() else { return false };
        if players::mob_uuid(mob).as_deref() != Some(guy.uuid.as_str()) {
            return false;
        }
        if hand == "main" {
            let (Ok(text) | Err(text)) = self.guy_claim(p);
            players::tell(&p.id, &format!("Leaf SMP Guy: {text}"));
        }
        true
    }
    /// Admin: `/leaf spawnguy` places the Guy where the admin stands (a villager that never moves).
    pub(super) fn spawn_guy_command(&mut self, p: &Player) -> Result<Option<String>, String> {
        if !self.is_admin(&p.id) {
            return Err("only admins can do that".into());
        }
        // The host's spawn-mob needs a UUID in the data (without one it returns none): give him a fresh one.
        let mut rng = temples::rules::Rng(level::unix_seconds() ^ p.x.to_bits() ^ p.y.to_bits().rotate_left(21) ^ p.z.to_bits().rotate_left(42));
        let [a, b, c, d] = temples::rules::uuid_ints(&mut rng);
        let snbt = format!(r#"{{id:"minecraft:villager",UUID:[I;{a},{b},{c},{d}],CustomName:{{text:"Leaf SMP Guy"}},CustomNameVisible:1b,NoAI:1b,Invulnerable:1b,Silent:1b,PersistenceRequired:1b,VillagerData:{{type:"minecraft:plains",profession:"minecraft:cartographer",level:2}}}}"#);
        let uuid = players::spawn_mob(&p.dimension, p.x, p.y, p.z, &snbt).ok_or("Could not place him here.")?;
        self.state.spawn_guy = Some(Guy { uuid, dimension: p.dimension.clone(), x: p.x, y: p.y, z: p.z });
        self.persist();
        Ok(Some("The Leaf SMP Guy is here. If an old one stands somewhere else, kill that one.".into()))
    }
    /// `/leaf daily` for clients that cannot right-click him: only close to where he stands.
    pub(super) fn daily_command(&mut self, p: &Player) -> Result<Option<String>, String> {
        let near = self.state.spawn_guy.as_ref().is_some_and(|g| {
            g.dimension == p.dimension && (g.x - p.x).powi(2) + (g.y - p.y).powi(2) + (g.z - p.z).powi(2) <= 64.0
        });
        if !near {
            return Err("Walk up to the Leaf SMP Guy at spawn.".into());
        }
        self.guy_claim(p).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAY: u64 = 86_400;

    #[test]
    fn a_player_below_ten_with_nothing_withdrawn_can_claim() {
        assert_eq!(claim_check(false, 4, 0, 10, 1_000_000, None, 24), Claim::Ok);
        assert_eq!(claim_check(false, 9, 0, 10, 1_000_000, Some(1_000_000 - DAY), 24), Claim::Ok);
    }
    #[test]
    fn the_heart_stops_at_the_cap() {
        assert_eq!(claim_check(false, 10, 0, 10, 5, None, 24), Claim::AtCap);
        assert_eq!(claim_check(false, 14, 0, 10, 5, None, 24), Claim::AtCap);
    }
    #[test]
    fn once_per_day() {
        assert_eq!(claim_check(false, 4, 0, 10, 1000 + 60, Some(1000), 24), Claim::Wait(DAY - 60));
        assert_eq!(claim_check(false, 4, 0, 10, 1000 + DAY, Some(1000), 24), Claim::Ok);
    }
    #[test]
    fn withdrawing_hearts_never_makes_a_player_eligible() {
        // 10 hearts, withdraw 6: bank 4, six items outside. Total is still 10.
        assert_eq!(claim_check(false, 4, 6, 10, 5, None, 24), Claim::Withdrew);
        // Died down to 3 with 2 still withdrawn: total 5, so the Guy helps.
        assert_eq!(claim_check(false, 3, 2, 10, 5, None, 24), Claim::Ok);
        // Total 10 exactly is not below the cap.
        assert_eq!(claim_check(false, 8, 2, 10, 5, None, 24), Claim::Withdrew);
    }
    #[test]
    fn a_player_who_is_out_gets_nothing() {
        assert_eq!(claim_check(true, 0, 0, 10, 5, None, 24), Claim::Out);
    }
    #[test]
    fn extreme_numbers_do_not_overflow() {
        assert_eq!(claim_check(false, i32::MAX, u32::MAX, 10, u64::MAX, Some(u64::MAX), u64::MAX), Claim::AtCap);
        assert_eq!(claim_check(false, 0, u32::MAX, 10, 0, Some(u64::MAX), u64::MAX), Claim::Withdrew);
    }
}
