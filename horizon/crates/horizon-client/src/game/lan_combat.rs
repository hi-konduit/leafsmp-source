//! Leaf L18, the world side of the combat anticheat (`lan/anticheat/combat.rs`
//! holds the checks and their tests): what a guest's attack, interaction and
//! container packets are checked against. A check that is `cancel` drops the
//! action (nothing is kicked); `log` writes one line a second and changes nothing.
use super::{Game, lan::LanHost};
use horizon_client::lan::combat::{self, Bounds, Check, Response};
use horizon_protocol::packets::play::UseItemOn;
use std::time::Instant;

/// How an attack on an entity may go on.
#[derive(Clone, Copy)]
pub(super) struct Gate {
    pub allowed: bool,
    /// The hit lands, but without a critical: the server's blocks say the player stands on the ground.
    pub deny_crit: bool,
}

/// How sure a trip is.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sev {
    /// Past every tolerance: cancelled (if the check is on cancel) and logged.
    Clear,
    /// Near the edge of the tolerance: counted into a violation level. `cancel`: dropped when the check is on
    /// cancel (a hit just past the reach margin); otherwise only logged. Logged loudly only when sustained.
    Border { cancel: bool },
}

/// Whether a trip drops the action: the check is on cancel, and the trip is clear, or borderline and
/// either marked cancel or sustained.
fn trip_cancels(on_cancel: bool, sev: Sev, sustained: bool) -> bool {
    on_cancel
        && match sev {
            Sev::Clear => true,
            Sev::Border { cancel } => cancel || sustained,
        }
}

/// The entities near a guest whose boxes are remembered, in blocks.
const NEAR: f64 = 14.0;

fn bounds_of(b: horizon_core::geometry::Aabb) -> Bounds {
    let (lo, hi) = (b.min_position(), b.max_position());
    ([lo.x, lo.y, lo.z], [hi.x, hi.y, hi.z])
}

impl Game<'_> {
    /// A trip of `check` by guest `gi`: counts it, writes the throttled log line and
    /// says whether the action is to be cancelled.
    fn combat_trip(
        host: &mut LanHost,
        gi: usize,
        check: Check,
        sev: Sev,
        detail: impl FnOnce() -> String,
    ) -> bool {
        let g = &mut host.hub.guests[gi];
        let response = combat::response(check, g.uuid);
        if response == Response::Off {
            return false;
        }
        let now = Instant::now();
        let weight = if sev == Sev::Clear { 1.0 } else { 0.34 };
        let vl = g.combat.violation(check, weight, now);
        let sustained = vl >= combat::SUSTAINED_VL;
        let cancel = trip_cancels(response == Response::Cancel, sev, sustained);
        if sev == Sev::Clear || sustained {
            if g.combat.tripped(check, now) {
                super::dedicated::log(
                    "WARN",
                    &format!(
                        "[anticheat] {} {} {} ({}, vl {vl:.1}) action={}",
                        g.name,
                        check.key(),
                        if cancel { "cancelled" } else { "flagged" },
                        detail(),
                        if cancel { "cancel" } else { "log" },
                    ),
                );
            }
        } else {
            let i = check.index();
            g.combat.counts[i] = g.combat.counts[i].saturating_add(1);
        }
        cancel
    }

    fn combat_on(host: &LanHost, gi: usize, check: Check) -> bool {
        combat::response(check, host.hub.guests[gi].uuid) != Response::Off
    }

    /// The box of entity `id` as the world has it now.
    fn combat_target_bounds(&self, host: &LanHost, id: i32) -> Option<Bounds> {
        if let Some(m) = self.mobs.iter().find(|m| m.id as i32 == id) {
            return Some(bounds_of(m.bounds()));
        }
        if let Some(g) = host.hub.guests.iter().find(|g| g.entity_id == id) {
            return Some(bounds_of(g.bounds()));
        }
        if let Some((lo, hi, _)) = self.object_target(id) {
            return Some((lo, hi));
        }
        self.tracked_special_box(id).map(bounds_of)
    }

    fn combat_opaque<'a>(&'a self, host: &'a LanHost) -> impl Fn([i32; 3]) -> bool + 'a {
        let encoder = &host.hub.encoder;
        move |p: [i32; 3]| encoder.is_opaque(self.world.block(p[0], p[1], p[2]).0)
    }

    /// The eyes of guest `gi` in the pose its body has.
    fn combat_eye(host: &LanHost, gi: usize) -> [f64; 3] {
        let g = &host.hub.guests[gi];
        let height = g
            .motion
            .as_ref()
            .map_or_else(|| g.eye_height(), |m| f64::from(m.dimensions.eye_height));
        [g.position[0], g.position[1] + height, g.position[2]]
    }

    /// Once a tick per guest: the view, the boxes of the entities near, the open
    /// container and the off hand, for the checks that look back in time.
    pub(super) fn combat_tick(&mut self, host: &mut LanHost, gi: usize) {
        let g = &host.hub.guests[gi];
        let eye = Self::combat_eye(host, gi);
        let near = |lo: [f64; 3], hi: [f64; 3]| {
            (0..3).all(|k| lo[k] - NEAR < eye[k] && hi[k] + NEAR > eye[k])
        };
        let mut seen: Vec<(i32, Bounds)> = Vec::new();
        for m in self.mobs.iter().filter(|m| m.alive()) {
            let b = bounds_of(m.bounds());
            if near(b.0, b.1) {
                seen.push((m.id as i32, b));
            }
        }
        for other in host
            .hub
            .guests
            .iter()
            .filter(|o| o.conn != g.conn && host.hub.here(o) && !o.dead)
        {
            let b = bounds_of(other.bounds());
            if near(b.0, b.1) {
                seen.push((other.entity_id, b));
            }
        }
        let totem = g
            .offhand
            .as_ref()
            .is_some_and(|s| &*s.item == "minecraft:totem_of_undying");
        let (rotation, menu, tick) = ((g.yaw, g.pitch), g.menu.is_some(), host.hub.ticks);
        let tracker = &mut host.hub.guests[gi].combat;
        tracker.record(rotation, seen.into_iter(), menu, tick);
        if let Some(ticks) = tracker.note_offhand(totem, tick) {
            Self::combat_trip(host, gi, Check::TotemRefill, Sev::Clear, || {
                format!("totem back in the off hand {ticks} tick(s) after the pop")
            });
        }
    }

    /// An attack or interaction with entity `id` by guest `conn`: reach, hitbox, line of
    /// sight, view cone and busy hands. Run before the guest is turned to face the target.
    pub(super) fn combat_entity_gate(
        &mut self,
        host: &mut LanHost,
        conn: u32,
        id: i32,
        attack: bool,
    ) -> Gate {
        let mut gate = Gate { allowed: true, deny_crit: false };
        let Some(gi) = host.hub.guests.iter().position(|g| g.conn == conn) else {
            return gate;
        };
        // Operators and creative players are not checked (unless horizon-anticheat-exempt-ops=false).
        if combat::exempt(host.hub.guests[gi].permission, host.hub.guests[gi].creative()) {
            return gate;
        }
        if attack {
            gate.deny_crit = self.combat_critical(host, gi);
        }
        let Some(current) = self.combat_target_bounds(host, id) else {
            return gate;
        };
        let (latency, tick) = (
            host.hub.guests[gi].latency.load(std::sync::atomic::Ordering::Relaxed),
            host.hub.ticks,
        );
        let lag = combat::lag_ticks(latency);
        let eye = Self::combat_eye(host, gi);
        let (yaw, pitch) = (host.hub.guests[gi].yaw, host.hub.guests[gi].pitch);
        let range = self
            .as_guest(host, conn, |g| {
                g.player
                    .as_mut()
                    .and_then(|p| p.attribute("minecraft:entity_interaction_range").ok())
            })
            .flatten()
            .unwrap_or(if host.hub.guests[gi].creative() { 5.0 } else { 3.0 });
        let tracker = &host.hub.guests[gi].combat;
        let boxes = tracker.boxes(id, lag, current);
        let rotations = tracker.rotations_with((yaw, pitch));
        let before = tracker.rotations();
        let mut cancel = false;

        // Autoclicker: the attacks past the limit of the last second are dropped.
        if attack
            && Self::combat_on(host, gi, Check::ClickRate)
            && host.hub.guests[gi].combat.attacks.over(Instant::now(), combat::ATTACKS_PER_SECOND)
        {
            cancel |= Self::combat_trip(host, gi, Check::ClickRate, Sev::Clear, || {
                format!("more than {} attacks a second", combat::ATTACKS_PER_SECOND)
            });
        }
        if Self::combat_on(host, gi, Check::Reach) {
            let (ok, nearest) = combat::reach(eye, &boxes, range);
            if !ok {
                let excess = nearest - (range + combat::REACH_MARGIN);
                let sev = if excess <= combat::REACH_BORDERLINE { Sev::Border { cancel: true } } else { Sev::Clear };
                cancel |= Self::combat_trip(host, gi, Check::Reach, sev, || {
                    format!("{nearest:.2} blocks to entity {id}, range {range:.1}, lag {lag} ticks")
                });
            }
        }
        if Self::combat_on(host, gi, Check::Sight) {
            let visible = {
                let opaque = self.combat_opaque(host);
                boxes.iter().rev().any(|b| combat::visible(eye, *b, &opaque))
            };
            if !visible {
                cancel |= Self::combat_trip(host, gi, Check::Sight, Sev::Clear, || {
                    format!("no line of sight to entity {id}")
                });
            }
        }
        if Self::combat_on(host, gi, Check::Cone) && !combat::in_cone(eye, &rotations, &boxes) {
            cancel |= Self::combat_trip(host, gi, Check::Cone, Sev::Clear, || {
                format!("entity {id} is outside the view (yaw {yaw:.0}, pitch {pitch:.0})")
            });
        }
        if Self::combat_on(host, gi, Check::Hitbox) {
            let sev = match combat::aim(eye, &rotations, &boxes, range) {
                combat::Aim::Hit => None,
                combat::Aim::Near => Some(Sev::Border { cancel: false }),
                combat::Aim::Miss => Some(Sev::Clear),
            };
            if let Some(sev) = sev {
                cancel |= Self::combat_trip(host, gi, Check::Hitbox, sev, || {
                    format!("view ray misses entity {id} (yaw {yaw:.0}, pitch {pitch:.0})")
                });
            }
        }
        if attack
            && Self::combat_on(host, gi, Check::Snap)
            && combat::snapped(eye, &before, (yaw, pitch), &boxes, range)
        {
            // A 90 degree flick onto a mob is normal PvE (bow and melee), so a snap only counts toward the
            // violation level and cancels once sustained, as real aimbots snap on every hit.
            cancel |= Self::combat_trip(host, gi, Check::Snap, Sev::Border { cancel: false }, || {
                format!("view snapped onto entity {id} (yaw {yaw:.0}, pitch {pitch:.0})")
            });
        }
        if attack && Self::combat_on(host, gi, Check::Busy) && !host.hub.guests[gi].bedrock_name() {
            let busy = self.combat_busy(host, conn, gi, lag, tick);
            if let Some(what) = busy {
                cancel |= Self::combat_trip(host, gi, Check::Busy, Sev::Clear, || {
                    format!("attacks while {what}")
                });
            }
        }
        if cancel {
            gate.allowed = false;
            gate.deny_crit = false;
        }
        gate
    }

    /// Why guest `gi`'s hands are busy, if they are.
    fn combat_busy(
        &mut self,
        host: &mut LanHost,
        conn: u32,
        gi: usize,
        lag: u64,
        tick: u64,
    ) -> Option<&'static str> {
        if host.hub.guests[gi].combat.menu_blocks(tick, lag) {
            return Some("a container is open");
        }
        let using = self
            .as_guest(host, conn, |g| {
                let (slot, ticks) = g.using?;
                let stack = g.stack_in(slot).cloned()?;
                let info = g.items().get(&stack.item).cloned()?;
                // A drink or food ends by its own count; the client's count ends one ping sooner.
                let duration = info
                    .consumable
                    .as_ref()
                    .filter(|_| info.blocks_attacks.is_none())
                    .map(|c| c.ticks().max(0) as u32);
                let busy = duration.is_none_or(|d| u64::from(ticks) + lag < u64::from(d));
                busy.then_some(if info.blocks_attacks.is_some() {
                    "blocking"
                } else if duration.is_some() {
                    "eating or drinking"
                } else {
                    "using an item"
                })
            })
            .flatten();
        using
    }

    /// Whether the server's blocks say guest `gi` stands on the ground while its client
    /// claims it is in the air: a hit then must not be critical.
    fn combat_critical(&mut self, host: &mut LanHost, gi: usize) -> bool {
        let g = &host.hub.guests[gi];
        if g.on_ground || g.flying || g.fall_flying || g.vehicle.is_some() {
            return false;
        }
        let half = f64::from(g.dimensions().width) / 2.0;
        let feet = g.position;
        let facts = self.res.facts();
        let standing = combat::standing_on_block(feet, half, |p| {
            facts.get(self.world.block(p[0], p[1], p[2])).full_collision
        });
        standing
            && Self::combat_on(host, gi, Check::Critical)
            && Self::combat_trip(host, gi, Check::Critical, Sev::Clear, || {
                format!("critical from {:.3} on solid ground", feet[1])
            })
    }

    /// A click on a block with crystal, anchor and bed rules (`handleUseItemOn`): their
    /// rate, and that the face clicked can be seen from the eyes. False cancels the click.
    pub(super) fn combat_block_gate(&mut self, host: &mut LanHost, conn: u32, p: &UseItemOn) -> bool {
        let Some(gi) = host.hub.guests.iter().position(|g| g.conn == conn) else {
            return true;
        };
        let held = {
            let g = &host.hub.guests[gi];
            let slot = if p.hand == 1 { None } else { g.inventory.get(g.selected) };
            let stack = if p.hand == 1 { g.offhand.as_ref() } else { slot.and_then(|s| s.as_ref()) };
            stack.map(|s| s.item.clone())
        };
        let clicked = {
            let state = self.world.block(p.pos[0], p.pos[1], p.pos[2]);
            self.res.facts().get(state).name.clone()
        };
        let is_bed = |n: &str| n.ends_with("_bed");
        let kind = if held.as_deref() == Some("minecraft:end_crystal") {
            Some(Check::CrystalRate)
        } else if held.as_deref() == Some("minecraft:respawn_anchor") || &*clicked == "minecraft:respawn_anchor" {
            Some(Check::AnchorRate)
        } else if held.as_deref().is_some_and(is_bed) || is_bed(&clicked) {
            Some(Check::BedRate)
        } else {
            None
        };
        let Some(kind) = kind else {
            return true;
        };
        let now = Instant::now();
        let mut cancel = false;
        if Self::combat_on(host, gi, kind) {
            let t = &mut host.hub.guests[gi].combat;
            let (window, limit) = match kind {
                Check::CrystalRate => (&mut t.crystal, combat::CRYSTAL_PER_SECOND),
                Check::AnchorRate => (&mut t.anchor, combat::ANCHOR_PER_SECOND),
                _ => (&mut t.bed, combat::BED_PER_SECOND),
            };
            if window.over(now, limit) {
                cancel |= Self::combat_trip(host, gi, kind, Sev::Clear, || {
                    format!("more than {limit} clicks a second on {}", kind.key())
                });
            }
        }
        if Self::combat_on(host, gi, Check::FaceSight) {
            let eye = Self::combat_eye(host, gi);
            let face = [
                [0, -1, 0],
                [0, 1, 0],
                [0, 0, -1],
                [0, 0, 1],
                [-1, 0, 0],
                [1, 0, 0],
            ][p.face.clamp(0, 5) as usize];
            let centre = [0, 1, 2].map(|k| f64::from(p.pos[k]) + 0.5 + 0.5 * f64::from(face[k]));
            // The face centre and four points near its corners, a little outside it.
            let axis = face.iter().position(|v| *v != 0).unwrap_or(1);
            let (u, v) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            let opaque = self.combat_opaque(host);
            let visible = [(0.0, 0.0), (0.4, 0.4), (0.4, -0.4), (-0.4, 0.4), (-0.4, -0.4)]
                .iter()
                .any(|(a, b)| {
                    let mut at = centre;
                    at[u] += a;
                    at[v] += b;
                    for k in 0..3 {
                        at[k] += 0.05 * f64::from(face[k]);
                    }
                    combat::clear(eye, at, &opaque)
                });
            drop(opaque);
            if !visible {
                cancel |= Self::combat_trip(host, gi, Check::FaceSight, Sev::Clear, || {
                    format!("{} click on {:?} face {} cannot be seen", kind.key(), p.pos, p.face)
                });
            }
        }
        !cancel
    }

    /// A container click packet: more of them than a screen sends is dropped.
    pub(super) fn combat_inventory_gate(&mut self, host: &mut LanHost, conn: u32) -> bool {
        let Some(gi) = host.hub.guests.iter().position(|g| g.conn == conn) else {
            return true;
        };
        if !Self::combat_on(host, gi, Check::InventoryRate) {
            return true;
        }
        let over = host.hub.guests[gi]
            .combat
            .inventory
            .over(Instant::now(), combat::INVENTORY_PER_SECOND);
        !(over
            && Self::combat_trip(host, gi, Check::InventoryRate, Sev::Clear, || {
                format!("more than {} container clicks a second", combat::INVENTORY_PER_SECOND)
            }))
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;
    use horizon_client::lan::combat::{SUSTAINED_VL, Tracker};
    use std::time::{Duration, Instant};

    /// Drive the snap check's severity through the real tracker: `snaps` snaps `gap` apart.
    fn cancelled(snaps: usize, gap: Duration) -> usize {
        let mut t = Tracker::default();
        let mut now = Instant::now();
        let mut cancels = 0;
        for _ in 0..snaps {
            let vl = t.violation(Check::Snap, 0.34, now);
            cancels += usize::from(trip_cancels(true, Sev::Border { cancel: false }, vl >= SUSTAINED_VL));
            now += gap;
        }
        cancels
    }

    #[test]
    fn a_few_flicks_in_a_fight_are_never_cancelled() {
        // The owner's log: a snap every 2 to 13 seconds for a minute.
        assert_eq!(cancelled(10, Duration::from_secs(3)), 0);
        assert_eq!(cancelled(30, Duration::from_secs(2)), 0);
        // Even one a second for ten seconds stays below the sustained level.
        assert_eq!(cancelled(10, Duration::from_secs(1)), 0);
    }

    #[test]
    fn a_killaura_snapping_every_hit_is_still_cancelled() {
        // A snap every 100 ms (two ticks): cancelled well within a second or two.
        assert!(cancelled(40, Duration::from_millis(100)) > 20);
        // The old behaviour (clear) still cancels at once; borderline cancel flag still honoured.
        assert!(trip_cancels(true, Sev::Clear, false));
        assert!(trip_cancels(true, Sev::Border { cancel: true }, false));
        assert!(!trip_cancels(false, Sev::Clear, true));
    }
}
