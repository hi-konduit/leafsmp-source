//! Server-side anticheat that works on what is sent (new code of the Leaf lanes
//! lives here, apart from the files it hooks into). Movement violation accounting
//! lives in this module.
pub mod airborne;
pub mod caves;
use std::time::{Duration, Instant};
pub mod displacement;
pub mod fall;
pub mod flight;
pub mod impulse;
pub mod kinematics;
#[cfg(test)]
mod legal;
pub mod knockback;
pub mod phase;
pub mod speed;
pub mod timer;

/// Ticks after a teleport or a game mode change in which the client may still
/// claim a position from before it (a creative player who falls through a floor
/// built under them is moved back by the server, and a client that just left
/// creative resolves its own box again).
pub const GRACE_TICKS: u64 = 5;

/// Whether movement checks hold off: the last teleport or game mode change is
/// at most `GRACE_TICKS` ago, or the last game mode change at most `MODE_GRACE_TICKS`.
pub fn in_grace(now: u64, teleport_tick: u64, mode_tick: u64) -> bool {
    now.saturating_sub(teleport_tick) <= GRACE_TICKS
        || now.saturating_sub(mode_tick) <= MODE_GRACE_TICKS
}

/// A client that has just left creative resolves its own box again over the
/// next ticks (a headless one claimed the floor's height more than five ticks
/// after `/gamemode survival` in two api runs), so a mode change holds the
/// checks longer than a teleport.
pub const MODE_GRACE_TICKS: u64 = 20;

/// The effects that legitimately move a body off the gravity curve.
pub const VERTICAL_EFFECTS: [&str; 4] = [
    "minecraft:jump_boost",
    "minecraft:levitation",
    "minecraft:slow_falling",
    "minecraft:wind_charged",
];

/// Whether any of the ids is a vertical effect, with or without the `minecraft:` prefix.
pub fn has_vertical_effect<'a>(ids: impl IntoIterator<Item = &'a str>) -> bool {
    ids.into_iter().any(|id| {
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        VERTICAL_EFFECTS.iter().any(|v| v.strip_prefix("minecraft:") == Some(id))
    })
}

/// Position packets after such an effect ends in which it still excuses vertical motion.
pub const EFFECT_GRACE_MOVES: u32 = 20;

/// A position accepted by the server and a decaying violation count.
#[derive(Debug)]
pub struct State {
    pub last_good: [f64; 3],
    pub timer: timer::Timer,
    pub fall: fall::Fall,
    pub hover: flight::Hover,
    pub climb: kinematics::Climb,
    pub knockback: knockback::Knockback,
    pub vehicle_hover: flight::Hover,
    pub vehicle_climb: kinematics::Climb,
    pub water_walk: flight::Hover,
    /// The gravity model (fly) and the horizontal pace (speed).
    pub air: airborne::Air,
    pub pace: speed::Pace,
    /// What the server tick saw under and around the player in the last ticks.
    pub surface: Surface,
    /// Fall damage owed for a no_fall setback (the fall the setback cut short), dealt
    /// by the next server tick.
    pub pending_fall: f64,
    /// Server-sent pushes in the last seconds: legal reasons for odd movement.
    pub impulse: impulse::Impulse,
    /// The last place the player stood on a block the server could see.
    pub last_ground: [f64; 3],
    /// Moves left in which a vertical effect (jump boost, levitation, slow falling, wind charged) that just
    /// ended still excuses vertical motion: the client sees the effect end a few ticks after the server.
    pub effect_grace: u32,
    /// Where the boat the player rides last stood on water or ground.
    pub vehicle_ground: Option<[f64; 3]>,
    violations: [f64; VIOLATION_SLOTS],
    updated: [Instant; VIOLATION_SLOTS],
}

/// Violation counters: 0 collision, 1 timer, 2 click_tp, 3 phase, 4 no_fall, 5 hover,
/// 6 speed, 7 spider, 8 step, 9 elytra, 10 anti_knockback, 11 vehicle, 12 jesus, 13 fly.
const VIOLATION_SLOTS: usize = 16;
/// Check slots for [`State::violation`] added after the first thirteen.
pub const FLY: usize = 13;

/// Memory, in server ticks, of what was under and around the player. The moves arrive
/// between server ticks, so the checks read the last few ticks, not the current one.
#[derive(Debug, Default, Clone, Copy)]
pub struct Surface {
    pub slippery: u32,
    pub soul: u32,
    /// Cobweb, honey, berry bushes, powder snow around the body.
    pub slowed: u32,
    /// A boat or minecart under the feet.
    pub on_entity: u32,
    /// Blocks the client stands on that the collision probe does not see
    /// (powder snow with leather boots, scaffolding).
    pub special: u32,
}

impl Surface {
    pub const MEMORY: u32 = 10;

    /// Once per server tick with what was found this tick.
    pub fn tick(&mut self, slippery: bool, soul: bool, slowed: bool, on_entity: bool, special: bool) {
        for (slot, seen) in [
            (&mut self.slippery, slippery),
            (&mut self.soul, soul),
            (&mut self.slowed, slowed),
            (&mut self.on_entity, on_entity),
            (&mut self.special, special),
        ] {
            *slot = if seen { Self::MEMORY } else { slot.saturating_sub(1) };
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

impl State {
    pub fn new(position: [f64; 3]) -> Self {
        Self {
            last_good: position,
            timer: timer::Timer::new(Instant::now()),
            fall: fall::Fall::default(),
            hover: flight::Hover::default(),
            climb: kinematics::Climb::default(),
            knockback: knockback::Knockback::default(),
            vehicle_hover: flight::Hover::default(),
            vehicle_climb: kinematics::Climb::default(),
            water_walk: flight::Hover::default(),
            air: airborne::Air::default(),
            pace: speed::Pace::default(),
            surface: Surface::default(),
            pending_fall: 0.0,
            impulse: impulse::Impulse::default(),
            last_ground: position,
            effect_grace: 0,
            vehicle_ground: None,
            violations: [0.0; VIOLATION_SLOTS],
            updated: [Instant::now(); VIOLATION_SLOTS],
        }
    }

    pub fn accept(&mut self, position: [f64; 3]) {
        self.last_good = position;
    }

    /// Decay one violation per ten seconds, independently of server TPS.
    pub fn violation(&mut self, check: usize, now: Instant) -> f64 {
        let elapsed = now
            .checked_duration_since(self.updated[check])
            .unwrap_or(Duration::ZERO);
        self.violations[check] =
            (self.violations[check] - elapsed.as_secs_f64() / 10.0).max(0.0) + 1.0;
        self.updated[check] = now;
        self.violations[check]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_actions_and_unknown_values() {
        assert_eq!(Action::parse("setback"), Action::Setback);
        assert_eq!(Action::parse("kick"), Action::Log);
        assert_eq!(Action::parse("log"), Action::Log);
        assert_eq!(Action::parse("invalid"), Action::Log);
    }

    #[test]
    fn floodgate_uuids_never_enforce() {
        assert_eq!(Action::for_player("setback", 0x462d53c8abac0, "vanilla"), Action::Log);
        assert_eq!(Action::for_player("setback", 1_u128 << 64, "vanilla"), Action::Setback);
        assert_eq!(Action::for_player("kick", 1_u128 << 64, "vanilla"), Action::Log);
    }

    #[test]
    fn geyser_brand_never_enforces_with_an_offline_uuid() {
        // Geyser with `auth-type: offline` hands out ordinary name-hash UUIDs.
        let offline = 0x1234_5678_9abc_def0_1234_5678_9abc_def0_u128;
        assert_eq!(Action::for_player("setback", offline, "Geyser"), Action::Log);
        assert_eq!(Action::for_player("setback", offline, "geyser"), Action::Log);
        assert_eq!(Action::for_player("setback", offline, "vanilla"), Action::Setback);
        assert_eq!(Action::for_player("setback", offline, "fabric"), Action::Setback);
        assert_eq!(Action::for_player("setback", offline, "horizon"), Action::Setback);
    }

    #[test]
    fn dotted_names_never_enforce() {
        assert_eq!(Action::for_named("setback", ".Steve", 1_u128 << 64, "vanilla"), Action::Log);
        assert_eq!(Action::for_named("setback", "Steve", 1_u128 << 64, "vanilla"), Action::Setback);
    }

    #[test]
    fn fly_speed_and_no_fall_hold_bedrock_sessions_too() {
        // for_movement does not look at who the player is; the other checks still do.
        assert_eq!(Action::for_movement("setback"), Action::Setback);
        assert_eq!(Action::for_movement("kick"), Action::Setback);
        assert_eq!(Action::for_movement("log"), Action::Log);
        assert!(bedrock_session(".WackySalami", 0x9_01f8_fbb7_a998, "Geyser"));
        assert!(bedrock_session("Steve", 0x9_01f8_fbb7_a998, "vanilla"));
        assert!(!bedrock_session("wackisalami", 1_u128 << 64, "vanilla"));
        let (java, bedrock) = (Leniency::for_session(false), Leniency::for_session(true));
        assert!(bedrock.fly_tolerance > java.fly_tolerance && bedrock.speed_scale > java.speed_scale);
        assert!(!kick_threshold(11.9, java) && kick_threshold(12.0, java));
        assert!(!kick_threshold(12.0, bedrock) && kick_threshold(20.0, bedrock));
    }

    #[test]
    fn surface_memory_fades_after_ten_ticks() {
        let mut s = Surface::default();
        s.tick(true, false, false, true, false);
        assert!(s.slippery > 0 && s.on_entity > 0 && s.soul == 0);
        for _ in 0..Surface::MEMORY {
            s.tick(false, false, false, false, false);
        }
        assert_eq!((s.slippery, s.on_entity), (0, 0));
    }

    #[test]
    fn violations_decay_and_positions_are_updated() {
        let mut state = State::new([0.0; 3]);
        let now = state.updated[0];
        assert_eq!(state.violation(0, now), 1.0);
        assert_eq!(state.violation(0, now + Duration::from_secs(5)), 1.5);
        assert_eq!(state.violation(0, now + Duration::from_secs(25)), 1.0);
        state.accept([1.0, 2.0, 3.0]);
        assert_eq!(state.last_good, [1.0, 2.0, 3.0]);
    }
}

/// A session that comes from Geyser. Geyser's Java side announces the client
/// brand `Geyser` on `minecraft:brand` (`GeyserImpl.NAME`, in
/// `PluginMessageUtils.GEYSER_BRAND_DATA`), whatever its `auth-type`. A
/// Floodgate-style UUID (zero high half: the Bedrock XUID in the low half) marks
/// the Floodgate setups. Both are client-supplied or deployment-supplied
/// markers, not authentication: a cheater who spoofs the brand `Geyser` gets
/// log-only movement checks, so deployments that care should only accept
/// Geyser connections from the Geyser host (forwarding secret / firewall).
pub fn is_bedrock(uuid: u128, brand: &str) -> bool {
    uuid >> 64 == 0 || brand.eq_ignore_ascii_case("geyser")
}

/// Configured response to a check. Unknown values conservatively log only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Setback,
    Kick,
    Log,
}

impl Action {
    /// Bedrock players, via Geyser or Floodgate, never get a movement
    /// response: they move a little differently, and a false positive there
    /// is worse than a miss. See `is_bedrock`.
    pub fn for_player(value: &str, uuid: u128, brand: &str) -> Self {
        if is_bedrock(uuid, brand) { Self::Log } else { Self::parse(value) }
    }

    /// As [`Action::for_player`], and a name that starts with `.` (Floodgate's
    /// default prefix, the way Bedrock players show on a Java server) never gets a
    /// response either.
    pub fn for_named(value: &str, name: &str, uuid: u128, brand: &str) -> Self {
        if name.starts_with('.') { Self::Log } else { Self::for_player(value, uuid, brand) }
    }

    /// The response for the checks that Bedrock players are held to as well
    /// (fly, speed, no_fall): a Geyser / Floodgate player is judged by the same
    /// configured action as a Java one, with the wider tolerances of [`Leniency`]
    /// instead of a free pass. `kick` here means "setback first, kick after repeated
    /// flags" (see [`kick_threshold`]), so it parses as a setback.
    pub fn for_movement(value: &str) -> Self {
        match value {
            "setback" | "kick" => Self::Setback,
            _ => Self::Log,
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "setback" => Self::Setback,
            // A repeated diagnostic is not yet proof of cheating. Until
            // each detector has validated exemptions, never kick from it.
            "kick" => Self::Log,
            _ => Self::Log,
        }
    }
}

/// Whether this session is a Bedrock one (Floodgate name prefix, Floodgate UUID or
/// the Geyser brand). Bedrock sessions get wider tolerances, never a free pass.
pub fn bedrock_session(name: &str, uuid: u128, brand: &str) -> bool {
    name.starts_with('.') || is_bedrock(uuid, brand)
}

/// Tolerances that differ between Java and Bedrock clients. Geyser rebuilds Java
/// moves from Bedrock `PlayerAuthInput`, so positions are a little noisier (rounding,
/// folded packets, its own step-up and ground handling) but gravity and drag are the
/// vanilla ones, so only margins widen, not the model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leniency {
    /// Fly: how far above the gravity curve a move may be.
    pub fly_tolerance: f64,
    /// Speed: factor on every horizontal limit.
    pub speed_scale: f64,
    /// Violation level at which a repeat offender is kicked after the setbacks.
    pub kick_vl: f64,
}

impl Leniency {
    pub const JAVA: Self = Self { fly_tolerance: flight_tolerance(), speed_scale: 1.0, kick_vl: 12.0 };
    pub const BEDROCK: Self = Self { fly_tolerance: 0.07, speed_scale: 1.15, kick_vl: 20.0 };

    pub fn for_session(bedrock: bool) -> Self {
        if bedrock { Self::BEDROCK } else { Self::JAVA }
    }
}

const fn flight_tolerance() -> f64 {
    airborne::TOLERANCE
}

/// Whether a repeat offender with `count` decayed violations in a check is now kicked.
pub fn kick_threshold(count: f64, lenient: Leniency) -> bool {
    count >= lenient.kick_vl
}

/// One row per flag in the audit log (`/co lookup action:anticheat user:<name>`), so a
/// cheater's history outlives the server log's rotation.
pub fn audit_flag(g: &super::guest::Guest, check: &str, detail: &str, count: f64, action: Action) {
    let dim = horizon_client_render::audit::dim_index(g.dimension.trim_start_matches("minecraft:"));
    let pos = [g.position[0].floor() as i32, g.position[1].floor() as i32, g.position[2].floor() as i32];
    horizon_client_render::audit::event_for(
        g.conn,
        dim,
        "anticheat",
        pos,
        &format!("{check} {detail} vl={count:.2} action={action:?}"),
    );
}
