//! Server-sent pushes (knockback, explosions, wind charges, mace smashes).
//! The server's own body does not keep them as velocity, so movement that
//! follows is explained by this window instead of by `PlayerMotion.velocity`.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// A push explains movement for this long after it was sent.
const GRACE_MS: u64 = 6_000;
/// While the player is still airborne the window keeps reaching this far ahead...
const AIRBORNE_MS: u64 = 1_500;
/// ...up to this long after the push began.
const CAP_MS: u64 = 20_000;

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Interior mutability: `Guest::send` only has `&self`.
#[derive(Debug, Default)]
pub struct Impulse {
    started: AtomicU64,
    until: AtomicU64,
}

impl Impulse {
    pub fn mark(&self) {
        self.mark_at(now_ms());
    }

    pub fn mark_at(&self, now: u64) {
        if self.until.load(Relaxed) <= now {
            self.started.store(now, Relaxed);
        }
        self.until.fetch_max(now + GRACE_MS, Relaxed);
    }

    /// Whether a push still explains movement. Airborne players keep it alive
    /// (a wind charge or slime launch lasts as long as the flight).
    pub fn active(&self, on_ground: bool) -> bool {
        self.active_at(now_ms(), on_ground)
    }

    pub fn active_at(&self, now: u64, on_ground: bool) -> bool {
        let until = self.until.load(Relaxed);
        if now >= until {
            return false;
        }
        if !on_ground {
            let cap = self.started.load(Relaxed) + CAP_MS;
            self.until.fetch_max((now + AIRBORNE_MS).min(cap), Relaxed);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knockback_explosion_and_wind_charge_explain_movement_for_a_while() {
        let i = Impulse::default();
        assert!(!i.active_at(1_000, true));
        i.mark_at(1_000);
        assert!(i.active_at(1_001, true));
        assert!(i.active_at(1_000 + GRACE_MS - 1, true));
        assert!(!i.active_at(1_000 + GRACE_MS, true));
    }

    #[test]
    fn a_long_flight_keeps_the_window_open_up_to_the_cap() {
        let i = Impulse::default();
        i.mark_at(1_000);
        let mut t = 1_000;
        while t < 1_000 + CAP_MS - 1_000 {
            assert!(i.active_at(t, false), "airborne at {t}");
            t += 1_000;
        }
        // Still on the cap: it ends, however long the player stays airborne.
        assert!(!i.active_at(1_000 + CAP_MS + GRACE_MS, false));
    }

    #[test]
    fn a_new_push_after_expiry_starts_a_new_window() {
        let i = Impulse::default();
        i.mark_at(1_000);
        assert!(!i.active_at(20_000, true));
        i.mark_at(20_000);
        assert!(i.active_at(21_000, true));
    }
}
