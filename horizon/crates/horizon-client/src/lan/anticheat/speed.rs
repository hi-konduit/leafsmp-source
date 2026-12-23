//! Conservative horizontal movement diagnostic.
pub fn too_fast(delta: [f64; 3], velocity: [f64; 3], exempt: bool) -> bool {
    if exempt {
        return false;
    }
    let horizontal = delta[0].hypot(delta[2]);
    let expected = velocity[0].hypot(velocity[2]);
    horizontal > 1.5 + 2.0 * expected
}

/// Horizontal blocks per move (one client tick) a vanilla walker, sprinter or
/// sprint-jumper stays under on plain ground (a sprint jump peaks near 0.65).
pub const BASE_LIMIT: f64 = 0.85;
/// Bucket level that raises a flag.
pub const BUCKET_LIMIT: f64 = 6.0;
const KEEP: f64 = 3.0;

/// What the surroundings allow, from the server's view of the player.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
    /// Amplifier of Speed (`None` without the effect).
    pub speed: Option<i32>,
    /// Ice, packed ice or blue ice under the feet in the last half second.
    pub slippery: bool,
    /// Soul sand or soul soil under the feet in the last half second (Soul Speed).
    pub soul: bool,
    /// Extra margin on every limit (0.0 for Java, 0.15 for Bedrock via Geyser).
    pub extra: f64,
}

impl Context {
    /// The horizontal distance one move may cover.
    pub fn limit(&self) -> f64 {
        let mut limit = BASE_LIMIT * (1.0 + self.extra.max(0.0));
        if let Some(amp) = self.speed {
            limit *= 1.0 + 0.2 * f64::from(amp.clamp(0, 254) + 1);
        }
        if self.slippery {
            limit *= 1.8;
        }
        if self.soul {
            limit *= 1.8;
        }
        limit
    }
}

/// Moves in the sustained-pace window (one second of client ticks).
const WINDOW: usize = 20;
/// Average horizontal blocks per move a vanilla sprint-jumper stays under (about 0.36)
/// with margin, before the context scales it. A speed hack that stays under the
/// per-move [`BASE_LIMIT`] (0.5 to 0.8 blocks a move) still beats this average.
pub const AVERAGE_LIMIT: f64 = 0.42;

/// Leaky bucket over the moves: a lag burst (a few quick moves) never fills it, a
/// speed hack that keeps beating the limit does within a quarter second.
#[derive(Debug, Default)]
pub struct Pace {
    bucket: f64,
    window: [f64; WINDOW],
    next: usize,
    filled: usize,
}

impl Pace {
    /// One move of `horizontal` blocks. Returns whether the bucket just overflowed.
    pub fn movement(&mut self, horizontal: f64, context: Context, exempt: bool) -> bool {
        if exempt {
            self.bucket = 0.0;
            self.filled = 0;
            return false;
        }
        let limit = context.limit();
        // A single oversized move (a lag burst) must not drag the average up for a second:
        // the per-move limit already weighs it.
        self.window[self.next] = horizontal.min(0.65 * limit / BASE_LIMIT);
        self.next = (self.next + 1) % WINDOW;
        self.filled = (self.filled + 1).min(WINDOW);
        let average = self.window.iter().sum::<f64>() / WINDOW as f64;
        if horizontal > limit {
            // Twice the limit weighs twice as much, up to three.
            self.bucket += (horizontal / limit).min(3.0);
        } else if self.filled == WINDOW && average > AVERAGE_LIMIT * limit / BASE_LIMIT {
            // Never above the per-move limit, but a whole second above what any
            // legal walk, sprint or sprint-jump averages.
            self.bucket += 1.0;
        } else {
            self.bucket = (self.bucket - 0.25).max(0.0);
        }
        if self.bucket >= BUCKET_LIMIT {
            self.bucket = KEEP;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_unexplained_speed() {
        assert!(too_fast([3.0, 0.0, 0.0], [0.0; 3], false));
    }
    #[test]
    fn allows_normal_velocity_and_exempt_motion() {
        assert!(!too_fast([0.8, 0.0, 0.0], [0.0; 3], false));
        assert!(!too_fast([3.0, 0.0, 0.0], [1.0, 0.0, 0.0], false));
        assert!(!too_fast([3.0, 0.0, 0.0], [0.0; 3], true));
    }

    #[test]
    fn pace_ignores_walking_sprint_jumping_and_short_bursts() {
        let mut pace = Pace::default();
        let plain = Context::default();
        // Sprint-jumping: a 0.65 peak right after takeoff, about 0.3 the rest of the jump.
        for n in 0..400 {
            let h = if n % 12 < 2 { 0.65 } else { 0.3 };
            assert!(!pace.movement(h, plain, false));
        }
        // A lag burst delivers a few fast moves at once.
        for _ in 0..3 {
            assert!(!pace.movement(1.2, plain, false));
        }
        for _ in 0..40 {
            assert!(!pace.movement(0.3, plain, false));
        }
        // Speed II, ice, soul speed raise the limit.
        let fast = Context { speed: Some(1), slippery: true, ..Context::default() };
        for _ in 0..400 {
            assert!(!pace.movement(1.0, fast, false));
        }
        assert!(Context { speed: Some(1), ..Context::default() }.limit() > 1.1);
    }

    #[test]
    fn pace_flags_a_speed_hack_and_keeps_flagging() {
        let mut pace = Pace::default();
        let plain = Context::default();
        let first = (0..20).position(|_| pace.movement(1.4, plain, false));
        assert!(matches!(first, Some(n) if n <= 5), "{first:?}");
        let flags = (0..100).filter(|_| pace.movement(1.4, plain, false)).count();
        assert!(flags >= 15, "{flags}");
        // Exempt moves (knockback, riptide, vehicles) never count and clear it.
        let mut pace = Pace::default();
        for _ in 0..100 {
            assert!(!pace.movement(5.0, plain, true));
        }
    }

    #[test]
    fn a_pace_under_the_per_move_limit_but_over_the_average_flags() {
        // 0.6 blocks every move is faster than any legal sprint-jump chain.
        let mut pace = Pace::default();
        let plain = Context::default();
        let first = (0..100).position(|_| pace.movement(0.6, plain, false));
        assert!(matches!(first, Some(n) if n <= 40), "{first:?}");
        // The real sprint-jump average (0.36) and mixed walking never flag.
        let mut pace = Pace::default();
        for n in 0..2000 {
            let h = if n % 12 < 4 { 0.52 } else { 0.30 };
            assert!(!pace.movement(h, plain, false));
        }
        // Bedrock's margin is wider: 0.45 a move passes there and flags on Java.
        let bedrock = Context { extra: 0.15, ..Context::default() };
        let mut java = Pace::default();
        let mut bed = Pace::default();
        let java_flags = (0..200).filter(|_| java.movement(0.45, plain, false)).count();
        let bed_flags = (0..200).filter(|_| bed.movement(0.45, bedrock, false)).count();
        assert!(java_flags > 0 && bed_flags == 0, "{java_flags} {bed_flags}");
    }
}
