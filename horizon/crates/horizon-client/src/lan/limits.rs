//! Leaf L24: crash and lag hardening for the inbound side of the server. The
//! protocol layer already bounds frames (2 MiB), inflated packets (8 MiB), NBT
//! (2 MiB, depth 512) and every string; what is here covers the rest: too many
//! connections from one address, a packet panic, a position out of the world,
//! and item data too big to send back.
use horizon_world::nbt::{self, Tag};
use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Open connections one address may hold (a status ping holds one briefly).
pub const MAX_CONNECTIONS_PER_IP: usize = 12;
/// New connections one address may make in [`CONNECT_WINDOW`].
pub const MAX_CONNECTS_PER_WINDOW: usize = 40;
pub const CONNECT_WINDOW: Duration = Duration::from_secs(10);
/// Open connections in all (each is a thread).
pub const MAX_CONNECTIONS: usize = 2048;

/// Packets a second a player may average when `rate-limit` is 0 (vanilla's
/// "off"). A real client sends tens; a negative `rate-limit` still turns it off.
pub const DEFAULT_RATE_LIMIT: i32 = 500;

/// The packets-a-second limit in force for the configured `rate-limit`.
pub fn effective_rate_limit(configured: i32) -> i32 {
    match configured {
        0 => DEFAULT_RATE_LIMIT,
        n if n < 0 => 0,
        n => n,
    }
}

/// The most component data (NBT bytes) one creative-mode stack may carry, so
/// 36 of them still fit one inventory packet (2 MiB) with room to spare.
pub const MAX_STACK_DATA_BYTES: usize = 32 * 1024;

/// Whether the saved-form components of a stack fit [`MAX_STACK_DATA_BYTES`].
pub fn stack_data_fits<'a>(components: impl IntoIterator<Item = &'a Tag>) -> bool {
    let mut total = 0usize;
    for tag in components {
        match nbt::write_network(tag, nbt::Limits::default()) {
            Ok(bytes) => total += bytes.len(),
            Err(_) => return false,
        }
        if total > MAX_STACK_DATA_BYTES {
            return false;
        }
    }
    true
}

/// A position inside the world (`Mth.clamp` in `ServerGamePacketListenerImpl`:
/// 3.0E7 horizontally, 2.0E7 vertically), or none for NaN and infinity.
pub fn sane_position(p: [f64; 3]) -> Option<[f64; 3]> {
    if p.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some([
        p[0].clamp(-3.0e7, 3.0e7),
        p[1].clamp(-2.0e7, 2.0e7),
        p[2].clamp(-3.0e7, 3.0e7),
    ])
}

/// Run `f`; if it panics, the panic message instead of unwinding on. One bad
/// packet then disconnects its sender rather than stopping the server.
pub fn guarded<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_owned())
    })
}

#[derive(Default)]
struct Entry {
    open: usize,
    recent: VecDeque<Instant>,
}

/// Connection admission by address: a cap on open connections per address and
/// on how fast one address connects. Loopback is exempt: a proxy in front
/// (Velocity) is every player's address, and has its own throttle.
pub struct IpGate {
    per_ip: usize,
    per_window: usize,
    window: Duration,
    total: usize,
    state: Mutex<(HashMap<IpAddr, Entry>, usize)>,
}

impl Default for IpGate {
    fn default() -> Self {
        Self::new(
            MAX_CONNECTIONS_PER_IP,
            MAX_CONNECTS_PER_WINDOW,
            CONNECT_WINDOW,
            MAX_CONNECTIONS,
        )
    }
}

/// A held connection slot; dropping it frees the slot.
pub struct Permit {
    gate: Arc<IpGate>,
    ip: IpAddr,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        state.1 = state.1.saturating_sub(1);
        if let Some(e) = state.0.get_mut(&self.ip) {
            e.open = e.open.saturating_sub(1);
            if e.open == 0 && e.recent.is_empty() {
                state.0.remove(&self.ip);
            }
        }
    }
}

impl IpGate {
    pub fn new(per_ip: usize, per_window: usize, window: Duration, total: usize) -> Self {
        Self {
            per_ip,
            per_window,
            window,
            total,
            state: Mutex::default(),
        }
    }

    /// A slot for a new connection from `ip`, or none when the address (or the
    /// server) is over a limit.
    pub fn admit(self: &Arc<Self>, ip: IpAddr, now: Instant) -> Option<Permit> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.1 >= self.total {
            return None;
        }
        if !ip.to_canonical().is_loopback() {
            let window = self.window;
            if state.0.len() > 4096 {
                // Addresses with nothing open and nothing recent are dead weight.
                state.0.retain(|_, e| {
                    e.recent.retain(|t| now.duration_since(*t) < window);
                    e.open > 0 || !e.recent.is_empty()
                });
            }
            let entry = state.0.entry(ip).or_default();
            while entry
                .recent
                .front()
                .is_some_and(|t| now.duration_since(*t) >= window)
            {
                entry.recent.pop_front();
            }
            if entry.open >= self.per_ip || entry.recent.len() >= self.per_window {
                return None;
            }
            entry.open += 1;
            entry.recent.push_back(now);
        }
        state.1 += 1;
        Some(Permit {
            gate: self.clone(),
            ip: ip.to_canonical(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([203, 0, 113, n])
    }

    #[test]
    fn one_address_holds_a_few_connections() {
        let gate = Arc::new(IpGate::new(3, 100, Duration::from_secs(10), 100));
        let now = Instant::now();
        let held: Vec<_> = (0..3).map(|_| gate.admit(ip(1), now).unwrap()).collect();
        assert!(gate.admit(ip(1), now).is_none(), "the fourth is refused");
        assert!(gate.admit(ip(2), now).is_some(), "another address is not");
        drop(held);
        assert!(gate.admit(ip(1), now).is_some(), "closing frees slots");
    }

    #[test]
    fn a_fast_connector_is_throttled_then_forgiven() {
        let gate = Arc::new(IpGate::new(100, 5, Duration::from_secs(10), 100));
        let t0 = Instant::now();
        for _ in 0..5 {
            drop(gate.admit(ip(1), t0).unwrap());
        }
        assert!(gate.admit(ip(1), t0).is_none(), "a sixth in the window");
        assert!(gate.admit(ip(1), t0 + Duration::from_secs(9)).is_none());
        assert!(gate.admit(ip(1), t0 + Duration::from_secs(11)).is_some());
    }

    #[test]
    fn loopback_is_exempt_but_the_total_holds() {
        let gate = Arc::new(IpGate::new(1, 1, Duration::from_secs(10), 4));
        let now = Instant::now();
        let lo = IpAddr::from([127, 0, 0, 1]);
        let held: Vec<_> = (0..4).map(|_| gate.admit(lo, now).unwrap()).collect();
        assert!(gate.admit(lo, now).is_none(), "the server-wide cap");
        drop(held);
        let mapped: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        assert!(gate.admit(mapped, now).is_some(), "v4-mapped loopback too");
    }

    #[test]
    fn dropped_permits_leave_no_entry_behind() {
        let gate = Arc::new(IpGate::new(2, 100, Duration::from_secs(10), 100));
        let now = Instant::now();
        drop(gate.admit(ip(9), now));
        let state = gate.state.lock().unwrap();
        assert_eq!(state.1, 0);
        // `recent` keeps the address until the window passes, bounded by the prune.
        assert!(state.0.len() <= 1);
    }

    #[test]
    fn the_rate_limit_default_is_on_and_negative_turns_it_off() {
        assert_eq!(effective_rate_limit(0), DEFAULT_RATE_LIMIT);
        assert_eq!(effective_rate_limit(10), 10);
        assert_eq!(effective_rate_limit(-1), 0);
        assert!(DEFAULT_RATE_LIMIT >= 200, "a real client stays far under it");
    }

    #[test]
    fn positions_outside_the_world_are_clamped_and_garbage_refused() {
        assert_eq!(sane_position([1.0, 64.0, -2.5]), Some([1.0, 64.0, -2.5]));
        assert_eq!(
            sane_position([1.0e300, -1.0e300, 4.0e7]),
            Some([3.0e7, -2.0e7, 3.0e7])
        );
        assert_eq!(sane_position([f64::NAN, 0.0, 0.0]), None);
        assert_eq!(sane_position([0.0, f64::INFINITY, 0.0]), None);
        assert_eq!(sane_position([0.0, 0.0, f64::NEG_INFINITY]), None);
    }

    #[test]
    fn a_panic_becomes_an_error() {
        assert_eq!(guarded(|| 7), Ok(7));
        let err = guarded(|| -> u8 { panic!("bad packet {}", 3) }).unwrap_err();
        assert_eq!(err, "bad packet 3");
        let err = guarded(|| -> u8 { panic!("static") }).unwrap_err();
        assert_eq!(err, "static");
        let v: Vec<u8> = Vec::new();
        assert!(guarded(|| v[3]).unwrap_err().contains("index out of bounds"));
    }

    #[test]
    fn stack_data_is_capped() {
        let small = Tag::compound([("k", Tag::String("v".into()))]);
        assert!(stack_data_fits([&small]));
        let big = Tag::compound([("k", Tag::String("x".repeat(MAX_STACK_DATA_BYTES).as_str().into()))]);
        assert!(!stack_data_fits([&big]));
        // Several components add up.
        let half = Tag::compound([(
            "k",
            Tag::String("x".repeat(MAX_STACK_DATA_BYTES / 2 + 100).as_str().into()),
        )]);
        assert!(stack_data_fits([&half]));
        assert!(!stack_data_fits([&half, &half]));
    }
}
