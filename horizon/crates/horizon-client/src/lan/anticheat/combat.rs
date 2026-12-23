//! Combat anticheat (Leaf L18): reach and hitboxes against the target's lagged
//! position, line of sight, view cone, one target per client tick, busy hands,
//! server-side criticals, and rate limits for crystals, anchors, beds and
//! inventory clicks. Everything here is plain data and functions so it is unit
//! tested without a world; `game/lan_combat.rs` feeds it the world.
//!
//! Every check has a response, set under `[properties]` in `server.toml` as
//! `horizon-anticheat-<key>` (see [`Check::key`]): `off`, `log` (count and log,
//! change nothing) or `cancel` (drop the action, never kick). A Bedrock (Floodgate)
//! session never gets more than `log`: none of these checks is tested with
//! Geyser. A legal player must never lose a hit, so every tolerance leans lenient.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// A box as (min, max).
pub type Bounds = ([f64; 3], [f64; 3]);

/// What a check does when it trips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Off,
    Log,
    Cancel,
}

impl Response {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" | "false" => Some(Self::Off),
            "log" => Some(Self::Log),
            // "setback" is what the movement checks call it; for an action it is the same.
            "cancel" | "setback" | "true" => Some(Self::Cancel),
            _ => None,
        }
    }
    fn code(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Log => 1,
            Self::Cancel => 2,
        }
    }
    fn from_code(code: u8) -> Option<Self> {
        [Self::Off, Self::Log, Self::Cancel].get(usize::from(code)).copied()
    }
    /// Floodgate forwards Bedrock XUIDs in the low 64 bits of a UUID (the same
    /// test as the movement checks): such a session is only ever logged.
    pub fn for_player(self, uuid: u128) -> Self {
        if uuid >> 64 == 0 && self == Self::Cancel {
            Self::Log
        } else {
            self
        }
    }
}

/// The checks. Each has one config key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// The target's box is farther than the entity interaction range (plus a margin).
    Reach,
    /// The view ray misses the (lagged, slightly enlarged) box: Hitboxes, Aimbot-less aura.
    Hitbox,
    /// No line of sight from the eyes to the target through opaque blocks.
    Sight,
    /// The target is far outside the view of every recent rotation.
    Cone,
    /// A second target between two client ticks.
    MultiTarget,
    /// Attacking while eating, drinking, blocking, drawing a bow or with a container open.
    Busy,
    /// A critical hit while the server's own blocks say the player stands on the ground.
    Critical,
    /// End crystals placed or broken faster than a hand can click.
    CrystalRate,
    /// Respawn anchors placed, charged or used faster than a hand can click.
    AnchorRate,
    /// Beds placed or used faster than a hand can click.
    BedRate,
    /// A crystal, anchor or bed click whose face cannot be seen from the eyes.
    FaceSight,
    /// Inventory clicks faster than vanilla's own screens send them.
    InventoryRate,
    /// A totem back in the off hand within two ticks of the pop. Flag only.
    TotemRefill,
    /// The view snapped (90 degrees or more in one tick) onto a target it did not face a tick before.
    Snap,
    /// More attacks per second than a hand can click (autoclicker).
    ClickRate,
}

/// Number of checks.
pub const CHECKS: usize = 15;

impl Check {
    pub const ALL: [Check; CHECKS] = [
        Check::Reach,
        Check::Hitbox,
        Check::Sight,
        Check::Cone,
        Check::MultiTarget,
        Check::Busy,
        Check::Critical,
        Check::CrystalRate,
        Check::AnchorRate,
        Check::BedRate,
        Check::FaceSight,
        Check::InventoryRate,
        Check::TotemRefill,
        Check::Snap,
        Check::ClickRate,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// The suffix of the `server.toml` property `horizon-anticheat-<key>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Reach => "reach",
            Self::Hitbox => "hitbox",
            Self::Sight => "sight",
            Self::Cone => "cone",
            Self::MultiTarget => "multi-target",
            Self::Busy => "busy",
            Self::Critical => "critical",
            Self::CrystalRate => "crystal-rate",
            Self::AnchorRate => "anchor-rate",
            Self::BedRate => "bed-rate",
            Self::FaceSight => "face-sight",
            Self::InventoryRate => "inventory-rate",
            Self::TotemRefill => "totem-refill",
            Self::Snap => "snap",
            Self::ClickRate => "click-rate",
        }
    }

    /// What the check does when `server.toml` says nothing: `cancel` for everything but a totem refill (a flag
    /// only, a bot could not provoke it). `hitbox` only cancels a clear miss (see [`aim`]) and `reach` a hit
    /// past the margin or a borderline one, and both log loudly only when sustained. Bedrock sessions are capped
    /// to `log` by `Response::for_player` (and never held to `busy`, see [`bedrock_name`]).
    pub fn default_response(self) -> Response {
        match self {
            Self::TotemRefill => Response::Log,
            _ => Response::Cancel,
        }
    }
}

const UNSET: u8 = u8::MAX;
static RESPONSES: [AtomicU8; CHECKS] = [const { AtomicU8::new(UNSET) }; CHECKS];
/// Operators (permission 2+) and creative players are not checked, unless `horizon-anticheat-exempt-ops=false`.
static EXEMPT_OPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether a player is exempt from every combat check: an operator or a creative player.
pub fn exempt(permission: u8, creative: bool) -> bool {
    EXEMPT_OPS.load(Ordering::Relaxed) && (permission >= 2 || creative)
}

/// A Bedrock player (through Geyser/Floodgate) joins with a name that starts with a dot.
pub fn bedrock_name(name: &str) -> bool {
    name.starts_with('.')
}

/// The response now in force for `check` (before the Bedrock rule).
pub fn configured(check: Check) -> Response {
    let response = Response::from_code(RESPONSES[check.index()].load(Ordering::Relaxed))
        .unwrap_or_else(|| check.default_response());
    // A totem refill is never more than a flag: a fast hand is not proof.
    if check == Check::TotemRefill && response == Response::Cancel {
        Response::Log
    } else {
        response
    }
}

/// The response for this player: the configured one, `log` at most for Bedrock.
pub fn response(check: Check, uuid: u128) -> Response {
    configured(check).for_player(uuid)
}

/// `reach=cancel, hitbox=log, ...`: what the server runs, logged at start.
pub fn summary() -> String {
    Check::ALL
        .iter()
        .map(|c| {
            let r = match configured(*c) {
                Response::Off => "off",
                Response::Log => "log",
                Response::Cancel => "cancel",
            };
            format!("{}={}", c.key(), r)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Set one check (tests, `configure`).
pub fn set(check: Check, response: Response) {
    RESPONSES[check.index()].store(response.code(), Ordering::Relaxed);
}

/// Read every check's `horizon-anticheat-<key>` from the server's properties;
/// returns the lines to log (unknown values keep the default).
pub fn configure<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Vec<String> {
    let mut lines = Vec::new();
    EXEMPT_OPS.store(
        !matches!(get("horizon-anticheat-exempt-ops").map(str::trim), Some("false" | "off" | "no")),
        Ordering::Relaxed,
    );
    for check in Check::ALL {
        let name = format!("horizon-anticheat-{}", check.key());
        match get(&name).map(|v| (v, Response::parse(v))) {
            Some((_, Some(r))) => set(check, r),
            Some((v, None)) => {
                set(check, check.default_response());
                lines.push(format!("{name} = \"{v}\" is not off, log or cancel: using the default"));
            }
            None => set(check, check.default_response()),
        }
    }
    lines
}

// --- limits -----------------------------------------------------------------

/// Added to the entity interaction range: vanilla's own check allows `range + 3`,
/// a client picks at `range`. The margin covers the attacker's sub-tick movement.
pub const REACH_MARGIN: f64 = 0.5;
/// The target's box is enlarged this much for the view ray: a rotation lags a
/// tick behind the click and the target moves between the client's picture and ours.
pub const HITBOX_MARGIN: f64 = 0.4;
/// A target is "in view" within this angle of any recent rotation's direction.
pub const CONE_DEGREES: f64 = 100.0;
/// Server ticks of target positions and rotations kept.
pub const HISTORY_TICKS: usize = 20;
/// Extra ticks of lag allowed on top of the measured ping (the client's own
/// interpolation of other players and mobs, and one tick of jitter).
pub const LAG_SLACK_TICKS: u64 = 4;
/// A hit past range plus margin by no more than this is borderline: cancelled, logged only when sustained.
pub const REACH_BORDERLINE: f64 = 0.5;
/// Aim tolerance: the ray may miss the box by this angle (grows with distance), and a miss within twice it is
/// only borderline.
pub const AIM_DEGREES: f64 = 3.0;
/// Attacks per second beyond which the extras are dropped.
pub const ATTACKS_PER_SECOND: usize = 20;
/// A turn of this many degrees within one tick, onto a target not faced a tick before, is a snap.
pub const SNAP_DEGREES: f64 = 90.0;
/// More distinct targets than this in one server tick (when the client sends no tick end) is a multi-aura.
pub const TARGETS_PER_TICK: usize = 2;
/// Violation level at which borderline trips become loud (log) and borderline aim misses are cancelled.
pub const SUSTAINED_VL: f64 = 4.0;
/// A violation level falls by one per this many seconds.
pub const VL_DECAY_SECONDS: f64 = 5.0;
/// End crystal breaks or placements, anchor and bed uses, per second.
pub const CRYSTAL_PER_SECOND: usize = 16;
pub const ANCHOR_PER_SECOND: usize = 16;
pub const BED_PER_SECOND: usize = 16;
/// Container click packets per second (a quick-craft drag or a shift-click sweep
/// is a few dozen; a macro is hundreds).
pub const INVENTORY_PER_SECOND: usize = 120;
/// A refill within this many ticks of a totem pop is faster than a human sees it.
pub const TOTEM_REFILL_TICKS: u64 = 2;

/// Ticks of lag for a ping in milliseconds, capped so a spoofed latency cannot
/// widen the checks without bound.
pub fn lag_ticks(latency_ms: i32) -> u64 {
    let ms = latency_ms.clamp(0, 400) as u64;
    ms.div_ceil(50) + LAG_SLACK_TICKS
}

// --- geometry ---------------------------------------------------------------

pub fn inflate(b: Bounds, by: f64) -> Bounds {
    (b.0.map(|v| v - by), b.1.map(|v| v + by))
}

/// `AABB.distanceToSqr(point)`'s square root: 0 inside the box.
pub fn distance_to_box(point: [f64; 3], b: Bounds) -> f64 {
    (0..3)
        .map(|k| {
            let d = (b.0[k] - point[k]).max(0.0).max(point[k] - b.1[k]);
            d * d
        })
        .sum::<f64>()
        .sqrt()
}

/// The unit view direction of a yaw and pitch in degrees (`Entity.calculateViewVector`).
pub fn view_vector(yaw: f32, pitch: f32) -> [f64; 3] {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

/// Whether the ray from `eye` along `dir` meets the box within `max` blocks.
pub fn ray_hits(eye: [f64; 3], dir: [f64; 3], b: Bounds, max: f64) -> bool {
    let (mut near, mut far) = (0.0_f64, max);
    for k in 0..3 {
        if dir[k].abs() < 1.0e-12 {
            if eye[k] < b.0[k] || eye[k] > b.1[k] {
                return false;
            }
            continue;
        }
        let (a, c) = ((b.0[k] - eye[k]) / dir[k], (b.1[k] - eye[k]) / dir[k]);
        near = near.max(a.min(c));
        far = far.min(a.max(c));
        if near > far {
            return false;
        }
    }
    true
}

/// Whether some ray from the eye reaches the box through no opaque block (the ESP's own
/// test, with its generous margin, so a box seen at a corner counts as seen).
pub fn visible(eye: [f64; 3], b: Bounds, opaque: impl Fn([i32; 3]) -> bool) -> bool {
    !super::esp::bounds_hidden(eye, b, opaque)
}

/// Whether the segment from the eye to `to` crosses no opaque block.
pub fn clear(eye: [f64; 3], to: [f64; 3], opaque: impl Fn([i32; 3]) -> bool) -> bool {
    super::esp::clear(eye, to, opaque)
}

pub fn centre(b: Bounds) -> [f64; 3] {
    [0, 1, 2].map(|k| (b.0[k] + b.1[k]) / 2.0)
}

/// The angle in degrees between a view direction and the direction to `to`.
pub fn angle_to(eye: [f64; 3], dir: [f64; 3], to: [f64; 3]) -> f64 {
    let d = [0, 1, 2].map(|k| to[k] - eye[k]);
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.0e-9 {
        return 0.0;
    }
    let dot = (0..3).map(|k| d[k] * dir[k]).sum::<f64>() / len;
    dot.clamp(-1.0, 1.0).acos().to_degrees()
}

/// Whether the player's feet rest on a block's top: the feet at a whole number
/// (within 1/1000) and a solid full block under the body's width. `solid` says
/// whether a block fills its whole cell with collision. Misses slabs, stairs
/// and fences on purpose: a miss only means a critical is not removed.
pub fn standing_on_block(feet: [f64; 3], half_width: f64, solid: impl Fn([i32; 3]) -> bool) -> bool {
    let top = feet[1].round();
    if (feet[1] - top).abs() > 1.0e-3 {
        return false;
    }
    let y = top as i32 - 1;
    let inset = half_width.min(0.3);
    [(0.0, 0.0), (inset, inset), (inset, -inset), (-inset, inset), (-inset, -inset)]
        .iter()
        .any(|(dx, dz)| {
            solid([
                (feet[0] + dx).floor() as i32,
                y,
                (feet[2] + dz).floor() as i32,
            ])
        })
}

/// Reach: the nearest of the target's recent boxes (`history`, oldest to newest,
/// the current one last) to the eye, and whether it is within range and margin.
pub fn reach(eye: [f64; 3], history: &[Bounds], range: f64) -> (bool, f64) {
    let nearest = history
        .iter()
        .map(|b| distance_to_box(eye, *b))
        .fold(f64::INFINITY, f64::min);
    (nearest <= range + REACH_MARGIN, nearest)
}

/// How well the view ray meets the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Hit,
    /// Misses by more than the tolerance but by less than 1.5 times it: not proof.
    Near,
    Miss,
}

/// Hitbox: the best of every recent rotation's ray against every recent (rewound) box, each box enlarged by
/// the margin plus `AIM_DEGREES` of angle at its distance (`Aim::Near`: 1.5 times that).
pub fn aim(eye: [f64; 3], rotations: &[(f32, f32)], history: &[Bounds], range: f64) -> Aim {
    let tan = AIM_DEGREES.to_radians().tan();
    let mut best = Aim::Miss;
    for (yaw, pitch) in rotations {
        let dir = view_vector(*yaw, *pitch);
        for b in history {
            let tol = HITBOX_MARGIN + tan * distance_to_box(eye, *b).max(1.0);
            let reach = range + REACH_MARGIN;
            if ray_hits(eye, dir, inflate(*b, tol), reach + tol) {
                return Aim::Hit;
            }
            if ray_hits(eye, dir, inflate(*b, tol * 1.5), reach + tol * 1.5) {
                best = Aim::Near;
            }
        }
    }
    best
}

/// Whether some recent rotation's ray meets some recent box, enlarged.
pub fn ray_meets(eye: [f64; 3], rotations: &[(f32, f32)], history: &[Bounds], range: f64) -> bool {
    aim(eye, rotations, history, range) == Aim::Hit
}

/// The angle in degrees between two views.
pub fn turn(a: (f32, f32), b: (f32, f32)) -> f64 {
    let (a, b) = (view_vector(a.0, a.1), view_vector(b.0, b.1));
    (0..3).map(|k| a[k] * b[k]).sum::<f64>().clamp(-1.0, 1.0).acos().to_degrees()
}

/// Snap: the view `now` turned `SNAP_DEGREES` or more from the last tick's, faces the target, and none of
/// the last three ticks' views (`before`, oldest first) did. A target at arm's length is never held to it.
pub fn snapped(eye: [f64; 3], before: &[(f32, f32)], now: (f32, f32), history: &[Bounds], range: f64) -> bool {
    let Some(last) = before.last() else { return false };
    if turn(*last, now) < SNAP_DEGREES
        || history.iter().any(|b| distance_to_box(eye, *b) < 1.0)
        || aim(eye, &[now], history, range) != Aim::Hit
    {
        return false;
    }
    let recent = &before[before.len().saturating_sub(3)..];
    aim(eye, recent, history, range) == Aim::Miss
}

/// Cone: some recent rotation looks within `CONE_DEGREES` of the target's centre,
/// or the target is so near that the eye is in or at its box.
pub fn in_cone(eye: [f64; 3], rotations: &[(f32, f32)], history: &[Bounds]) -> bool {
    history.iter().any(|b| {
        distance_to_box(eye, *b) < 1.0
            || rotations.iter().any(|(yaw, pitch)| {
                angle_to(eye, view_vector(*yaw, *pitch), centre(*b)) <= CONE_DEGREES
            })
    })
}

// --- state ------------------------------------------------------------------

/// The events of the last second.
#[derive(Debug, Default)]
pub struct Window {
    stamps: VecDeque<Instant>,
}

impl Window {
    /// Count an event; true when it is over `limit` within the last second
    /// (and, being refused, is not counted).
    pub fn over(&mut self, now: Instant, limit: usize) -> bool {
        while self
            .stamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(1))
        {
            self.stamps.pop_front();
        }
        if self.stamps.len() >= limit {
            return true;
        }
        self.stamps.push_back(now);
        false
    }
}

/// What the combat checks keep per player.
#[derive(Debug, Default)]
pub struct Tracker {
    /// The view at the end of each of the last server ticks, newest last.
    rotations: VecDeque<(f32, f32)>,
    /// Boxes of entities near the player per server tick, newest last.
    near: HashMap<i32, VecDeque<Bounds>>,
    /// Targets attacked since the client's last tick end, and whether it sends them at all.
    targets: Vec<i32>,
    pub sends_tick_end: bool,
    /// The server tick a container was first seen open.
    menu_since: Option<u64>,
    pub crystal: Window,
    pub anchor: Window,
    pub bed: Window,
    pub inventory: Window,
    /// Attacks of the last second (autoclicker).
    pub attacks: Window,
    /// Distinct targets attacked in the current server tick.
    tick_targets: (u64, Vec<i32>),
    vl: [f64; CHECKS],
    vl_at: [Option<Instant>; CHECKS],
    totem_held: bool,
    totem_popped: Option<u64>,
    logged: [Option<Instant>; CHECKS],
    /// How many times each check tripped (for tests and `/leaf` diagnostics).
    pub counts: [u32; CHECKS],
}

impl Tracker {
    /// One server tick: remember the view and the boxes of the entities near.
    pub fn record(
        &mut self,
        rotation: (f32, f32),
        entities: impl Iterator<Item = (i32, Bounds)>,
        menu_open: bool,
        tick: u64,
    ) {
        push_capped(&mut self.rotations, rotation);
        let mut seen = Vec::new();
        for (id, bounds) in entities {
            push_capped(self.near.entry(id).or_default(), bounds);
            seen.push(id);
        }
        self.near.retain(|id, _| seen.contains(id));
        match (menu_open, self.menu_since) {
            (true, None) => self.menu_since = Some(tick),
            (false, Some(_)) => self.menu_since = None,
            _ => {}
        }
    }

    /// The recent rotations plus the one the attack arrives with.
    pub fn rotations_with(&self, now: (f32, f32)) -> Vec<(f32, f32)> {
        self.rotations.iter().copied().chain(std::iter::once(now)).collect()
    }

    /// The boxes of `id` over the last `ticks` server ticks, then `current`.
    pub fn boxes(&self, id: i32, ticks: u64, current: Bounds) -> Vec<Bounds> {
        let mut out: Vec<Bounds> = self
            .near
            .get(&id)
            .map(|h| {
                let skip = h.len().saturating_sub(ticks as usize);
                h.iter().skip(skip).copied().collect()
            })
            .unwrap_or_default();
        out.push(current);
        out
    }

    /// An attack on `id`: true when it is a second target since the client's last
    /// tick end (a client that never sends one is never held to this).
    pub fn extra_target(&mut self, id: i32) -> bool {
        if !self.targets.contains(&id) {
            self.targets.push(id);
        }
        self.sends_tick_end && self.targets.len() > 1
    }

    /// Whether an attack on `id` in server tick `tick` is a multi-aura for a client that sends no tick end:
    /// more than `TARGETS_PER_TICK` distinct targets in one server tick.
    pub fn flood_targets(&mut self, id: i32, tick: u64) -> bool {
        if self.tick_targets.0 != tick {
            self.tick_targets = (tick, Vec::new());
        }
        if !self.tick_targets.1.contains(&id) {
            self.tick_targets.1.push(id);
        }
        !self.sends_tick_end && self.tick_targets.1.len() > TARGETS_PER_TICK
    }

    /// The views at the end of the last server ticks, oldest first.
    pub fn rotations(&self) -> Vec<(f32, f32)> {
        self.rotations.iter().copied().collect()
    }

    /// Add `weight` to the check's violation level (it falls one per `VL_DECAY_SECONDS`) and return it.
    pub fn violation(&mut self, check: Check, weight: f64, now: Instant) -> f64 {
        let i = check.index();
        let elapsed = self.vl_at[i].map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
        self.vl[i] = (self.vl[i] - elapsed / VL_DECAY_SECONDS).max(0.0) + weight;
        self.vl_at[i] = Some(now);
        self.vl[i]
    }

    pub fn client_tick_end(&mut self) {
        self.sends_tick_end = true;
        self.targets.clear();
    }

    /// Whether a container has been open long enough that the client has surely
    /// seen it (an attack sent before the screen opened is legal).
    pub fn menu_blocks(&self, tick: u64, lag: u64) -> bool {
        self.menu_since.is_some_and(|since| tick.saturating_sub(since) > lag)
    }

    /// The off hand each tick: `Some(ticks)` when a totem is back that many ticks after a pop.
    pub fn note_offhand(&mut self, totem: bool, tick: u64) -> Option<u64> {
        let mut refill = None;
        if self.totem_held && !totem {
            self.totem_popped = Some(tick);
        } else if totem && !self.totem_held {
            refill = self
                .totem_popped
                .take()
                .map(|at| tick.saturating_sub(at))
                .filter(|d| *d <= TOTEM_REFILL_TICKS);
        }
        self.totem_held = totem;
        refill
    }

    /// Count a trip, and say whether to write a log line (one a second per check).
    pub fn tripped(&mut self, check: Check, now: Instant) -> bool {
        let i = check.index();
        self.counts[i] = self.counts[i].saturating_add(1);
        let due = self.logged[i]
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
        if due {
            self.logged[i] = Some(now);
        }
        due
    }
}

fn push_capped<T>(q: &mut VecDeque<T>, v: T) {
    if q.len() >= HISTORY_TICKS {
        q.pop_front();
    }
    q.push_back(v);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64, z: f64) -> Bounds {
        ([x - 0.3, y, z - 0.3], [x + 0.3, y + 1.8, z + 0.3])
    }
    const EYE: [f64; 3] = [0.0, 1.62, 0.0];

    #[test]
    fn config_parsing_and_bedrock_cap() {
        assert_eq!(Response::parse("cancel"), Some(Response::Cancel));
        assert_eq!(Response::parse(" LOG "), Some(Response::Log));
        assert_eq!(Response::parse("off"), Some(Response::Off));
        assert_eq!(Response::parse("kick"), None);
        let java = 1_u128 << 64;
        assert_eq!(Response::Cancel.for_player(java), Response::Cancel);
        assert_eq!(Response::Cancel.for_player(0x462d53c8abac0), Response::Log);
        assert_eq!(Response::Off.for_player(0x462d53c8abac0), Response::Off);
    }

    #[test]
    fn defaults_cancel_except_the_logged_checks_and_bedrock_stays_log() {
        let java = 1_u128 << 64;
        let bedrock = 0x462d53c8abac0_u128;
        for check in Check::ALL.into_iter().filter(|c| *c != Check::TotemRefill) {
            assert_eq!(check.default_response(), Response::Cancel, "{}", check.key());
            assert_eq!(check.default_response().for_player(java), Response::Cancel);
            assert_eq!(check.default_response().for_player(bedrock), Response::Log, "{}", check.key());
        }
        assert_eq!(Check::TotemRefill.default_response(), Response::Log);
    }

    #[test]
    fn config_reads_each_key_and_falls_back() {
        let lines = configure(|k| match k {
            "horizon-anticheat-reach" => Some("cancel"),
            "horizon-anticheat-busy" => Some("kick"),
            "horizon-anticheat-totem-refill" => Some("cancel"),
            _ => None,
        });
        assert_eq!(configured(Check::Reach), Response::Cancel);
        assert_eq!(configured(Check::Busy), Check::Busy.default_response());
        // A totem refill is a flag, whatever the file says.
        assert_eq!(configured(Check::TotemRefill), Response::Log);
        assert_eq!(lines.len(), 1);
        configure(|_| None);
        assert_eq!(configured(Check::Reach), Check::Reach.default_response());
    }

    #[test]
    fn vanilla_reach_passes_and_long_reach_fails() {
        // Three blocks to the box face: a normal hit.
        let near = at(0.0, 0.0, 3.3);
        assert!(reach(EYE, &[near], 3.0).0);
        // Boundary: exactly range + margin passes, a hair more fails.
        let edge = at(0.0, 0.0, 3.8 - 1.0e-6);
        assert!(reach(EYE, &[edge], 3.0).0);
        let past = at(0.0, 0.0, 3.8 + 0.01);
        assert!(!reach(EYE, &[past], 3.0).0);
        // Meteor's 6 block reach.
        assert!(!reach(EYE, &[at(0.0, 0.0, 6.0)], 3.0).0);
        // Creative's 5.
        assert!(reach(EYE, &[at(0.0, 0.0, 5.0)], 5.0).0);
    }

    #[test]
    fn a_lagged_target_is_hit_where_the_client_saw_it() {
        let mut t = Tracker::default();
        // The target walks away at 0.4 blocks a tick, starting 3 blocks off.
        for tick in 0..8_u32 {
            let z = 3.3 + 0.4 * f64::from(tick);
            t.record((0.0, 0.0), std::iter::once((7, at(0.0, 0.0, z))), false, u64::from(tick));
        }
        let now = at(0.0, 0.0, 3.3 + 0.4 * 8.0);
        // A client at 250 ms ping saw it 5 ticks (+ slack) ago: legal.
        let lag = lag_ticks(250);
        assert_eq!(lag, 5 + LAG_SLACK_TICKS);
        assert!(reach(EYE, &t.boxes(7, lag, now), 3.0).0);
        // At 0 ms it only saw the last few ticks: the same hit is out of reach.
        let low = lag_ticks(0);
        assert!(!reach(EYE, &t.boxes(7, low - LAG_SLACK_TICKS, now), 3.0).0);
    }

    #[test]
    fn a_spoofed_ping_does_not_widen_the_window_without_bound() {
        assert_eq!(lag_ticks(10_000), 8 + LAG_SLACK_TICKS);
        assert_eq!(lag_ticks(-5), LAG_SLACK_TICKS);
    }

    #[test]
    fn hitbox_ray_accepts_an_aimed_hit_and_refuses_an_expanded_box() {
        let target = at(0.0, 0.0, 3.0);
        // Looking straight at it (yaw 0 faces +z).
        assert!(ray_meets(EYE, &[(0.0, 0.0)], &[target], 3.0));
        // 0.2 blocks off the edge at 3 blocks is inside the margin; 1.0 off is not.
        let near_miss = (-(((0.3 + 0.2) / 3.0_f64).atan().to_degrees()) as f32, 0.0);
        assert!(ray_meets(EYE, &[near_miss], &[target], 3.0));
        let wide = (-(((0.3 + 1.0) / 3.0_f64).atan().to_degrees()) as f32, 0.0);
        assert!(!ray_meets(EYE, &[wide], &[target], 3.0));
        // A recent rotation that did aim counts: a flick after aiming is legal.
        assert!(ray_meets(EYE, &[(0.0, 0.0), wide], &[target], 3.0));
    }

    #[test]
    fn aim_tolerates_angle_and_distance_and_calls_clear_misses() {
        let target = at(0.0, 0.0, 4.0);
        // Dead on, and 4 degrees off at 4 blocks: hits.
        assert_eq!(aim(EYE, &[(0.0, 0.0)], &[target], 3.0), Aim::Hit);
        assert_eq!(aim(EYE, &[(4.0, 0.0)], &[target], 3.0), Aim::Hit);
        // 25 degrees off at 4 blocks (1.9 blocks sideways): a clear miss.
        assert_eq!(aim(EYE, &[(25.0, 0.0)], &[target], 3.0), Aim::Miss);
        // Straight down at an entity 4 blocks off (the live yaw 113 / pitch 83 case).
        assert_eq!(aim(EYE, &[(113.0, 83.0)], &[at(3.0, 0.0, 2.0)], 3.0), Aim::Miss);
        // Just past the tolerance: borderline, not a clear miss.
        let off = 20.0_f32; // just past the tolerance, inside the 1.5x band
        assert_eq!(aim(EYE, &[(off, 0.0)], &[target], 3.0), Aim::Near);
        // Any recent rotation that aimed counts.
        assert_eq!(aim(EYE, &[(60.0, 0.0), (0.0, 0.0)], &[target], 3.0), Aim::Hit);
        // A rewound box counts too.
        assert_eq!(aim(EYE, &[(0.0, 0.0)], &[at(3.0, 0.0, 3.0), target], 3.0), Aim::Hit);
    }

    #[test]
    fn a_snap_onto_a_target_is_caught_but_an_aimed_hit_is_not() {
        let target = [at(0.0, 0.0, 3.0)];
        // Looking behind (yaw 180) for three ticks, then facing the target: snap.
        let before = [(180.0, 0.0); 3];
        assert!(snapped(EYE, &before, (0.0, 0.0), &target, 3.0));
        // Already facing it a tick ago: no snap.
        assert!(!snapped(EYE, &[(180.0, 0.0), (180.0, 0.0), (0.0, 0.0)], (0.0, 0.0), &target, 3.0));
        // A 40 degree adjustment: no snap.
        assert!(!snapped(EYE, &[(40.0, 0.0)], (0.0, 0.0), &target, 3.0));
        // A target at arm's length: never.
        assert!(!snapped(EYE, &before, (0.0, 0.0), &[at(0.0, 0.0, 0.6)], 3.0));
        // No history yet: never.
        assert!(!snapped(EYE, &[], (0.0, 0.0), &target, 3.0));
    }

    #[test]
    fn many_targets_in_one_server_tick_trip_without_a_tick_end() {
        let mut t = Tracker::default();
        assert!(!t.flood_targets(1, 10));
        assert!(!t.flood_targets(2, 10));
        assert!(!t.flood_targets(2, 10));
        assert!(t.flood_targets(3, 10));
        assert!(!t.flood_targets(1, 11), "a new server tick starts over");
        t.client_tick_end();
        assert!(!t.flood_targets(4, 11), "a client with tick ends is judged by them");
    }

    #[test]
    fn forty_attacks_a_second_are_cut_to_twenty_and_a_fast_human_is_not() {
        let t0 = Instant::now();
        let mut w = Window::default();
        let dropped = (0..40).filter(|i| w.over(t0 + Duration::from_millis(25 * *i), ATTACKS_PER_SECOND)).count();
        assert!(dropped >= 18, "{dropped}");
        let mut w = Window::default();
        assert!(!(0..40).any(|i| w.over(t0 + Duration::from_millis(60 * i), ATTACKS_PER_SECOND)));
    }

    #[test]
    fn violations_decay_and_exemptions() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        for _ in 0..3 {
            t.violation(Check::Reach, 1.0, t0);
        }
        assert!((t.violation(Check::Reach, 1.0, t0) - 4.0).abs() < 1e-9);
        let later = t.violation(Check::Reach, 0.0, t0 + Duration::from_secs(10));
        assert!((later - 2.0).abs() < 1e-9, "{later}");
        assert_eq!(t.violation(Check::Hitbox, 0.34, t0), 0.34);
        assert!(exempt(4, false) && exempt(0, true) && !exempt(0, false));
        assert!(bedrock_name(".nyxsiz_frr") && !bedrock_name("wackisalami"));
    }

    #[test]
    fn cone_refuses_a_target_behind_and_allows_a_flick() {
        let behind = at(0.0, 0.0, -2.0);
        assert!(!in_cone(EYE, &[(0.0, 0.0)], &[behind]));
        // 100 degrees to the side is a wide flick but still seen; 130 is not.
        assert!(in_cone(EYE, &[(0.0, 0.0)], &[at(3.0, 0.0, -0.3)]));
        assert!(!in_cone(EYE, &[(0.0, 0.0)], &[at(2.0, 0.0, -2.0)]));
        let side = at(2.0, 0.0, 2.0);
        assert!(in_cone(EYE, &[(0.0, 0.0)], &[side]));
        // A target inside the player is always in view.
        assert!(in_cone(EYE, &[(180.0, 0.0)], &[at(0.0, 0.0, 0.2)]));
    }

    #[test]
    fn one_target_per_client_tick() {
        let mut t = Tracker::default();
        // A client that never sends a tick end is not held to it.
        assert!(!t.extra_target(1));
        assert!(!t.extra_target(2));
        t.client_tick_end();
        assert!(!t.extra_target(1));
        assert!(!t.extra_target(1), "the same target twice is a double click");
        assert!(t.extra_target(2));
        t.client_tick_end();
        assert!(!t.extra_target(2), "a new client tick starts over");
    }

    #[test]
    fn busy_menus_wait_for_the_client_to_see_them() {
        let mut t = Tracker::default();
        t.record((0.0, 0.0), std::iter::empty(), true, 100);
        let lag = lag_ticks(100);
        assert!(!t.menu_blocks(100 + lag, lag));
        assert!(t.menu_blocks(100 + lag + 1, lag));
        t.record((0.0, 0.0), std::iter::empty(), false, 120);
        assert!(!t.menu_blocks(121, lag));
    }

    #[test]
    fn rate_windows_allow_the_limit_and_refuse_the_rest() {
        let mut w = Window::default();
        let t0 = Instant::now();
        for _ in 0..16 {
            assert!(!w.over(t0, 16));
        }
        assert!(w.over(t0, 16));
        // A second later the oldest are forgotten.
        assert!(!w.over(t0 + Duration::from_millis(1001), 16));
        // 20 events a second (one a tick) trips a limit of 16.
        let mut w = Window::default();
        let tripped = (0..40)
            .filter(|i| w.over(t0 + Duration::from_millis(50 * *i), 16))
            .count();
        assert!(tripped > 0);
        // A legal 10 a second never does.
        let mut w = Window::default();
        assert!(!(0..100).any(|i| w.over(t0 + Duration::from_millis(100 * i), 16)));
    }

    #[test]
    fn criticals_need_air_under_the_feet() {
        let floor = |p: [i32; 3]| p[1] == 63;
        // On the block's top: a critical must not happen.
        assert!(standing_on_block([0.5, 64.0, 0.5], 0.3, floor));
        // A packet "mini jump" of 0.0625 is not a whole number: the real jump's air.
        assert!(!standing_on_block([0.5, 64.0625, 0.5], 0.3, floor));
        // Falling by a block: air.
        assert!(!standing_on_block([0.5, 65.0, 0.5], 0.3, floor));
        // Half a body over the edge still stands.
        assert!(standing_on_block([0.5, 64.0, 0.95], 0.3, |p| p == [0, 63, 0]));
        // Nothing under: air.
        assert!(!standing_on_block([0.5, 64.0, 0.5], 0.3, |_| false));
    }

    #[test]
    fn totem_refills_within_two_ticks_are_flagged() {
        let mut t = Tracker::default();
        assert_eq!(t.note_offhand(true, 10), None);
        assert_eq!(t.note_offhand(false, 11), None);
        assert_eq!(t.note_offhand(true, 12), Some(1));
        // A human refill a second later is fine.
        assert_eq!(t.note_offhand(false, 40), None);
        assert_eq!(t.note_offhand(true, 60), None);
        // A first totem after a long time with no pop is not a refill.
        let mut t = Tracker::default();
        assert_eq!(t.note_offhand(true, 5), None);
    }

    #[test]
    fn logs_are_throttled_but_every_trip_is_counted() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        assert!(t.tripped(Check::Reach, t0));
        assert!(!t.tripped(Check::Reach, t0 + Duration::from_millis(200)));
        assert!(t.tripped(Check::Reach, t0 + Duration::from_millis(1200)));
        assert_eq!(t.counts[Check::Reach.index()], 3);
    }

    #[test]
    fn history_is_bounded_and_forgets_entities_that_left() {
        let mut t = Tracker::default();
        for tick in 0..100 {
            t.record((0.0, 0.0), [(1, at(0.0, 0.0, 3.0)), (2, at(1.0, 0.0, 3.0))].into_iter(), false, tick);
        }
        assert_eq!(t.boxes(1, 1000, at(0.0, 0.0, 3.0)).len(), HISTORY_TICKS + 1);
        t.record((0.0, 0.0), std::iter::once((1, at(0.0, 0.0, 3.0))), false, 101);
        assert_eq!(t.boxes(2, 1000, at(0.0, 0.0, 3.0)).len(), 1);
    }
}
