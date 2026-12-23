//! The wave director: a POI with `[[temples.wave]]` rows and layout `spawn_points` runs its waves on its own.
//! Wave 1 starts when a player is inside; each cleared wave is followed by a bigger one; after the last one the
//! POI rests 30 to 60 s and starts over. Everyone leaving removes the wave mobs and resets to wave 1.
//! The state machine is pure (`next_step`) so it is unit-tested; the rest talks to the host.
use super::poi::Tracked;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    /// Nobody was inside: the next player starts wave 1.
    #[default]
    Idle,
    /// A wave is out: mobs are being spawned and fought.
    Active,
    /// Cleared; the next wave starts at this tick.
    Gap(u64),
    /// Last wave cleared; wave 1 starts again at this tick.
    Break(u64),
}

pub fn phase_word(p: Phase) -> &'static str {
    match p {
        Phase::Idle => "idle",
        Phase::Active => "active",
        Phase::Gap(_) => "gap",
        Phase::Break(_) => "break",
    }
}

/// What one POI's director is doing. Not saved.
#[derive(Default)]
pub struct WaveRun {
    pub phase: Phase,
    /// The current (or just cleared) wave, from 1.
    pub number: u32,
    /// Roster keys still to spawn this wave.
    pub queue: Vec<String>,
    /// Mobs in this wave (for the bar).
    pub total: u32,
    pub started: u64,
    /// Tick the break began and how long it lasts (for the bar).
    pub break_from: u64,
    pub overcharged: bool,
    /// Consecutive spawn attempts that found no point at a fair distance.
    pub stall: u32,
    /// Players who see the bar.
    pub bar: BTreeSet<String>,
    /// Glow windows: the tick the next one starts (0 = not set yet) and the tick the current one ends.
    pub glow_next: u64,
    pub glow_off: Option<u64>,
}

/// What the director does next, from the facts. `alive` counts wave mobs still out.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Begin this wave.
    Start(u32),
    /// The wave ended: Gap (more to come) or Break (it was the last).
    Cleared { last: bool },
    /// Rested: back to wave 1.
    Restart,
}

#[allow(clippy::too_many_arguments)]
pub fn next_step(phase: Phase, number: u32, last: u32, queue_left: usize, alive: usize, tick: u64, started: u64, timeout_ticks: u64) -> Step {
    match phase {
        Phase::Idle => Step::Start(1),
        Phase::Active if queue_left == 0 && alive == 0 || tick.saturating_sub(started) >= timeout_ticks => Step::Cleared { last: number >= last },
        Phase::Active => Step::Wait,
        Phase::Gap(until) if tick >= until => Step::Start(number + 1),
        Phase::Break(until) if tick >= until => Step::Restart,
        _ => Step::Wait,
    }
}

/// How many of a group to spawn: the wave's count, scaled for the players inside and the altar overcharge.
pub fn scaled(count: u32, players: usize, extra_percent: u32, overcharge: Option<u32>) -> u32 {
    let extra = u64::from(extra_percent) * (players.max(1) as u64 - 1);
    let mut pct = 100 + extra;
    if let Some(o) = overcharge {
        pct = pct * u64::from(o) / 100;
    }
    ((u64::from(count) * pct).div_ceil(100) as u32).max(1)
}

/// The mobs of one wave before the shuffle: every group scaled by the players inside and the overcharge.
/// A `unique` group (a boss) never scales: its count is `min(count, 1)`, however many players raid.
pub fn wave_queue(mobs: &[super::config::WaveMob], players: usize, extra_percent: u32, overcharge: Option<u32>) -> Vec<String> {
    let mut queue = Vec::new();
    for m in mobs {
        let n = if m.unique { m.count.min(1) } else { scaled(m.count, players, extra_percent, overcharge) };
        for _ in 0..n {
            queue.push(m.key.clone());
        }
    }
    queue
}

impl Leaf {
    /// Does this POI run the director? It needs wave rows and spawn points; otherwise the old spawner runs.
    pub(super) fn tm_has_waves(&self, tid: &str, t: &Temple) -> bool {
        !t.waves.spawn_points.is_empty() && self.tm.cfg.wave.iter().any(|w| w.temple == tid)
    }

    fn tm_inside(&self, tid: &str) -> Vec<String> {
        self.tm.at.iter().filter(|(_, t)| t.as_str() == tid).map(|(p, _)| p.clone()).collect()
    }

    /// One director pass (every poll): state machine, spawning and the bar.
    pub(super) fn tm_waves(&mut self, tid: &str, t: &Temple, tick: u64) {
        let cfg = self.tm.cfg.clone();
        let d = &cfg.director;
        let defs: Vec<&WaveDef> = {
            let mut v: Vec<_> = cfg.wave.iter().filter(|w| w.temple == tid).collect();
            v.sort_by_key(|w| w.number);
            v
        };
        let last = defs.len() as u32;
        let inside = self.tm_inside(tid);
        let (players, empty_since) = self.tm.pois.get(tid).map_or((0, None), |r| (r.players, r.empty_since));
        if players == 0 {
            let gone = empty_since.is_some_and(|s| tick.saturating_sub(s) >= d.empty_reset_seconds * TICKS_PER_SECOND);
            if gone && self.tm.pois.get(tid).is_some_and(|r| r.wave.phase != Phase::Idle || !r.tracked.is_empty() || !r.wave.bar.is_empty()) {
                self.tm_despawn(t, tid);
                let run = self.tm.pois.entry(tid.to_owned()).or_default();
                for id in std::mem::take(&mut run.wave.bar) {
                    players::remove_boss_bar(&id, &wave_bar_id(tid));
                }
                run.wave = WaveRun::default();
            }
            return;
        }
        let alive = self.tm.pois.get(tid).map_or(0, |r| r.tracked.iter().filter(|m| !m.guard).count());
        let overcharge = self.state.altars.contains_key(if tid == "autumn" { "fall" } else { tid }).then_some(d.overcharge_percent);
        let (phase, number, queue_left, started) = {
            let w = &self.tm.pois.entry(tid.to_owned()).or_default().wave;
            (w.phase, w.number, w.queue.len(), w.started)
        };
        match next_step(phase, number, last, queue_left, alive, tick, started, d.wave_timeout_seconds * TICKS_PER_SECOND) {
            Step::Wait => {}
            Step::Start(n) => {
                let Some(def) = defs.iter().find(|w| w.number == n) else { return };
                let mut queue = wave_queue(&def.mobs, players, d.extra_player_percent, overcharge);
                // Shuffle so the groups come mixed (Fisher-Yates).
                for i in (1..queue.len()).rev() {
                    let j = (self.tm.rng.next_u64() % (i as u64 + 1)) as usize;
                    queue.swap(i, j);
                }
                let total = queue.len() as u32;
                let w = &mut self.tm.pois.entry(tid.to_owned()).or_default().wave;
                *w = WaveRun { phase: Phase::Active, number: n, queue, total, started: tick, overcharged: overcharge.is_some(), bar: std::mem::take(&mut w.bar), ..WaveRun::default() };
                let sub = format!("§7{}{}", def.title, if overcharge.is_some() { " §c(overcharged)" } else { "" });
                for id in &inside {
                    players::send_title(id, &format!("§6Wave {n}/{last}"), Some(&sub), Some(5), Some(40), Some(10));
                }
            }
            Step::Cleared { last: was_last } => {
                // Timed out: whatever is left is removed.
                if alive > 0 || queue_left > 0 {
                    self.tm_despawn(t, tid);
                }
                let secs = if was_last { d.break_min_seconds + self.tm.rng.range(0, (d.break_max_seconds - d.break_min_seconds) as u32) as u64 } else { d.wave_gap_seconds };
                let until = tick + secs * TICKS_PER_SECOND;
                let w = &mut self.tm.pois.entry(tid.to_owned()).or_default().wave;
                w.queue.clear();
                w.break_from = tick;
                w.phase = if was_last { Phase::Break(until) } else { Phase::Gap(until) };
                for id in &inside {
                    if was_last {
                        players::tell(id, &format!("§6[{}] §aThe last wave is down! It rests for {secs} s, then it starts over.", t.name));
                    } else {
                        players::send_action_bar(id, &format!("§aWave {number} cleared! The next one is coming..."));
                    }
                }
            }
            Step::Restart => {
                let w = &mut self.tm.pois.entry(tid.to_owned()).or_default().wave;
                w.phase = Phase::Idle;
                w.number = 0;
            }
        }
        if tick.is_multiple_of(cfg.spawn_ticks) {
            self.tm_wave_spawn(tid, t, tick);
        }
        self.tm_wave_bar(tid, &t.name, &inside, last, tick);
    }

    /// Spawn up to `burst` mobs of the queue at fair spawn points, within the alive cap.
    fn tm_wave_spawn(&mut self, tid: &str, t: &Temple, tick: u64) {
        let cfg = self.tm.cfg.clone();
        let d = &cfg.director;
        let ppl: Vec<(f64, f64, f64)> = players::online().iter().filter(|p| p.dimension == t.dimension && self.tm.at.get(&p.id).is_some_and(|x| x == tid)).map(|p| (p.x, p.y, p.z)).collect();
        for _ in 0..d.burst {
            let (alive, key, stall) = {
                let run = self.tm.pois.entry(tid.to_owned()).or_default();
                if run.wave.phase != Phase::Active {
                    return;
                }
                (run.tracked.iter().filter(|m| !m.guard).count(), run.wave.queue.last().cloned(), run.wave.stall)
            };
            let Some(key) = key else { return };
            if alive >= d.max_alive as usize {
                return;
            }
            let Some(entry) = cfg.roster.iter().find(|e| e.temple == tid && e.key == key).cloned() else {
                self.tm.pois.entry(tid.to_owned()).or_default().wave.queue.pop();
                continue;
            };
            let Some(at) = self.tm_pick_spawn(t, &ppl, d.min_distance, d.max_distance, stall >= 3) else {
                self.tm.pois.entry(tid.to_owned()).or_default().wave.stall += 1;
                return;
            };
            let uuid = uuid_ints(&mut self.tm.rng);
            let attrs = [("minecraft:follow_range", d.follow_range)];
            let snbt = mob_snbt(&entry, uuid, cfg.xp_percent, if d.hunt { &attrs } else { &[] });
            let (x, y, z) = (f64::from(at[0]) + 0.5, f64::from(at[1]), f64::from(at[2]) + 0.5);
            if players::spawn_mob(&t.dimension, x, y, z, &snbt).is_none() {
                return;
            }
            let run = self.tm.pois.entry(tid.to_owned()).or_default();
            run.wave.queue.pop();
            run.wave.stall = 0;
            run.tracked.push(Tracked { uuid: uuid_text(uuid), key: entry.key.clone(), kind: entry.kind.clone(), pos: (x, y, z), home: (x, y, z), miss: 0, born: tick, guard: false, last_dist: 0.0, checked: 0, glowing: false });
        }
    }

    /// A random spawn point (feet cell) that has solid floor and two free cells now and lies at a fair distance
    /// from the players inside (`relaxed` drops the minimum, for a POI where every point is close).
    fn tm_pick_spawn(&mut self, t: &Temple, ppl: &[(f64, f64, f64)], min: f64, max: f64, relaxed: bool) -> Option<Pt> {
        let pts = &t.waves.spawn_points;
        for _ in 0..12 {
            let p = pts[(self.tm.rng.next_u64() % pts.len() as u64) as usize];
            let near = ppl.iter().map(|a| ((a.0 - f64::from(p[0]) - 0.5).powi(2) + (a.1 - f64::from(p[1])).powi(2) + (a.2 - f64::from(p[2]) - 0.5).powi(2)).sqrt()).fold(f64::INFINITY, f64::min);
            if !ppl.is_empty() && (near > max || near < min && !relaxed) {
                continue;
            }
            let at = |dy: i32| level::get_block(&t.dimension, level::BlockPos { x: p[0], y: p[1] + dy, z: p[2] });
            if let (Some(f), Some(a), Some(b)) = (at(-1), at(0), at(1))
                && !poi::passable(&f)
                && poi::passable(&a)
                && poi::passable(&b)
            {
                return Some(p);
            }
        }
        None
    }

    /// The boss bar: wave number and what is left, or the break countdown. Created for players who come in,
    /// removed for those who leave.
    fn tm_wave_bar(&mut self, tid: &str, name: &str, inside: &[String], last: u32, tick: u64) {
        let Some(run) = self.tm.pois.get_mut(tid) else { return };
        let alive = run.tracked.iter().filter(|m| !m.guard).count();
        let w = &mut run.wave;
        let id = wave_bar_id(tid);
        let secs_to = |until: u64| until.saturating_sub(tick).div_ceil(TICKS_PER_SECOND);
        let (title, health, color) = match w.phase {
            Phase::Active => {
                let left = alive + w.queue.len();
                let mark = if w.overcharged { " §c§lOVERCHARGED" } else { "" };
                (format!("§6{name} §7- §eWave {}/{last} §7- §c{left} left{mark}", w.number), left as f32 / w.total.max(1) as f32, if w.overcharged { BossBarColor::Red } else { BossBarColor::Yellow })
            }
            Phase::Gap(until) => (format!("§aWave {} cleared §7- next wave in {}s", w.number, secs_to(until)), 1.0, BossBarColor::Green),
            Phase::Break(until) => {
                let span = (until.saturating_sub(w.break_from)).max(1);
                (format!("§aAll {last} waves cleared! §7Starting over in {}s", secs_to(until)), until.saturating_sub(tick) as f32 / span as f32, BossBarColor::Green)
            }
            Phase::Idle => (format!("§6{name} §7- §ewave 1 incoming"), 1.0, BossBarColor::Yellow),
        };
        let bar = BossBar { id: id.clone(), title, health: health.clamp(0.0, 1.0), color, division: BossBarDivision::NotchedTen, darken_sky: false, dragon_music: false, create_fog: false };
        for p in inside {
            if w.bar.insert(p.clone()) {
                players::create_boss_bar(p, &bar);
            } else {
                players::update_boss_bar(p, &bar);
            }
        }
        let gone: Vec<String> = w.bar.iter().filter(|p| !inside.contains(p)).cloned().collect();
        for p in gone {
            players::remove_boss_bar(&p, &id);
            w.bar.remove(&p);
        }
    }
}

pub fn wave_bar_id(tid: &str) -> String {
    format!("leaf_wave_{tid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn director_runs_wave_after_wave_then_rests_then_restarts() {
        let t = 12_000;
        assert_eq!(next_step(Phase::Idle, 0, 6, 0, 0, 0, 0, t), Step::Start(1));
        assert_eq!(next_step(Phase::Active, 1, 6, 3, 2, 10, 0, t), Step::Wait);
        assert_eq!(next_step(Phase::Active, 1, 6, 0, 2, 10, 0, t), Step::Wait, "mobs still out");
        assert_eq!(next_step(Phase::Active, 1, 6, 0, 0, 10, 0, t), Step::Cleared { last: false });
        assert_eq!(next_step(Phase::Active, 6, 6, 0, 0, 10, 0, t), Step::Cleared { last: true });
        assert_eq!(next_step(Phase::Active, 2, 6, 5, 5, t, 0, t), Step::Cleared { last: false }, "timeout clears stragglers");
        assert_eq!(next_step(Phase::Gap(100), 1, 6, 0, 0, 99, 0, t), Step::Wait);
        assert_eq!(next_step(Phase::Gap(100), 1, 6, 0, 0, 100, 0, t), Step::Start(2));
        assert_eq!(next_step(Phase::Break(100), 6, 6, 0, 0, 100, 0, t), Step::Restart);
    }
    #[test]
    fn waves_grow_with_players_and_overcharge() {
        assert_eq!(scaled(6, 1, 50, None), 6);
        assert_eq!(scaled(6, 3, 50, None), 12);
        assert_eq!(scaled(6, 1, 50, Some(150)), 9);
        assert_eq!(scaled(1, 1, 50, None), 1);
        assert_eq!(scaled(0, 1, 50, None), 1);
    }
    #[test]
    fn timeout_fires_at_the_exact_tick_and_not_before() {
        let t = 600;
        assert_eq!(next_step(Phase::Active, 3, 6, 4, 4, 1_599, 1_000, t), Step::Wait);
        assert_eq!(next_step(Phase::Active, 3, 6, 4, 4, 1_600, 1_000, t), Step::Cleared { last: false });
        // A tick before the start (a clock reset) never underflows into a timeout.
        assert_eq!(next_step(Phase::Active, 3, 6, 4, 4, 10, 1_000, t), Step::Wait);
    }
    #[test]
    fn the_last_wave_timing_out_still_counts_as_the_last() {
        assert_eq!(next_step(Phase::Active, 6, 6, 9, 9, 50_000, 0, 600), Step::Cleared { last: true });
        // A number past the last (a config that lost waves mid-run) also ends the cycle instead of looking for wave 7.
        assert_eq!(next_step(Phase::Active, 7, 6, 0, 0, 1, 0, 600), Step::Cleared { last: true });
    }
    #[test]
    fn a_full_cycle_runs_every_wave_once_in_order() {
        // Drive the pure machine the way `tm_waves` does: every wave is cleared at once.
        let (last, gap, brk) = (4u32, 100u64, 600u64);
        let (mut phase, mut number, mut tick) = (Phase::Idle, 0u32, 0u64);
        let mut started = Vec::new();
        for _ in 0..40 {
            match next_step(phase, number, last, 0, 0, tick, tick, 12_000) {
                Step::Start(n) => {
                    // Active with an empty queue and no mobs: the next pass clears it.
                    started.push(n);
                    number = n;
                    phase = Phase::Active;
                }
                Step::Cleared { last: true } => phase = Phase::Break(tick + brk),
                Step::Cleared { last: false } => phase = Phase::Gap(tick + gap),
                Step::Restart => {
                    phase = Phase::Idle;
                    number = 0;
                }
                Step::Wait => {}
            }
            tick += 50;
        }
        assert_eq!(&started[..5], &[1, 2, 3, 4, 1], "waves 1..=4 then a restart at 1: {started:?}");
    }
    #[test]
    fn gap_and_break_wait_until_their_tick() {
        assert_eq!(next_step(Phase::Break(500), 6, 6, 0, 0, 499, 0, 600), Step::Wait);
        assert_eq!(next_step(Phase::Break(500), 6, 6, 0, 0, 501, 0, 600), Step::Restart);
        assert_eq!(next_step(Phase::Gap(0), 2, 6, 0, 0, 0, 0, 600), Step::Start(3));
    }
    #[test]
    fn winter_wave_6_never_doubles_a_boss_at_any_player_count() {
        let cfg = Temples::bundled();
        let wave = cfg.wave.iter().find(|w| w.temple == "winter" && w.number == 6).expect("winter wave 6");
        for players in [1usize, 2, 3, 4, 8, 16] {
            for overcharge in [None, Some(150)] {
                let q = wave_queue(&wave.mobs, players, cfg.director.extra_player_percent, overcharge);
                let count = |k: &str| q.iter().filter(|m| m.as_str() == k).count();
                assert_eq!(count("rime_king"), 1, "{players} players, overcharge {overcharge:?}");
                assert_eq!(count("avalanche"), 1, "{players} players, overcharge {overcharge:?}");
            }
        }
        // Regular mobs still scale with the raid.
        let solo = wave_queue(&wave.mobs, 1, cfg.director.extra_player_percent, None);
        let eight = wave_queue(&wave.mobs, 8, cfg.director.extra_player_percent, None);
        let thralls = |q: &[String]| q.iter().filter(|m| m.as_str() == "frozen_thrall").count();
        assert_eq!(thralls(&solo), 5);
        assert!(thralls(&eight) > 5, "normal mobs scale: {}", thralls(&eight));
    }
    #[test]
    fn every_boss_wave_in_every_poi_spawns_one_boss_for_any_raid_size() {
        let cfg = Temples::bundled();
        for w in &cfg.wave {
            for m in w.mobs.iter().filter(|m| m.unique) {
                for players in [1usize, 2, 4, 8] {
                    let q = wave_queue(&w.mobs, players, cfg.director.extra_player_percent, Some(150));
                    assert_eq!(q.iter().filter(|k| **k == m.key).count(), 1, "{} wave {} {} with {players} players", w.temple, w.number, m.key);
                }
            }
        }
        for key in ["harvest_king", "lord_of_bloom", "avalanche", "rime_king", "crucible_warlord"] {
            assert!(cfg.wave.iter().any(|w| w.mobs.iter().any(|m| m.key == key && m.unique)), "{key} must be unique");
        }
    }
    #[test]
    fn scaling_stays_in_range_at_the_config_limits() {
        // Config caps: count 60, extra_player_percent 300, overcharge 50..=400.
        assert_eq!(scaled(60, 100, 300, Some(400)), 60 * (100 + 300 * 99) * 4 / 100);
        // An empty POI scales like a single player.
        assert_eq!(scaled(5, 0, 300, None), 5);
        // Overcharge below 100 shrinks a wave but never to nothing.
        assert_eq!(scaled(1, 1, 0, Some(50)), 1);
        assert_eq!(scaled(3, 1, 0, Some(50)), 2, "1.5 rounds up");
    }

}
