//! Combat tag (Leaf L23): who fought another player in the last 15 s. A tagged
//! player who disconnects is killed (items drop, see `game/lan.rs`). The Leaf SMP mod keeps
//! its own clock for the action bar and the teleport block; both use 15 s.
//! Plain data with an explicit clock so it is unit tested without a server.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// How long a fight tags both players.
pub const WINDOW_MS: u64 = 15_000;

#[derive(Default)]
pub struct Tags {
    until: HashMap<String, u64>,
}

impl Tags {
    /// Tag both sides of a hit between two different players.
    pub fn tag(&mut self, a: &str, b: &str, now_ms: u64) {
        if a == b {
            return;
        }
        for id in [a, b] {
            self.until.insert(id.to_owned(), now_ms + WINDOW_MS);
        }
    }
    /// Milliseconds left on `id`'s tag.
    pub fn remaining(&self, id: &str, now_ms: u64) -> u64 {
        self.until.get(id).map_or(0, |u| u.saturating_sub(now_ms))
    }
    /// Remove `id`'s tag; true when it was still running.
    pub fn take(&mut self, id: &str, now_ms: u64) -> bool {
        let live = self.remaining(id, now_ms) > 0;
        self.until.remove(id);
        self.until.retain(|_, u| *u > now_ms);
        live
    }
    /// A death ends the fight.
    pub fn clear(&mut self, id: &str) {
        self.until.remove(id);
    }
}

static TAGS: Mutex<Option<Tags>> = Mutex::new(None);

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn with<R>(f: impl FnOnce(&mut Tags, u64) -> R) -> R {
    let mut guard = TAGS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Tags::default), now_ms())
}

/// A hit between players reached its victim.
pub fn tag(a: &str, b: &str) {
    with(|t, now| t.tag(a, b, now));
}
/// Whether `id` was tagged; consumes the tag.
pub fn take(id: &str) -> bool {
    with(|t, now| t.take(id, now))
}
pub fn clear(id: &str) {
    with(|t, _| t.clear(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_are_tagged_for_fifteen_seconds() {
        let mut t = Tags::default();
        t.tag("a", "b", 1_000);
        assert_eq!(t.remaining("a", 1_000), 15_000);
        assert_eq!(t.remaining("b", 6_000), 10_000);
        assert_eq!(t.remaining("a", 16_000), 0);
        assert_eq!(t.remaining("c", 1_000), 0);
    }

    #[test]
    fn self_hits_do_not_tag() {
        let mut t = Tags::default();
        t.tag("a", "a", 0);
        assert_eq!(t.remaining("a", 0), 0);
    }

    #[test]
    fn take_reports_live_tags_once() {
        let mut t = Tags::default();
        t.tag("a", "b", 0);
        assert!(t.take("a", 14_999));
        assert!(!t.take("a", 14_999));
        assert!(!t.take("b", 15_000));
    }

    #[test]
    fn a_new_hit_extends_the_tag_and_death_clears_it() {
        let mut t = Tags::default();
        t.tag("a", "b", 0);
        t.tag("a", "c", 10_000);
        assert_eq!(t.remaining("a", 20_000), 5_000);
        t.clear("a");
        assert_eq!(t.remaining("a", 20_000), 0);
    }
}
