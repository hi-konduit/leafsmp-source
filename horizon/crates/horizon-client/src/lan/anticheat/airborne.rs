//! Fly check: a gravity model for the moves of a body the server sees unsupported.
//!
//! In the air a vanilla player's vertical step follows `dy' = (dy - 0.08) * 0.98` tick by
//! tick, whatever the client does (a jump, a step off an edge, a fall). A fly hack hovers
//! (`dy` stays near 0) or climbs (`dy` above the curve). A move above the curve by more
//! than [`TOLERANCE`] fills a leaky bucket; it empties on moves that follow the curve and
//! on any move on support, so a hiccup (a piston, a bubble, a packet burst) never adds up
//! to a flag but a tenth of a second of hovering does not need long to. The caller
//! exempts what legitimately leaves the curve: effects (jump boost, levitation, slow
//! falling), liquids, climbables, cobwebs and honey, vehicles, gliding, riptide,
//! creative/spectator, and server pushes (knockback, explosions, slime bounces).

/// Moves in the air before the model applies (the jump's first steps are the client's).
const WARMUP_MOVES: u32 = 2;
/// How far above the gravity curve a move may be.
pub const TOLERANCE: f64 = 0.04;
/// Bucket level that raises a flag.
pub const LIMIT: f64 = 12.0;
/// After a flag the bucket keeps this much, so a hack that goes on flags again soon.
const KEEP: f64 = 6.0;

/// The vertical step vanilla gravity and drag make after `dy`.
pub fn next_dy(dy: f64) -> f64 {
    (dy - 0.08) * 0.98
}

#[derive(Debug, Default)]
pub struct Air {
    moves: u32,
    prev_dy: f64,
    bucket: f64,
}

impl Air {
    /// One move. `supported`: the server sees blocks (or a boat) under the feet.
    /// `exempt`: a legitimate reason for any vertical motion. Returns whether the
    /// bucket just overflowed.
    pub fn movement(&mut self, dy: f64, supported: bool, exempt: bool) -> bool {
        self.movement_with(dy, supported, exempt, TOLERANCE)
    }

    /// As [`Air::movement`] with an explicit tolerance (Bedrock sessions are wider).
    pub fn movement_with(&mut self, dy: f64, supported: bool, exempt: bool, tolerance: f64) -> bool {
        if supported || exempt {
            self.moves = 0;
            self.prev_dy = dy;
            self.bucket = if supported {
                (self.bucket - 2.0).max(0.0)
            } else {
                0.0
            };
            return false;
        }
        self.moves = self.moves.saturating_add(1);
        let predicted = next_dy(self.prev_dy);
        self.prev_dy = dy;
        if self.moves <= WARMUP_MOVES {
            return false;
        }
        let excess = dy - predicted;
        if excess > tolerance {
            // Climbing above the curve is worse than hovering on it.
            self.bucket += if dy > 0.0 { 2.0 } else { 1.0 };
        } else {
            self.bucket = (self.bucket - 0.5).max(0.0);
        }
        if self.bucket >= LIMIT {
            self.bucket = KEEP;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    fn bucket(&self) -> f64 {
        self.bucket
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump(air: &mut Air) -> bool {
        let mut flagged = false;
        let mut dy = 0.42;
        // Takeoff from support, then the arc down onto support again.
        air.movement(0.0, true, false);
        for _ in 0..40 {
            flagged |= air.movement(dy, false, false);
            dy = next_dy(dy);
            if dy < -3.0 {
                break;
            }
        }
        flagged |= air.movement(-0.0784, true, false);
        flagged
    }

    #[test]
    fn a_plain_jump_and_a_long_fall_never_flag() {
        let mut air = Air::default();
        for _ in 0..50 {
            assert!(!jump(&mut air));
        }
        assert_eq!(air.bucket(), 0.0);
        // Stepping off an edge and falling 100 blocks.
        let mut air = Air::default();
        let mut dy = 0.0;
        for _ in 0..200 {
            assert!(!air.movement(dy, false, false));
            dy = next_dy(dy).max(-3.92);
        }
    }

    #[test]
    fn hovering_and_ascending_flag_within_a_second() {
        let mut hover = Air::default();
        let flagged = (0..40).position(|_| hover.movement(0.0, false, false));
        assert!(matches!(flagged, Some(n) if n <= 20), "hover flagged at {flagged:?}");
        let mut climb = Air::default();
        let flagged = (0..40).position(|_| climb.movement(0.11, false, false));
        assert!(matches!(flagged, Some(n) if n <= 12), "climb flagged at {flagged:?}");
    }

    #[test]
    fn a_hack_that_goes_on_keeps_flagging() {
        let mut air = Air::default();
        let flags = (0..120).filter(|_| air.movement(0.0, false, false)).count();
        assert!(flags >= 5, "{flags}");
    }

    #[test]
    fn exemptions_and_support_empty_the_bucket() {
        let mut air = Air::default();
        for _ in 0..8 {
            air.movement(0.0, false, false);
        }
        assert!(air.bucket() > 0.0);
        // Levitation, a ladder, water: exempt moves never fill it.
        for _ in 0..500 {
            assert!(!air.movement(0.1, false, true));
        }
        assert_eq!(air.bucket(), 0.0);
        // Support drains it too.
        let mut air = Air::default();
        for _ in 0..8 {
            air.movement(0.0, false, false);
        }
        air.movement(0.0, true, false);
        air.movement(0.0, true, false);
        air.movement(0.0, true, false);
        air.movement(0.0, true, false);
        assert_eq!(air.bucket(), 0.0);
    }

    #[test]
    fn a_short_push_is_not_a_flag() {
        // A piston or a bump: three moves above the curve, then gravity again.
        let mut air = Air::default();
        for _ in 0..3 {
            air.movement(-0.5, false, false);
        }
        for dy in [0.4, 0.4, 0.4] {
            assert!(!air.movement(dy, false, false));
        }
        let mut dy = 0.3;
        for _ in 0..30 {
            assert!(!air.movement(dy, false, false));
            dy = next_dy(dy);
        }
    }

    #[test]
    fn the_first_air_moves_belong_to_the_client() {
        let mut air = Air::default();
        // A jump's takeoff steps are not judged.
        assert!(!air.movement(0.42, false, false));
        assert!(!air.movement(0.6, false, false));
        assert_eq!(air.bucket(), 0.0);
    }

    #[test]
    fn bedrock_tolerance_forgives_geyser_rounding_but_not_hovering() {
        // 0.05 above the curve every move: noise for Geyser, a flag for Java.
        let run = |tolerance: f64| {
            let mut air = Air::default();
            let mut dy = 0.0;
            let mut flags = 0;
            for _ in 0..200 {
                dy = next_dy(dy) + 0.05;
                flags += usize::from(air.movement_with(dy, false, false, tolerance));
            }
            flags
        };
        assert!(run(TOLERANCE) > 0);
        assert_eq!(run(0.07), 0);
        let mut air = Air::default();
        assert!((0..40).any(|_| air.movement_with(0.0, false, false, 0.07)));
    }
}
