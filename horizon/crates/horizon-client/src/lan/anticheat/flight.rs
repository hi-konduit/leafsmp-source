//! Conservative hover diagnostic.
/// An exposed full-block fluid surface, excluding an immersed swimmer.
pub fn fluid_surface(y: f64, fluid_below: bool, fluid_at_feet: bool) -> bool {
    fluid_below && !fluid_at_feet && (y - y.round()).abs() < 0.0001
}

#[derive(Debug, Default)]
pub struct Hover {
    ticks: u32,
    anchor: Option<[f64; 3]>,
}
impl Hover {
    /// Remember the location at the start of a candidate hover.
    pub fn remember(&mut self, position: [f64; 3]) {
        if self.ticks == 0 {
            self.anchor = Some(position);
        }
    }
    pub fn anchor(&self) -> Option<[f64; 3]> {
        self.anchor
    }
    /// Count stationary airborne ticks; a caller must exempt legitimate causes.
    pub fn tick(&mut self, airborne: bool, dy: f64, exempt: bool) -> bool {
        if !airborne || exempt || dy.abs() > 0.03 {
            self.ticks = 0;
            self.anchor = None;
            return false;
        }
        self.ticks = self.ticks.saturating_add(1);
        self.ticks == 100
    }
    pub fn reset(&mut self) {
        self.ticks = 0;
        self.anchor = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fluid_surface_excludes_swimmers_and_air() {
        assert!(fluid_surface(202.0, true, false));
        assert!(!fluid_surface(201.9, true, false));
        assert!(!fluid_surface(202.0, true, true));
        assert!(!fluid_surface(202.0, false, false));
    }
    #[test]
    fn sustained_hover_flags_once() {
        let mut hover = Hover::default();
        for _ in 0..99 {
            assert!(!hover.tick(true, 0.0, false));
        }
        assert!(hover.tick(true, 0.0, false));
        assert!(!hover.tick(true, 0.0, false));
    }
    #[test]
    fn ground_exemptions_and_vertical_motion_reset() {
        let mut hover = Hover::default();
        for _ in 0..99 {
            hover.tick(true, 0.0, false);
        }
        assert!(!hover.tick(true, 0.0, true));
        for _ in 0..99 {
            hover.tick(true, 0.0, false);
        }
        assert!(!hover.tick(false, 0.0, false));
        for _ in 0..99 {
            hover.tick(true, 0.0, false);
        }
        assert!(!hover.tick(true, 0.1, false));
    }
}
