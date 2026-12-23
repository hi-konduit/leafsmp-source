//! The always-on part of a POI: while a player is inside, mobs spawn in its arena up to the cap, are leashed
//! to it and credited when they die; guards (villagers, golems, the Warden) come back on a timer; and a POI
//! that has been empty for a while is cleared. This runs once per level a POI is in (`tm_pass`), because a
//! mod can only spawn and poll mobs in the level a call runs in.
use super::*;

/// A tracked mob that went missing: (uuid, roster key, last position, a player was credited with the kill).
type DeadMob = (String, String, (f64, f64, f64), bool);

/// Blocks around a region where the POI's own mobs are still looked for.
pub(super) const SWEEP_MARGIN: i32 = 16;
/// Blocks around the region where the restock mob is still looked for and brought back.
pub(super) const BOSS_MARGIN: i32 = 48;

/// A mob the POI spawned and still waits for.
pub struct Tracked {
    pub uuid: String,
    /// Roster key (the drop table and guard slot it belongs to).
    pub key: String,
    pub kind: String,
    pub pos: (f64, f64, f64),
    /// Where it spawned: a mob that leaves the arena is teleported back here.
    pub home: (f64, f64, f64),
    pub miss: u32,
    pub born: u64,
    pub guard: bool,
    /// Hunting: its distance to the nearest player at the last check, and when that was (0 = never).
    pub last_dist: f64,
    pub checked: u64,
    /// Whether it was last put back with the Glowing flag.
    pub glowing: bool,
}

/// What one POI is doing right now. Not saved: a restart starts every POI empty.
#[derive(Default)]
pub struct PoiRun {
    pub tracked: Vec<Tracked>,
    /// Kills credited to players in this POI: (kind, tick).
    pub kills: Vec<(String, u64)>,
    /// Players inside at the last scan.
    pub players: usize,
    /// Tick the last player left; None while someone is inside.
    pub empty_since: Option<u64>,
    /// Guards waiting to come back: (roster key, tick they are due).
    pub due: Vec<(String, u64)>,
    /// Tick the first combat block or item was used since the last cleanup.
    pub combat_since: Option<u64>,
    /// Combat blocks players placed: position and block id, so only those are cleared.
    pub combat_blocks: Vec<([i32; 3], String)>,
    /// A restock happened and its extra spawn has not been made yet.
    pub boss_due: bool,
    /// Tick the extra mob was spawned or first seen; its empty-POI timer never starts before this.
    pub boss_since: Option<u64>,
    /// The wave director's state (POIs with waves only).
    pub wave: super::waves::WaveRun,
}

pub(super) fn passable(block: &str) -> bool {
    block.ends_with(":air") || block.contains("water") || block.contains("lava") || block.contains("grass") && !block.contains("block")
}

impl Leaf {
    /// Set a block in `dim`: now when that is the level this call runs in, else queued for that level's pass.
    pub(super) fn tm_set(&mut self, dim: &str, pos: [i32; 3], state: &str) {
        if level::active_dimension() == dim {
            level::set_block(dim, level::BlockPos { x: pos[0], y: pos[1], z: pos[2] }, state);
        } else {
            self.tm.fix.push((dim.to_owned(), pos, state.to_owned()));
        }
    }

    /// One pass for the POIs of `dim` (the level this call runs in): the queued block fixes first, then each
    /// POI's chest, spawner, poll, guards, sweep and cleanup.
    pub(super) fn tm_pass(&mut self, dim: &str, tick: u64) {
        let Some(layout) = self.tm.layout.clone() else { return };
        let fixes: Vec<_> = std::mem::take(&mut self.tm.fix);
        for (d, pos, state) in fixes {
            if d == dim {
                level::set_block(&d, level::BlockPos { x: pos[0], y: pos[1], z: pos[2] }, &state);
            } else {
                self.tm.fix.push((d, pos, state));
            }
        }
        // Chest labels once a second, in the pass of the level their chests stand in (see `tm_chest_labels`).
        if tick.is_multiple_of(super::TICKS_PER_SECOND) {
            self.tm_chest_labels(dim);
        }
        let cfg = self.tm.cfg.clone();
        for (tid, t) in layout.temples.iter().filter(|(_, t)| t.dimension == dim) {
            let Some(poi) = cfg.poi_of(tid) else { continue };
            let (players, empty_since) = self.tm.pois.get(tid).map_or((0, None), |r| (r.players, r.empty_since));
            if !poi.restock_boss.is_empty() && tick.is_multiple_of(cfg.poll_ticks) {
                self.tm_boss(tid, t, &poi.restock_boss, players, empty_since, tick);
            }
            let waves = self.tm_has_waves(tid, t);
            if waves && tick.is_multiple_of(cfg.poll_ticks) {
                // The chests stand before the first mob does, so nothing spawns inside one.
                if players > 0 && self.tm.pois.get(tid).is_some_and(|r| r.wave.phase == super::waves::Phase::Idle) {
                    self.tm_ensure_loot_chests(t);
                }
                self.tm_waves(tid, t, tick);
            }
            // The loot chests stand whether or not a player the rules bind is inside: their labels are kept up the same way,
            // and a POI with only a creative admin in it (exempt, so counted as empty) had labels and no chests.
            if tick.is_multiple_of(100) {
                self.tm_ensure_loot_chests(t);
            }
            if players > 0 {
                if tick.is_multiple_of(100) {
                    self.tm_ensure_chest(t);
                    self.tm_ensure_blocks(t);
                }
                if tick.is_multiple_of(cfg.poll_ticks) {
                    self.tm_poll(tid, t, tick, waves);
                }
                if !waves && tick.is_multiple_of(cfg.spawn_ticks) {
                    self.tm_spawn_wave(tid, t, poi.base, players, tick);
                }
                if tick.is_multiple_of(40) {
                    self.tm_sweep(tid, t);
                }
            }
            if poi.combat {
                let due = self.tm.pois.get(tid).and_then(|r| r.combat_since).is_some_and(|s| tick.saturating_sub(s) >= cfg.combat_cleanup_seconds * TICKS_PER_SECOND);
                let emptied = players == 0 && self.tm.pois.get(tid).is_some_and(|r| r.combat_since.is_some());
                if due || emptied {
                    self.tm_clear_combat(tid, t);
                }
            }
            self.tm_repair(tid, t, tick);
            self.tm_mend(tid, t, tick);
            if players == 0
                && !waves
                && let Some(since) = empty_since
                && tick.saturating_sub(since) >= cfg.empty_despawn_seconds * TICKS_PER_SECOND
                && self.tm.pois.get(tid).is_some_and(|r| !r.tracked.is_empty())
            {
                self.tm_despawn(t, tid);
            }
        }
    }

    /// The restock mob: spawned once after a vault restock when none of its kind is around, kept inside the
    /// region (brought back to the arena centre when it leaves), and removed once the POI has been empty for
    /// `boss_empty_seconds`. Never more than one is spawned.
    fn tm_boss(&mut self, tid: &str, t: &Temple, kind: &str, players: usize, empty_since: Option<u64>, tick: u64) {
        let cfg = self.tm.cfg.clone();
        let (cx, cy, cz) = Temple::point(t.waves.arena_center);
        let home = (cx, cy + 3.0, cz);
        let mobs: Vec<_> = Self::tm_mobs_within(t, BOSS_MARGIN).into_iter().filter(|m| m.kind == kind).collect();
        if mobs.is_empty() {
            let due = self.tm.pois.get(tid).is_some_and(|r| r.boss_due);
            if due {
                let uuid = uuid_ints(&mut self.tm.rng);
                let entry = RosterEntry { temple: tid.to_owned(), key: "restock".into(), kind: kind.to_owned(), vanilla_loot: true, xp_percent: 100, ..RosterEntry::default() };
                let y = self.tm_ground(t, home.0, home.2) + 1.0;
                if players::spawn_mob(&t.dimension, home.0, y, home.2, &mob_snbt(&entry, uuid, cfg.xp_percent, &[])).is_some() {
                    let run = self.tm.pois.entry(tid.to_owned()).or_default();
                    run.boss_due = false;
                    run.boss_since = Some(tick);
                }
            }
            return;
        }
        let run = self.tm.pois.entry(tid.to_owned()).or_default();
        // One is alive: a pending restock spawns nothing.
        run.boss_due = false;
        let since = *run.boss_since.get_or_insert(tick);
        for m in &mobs {
            if !t.region().contains_pos(m.x, m.y, m.z) {
                players::teleport_mob(m.id, home.0, home.1, home.2);
            }
        }
        if players == 0 && tick.saturating_sub(empty_since.unwrap_or(0).max(since)) >= cfg.boss_empty_seconds * TICKS_PER_SECOND {
            for m in &mobs {
                players::remove_mob(m.id);
            }
            run.boss_since = None;
        }
    }

    /// Put a chest where the layout wants the vault, if that block is air (a block that is there is left alone).
    fn tm_ensure_chest(&self, t: &Temple) {
        let Some(c) = t.waves.chest else { return };
        let pos = level::BlockPos { x: c[0], y: c[1], z: c[2] };
        if level::get_block(&t.dimension, pos).is_some_and(|b| b.ends_with(":air")) {
            level::set_block(&t.dimension, pos, "minecraft:chest[facing=south]");
        }
    }

    /// The y to stand on at a flat position: the nearest floor at or below the arena center's level, else one
    /// above it; the center's own level if nothing is found.
    pub(super) fn tm_ground(&self, t: &Temple, x: f64, z: f64) -> f64 {
        let cfg = &self.tm.cfg;
        let base = t.waves.arena_center[1];
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let block = |y: i32| level::get_block(&t.dimension, level::BlockPos { x: bx, y, z: bz });
        let standable = |y: i32| match (block(y), block(y + 1), block(y + 2)) {
            (Some(f), Some(a), Some(b)) => !passable(&f) && passable(&a) && passable(&b),
            _ => false,
        };
        let down = (base - cfg.spawn_search_down..base).rev();
        let up = base..=base + cfg.spawn_search_up;
        for y in down.chain(up) {
            if standable(y) {
                return f64::from(y) + 1.0;
            }
        }
        f64::from(base)
    }

    /// Spawn one roster entry at a flat position and track it.
    fn tm_spawn_one(&mut self, tid: &str, t: &Temple, entry: &RosterEntry, at: (f64, f64), tick: u64) -> bool {
        let uuid = uuid_ints(&mut self.tm.rng);
        let snbt = mob_snbt(entry, uuid, self.tm.cfg.xp_percent, &[]);
        let y = self.tm_ground(t, at.0, at.1);
        if players::spawn_mob(&t.dimension, at.0, y, at.1, &snbt).is_none() {
            return false;
        }
        let run = self.tm.pois.entry(tid.to_owned()).or_default();
        run.tracked.push(Tracked { uuid: uuid_text(uuid), key: entry.key.clone(), kind: entry.kind.clone(), pos: (at.0, y, at.1), home: (at.0, y, at.1), miss: 0, born: tick, guard: entry.guard > 0, last_dist: 0.0, checked: 0, glowing: false });
        true
    }

    /// Top the POI up toward its cap (a few mobs per attempt), then keep its guards alive.
    fn tm_spawn_wave(&mut self, tid: &str, t: &Temple, base: u32, players: usize, tick: u64) {
        let cfg = self.tm.cfg.clone();
        let cap = mob_cap(base, players, cfg.cap_ceiling) as usize;
        let (cx, _, cz) = Temple::point(t.waves.arena_center);
        for _ in 0..cfg.spawn_burst {
            let alive = self.tm.pois.get(tid).map_or(0, |r| r.tracked.iter().filter(|m| !m.guard).count());
            if alive >= cap {
                break;
            }
            let Some(entry) = pick_roster(&cfg.roster, tid, &mut self.tm.rng).cloned() else { break };
            let phase = self.tm.rng.unit() * std::f64::consts::TAU;
            let inset = cfg.spawn_inset + self.tm.rng.unit() * (t.waves.arena_radius * 0.5);
            let (x, z) = ring_points((cx, cz), t.waves.arena_radius, inset, 1, phase)[0];
            self.tm_spawn_one(tid, t, &entry, (x, z), tick);
        }
        // Guards: keep `guard` of each alive, counting the ones already waiting to come back.
        for g in cfg.roster.iter().filter(|e| e.temple == tid && e.guard > 0) {
            let run = self.tm.pois.entry(tid.to_owned()).or_default();
            // A guard that is due is no longer waiting; every slot neither alive nor waiting is filled now
            // (the first fill, or a guard whose timer ran out).
            run.due.retain(|(k, due)| !(*k == g.key && *due <= tick));
            let alive = run.tracked.iter().filter(|m| m.key == g.key).count();
            let waiting = run.due.iter().filter(|(k, _)| *k == g.key).count();
            let want = (g.guard as usize).saturating_sub(alive + waiting);
            for _ in 0..want {
                let phase = self.tm.rng.unit() * std::f64::consts::TAU;
                let spread = 1.0 + self.tm.rng.unit() * g.spread.max(0.0);
                let at = (cx + spread * phase.cos(), cz + spread * phase.sin());
                self.tm_spawn_one(tid, t, g, at, tick);
            }
        }
    }

    /// Match tracked mobs against what lives around the arena. A tracked mob that is no longer found has died
    /// only when a player was credited with killing that kind (guards: when a player stands close, or after
    /// a long time); a mob merely not found (unloaded) stays tracked. A mob outside the arena goes back home.
    fn tm_poll(&mut self, tid: &str, t: &Temple, tick: u64, region_leash: bool) {
        let cfg = self.tm.cfg.clone();
        let mobs = Self::tm_region_mobs(t);
        let (cx, _, cz) = Temple::point(t.waves.arena_center);
        let near_players: Vec<(f64, f64, f64)> = players::online().iter().filter(|p| p.dimension == t.dimension).map(|p| (p.x, p.y, p.z)).collect();
        let per_second = TICKS_PER_SECOND.div_ceil(cfg.poll_ticks.max(1));
        let vanish_polls = (cfg.vanish_seconds * per_second) as u32;
        let lost_polls = (cfg.lost_seconds * per_second) as u32;
        let born_grace = cfg.poll_ticks * 4;
        let ttl = cfg.kill_credit_seconds * TICKS_PER_SECOND;
        let Some(run) = self.tm.pois.get_mut(tid) else { return };
        let mut dead: Vec<DeadMob> = Vec::new();
        let mut kills = std::mem::take(&mut run.kills);
        for m in run.tracked.iter_mut() {
            if let Some(found) = mobs.iter().find(|x| x.uuid == m.uuid) {
                m.pos = (found.x, found.y, found.z);
                m.miss = 0;
                // Wave mobs roam the whole build; only leaving the region sends them home.
                let leash = if region_leash {
                    (!t.region().contains_pos(found.x, found.y, found.z)).then_some(m.home)
                } else {
                    leash_target((cx, cz), t.waves.arena_radius, cfg.leash_margin, (found.x, found.z), m.home)
                };
                if let Some((x, y, z)) = leash {
                    players::teleport_mob(found.id, x, y, z);
                }
                continue;
            }
            if tick.saturating_sub(m.born) <= born_grace {
                continue;
            }
            m.miss = m.miss.saturating_add(1);
            let near = near_players.iter().any(|a| (a.0 - m.pos.0).powi(2) + (a.1 - m.pos.1).powi(2) + (a.2 - m.pos.2).powi(2) <= cfg.vanish_radius.powi(2));
            if !m.guard && m.miss >= 2 && take_kill(&mut kills, &m.kind, tick, ttl) {
                dead.push((m.uuid.clone(), m.key.clone(), m.pos, true));
            } else if (m.miss >= 3 && m.kind.ends_with(":creeper") || m.miss >= vanish_polls || m.guard && m.miss >= 3) && near || m.miss >= lost_polls {
                // Gone while a player stands close (its chunk is loaded), or gone a long while: it died to
                // something else. Nobody to credit, so no drops.
                dead.push((m.uuid.clone(), m.key.clone(), m.pos, false));
            }
        }
        run.kills = kills;
        run.tracked.retain(|m| !dead.iter().any(|(u, ..)| *u == m.uuid));
        for (_, key, pos, credited) in dead {
            if let Some(g) = cfg.roster.iter().find(|e| e.temple == tid && e.key == key && e.guard > 0) {
                let due = tick + g.respawn_seconds * TICKS_PER_SECOND;
                self.tm.pois.entry(tid.to_owned()).or_default().due.push((key, due));
            } else if credited {
                for r in roll_drops(&cfg.drops, tid, &key, &mut self.tm.rng) {
                    players::drop_stack(&t.dimension, pos.0, pos.1 + 0.5, pos.2, &stack_snbt(&r));
                }
            }
        }
        if region_leash {
            self.tm_hunt(tid, t, tick, &mobs);
            self.tm_glow(tid, t, tick, &mobs);
        }
    }

    /// A player was credited with a kill: that lets the missing mob of that kind count as dead.
    pub(crate) fn tm_credit_kill(&mut self, p: &Player, kind: &str) {
        let now = self.now;
        if let Some(tid) = self.tm.at.get(&p.id).cloned() {
            self.tm.pois.entry(tid).or_default().kills.push((kind.to_owned(), now));
        }
    }

    /// Every living mob in the POI region and a margin around it.
    pub(super) fn tm_region_mobs(t: &Temple) -> Vec<players::Mob> {
        Self::tm_mobs_within(t, SWEEP_MARGIN)
    }
    pub(super) fn tm_mobs_within(t: &Temple, margin: i32) -> Vec<players::Mob> {
        let reach = spawnzone::SpawnZone { min: t.region().min.map(|v| v - margin), max: t.region().max.map(|v| v + margin), ..Default::default() };
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (cx, cy, cz) in reach.sweep_centres() {
            for m in players::mobs_near(&t.dimension, cx, cy, cz, 64.0) {
                if seen.insert(m.id) {
                    out.push(m);
                }
            }
        }
        out
    }

    /// Remove every mob the POI spawned and forget them (the guards' timers stay).
    pub(super) fn tm_despawn(&mut self, t: &Temple, tid: &str) {
        let Some(run) = self.tm.pois.get_mut(tid) else { return };
        let uuids: BTreeSet<String> = run.tracked.drain(..).map(|m| m.uuid).collect();
        run.kills.clear();
        for m in Self::tm_region_mobs(t) {
            if uuids.contains(&m.uuid) {
                players::remove_mob(m.id);
            }
        }
    }

    /// Mobs that do not belong are removed within seconds: any mob inside the region that the spawner did not
    /// make (a spawn egg, a stray from outside, a leftover from before a restart). Owned, ridden and kept kinds
    /// (villagers, vexes an evoker calls) are spared.
    fn tm_sweep(&self, tid: &str, t: &Temple) {
        let keep_kinds = &self.config.spawn_zone.keep_kinds;
        let boss = self.tm.cfg.poi_of(tid).map(|p| p.restock_boss.as_str()).filter(|b| !b.is_empty());
        let tracked: BTreeSet<&str> = self.tm.pois.get(tid).map(|r| r.tracked.iter().map(|m| m.uuid.as_str()).collect()).unwrap_or_default();
        for m in Self::tm_region_mobs(t) {
            let verdict = SweepMob {
                spared: m.owner.is_some() || m.ridden_by.is_some() || m.kind == "minecraft:vex" || keep_kinds.contains(&m.kind) || boss.is_some_and(|b| b == m.kind),
                tracked: tracked.contains(m.uuid.as_str()),
                in_region: t.region().contains_pos(m.x, m.y, m.z),
            };
            if sweep_verdict(&verdict) == Sweep::Remove {
                players::remove_mob(m.id);
            }
        }
    }

    /// Clear the combat blocks players placed and every end crystal and minecart in the region. Only blocks the
    /// players placed are touched; the structure is never.
    fn tm_clear_combat(&mut self, tid: &str, t: &Temple) {
        let Some(run) = self.tm.pois.get_mut(tid) else { return };
        // A block whose chunk is not loaded cannot be looked at: keep it for the next cleanup.
        let mut left = Vec::new();
        for (pos, id) in std::mem::take(&mut run.combat_blocks) {
            let at = level::BlockPos { x: pos[0], y: pos[1], z: pos[2] };
            match level::get_block(&t.dimension, at) {
                None => left.push((pos, id)),
                Some(b) if b.split('[').next() == Some(id.as_str()) => {
                    level::set_block(&t.dimension, at, "minecraft:air");
                }
                Some(_) => {}
            }
        }
        run.combat_since = if left.is_empty() { None } else { run.combat_since };
        run.combat_blocks = left;
        let (min, max) = (t.region().min, t.region().max);
        let (lo, hi) = (level::BlockPos { x: min[0], y: min[1], z: min[2] }, level::BlockPos { x: max[0], y: max[1], z: max[2] });
        level::remove_entities(&t.dimension, lo, hi, "end_crystal");
        level::remove_entities(&t.dimension, lo, hi, "minecart");
    }
}
