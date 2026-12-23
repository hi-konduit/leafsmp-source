//! Donut-style obscuring, what a freecam or ESP client is told:
//!  * entities (and players) farther than a distance from the viewer are not sent,
//!    with no ray tracing; underground both ways a vertical limit applies too;
//!  * terrain in chunks farther than a distance is sent with everything deeper than a
//!    few blocks under the top solid block of each column as solid rock, so caves and
//!    ores do not exist for a viewer that is not near them; the near area is real, with
//!    only the enclosed ores, spawners and containers masked (`xray`).
//! The pure rules are here and unit tested; `hub` and `chunks` apply them.

#[derive(Clone, Debug)]
pub struct Obscure {
    pub depth: bool,
    /// Blocks from the player inside which terrain is sent real.
    pub depth_distance: i32,
    /// Blocks under the top solid block that far chunks keep real.
    pub depth_keep: i32,
    /// Enclosed masked blocks this close to a player are shown.
    pub reveal_radius: i32,
    /// Entities farther than this (horizontal) are not sent; 0: all are.
    pub entity_distance: i32,
    pub entity_vertical: i32,
    pub entity_hysteresis: i32,
}

impl Default for Obscure {
    fn default() -> Self {
        Self {
            depth: true,
            depth_distance: 40,
            depth_keep: 3,
            reveal_radius: 3,
            entity_distance: 48,
            entity_vertical: 24,
            entity_hysteresis: 4,
        }
    }
}

impl Obscure {
    /// Nothing is hidden (the integrated server and tests).
    pub fn off() -> Self {
        Self { depth: false, entity_distance: 0, reveal_radius: 0, ..Self::default() }
    }
}

/// Whether the entity at `target` is too far from the viewer at `viewer` to be sent.
/// `was_hidden`: it is hidden now, so it must come `entity_hysteresis` closer to be shown.
/// `both_underground` is only asked when the vertical limit could apply.
pub fn too_far(
    o: &Obscure,
    viewer: [f64; 3],
    target: [f64; 3],
    was_hidden: bool,
    both_underground: impl FnOnce() -> bool,
) -> bool {
    if o.entity_distance <= 0 {
        return false;
    }
    let give = if was_hidden { f64::from(o.entity_hysteresis) } else { 0.0 };
    let reach = (f64::from(o.entity_distance) - give).max(0.0);
    let (dx, dz) = (target[0] - viewer[0], target[2] - viewer[2]);
    if !(dx * dx + dz * dz).is_finite() || dx * dx + dz * dz > reach * reach {
        return true;
    }
    if o.entity_vertical > 0 {
        let up = (f64::from(o.entity_vertical) - give).max(0.0);
        if (target[1] - viewer[1]).abs() > up && both_underground() {
            return true;
        }
    }
    false
}

/// The horizontal distance (blocks) from `pos` to the nearest point of column (cx, cz).
pub fn column_distance(pos: [f64; 3], cx: i32, cz: i32) -> f64 {
    let near = |p: f64, c: i32| {
        let (lo, hi) = (f64::from(c * 16), f64::from(c * 16 + 16));
        (lo - p).max(0.0).max(p - hi)
    };
    let (dx, dz) = (near(pos[0], cx), near(pos[2], cz));
    (dx * dx + dz * dz).sqrt()
}

/// A column is sent far (depth masked) when its nearest point is beyond `distance`.
pub fn column_far(pos: [f64; 3], cx: i32, cz: i32, distance: i32) -> bool {
    column_distance(pos, cx, cz) > f64::from(distance)
}

/// A far column is resent real once the viewer is this much inside the distance
/// (8 blocks of hysteresis, so walking along the edge does not resend it again and again).
pub fn column_near_again(pos: [f64; 3], cx: i32, cz: i32, distance: i32) -> bool {
    column_distance(pos, cx, cz) <= f64::from((distance - 8).max(0))
}

/// How a section sits against a column's per-block rock limits.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Slab {
    /// Every block is below its column's limit: all rock.
    Rock,
    /// Straddles: blocks below their column's limit are rock.
    Partial,
    /// Every block is at or above its limit: untouched.
    Real,
}

/// `limits[x + z * 16]`: blocks with y below it are rock. The section spans `lo..=hi`.
pub fn classify(limits: &[i32; 256], lo: i32, hi: i32) -> Slab {
    let (min, max) = limits.iter().fold((i32::MAX, i32::MIN), |(a, b), &l| (a.min(l), b.max(l)));
    if hi < min {
        Slab::Rock
    } else if lo >= max {
        Slab::Real
    } else {
        Slab::Partial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_far_away_are_hidden_near_ones_not() {
        let o = Obscure::default();
        let v = [0.0, 70.0, 0.0];
        assert!(!too_far(&o, v, [20.0, 70.0, 0.0], false, || false));
        assert!(!too_far(&o, v, [47.9, 70.0, 0.0], false, || false));
        assert!(too_far(&o, v, [60.0, 70.0, 0.0], false, || false));
        // Diagonal: 40 + 40 is 56.6 away.
        assert!(too_far(&o, v, [40.0, 70.0, 40.0], false, || false));
    }
    #[test]
    fn hysteresis_stops_edge_flicker() {
        let o = Obscure::default();
        let v = [0.0, 70.0, 0.0];
        // Visible at 47 stays visible to 48; hidden at 49 needs 44 to come back.
        assert!(!too_far(&o, v, [47.0, 70.0, 0.0], false, || false));
        assert!(too_far(&o, v, [47.0, 70.0, 0.0], true, || false), "a hidden one at 47 stays hidden");
        assert!(!too_far(&o, v, [43.0, 70.0, 0.0], true, || false));
    }
    #[test]
    fn vertical_limit_only_underground() {
        let o = Obscure::default();
        let v = [0.0, 10.0, 0.0];
        assert!(!too_far(&o, v, [5.0, 50.0, 0.0], false, || false), "one is on the surface");
        assert!(too_far(&o, v, [5.0, 50.0, 0.0], false, || true), "both underground, 40 apart");
        assert!(!too_far(&o, v, [5.0, 30.0, 0.0], false, || true), "20 apart is within 24");
    }
    #[test]
    fn zero_distance_sends_everything() {
        let o = Obscure { entity_distance: 0, ..Obscure::default() };
        assert!(!too_far(&o, [0.0; 3], [9000.0, 0.0, 9000.0], false, || true));
    }
    #[test]
    fn column_distance_uses_the_nearest_edge() {
        assert_eq!(column_distance([8.0, 0.0, 8.0], 0, 0), 0.0);
        assert_eq!(column_distance([-10.0, 0.0, 8.0], 0, 0), 10.0);
        assert!(!column_far([0.0, 0.0, 0.0], 2, 0, 40), "chunk 2 starts at x=32");
        assert!(column_far([0.0, 0.0, 0.0], 3, 0, 40), "chunk 3 starts at x=48");
        assert!(column_near_again([0.0, 0.0, 0.0], 2, 0, 40));
        assert!(!column_near_again([0.0, 0.0, 0.0], 3, 0, 40));
    }
    #[test]
    fn sections_classify_against_the_limits() {
        let mut limits = [60; 256];
        assert_eq!(classify(&limits, 0, 15), Slab::Rock);
        assert_eq!(classify(&limits, 48, 63), Slab::Partial);
        assert_eq!(classify(&limits, 64, 79), Slab::Real);
        limits[5] = 100;
        assert_eq!(classify(&limits, 64, 79), Slab::Partial);
    }
}
