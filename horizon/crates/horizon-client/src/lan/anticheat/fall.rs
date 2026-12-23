//! Tracks descent independently of the client's ground bit.
/// Derive ground state from block support when authoritative fall checks are enabled.
pub fn server_ground(supported: bool, dy: f64) -> bool {
    supported && dy <= 0.0
}

/// A claim of ground after a descent this short is never judged: vanilla hurts from
/// 3 blocks up, and block-edge and landing-tick rounding make a small gap normal.
pub const MIN_DESCENT: f64 = 3.5;
/// Violations (decay: one per 10 s) at which the player is also set back, on top of
/// the damage the server computes.
pub const SETBACK_VIOLATIONS: f64 = 8.0;

/// The damage vanilla `LivingEntity.causeFallDamage` would deal before armor and
/// enchantment reductions: `ceil(distance - 3)` (the server's own landing code applies
/// feather falling, slow falling, water, hay, slime, beds, powder snow, ladders and
/// the rest when the body lands on ground the server sees).
pub fn expected_damage(distance: f64, safe: f64) -> f64 {
    (distance - safe).ceil().max(0.0)
}

#[derive(Debug, Default)]
pub struct Fall {
    distance: f64,
}

impl Fall {
    /// `supported` is server-observed collision support. Returns the descent
    /// when a client reports ground without server-observed support.
    pub fn movement(&mut self, dy: f64, supported: bool, claimed_ground: bool) -> Option<f64> {
        if dy < 0.0 {
            self.distance -= dy;
        }
        if supported {
            self.distance = 0.0;
            return None;
        }
        (claimed_ground && self.distance > MIN_DESCENT).then_some(self.distance)
    }

    pub fn reset(&mut self) {
        self.distance = 0.0;
    }

    pub fn distance(&self) -> f64 {
        self.distance
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_only_counts_as_ground_while_not_ascending() {
        assert!(server_ground(true, -0.5));
        assert!(server_ground(true, 0.0));
        assert!(!server_ground(true, 0.2));
        assert!(!server_ground(false, -0.5));
    }
    #[test]
    fn spoofed_ground_does_not_erase_descent() {
        let mut fall = Fall::default();
        assert_eq!(fall.movement(-2.0, false, true), None);
        assert_eq!(fall.movement(-2.0, false, true), Some(4.0));
        assert_eq!(fall.movement(0.0, true, true), None);
        assert_eq!(fall.movement(-1.0, false, true), None);
    }
    #[test]
    fn short_descents_are_ignored() {
        let mut fall = Fall::default();
        assert_eq!(fall.movement(-3.25, false, true), None);
        assert_eq!(fall.movement(-0.25, false, true), None);
        assert_eq!(fall.movement(-0.1, false, true), Some(3.6));
    }
    #[test]
    fn vanilla_damage_formula() {
        assert_eq!(expected_damage(3.0, 3.0), 0.0);
        assert_eq!(expected_damage(3.25, 3.0), 1.0);
        assert_eq!(expected_damage(6.81, 3.0), 4.0);
        assert_eq!(expected_damage(23.0, 3.0), 20.0);
        assert_eq!(expected_damage(1.0, 3.0), 0.0);
    }
    #[test]
    fn resets_for_teleports_and_safe_contexts() {
        let mut fall = Fall::default();
        fall.movement(-8.0, false, false);
        fall.reset();
        assert_eq!(fall.movement(0.0, false, true), None);
    }
}
