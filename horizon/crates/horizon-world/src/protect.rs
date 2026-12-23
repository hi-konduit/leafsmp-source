//! Protected zones (Leaf spawn protection): boxes in which explosions break
//! nothing and fire and fluid spreading in from outside change nothing. Players'
//! own edits are the mod's business (`leafsmp` spawnzone); this covers the world
//! itself. Set once at startup from `horizon-protect-*`; read on hot paths, so a
//! relaxed flag short-circuits the empty case.
use std::sync::{
    RwLock,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    /// 0 overworld, 1 nether, 2 end.
    pub dim: u8,
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl Zone {
    pub fn contains(&self, dim: u8, p: [i32; 3]) -> bool {
        dim == self.dim && (0..3).all(|k| (self.min[k]..=self.max[k]).contains(&p[k]))
    }
}

static ZONES: RwLock<Vec<Zone>> = RwLock::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);
static EXPLOSIONS: AtomicBool = AtomicBool::new(false);
static ENVIRONMENT: AtomicBool = AtomicBool::new(false);
static BUFFER: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// `kind` ("explosion", "fire", "fluid"), dimension, position, extra text.
type Report = fn(&str, u8, [i32; 3], &str);
static REPORT: std::sync::OnceLock<Report> = std::sync::OnceLock::new();

/// `dimension,minX,minY,minZ,maxX,maxY,maxZ`; the dimension is `minecraft:overworld`,
/// `minecraft:the_nether` or `minecraft:the_end` (or the short names).
pub fn parse(text: &str) -> Result<Zone, String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() != 7 {
        return Err(format!("protect zone needs 7 comma-separated values, got {}", parts.len()));
    }
    let dim = match parts[0].strip_prefix("minecraft:").unwrap_or(parts[0]) {
        "overworld" => 0,
        "the_nether" | "nether" => 1,
        "the_end" | "end" => 2,
        other => return Err(format!("unknown dimension {other}")),
    };
    let mut n = [0i32; 6];
    for (i, v) in parts[1..].iter().enumerate() {
        n[i] = v.parse().map_err(|_| format!("bad number {v}"))?;
    }
    let (a, b) = ([n[0], n[1], n[2]], [n[3], n[4], n[5]]);
    Ok(Zone { dim, min: [0, 1, 2].map(|k| a[k].min(b[k])), max: [0, 1, 2].map(|k| a[k].max(b[k])) })
}

/// Install the zones and switches. An empty list switches everything off.
pub fn configure(zones: Vec<Zone>, explosions: bool, environment: bool, buffer: i32) {
    BUFFER.store(buffer.max(0), Ordering::Relaxed);
    let any = !zones.is_empty();
    *ZONES.write().unwrap() = zones;
    ANY.store(any, Ordering::Relaxed);
    EXPLOSIONS.store(any && explosions, Ordering::Relaxed);
    ENVIRONMENT.store(any && environment, Ordering::Relaxed);
}

/// Where blocked attempts are reported (the audit log).
pub fn set_reporter(f: Report) {
    let _ = REPORT.set(f);
}
pub fn report(kind: &str, dim: u8, p: [i32; 3], text: &str) {
    if let Some(f) = REPORT.get() {
        f(kind, dim, p, text);
    }
}

pub fn explosions_on() -> bool {
    EXPLOSIONS.load(Ordering::Relaxed)
}
pub fn contains(dim: u8, p: [i32; 3]) -> bool {
    ANY.load(Ordering::Relaxed) && ZONES.read().unwrap().iter().any(|z| z.contains(dim, p))
}
/// Whether `p` is in a zone or within `margin` blocks of one.
pub fn near(dim: u8, p: [i32; 3], margin: i32) -> bool {
    ANY.load(Ordering::Relaxed)
        && ZONES.read().unwrap().iter().any(|z| {
            dim == z.dim && (0..3).all(|k| (z.min[k] - margin..=z.max[k] + margin).contains(&p[k]))
        })
}
/// Machines (pistons, dispensers) may not act on this block: it is in a zone or its buffer.
pub fn machine_blocked(dim: u8, p: [i32; 3]) -> bool {
    ENVIRONMENT.load(Ordering::Relaxed) && near(dim, p, BUFFER.load(Ordering::Relaxed))
}
/// Falling blocks and mobs may not land on or break this block: it is in a zone.
pub fn world_blocked(dim: u8, p: [i32; 3]) -> bool {
    ENVIRONMENT.load(Ordering::Relaxed) && contains(dim, p)
}
/// An explosion must not touch this block.
pub fn explosion_blocked(dim: u8, p: [i32; 3]) -> bool {
    explosions_on() && contains(dim, p)
}
/// Fire or fluid at `from` may not change `to`: `to` is inside a zone `from` is not
/// (spreading within a zone is not touched).
pub fn spread_blocked(dim: u8, from: [i32; 3], to: [i32; 3]) -> bool {
    ENVIRONMENT.load(Ordering::Relaxed) && contains(dim, to) && !contains(dim, from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffer_and_machine_rules() {
        let z = parse("minecraft:overworld,0,0,0,10,10,10").unwrap();
        assert!(z.contains(0, [10, 10, 10]) && !z.contains(0, [11, 5, 5]));
        configure(vec![z], true, true, 8);
        assert!(near(0, [18, 5, 5], 8) && !near(0, [19, 5, 5], 8));
        assert!(machine_blocked(0, [-8, 5, 5]) && !machine_blocked(0, [-9, 5, 5]));
        assert!(world_blocked(0, [5, 5, 5]) && !world_blocked(0, [12, 5, 5]));
        assert!(!machine_blocked(1, [5, 5, 5]), "other dimension");
        configure(vec![], true, true, 8);
        assert!(!machine_blocked(0, [5, 5, 5]));
    }
    #[test]
    fn parse_and_contain() {
        let z = parse("minecraft:overworld,-46,50,-78,14,320,-18").unwrap();
        assert!(z.contains(0, [-46, 50, -78]) && z.contains(0, [14, 320, -18]));
        assert!(!z.contains(0, [15, 60, -20]) && !z.contains(1, [0, 60, -20]));
        assert!(parse("overworld,1,2,3").is_err());
        assert!(parse("mars,0,0,0,1,1,1").is_err());
        let z = parse("nether,5,5,5,0,0,0").unwrap();
        assert_eq!((z.dim, z.min, z.max), (1, [0; 3], [5; 3]));
    }
}
