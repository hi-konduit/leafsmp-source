//! Conservative displacement detection, with allowance for server velocity.
/// Returns true only for a move well beyond the server's known velocity.
pub fn too_large(delta: [f64; 3], velocity: [f64; 3]) -> bool {
    let length = |v: [f64; 3]| v.into_iter().map(|x| x * x).sum::<f64>().sqrt();
    length(delta) > 20.0 + length(velocity) * 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_unexplained_move_is_flagged() {
        assert!(too_large([25.0, 0.0, 0.0], [0.0; 3]));
    }
    #[test]
    fn ordinary_and_velocity_driven_moves_are_allowed() {
        assert!(!too_large([9.9, 0.0, 0.0], [0.0; 3]));
        assert!(!too_large([30.0, 0.0, 0.0], [8.0, 0.0, 0.0]));
    }
}
