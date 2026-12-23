//! Wave mobs hunt, and glow now and then. All numbers are `[temples.director]` and apply to every POI that runs the
//! wave director.
//!
//! The mod API cannot set a mob's attack target, so hunting is built from what it can do: wave mobs spawn with a long
//! `follow_range` (the game's own target goals then notice players that far away), and every `retarget_seconds` each
//! mob picks the nearest player inside the POI; one that got hardly any closer since the last look (stuck or idle) and is
//! still far from that player is nudged a few blocks closer, or put at a valid spawn point near the players when it
//! is very far or cannot be nudged. A mob never leaves the region. Ranged mobs and witches are left alone once they
//! are within `ranged_range`. Glow: the Glowing flag can only be given when a mob is created, so a glow window puts
//! each living wave mob back as itself (same UUID, position and health) with the flag set, then again without it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hunt {
    Leave,
    Nudge,
    Warp,
}

/// What to do with a mob `dist` blocks from its target that got `progress` blocks closer since the last look
/// (negative: it moved away). A mob that is making progress is left alone, however it gets there.
pub fn hunt_action(dist: f64, progress: f64, ranged: bool, d: &Director) -> Hunt {
    let hold = if ranged { d.ranged_range } else { d.hunt_near };
    if dist <= hold || progress >= d.stuck_move {
        Hunt::Leave
    } else if dist > d.warp_distance {
        Hunt::Warp
    } else {
        Hunt::Nudge
    }
}

/// The point `step` blocks from `from` toward `to` (never past it), flat.
pub fn toward(from: (f64, f64), to: (f64, f64), step: f64) -> (f64, f64) {
    let (dx, dz) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dz);
    if len < 1e-6 {
        return from;
    }
    let s = step.min(len);
    (from.0 + dx / len * s, from.1 + dz / len * s)
}

/// Roster kinds are written with or without the `minecraft:` prefix; compare without it.
fn kind_in(list: &[String], kind: &str) -> bool {
    let bare = |s: &str| s.strip_prefix("minecraft:").unwrap_or(s).to_owned();
    list.iter().any(|k| bare(k) == bare(kind))
}

fn dist3(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

impl Leaf {
    /// The y to stand on at a flat position, within a few blocks of `y0`, or None (a wall, a pit, no chunk).
    fn tm_floor_near(t: &Temple, x: f64, z: f64, y0: f64) -> Option<f64> {
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let base = y0.floor() as i32;
        let block = |y: i32| level::get_block(&t.dimension, level::BlockPos { x: bx, y, z: bz });
        for y in [base, base + 1, base - 1, base + 2, base - 2, base - 3, base + 3] {
            if let (Some(f), Some(a), Some(b)) = (block(y - 1), block(y), block(y + 1))
                && !poi::passable(&f)
                && poi::passable(&a)
                && poi::passable(&b)
            {
                return Some(f64::from(y));
            }
        }
        None
    }

    /// A valid spawn point near the players for a mob at `from`: free floor, inside the region, not nearer than
    /// `min_distance` to any player, and nearer to `target` than the mob is. One of the three closest, at random.
    fn tm_warp_point(&mut self, t: &Temple, ppl: &[(f64, f64, f64)], target: (f64, f64, f64), from: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
        let min = self.tm.cfg.director.min_distance;
        let here = dist3(from, target);
        let mut ok: Vec<(f64, (f64, f64, f64))> = Vec::new();
        for p in &t.waves.spawn_points {
            let at = (f64::from(p[0]) + 0.5, f64::from(p[1]), f64::from(p[2]) + 0.5);
            let d = dist3(at, target);
            if d >= here || ppl.iter().any(|a| dist3(*a, at) < min) || !t.region().contains_pos(at.0, at.1, at.2) {
                continue;
            }
            ok.push((d, at));
        }
        ok.sort_by(|a, b| a.0.total_cmp(&b.0));
        ok.truncate(3);
        while !ok.is_empty() {
            let i = (self.tm.rng.next_u64() % ok.len() as u64) as usize;
            let (_, at) = ok.remove(i);
            let c = |dy: i32| level::get_block(&t.dimension, level::BlockPos { x: at.0.floor() as i32, y: at.1 as i32 + dy, z: at.2.floor() as i32 });
            if let (Some(f), Some(a), Some(b)) = (c(-1), c(0), c(1))
                && !poi::passable(&f)
                && poi::passable(&a)
                && poi::passable(&b)
            {
                return Some(at);
            }
        }
        None
    }

    /// Hunting and glowing for one wave POI. `mobs` are the living mobs around the region (this poll's scan).
    pub(super) fn tm_hunt(&mut self, tid: &str, t: &Temple, tick: u64, mobs: &[players::Mob]) {
        let cfg = self.tm.cfg.clone();
        let d = &cfg.director;
        if !d.hunt || self.tm.pois.get(tid).is_none_or(|r| r.wave.phase != waves::Phase::Active) {
            return;
        }
        let ppl: Vec<(f64, f64, f64)> = players::online().iter().filter(|p| p.dimension == t.dimension && self.tm.at.get(&p.id).is_some_and(|x| x == tid)).map(|p| (p.x, p.y, p.z)).collect();
        if ppl.is_empty() {
            return;
        }
        let every = d.retarget_seconds * TICKS_PER_SECOND;
        let due: Vec<(usize, String, bool, bool)> = self.tm.pois.get(tid).map(|r| r.tracked.iter().enumerate().filter(|(_, m)| !m.guard && tick.saturating_sub(m.checked) >= every).map(|(i, m)| (i, m.uuid.clone(), kind_in(&d.ranged_kinds, &m.kind), kind_in(&d.flying_kinds, &m.kind))).collect()).unwrap_or_default();
        for (i, uuid, ranged, flying) in due {
            let Some(found) = mobs.iter().find(|x| x.uuid == uuid) else { continue };
            let at = (found.x, found.y, found.z);
            let Some(&target) = ppl.iter().min_by(|a, b| dist3(**a, at).total_cmp(&dist3(**b, at))) else { continue };
            let Some(m) = self.tm.pois.get_mut(tid).and_then(|r| r.tracked.get_mut(i)) else { continue };
            let dist = dist3(at, target);
            let first = m.checked == 0;
            let progress = m.last_dist - dist;
            m.last_dist = dist;
            m.checked = tick;
            if first {
                continue;
            }
            let mut act = hunt_action(dist, progress, ranged, d);
            if act == Hunt::Nudge {
                let hold = if ranged { d.ranged_range } else { d.hunt_near };
                let step = d.nudge_blocks.min((dist - hold).max(1.0));
                // Flyers have no floor: they may be moved through the air, trying a few heights and shorter steps.
                let mut spot = None;
                for frac in [1.0, 0.6, 0.3] {
                    let (nx, nz) = toward((at.0, at.2), (target.0, target.2), step * frac);
                    let air = |y: f64| {
                        let b = |dy: i32| level::get_block(&t.dimension, level::BlockPos { x: nx.floor() as i32, y: y.floor() as i32 + dy, z: nz.floor() as i32 });
                        matches!((b(0), b(1)), (Some(a), Some(c)) if poi::passable(&a) && poi::passable(&c))
                    };
                    let y = Self::tm_floor_near(t, nx, nz, at.1).or_else(|| if flying { [0.0, 1.0, -1.0, 2.0, -2.0].iter().map(|dy| at.1 + dy).find(|y| air(*y)) } else { None });
                    if let Some(y) = y.filter(|y| t.region().contains_pos(nx, *y, nz)) {
                        spot = Some((nx, y, nz));
                        break;
                    }
                }
                match spot {
                    Some((nx, y, nz)) => {
                        players::teleport_mob(found.id, nx, y, nz);
                    }
                    None => act = Hunt::Warp,
                }
            }
            if act == Hunt::Warp
                && let Some((x, y, z)) = self.tm_warp_point(t, &ppl, target, at)
            {
                players::teleport_mob(found.id, x, y, z);
            }
        }
    }

    /// The glow window: every `glow_every_seconds` all living wave mobs glow for `glow_seconds`.
    pub(super) fn tm_glow(&mut self, tid: &str, t: &Temple, tick: u64, mobs: &[players::Mob]) {
        let cfg = self.tm.cfg.clone();
        let d = &cfg.director;
        if d.glow_every_seconds == 0 {
            return;
        }
        let Some(run) = self.tm.pois.get_mut(tid) else { return };
        if run.wave.phase != waves::Phase::Active {
            run.wave.glow_next = 0;
            run.wave.glow_off = None;
            return;
        }
        if run.wave.glow_next == 0 {
            run.wave.glow_next = tick + d.glow_every_seconds * TICKS_PER_SECOND;
        }
        let on = if run.wave.glow_off.is_some_and(|off| tick >= off) {
            run.wave.glow_off = None;
            Some(false)
        } else if run.wave.glow_off.is_none() && tick >= run.wave.glow_next {
            run.wave.glow_next = tick + d.glow_every_seconds * TICKS_PER_SECOND;
            run.wave.glow_off = Some(tick + d.glow_seconds * TICKS_PER_SECOND);
            Some(true)
        } else {
            None
        };
        let Some(on) = on else { return };
        let todo: Vec<(String, String)> = run.tracked.iter().filter(|m| !m.guard && m.glowing != on).map(|m| (m.uuid.clone(), m.key.clone())).collect();
        for (uuid, key) in todo {
            let Some(found) = mobs.iter().find(|x| x.uuid == uuid) else { continue };
            let Some(entry) = cfg.roster.iter().find(|e| e.temple == tid && e.key == key) else { continue };
            let Some(ints) = uuid_parse(&uuid) else { continue };
            let attrs = [("minecraft:follow_range", d.follow_range)];
            let snbt = mob_snbt_ex(entry, ints, cfg.xp_percent, if d.hunt { &attrs } else { &[] }, on, Some(found.health));
            players::remove_mob(found.id);
            let mut back = players::spawn_mob(&t.dimension, found.x, found.y, found.z, &snbt).is_some();
            if !back {
                back = players::spawn_mob(&t.dimension, found.x, found.y + 0.2, found.z, &snbt).is_some();
            }
            if back && let Some(m) = self.tm.pois.get_mut(tid).and_then(|r| r.tracked.iter_mut().find(|m| m.uuid == uuid)) {
                m.glowing = on;
                m.born = tick;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stuck_far_mobs_are_nudged_then_warped_and_the_rest_are_left() {
        let d = Director::default();
        assert_eq!(hunt_action(30.0, 0.2, false, &d), Hunt::Nudge, "stuck and far");
        assert_eq!(hunt_action(60.0, 0.2, false, &d), Hunt::Warp, "stuck and very far");
        assert_eq!(hunt_action(30.0, 5.0, false, &d), Hunt::Leave, "already closing in");
        assert_eq!(hunt_action(30.0, -3.0, false, &d), Hunt::Nudge, "moving away or circling");
        assert_eq!(hunt_action(3.0, 0.0, false, &d), Hunt::Leave, "close enough to fight");
        assert_eq!(hunt_action(10.0, 0.0, true, &d), Hunt::Leave, "ranged mobs hold at range");
        assert_eq!(hunt_action(25.0, 0.0, true, &d), Hunt::Nudge, "ranged mobs still come within range");
    }
    #[test]
    fn nudge_moves_toward_without_overshooting() {
        assert_eq!(toward((0.0, 0.0), (10.0, 0.0), 4.0), (4.0, 0.0));
        assert_eq!(toward((0.0, 0.0), (2.0, 0.0), 4.0), (2.0, 0.0));
        assert_eq!(toward((1.0, 1.0), (1.0, 1.0), 4.0), (1.0, 1.0));
    }
    #[test]
    fn kinds_match_with_or_without_the_prefix() {
        let l = vec!["minecraft:vex".to_string(), "blaze".to_string()];
        assert!(kind_in(&l, "vex") && kind_in(&l, "minecraft:blaze") && !kind_in(&l, "zombie"));
    }
    #[test]
    fn uuid_round_trips() {
        let u = [0x1234_5678, -2, 0x4abc_def0, -1];
        assert_eq!(uuid_parse(&uuid_text(u)), Some(u));
        assert_eq!(uuid_parse("nope"), None);
    }
}
