//! Log-only movement diagnostics for unresolved prediction cases.
#[derive(Debug, Default)]
pub struct Climb {
    ticks: u32,
    /// Moves left in which a fast fall just before still explains a rise.
    bounce: u32,
}
/// A drop this fast in one move is a fall of about 3 blocks or more.
const FAST_FALL: f64 = -0.6;
const BOUNCE_MOVES: u32 = 80;
impl Climb {
    /// Every move: a slime block, bed or similar throws a fast faller back up
    /// by as much as it fell, and only the client knows it bounced.
    pub fn note(&mut self, dy: f64) {
        if dy <= FAST_FALL {
            self.bounce = BOUNCE_MOVES;
        } else {
            self.bounce = self.bounce.saturating_sub(1);
        }
    }
    pub fn bounced(&self) -> bool {
        self.bounce > 0
    }
    pub fn tick(&mut self, dy: f64, expected_y: f64, exempt: bool) -> bool {
        if exempt || dy <= 0.05 || expected_y > 0.1 {
            self.ticks = 0;
            return false;
        }
        self.ticks = self.ticks.saturating_add(1);
        self.ticks == 12
    }
    pub fn reset(&mut self) {
        self.ticks = 0;
        self.bounce = 0;
    }
}
pub fn step(dy: f64, expected_y: f64, from_ground: bool, exempt: bool) -> bool {
    !exempt && from_ground && dy > 1.0 && expected_y < 0.1
}
pub fn elytra(delta: [f64; 3], velocity: [f64; 3], exempt: bool) -> bool {
    !exempt && delta[0].hypot(delta[2]) > 4.0 + 2.0 * velocity[0].hypot(velocity[2])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sustained_unexplained_climb_is_detected() {
        let mut c = Climb::default();
        for _ in 0..11 {
            assert!(!c.tick(0.2, 0.0, false));
        }
        assert!(c.tick(0.2, 0.0, false));
    }
    #[test]
    fn climb_exemptions_and_velocity_reset_counter() {
        let mut c = Climb::default();
        for _ in 0..11 {
            c.tick(0.2, 0.0, false);
        }
        assert!(!c.tick(0.2, 0.0, true));
        for _ in 0..11 {
            c.tick(0.2, 0.0, false);
        }
        assert!(!c.tick(0.2, 0.4, false));
    }
    #[test]
    fn a_slime_bounce_after_a_fast_fall_is_not_a_climb() {
        let mut c = Climb::default();
        c.note(-1.4);
        assert!(c.bounced());
        // The caller treats the next rise as exempt while the memory lasts.
        for _ in 0..BOUNCE_MOVES - 1 {
            c.note(0.3);
            assert!(c.bounced());
        }
        c.note(0.3);
        assert!(!c.bounced());
        // A plain jump (never a fast fall) is no bounce.
        let mut j = Climb::default();
        j.note(-0.08);
        assert!(!j.bounced());
        c.note(-1.0);
        c.reset();
        assert!(!c.bounced());
    }
    #[test]
    fn step_and_elytra_have_velocity_allowances() {
        assert!(step(1.2, 0.0, true, false));
        assert!(!step(1.2, 0.5, true, false));
        assert!(!step(1.2, 0.0, true, true));
        assert!(elytra([6.0, 0.0, 0.0], [0.0; 3], false));
        assert!(!elytra([6.0, 0.0, 0.0], [2.0, 0.0, 0.0], false));
        assert!(!elytra([6.0, 0.0, 0.0], [0.0; 3], true));
    }
}
