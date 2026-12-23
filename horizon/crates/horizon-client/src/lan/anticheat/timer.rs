//! Wall-clock client tick budget. A burst absorbs network jitter and delayed packets.
use std::time::Instant;

#[derive(Debug)]
pub struct Timer {
    last: Instant,
    balance: f64,
}

impl Timer {
    pub fn new(now: Instant) -> Self {
        Self {
            last: now,
            balance: 0.0,
        }
    }

    /// Returns the budget deficit beyond the allowed burst, if any.
    pub fn tick(&mut self, now: Instant, ping_ms: i32) -> Option<f64> {
        let elapsed = now
            .checked_duration_since(self.last)
            .unwrap_or_default()
            .as_secs_f64();
        self.last = now;
        // Do not build unlimited credit while idle.
        self.balance = (self.balance - elapsed * 20.0).max(0.0) + 1.0;
        let tolerance = 40.0 + f64::from(ping_ms.clamp(0, 2000)) * 0.02;
        if self.balance > tolerance {
            Some(self.balance - tolerance)
        } else {
            None
        }
    }

    pub fn reset(&mut self, now: Instant) {
        self.last = now;
        self.balance = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn normal_ticks_and_jitter_are_allowed() {
        let now = Instant::now();
        let mut t = Timer::new(now);
        for n in 0..100 {
            assert_eq!(t.tick(now + Duration::from_millis(n * 50), 100), None);
        }
        for _ in 0..35 {
            assert_eq!(t.tick(now + Duration::from_secs(5), 100), None);
        }
    }

    #[test]
    fn detects_sustained_fast_ticks_and_resets() {
        let now = Instant::now();
        let mut t = Timer::new(now);
        let mut violations = 0;
        for n in 0..100 {
            violations += usize::from(t.tick(now + Duration::from_millis(n * 10), 0).is_some());
        }
        assert!(violations > 0);
        t.reset(now + Duration::from_secs(10));
        assert_eq!(t.tick(now + Duration::from_secs(10), 0), None);
    }

    #[test]
    fn ping_allows_larger_burst() {
        let now = Instant::now();
        let mut low = Timer::new(now);
        let mut high = Timer::new(now);
        for _ in 0..50 {
            low.tick(now, 0);
            high.tick(now, 1000);
        }
        assert!(low.tick(now, 0).is_some());
        assert!(high.tick(now, 1000).is_none());
    }
}
