//! Diagnostic for failure to carry a server-sent horizontal impulse.
#[derive(Debug, Default)]
pub struct Knockback {
    pending: Option<Pending>,
}
#[derive(Debug)]
struct Pending {
    direction: [f64; 2],
    expected: f64,
    carried: f64,
    ticks: u32,
}
impl Knockback {
    pub fn impulse(&mut self, velocity: [f64; 3], ping_ms: i32) {
        let length = velocity[0].hypot(velocity[2]);
        self.pending = (length >= 0.2).then(|| Pending {
            direction: [velocity[0] / length, velocity[2] / length],
            expected: length * 0.1,
            carried: 0.0,
            ticks: 6 + (ping_ms.clamp(0, 2000) as u32 / 50),
        });
    }
    pub fn movement(&mut self, delta: [f64; 3], exempt: bool) -> bool {
        if exempt {
            self.pending = None;
            return false;
        }
        let Some(p) = self.pending.as_mut() else {
            return false;
        };
        p.carried += (delta[0] * p.direction[0] + delta[2] * p.direction[1]).max(0.0);
        p.ticks = p.ticks.saturating_sub(1);
        if p.ticks != 0 {
            return false;
        }
        let flagged = p.carried < p.expected;
        self.pending = None;
        flagged
    }
    pub fn reset(&mut self) {
        self.pending = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_impulse_is_detected() {
        let mut k = Knockback::default();
        k.impulse([0.4, 0.0, 0.0], 0);
        for _ in 0..5 {
            assert!(!k.movement([0.0; 3], false));
        }
        assert!(k.movement([0.0; 3], false));
    }
    #[test]
    fn carried_and_obstructed_impulses_are_allowed() {
        let mut k = Knockback::default();
        k.impulse([0.4, 0.0, 0.0], 0);
        for _ in 0..6 {
            assert!(!k.movement([0.1, 0.0, 0.0], false));
        }
        k.impulse([0.4, 0.0, 0.0], 0);
        for _ in 0..10 {
            assert!(!k.movement([0.0; 3], true));
        }
    }
}
