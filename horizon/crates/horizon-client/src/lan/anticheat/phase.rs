//! Compare the requested path with the block collision resolver's result.
/// A large discrepancy indicates that the path crossed an obstacle.
pub fn crossed(requested: [f64; 3], resolved: [f64; 3]) -> bool {
    (0..3).any(|axis| (requested[axis] - resolved[axis]).abs() > 0.5)
}

/// Whether a move that stood in free space went through blocks. A player
/// whose box already overlapped blocks (placed or filled around them, a piston
/// or falling sand) is pushed out by the resolver and has gone through nothing,
/// and the resolver's position context cannot tell a player sneaking down
/// through scaffolding (or along a ladder or vines) from one who stands on it.
pub fn crossing(old_free: bool, climbing: bool, requested: [f64; 3], resolved: [f64; 3]) -> bool {
    old_free && !climbing && crossed(requested, resolved)
}

#[cfg(test)]
mod tests {
    use super::{crossed, crossing};

    #[test]
    fn legal_overlap_and_climbing_are_never_a_phase() {
        let (asked, got) = ([2.0, 0.0, 0.0], [0.2, 0.0, 0.0]);
        assert!(crossing(true, false, asked, got));
        // Blocks filled or placed around the player, a piston, falling sand.
        assert!(!crossing(false, false, asked, got));
        // Sneaking down scaffolding, ladders and vines.
        assert!(!crossing(true, true, [0.0, -1.0, 0.0], [0.0, -0.1, 0.0]));
        // Falling onto the ground the server also sees (nothing crossed).
        assert!(!crossing(true, false, [0.0, -0.8, 0.0], [0.0, -0.8, 0.0]));
    }

    #[test]
    fn detects_horizontal_and_vertical_crossings() {
        assert!(crossed([2.0, 0.0, 0.0], [0.2, 0.0, 0.0]));
        assert!(crossed([0.0, -2.0, 0.0], [0.0, -0.2, 0.0]));
    }

    #[test]
    fn allows_clear_movement_and_small_resolution_differences() {
        assert!(!crossed([1.0, 0.4, 0.0], [1.0, 0.4, 0.0]));
        assert!(!crossed([1.0, 0.4, 0.0], [0.9, 0.6, 0.0]));
    }
}
