//! Line-of-sight geometry and the viewer exemptions of entity hiding. Entities
//! are no longer ray traced to decide what a viewer is sent (see `obscure`: distance
//! only); what remains is the shared segment walk (`clear`, `bounds_hidden`), which
//! the combat checks (`anticheat::combat`, reach and sight) still use, and the
//! reasons an entity must always be sent to a viewer (`exemptions`).

/// The box `bounds_hidden` rays go to is this much larger on every side.
pub const MARGIN: f64 = 1.0;

/// Whether the segment from `eye` to `to` crosses no opaque block: an
/// Amanatides and Woo walk over the cells between them. The cell holding the
/// eye is not tested, so an eye inside a block (a pearl in a corner) sees out.
pub fn clear(eye: [f64; 3], to: [f64; 3], opaque: impl Fn([i32; 3]) -> bool) -> bool {
    let cell = |p: [f64; 3]| p.map(|v| v.floor() as i32);
    let end = cell(to);
    let mut at = cell(eye);
    let d = [0, 1, 2].map(|k| to[k] - eye[k]);
    let step = d.map(|v| {
        if v > 0.0 {
            1
        } else if v < 0.0 {
            -1
        } else {
            0
        }
    });
    // The segment's parameter (0 at the eye, 1 at `to`) where each axis next
    // leaves its cell, and how much it takes to cross one cell on that axis.
    let mut t_max = [0, 1, 2].map(|k| {
        if step[k] == 0 {
            f64::INFINITY
        } else {
            let edge = if step[k] > 0 { at[k] + 1 } else { at[k] };
            (f64::from(edge) - eye[k]) / d[k]
        }
    });
    let t_delta = [0, 1, 2].map(|k| {
        if step[k] == 0 {
            f64::INFINITY
        } else {
            1.0 / d[k].abs()
        }
    });
    while at != end {
        let next = (0..3)
            .filter(|&k| at[k] != end[k])
            .map(|k| t_max[k])
            .fold(f64::INFINITY, f64::min);
        // Cross all tied axes together. Cells touched only at an edge or corner
        // do not prove occlusion, so they must not hide an entity.
        for k in 0..3 {
            if at[k] != end[k] && t_max[k] == next {
                at[k] += step[k];
                t_max[k] += t_delta[k];
            }
        }
        if opaque(at) {
            return false;
        }
    }
    true
}

/// Test an arbitrary bounding box, enlarged equally on every axis.
pub fn bounds_hidden(
    eye: [f64; 3],
    bounds: ([f64; 3], [f64; 3]),
    opaque: impl Fn([i32; 3]) -> bool,
) -> bool {
    let lo = bounds.0.map(|x| x - MARGIN);
    let hi = bounds.1.map(|x| x + MARGIN);
    // Invalid or very large boxes cannot be checked within a bounded amount of work.
    if (0..3)
        .any(|k| !lo[k].is_finite() || !hi[k].is_finite() || hi[k] < lo[k] || hi[k] - lo[k] > 16.0)
    {
        return false;
    }
    // Include corners, edge midpoints, face centres and interior points. Larger
    // boxes receive more samples, with spacing no greater than one block.
    let steps = std::array::from_fn::<_, 3, _>(|k| ((hi[k] - lo[k]).ceil() as usize).max(2));
    for x in 0..=steps[0] {
        for y in 0..=steps[1] {
            for z in 0..=steps[2] {
                let indices = [x, y, z];
                let point = std::array::from_fn(|k| {
                    lo[k] + (hi[k] - lo[k]) * indices[k] as f64 / steps[k] as f64
                });
                if clear(eye, point, &opaque) {
                    return false;
                }
            }
        }
    }
    true
}

/// The thrown ender pearl entity (Leaf pearl ESP).
pub const PEARL: &str = "minecraft:ender_pearl";

/// Viewer-specific reasons an entity must remain available.
#[derive(Default)]
pub struct Exemptions {
    pub self_entity: bool,
    pub riding: bool,
    pub interacting: bool,
    pub owned_projectile: bool,
    pub leash: bool,
    pub boss: bool,
    pub recent_drop: bool,
    /// Leaf `horizon-pearl-glow`: a thrown ender pearl is always sent.
    pub pearl: bool,
}
impl Exemptions {
    pub fn any(&self) -> bool {
        self.self_entity
            || self.riding
            || self.interacting
            || self.owned_projectile
            || self.leash
            || self.boss
            || self.recent_drop
            || self.pearl
    }
}

/// The viewer-specific exemptions of `e` for the viewer with entity id
/// `viewer` and UUID `uuid`. `related`: `e` is in the viewer's riding tree;
/// `interacting`: the viewer attacked or used it this tick.
pub fn exemptions(
    e: &super::entity::EntityState,
    viewer: i32,
    uuid: u128,
    related: bool,
    interacting: bool,
) -> Exemptions {
    Exemptions {
        self_entity: e.id == viewer,
        riding: related,
        interacting,
        owned_projectile: e.visibility.owner == Some(viewer)
            || e.visibility.owner_uuid == Some(uuid),
        leash: e.leash == Some(viewer),
        boss: e.visibility.boss,
        recent_drop: e.visibility.dropper == Some(uuid),
        pearl: e.kind == PEARL && horizon_world::leaf_rules::pearl_glow(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opaque cells as a set; everything else is air.
    fn walls(cells: &[[i32; 3]]) -> impl Fn([i32; 3]) -> bool + '_ {
        move |p| cells.contains(&p)
    }

    #[test]
    fn exemptions_follow_the_entity_state() {
        use super::super::entity::EntityState;
        let (viewer, uuid) = (7, 0xabcd_u128);
        let mut e = EntityState {
            id: 40,
            ..Default::default()
        };
        assert!(!exemptions(&e, viewer, uuid, false, false).any());
        // Another viewer's projectile, drop, or leash holder is no exemption.
        e.visibility.owner = Some(8);
        e.visibility.owner_uuid = Some(1);
        e.visibility.dropper = Some(1);
        e.leash = Some(8);
        assert!(!exemptions(&e, viewer, uuid, false, false).any());
        assert!(exemptions(&e, 40, uuid, false, false).self_entity);
        assert!(exemptions(&e, viewer, uuid, true, false).riding);
        assert!(exemptions(&e, viewer, uuid, false, true).interacting);
        for set in [
            (|e: &mut EntityState| e.visibility.owner = Some(7)) as fn(&mut EntityState),
            |e| e.visibility.owner_uuid = Some(0xabcd),
            |e| e.visibility.dropper = Some(0xabcd),
            |e| e.leash = Some(7),
            |e| e.visibility.boss = true,
        ] {
            let mut e = EntityState {
                id: 40,
                ..Default::default()
            };
            set(&mut e);
            assert!(exemptions(&e, viewer, uuid, false, false).any());
        }
    }

    #[test]
    fn a_wall_blocks_the_ray_and_open_air_does_not() {
        let wall = [[2, 1, 0], [2, 2, 0]];
        assert!(!clear([0.5, 1.5, 0.5], [4.5, 1.5, 0.5], walls(&wall)));
        assert!(clear([0.5, 1.5, 0.5], [4.5, 1.5, 0.5], walls(&[])));
        // Over the wall: the ray passes above it.
        assert!(clear([0.5, 4.5, 0.5], [4.5, 4.5, 0.5], walls(&wall)));
        // A diagonal that slips past the corner of the wall.
        assert!(clear([0.5, 1.5, 0.5], [4.5, 1.5, 3.5], walls(&[[2, 1, 0]])));
    }

    #[test]
    fn edge_and_corner_touches_do_not_occlude() {
        assert!(clear([0.5, 0.5, 0.5], [2.5, 2.5, 0.5], |p| p == [1, 0, 0]));
        assert!(clear([0.5, 0.5, 0.5], [2.5, 2.5, 2.5], |p| p == [1, 0, 0]));
        assert!(!clear([0.5, 0.5, 0.5], [2.5, 2.5, 0.5], |p| p == [1, 1, 0]));
    }

    #[test]
    fn an_eye_inside_a_block_sees_out_of_it() {
        // The eye is in the opaque block at (0, 1, 0), and the air beyond it is open.
        let own_block = [[0, 1, 0]];
        assert!(clear([0.5, 1.5, 0.5], [4.5, 1.5, 0.5], walls(&own_block)));
        // Only the eye's own block is passed over: a wall further out still blocks.
        let with_wall = [[0, 1, 0], [2, 1, 0]];
        assert!(!clear([0.5, 1.5, 0.5], [4.5, 1.5, 0.5], walls(&with_wall)));
        // An eye outside any block is blocked by the same wall as anyone else.
        assert!(!clear(
            [-0.5, 1.5, 0.5],
            [4.5, 1.5, 0.5],
            walls(&[[2, 1, 0]])
        ));
    }

    #[test]
    fn large_and_invalid_boxes_fail_open() {
        let eye = [0.5, 1.5, 0.5];
        let wall = |p: [i32; 3]| p[0] == 2;
        let huge = ([5.0, 0.0, 0.0], [40.0, 2.0, 2.0]);
        assert!(!bounds_hidden(eye, huge, wall));
        let nan = ([f64::NAN; 3], [1.0; 3]);
        assert!(!bounds_hidden(eye, nan, wall));
    }
}
