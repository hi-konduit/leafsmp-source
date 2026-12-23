//! "The Shattered Seasons": a 42 second, ten-shot first-join cutscene, 100% server side (titles, sounds,
//! particles and teleports only), so Java 1.21.11 through ViaProxy, Java 26.3 and Bedrock through Geyser
//! see the same thing with no client mod.
//!
//! Nine camera shots play inside the sealed soundstage under Spawn; the tenth is a sky-dive: the player
//! is dropped 35 blocks above the configured Spawn (the elevated Four Seasons Courtyard) and takes no
//! damage on the way down (Resistance V plus every incoming hit vetoed for `DIVE_GUARD_TICKS`).
//!
//! The mod API cannot change a game mode, so the camera is a teleported player who is invulnerable
//! for the length of the show (Resistance V, zero velocity, and every damage vetoed). Nobody is ever
//! left in spectator: there is no mode to restore. What must be restored after a crash is the
//! player's position and effects, so a `restore` marker is saved the moment a show starts and is
//! only cleared when the dive guard ends. A player who disconnects mid-show or mid-dive is put back at
//! Spawn on the next join.
//!
//! The timeline and the bookkeeping are pure (`Director`, `StoryState`) and unit tested; `Leaf` only
//! turns their `Fx` values into host calls.
use super::*;
use std::collections::BTreeMap;

pub(super) const BEATS: usize = 10;
/// The tick the sky-dive starts (shot 10) and the tick the show is over (42 seconds).
pub(super) const DIVE_TICK: u64 = 720;
pub(super) const TOTAL_TICKS: u64 = 840;
/// How long a diver is untouchable after the drop: Resistance V and every hit vetoed (6 seconds).
pub(super) const DIVE_GUARD_TICKS: u64 = 120;
/// Blocks above the configured Spawn the dive starts.
pub(super) const DIVE_HEIGHT: f64 = 35.0;
pub(super) const DIVE_PITCH: f32 = 65.0;
/// The Winter Guardian actor appears at tick 230 and is removed when shot 7 begins (tick 480).
pub(super) const ACTOR_SPAWN_TICK: u64 = 230;
pub(super) const ACTOR_AT: [f64; 3] = [-434.0, -40.0, 20.0];
/// The shot-6 impact: a 20 tick Darkness flash that ends the shot.
pub(super) const FLASH_TICK: u64 = 460;
pub(super) const FLASH_TICKS: u32 = 20;
/// The camera moves every 2 ticks (10 steps a second): smooth on Java and on Bedrock, no rubber banding.
pub(super) const STEP_TICKS: u64 = 2;
/// The narrator track (`leafsmp:cutscene.intro`, 42 s) starts with the show. Sounds are positional, so it plays at the
/// middle of the camera path with volume 4.0 (range 64 blocks) to stay at full loudness at every shot.
pub(super) const INTRO_SOUND: &str = "leafsmp:cutscene.intro";
pub(super) const INTRO_AT: [f64; 3] = [-448.0, -37.0, 14.0];
/// After the dive: the player has landed by `LEVEL_FROM` ticks (see the free-fall test), then the view eases back
/// to level over `LEVEL_STEPS` steps, `STEP_TICKS` apart, but only while they still look down from the dive.
pub(super) const LEVEL_FROM: u64 = 70;
pub(super) const LEVEL_STEPS: u64 = 5;
/// A new player gets 3 seconds to load the world before the show starts.
pub(super) const JOIN_DELAY_TICKS: u64 = 60;
/// Resistance V plus Invisibility, longer than the show so a stray tick cannot drop them early.
pub(super) const EFFECT_TICKS: u32 = (TOTAL_TICKS as u32) + 100;
pub(super) const CAMERA_EFFECTS: [&str; 2] = ["minecraft:resistance", "minecraft:invisibility"];

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Story {
    /// Play the cutscene once for every brand-new player.
    pub enabled: bool,
}
impl Default for Story {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Saved with the rest of `state.json`; every part has a default so an old file loads unchanged.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct StoryState {
    /// Players who have been shown the cutscene (UUIDs). Written when a show starts, so a crash never loops it.
    #[serde(default)]
    pub seen_intro: BTreeSet<String>,
    /// Players whose show started and has not ended: put them back at Spawn on their next join.
    #[serde(default)]
    pub restore: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cam {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

pub(super) struct Shot {
    pub start: u64,
    pub end: u64,
    pub title: &'static str,
    pub subtitle: &'static str,
    /// (sound, volume, pitch) played when the shot starts.
    pub sounds: &'static [(&'static str, f32, f32)],
    /// 0xRRGGBB dust bursts at the look-at point when the shot starts.
    pub dust: &'static [u32],
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub look: [f64; 3],
}

/// The ten shots. `spawn` is the real Spawn (x, y, z): the last shot drops the player above it.
pub(super) fn shots(spawn: [f64; 3]) -> [Shot; BEATS] {
    let sh = |start, end, title, subtitle, sounds, dust, from, to, look| Shot { start, end, title, subtitle, sounds, dust, from, to, look };
    [
        sh(0, 80, "THE FOUR SEASONS", "Long ago, they lived in balance.",
            &[("minecraft:block.amethyst_block.chime", 1.0, 1.0)], &[0xB388FF],
            [-448.0, -32.0, -8.0], [-448.0, -35.0, -3.0], [-448.0, -37.5, 8.5]),
        sh(80, 160, "HARMONY", "Every realm had its place...",
            &[("minecraft:block.beacon.ambient", 0.8, 1.2)], &[0xFF69B4, 0xFFD700],
            [-457.0, -33.0, 3.0], [-438.0, -37.0, 4.0], [-442.0, -40.0, 7.0]),
        sh(160, 240, "UNTIL WINTER", "...one guardian wanted it all.",
            &[("minecraft:block.portal.ambient", 0.8, 0.8)], &[0x00E5FF],
            [-456.0, -34.0, 16.0], [-445.0, -34.0, 15.0], [-442.0, -33.0, 14.5]),
        sh(240, 320, "WINTER GUARDIAN", "He marched on the Nether.",
            &[("minecraft:entity.warden.heartbeat", 1.0, 1.0)], &[0x00E5FF],
            [-433.0, -39.0, 13.0], [-433.0, -39.0, 16.0], [-434.0, -38.0, 19.5]),
        sh(320, 400, "THE INVASION", "He tore into the fire for power.",
            &[("minecraft:block.portal.travel", 0.6, 1.2)], &[0xFF8C00, 0x3070FF],
            [-440.0, -40.0, 22.0], [-439.0, -41.0, 26.0], [-434.0, -41.0, 27.5]),
        sh(400, 480, "FIRE MEETS ICE", "The realms collided.",
            &[("minecraft:entity.lightning_bolt.thunder", 1.0, 1.0), ("minecraft:entity.generic.explode", 1.0, 0.8)], &[0xFF8C00, 0x00E5FF],
            [-435.0, -35.0, 27.0], [-433.0, -35.0, 27.0], [-434.0, -41.0, 27.5]),
        sh(480, 560, "IT SHATTERED", "And the world broke apart.",
            &[("minecraft:block.glass.break", 1.0, 0.8), ("minecraft:entity.wither.spawn", 0.7, 1.0)], &[0xDDEEFF],
            [-448.0, -35.0, 0.0], [-448.0, -26.0, -10.0], [-448.0, -37.5, 8.5]),
        sh(560, 640, "A FIFTH SEASON", "Something darker woke in the cracks.",
            &[("minecraft:block.beacon.activate", 1.0, 0.7)], &[0x8A2BE2, 0xFF8C00],
            [-452.0, -36.0, 6.0], [-443.0, -36.0, 4.0], [-448.0, -38.0, 8.5]),
        sh(640, 720, "YOUR CHOICE", "12,000 blocks to the Farlands. Ruins or caves?",
            &[("minecraft:event.raid.horn", 1.0, 1.0)], &[0xFFB347],
            [-464.0, -39.0, 22.0], [-464.0, -43.0, 26.0], [-464.0, -40.0, 36.0]),
        // Shot 10 has no camera: the player is dropped 35 blocks above Spawn at `DIVE_TICK`.
        sh(DIVE_TICK, TOTAL_TICKS, "LEAF SMP", "Survive the shattered seasons.",
            &[("minecraft:ui.toast.challenge_complete", 1.0, 1.0)], &[0xFFD700],
            [spawn[0], spawn[1] + DIVE_HEIGHT, spawn[2]], [spawn[0], spawn[1] + DIVE_HEIGHT, spawn[2]], [spawn[0], spawn[1], spawn[2]]),
    ]
}

/// Where the sky-dive drops the player: straight above Spawn.
pub(super) fn dive_point(spawn: [f64; 3]) -> [f64; 3] {
    [spawn[0], spawn[1] + DIVE_HEIGHT, spawn[2]]
}

/// Minecraft yaw and pitch (degrees) for a camera at `from` looking at `at`.
pub(super) fn look_angles(from: [f64; 3], at: [f64; 3]) -> (f32, f32) {
    let (dx, dy, dz) = (at[0] - from[0], at[1] - from[1], at[2] - from[2]);
    let yaw = (-dx).atan2(dz).to_degrees();
    let pitch = -dy.atan2(dx.hypot(dz)).to_degrees();
    (yaw as f32, pitch as f32)
}

/// Smoothstep: the camera eases in and out of each shot instead of lurching.
fn ease(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// The shot playing at `elapsed` ticks into the show.
pub(super) fn shot_at(shots: &[Shot; BEATS], elapsed: u64) -> Option<usize> {
    shots.iter().position(|s| (s.start..s.end).contains(&elapsed))
}

/// The camera at `elapsed` ticks into the show; None in the sky-dive (shot 10) and once the show is over.
pub(super) fn camera(shots: &[Shot; BEATS], elapsed: u64) -> Option<Cam> {
    if elapsed >= DIVE_TICK {
        return None;
    }
    let shot = &shots[shot_at(shots, elapsed)?];
    let t = ease((elapsed - shot.start) as f64 / (shot.end - shot.start - 1) as f64);
    let at = |i: usize| shot.from[i] + (shot.to[i] - shot.from[i]) * t;
    let pos = [at(0), at(1), at(2)];
    let (yaw, pitch) = look_angles(pos, shot.look);
    Some(Cam { x: pos[0], y: pos[1], z: pos[2], yaw, pitch })
}

/// Walks down from `top` for the first solid block with two free blocks above it. `block` returns the
/// state at a height, None where the chunk is not loaded. Falls back to `fallback` when nothing fits.
pub(super) fn surface_y(block: impl Fn(i32) -> Option<String>, top: i32, bottom: i32, fallback: f64) -> f64 {
    let free = |s: &Option<String>| s.as_deref().is_some_and(|s| s == "minecraft:air" || s.starts_with("minecraft:cave_air") || s.starts_with("minecraft:void_air"));
    let mut y = top;
    while y > bottom {
        if free(&block(y + 1)) && free(&block(y + 2)) {
            let below = block(y);
            if below.as_deref().is_some_and(|s| {
                !(s == "minecraft:air" || s.starts_with("minecraft:cave_air") || s.contains("water") || s.contains("lava") || s.contains("leaves"))
            }) {
                return f64::from(y) + 1.0;
            }
        }
        y -= 1;
    }
    fallback
}

/// What the host must do. `Director::tick` and friends produce these in order.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fx {
    /// The show begins: apply the camera effects.
    Begin(String),
    Camera(String, Cam),
    /// A shot starts: its title, subtitle, sounds and dust.
    Beat(String, usize),
    /// Spawn the Winter Guardian actor (shot 4).
    ActorOn(String),
    /// Remove it again (shot 7 begins, or the show ends early).
    ActorOff(String),
    /// The 20 tick Darkness flash of the impact.
    Flash(String),
    /// Shot 10: kit, effects cleared, drop from above Spawn with the fall guard on. `true` when skipped.
    Dive(String, bool),
    /// One easing step of the view back to level after the landing.
    Level(String),
    /// The dive guard ran out: the player is back to normal.
    Landed(String),
}

struct Run {
    start: u64,
    started: bool,
}

/// Which players have a show queued or running. Not saved: `StoryState::restore` covers a crash.
#[derive(Default)]
pub(super) struct Director {
    runs: BTreeMap<String, Run>,
    /// Players in the sky-dive and the tick their guard ends.
    dives: BTreeMap<String, u64>,
}

impl Director {
    /// Queue a show `delay` ticks from `now`. False when one is already queued or running.
    pub fn queue(&mut self, id: &str, now: u64, delay: u64) -> bool {
        if self.runs.contains_key(id) || self.dives.contains_key(id) {
            return false;
        }
        self.runs.insert(id.to_owned(), Run { start: now + delay, started: false });
        true
    }
    /// A show that is queued or running.
    pub fn busy(&self, id: &str) -> bool {
        self.runs.contains_key(id)
    }
    /// A player who is untouchable: the camera is live, or the sky-dive guard has not ended.
    pub fn active(&self, id: &str) -> bool {
        self.runs.get(id).is_some_and(|r| r.started) || self.dives.contains_key(id)
    }
    /// A show whose camera is live (anything else must not move the player).
    pub fn filming(&self, id: &str) -> bool {
        self.runs.get(id).is_some_and(|r| r.started)
    }
    /// `/skip` or sneak: jump to the sky-dive now. A show still waiting to start is simply cancelled (None).
    pub fn skip(&mut self, id: &str, now: u64, st: &mut StoryState) -> Vec<Fx> {
        let Some(run) = self.runs.remove(id) else { return Vec::new() };
        if !run.started {
            return Vec::new();
        }
        self.dives.insert(id.to_owned(), now + DIVE_GUARD_TICKS);
        st.restore.insert(id.to_owned());
        vec![Fx::ActorOff(id.to_owned()), Fx::Beat(id.to_owned(), BEATS - 1), Fx::Dive(id.to_owned(), true)]
    }
    /// The player disconnected: forget the run and the dive. The `restore` marker stays, so their next join fixes them.
    pub fn left(&mut self, id: &str) {
        self.runs.remove(id);
        self.dives.remove(id);
    }
    /// Everything due at `now`. `online` lists who is connected; anyone missing is treated as having left.
    pub fn tick(&mut self, now: u64, st: &mut StoryState, spawn: [f64; 3], online: &[String]) -> Vec<Fx> {
        let mut out = Vec::new();
        let gone: Vec<String> = self.runs.keys().chain(self.dives.keys()).filter(|id| !online.contains(id)).cloned().collect();
        for id in gone {
            if self.runs.contains_key(&id) {
                out.push(Fx::ActorOff(id.clone()));
            }
            self.left(&id);
        }
        for (id, until) in &self.dives {
            let off = now.saturating_sub(until - DIVE_GUARD_TICKS);
            if now >= until - DIVE_GUARD_TICKS && off >= LEVEL_FROM && off < LEVEL_FROM + LEVEL_STEPS * STEP_TICKS && (off - LEVEL_FROM) % STEP_TICKS == 0 {
                out.push(Fx::Level(id.clone()));
            }
        }
        let ended: Vec<String> = self.dives.iter().filter(|(_, until)| now >= **until).map(|(id, _)| id.clone()).collect();
        for id in ended {
            self.dives.remove(&id);
            st.restore.remove(&id);
            out.push(Fx::Landed(id));
        }
        let shots = shots(spawn);
        let ids: Vec<String> = self.runs.keys().cloned().collect();
        for id in ids {
            let Some(run) = self.runs.get_mut(&id) else { continue };
            if now < run.start {
                continue;
            }
            let elapsed = now - run.start;
            if !run.started {
                run.started = true;
                st.seen_intro.insert(id.clone());
                st.restore.insert(id.clone());
                out.push(Fx::Begin(id.clone()));
            }
            if let Some(i) = shots.iter().position(|s| s.start == elapsed) {
                out.push(Fx::Beat(id.clone(), i));
            }
            if elapsed == ACTOR_SPAWN_TICK {
                out.push(Fx::ActorOn(id.clone()));
            }
            if elapsed == FLASH_TICK {
                out.push(Fx::Flash(id.clone()));
            }
            if elapsed == shots[6].start {
                out.push(Fx::ActorOff(id.clone()));
            }
            if elapsed == DIVE_TICK {
                self.runs.remove(&id);
                self.dives.insert(id.clone(), now + DIVE_GUARD_TICKS);
                out.push(Fx::Dive(id, false));
                continue;
            }
            if elapsed % STEP_TICKS == 0 {
                if let Some(cam) = camera(&shots, elapsed) {
                    out.push(Fx::Camera(id.clone(), cam));
                }
            }
        }
        out
    }
}

impl Leaf {
    fn spawn_xyz(&self) -> [f64; 3] {
        let s = self.config.spawn_zone.spawn;
        [s[0], s[1], s[2]]
    }
    fn story_dim(&self) -> String {
        self.config.spawn_zone.dimension.clone()
    }
    /// Spawn, snapped to the real surface so nobody lands inside a block or in a drop.
    fn story_landing(&self) -> (f64, f64, f64, f32) {
        let [x, y, z] = self.spawn_xyz();
        let dim = self.story_dim();
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let y = surface_y(
            |h| level::get_block(&dim, level::BlockPos { x: bx, y: h, z: bz }),
            (y as i32) + 24,
            (y as i32) - 24,
            y,
        );
        (x, y, z, self.config.spawn_zone.spawn[3] as f32)
    }
    /// Put a player at Spawn with no camera effects. Used when a show ends and for crash recovery.
    pub(super) fn story_put_back(&self, id: &str) {
        let (x, y, z, yaw) = self.story_landing();
        for e in CAMERA_EFFECTS {
            players::clear_effect(id, e);
        }
        players::set_velocity(id, 0.0, 0.0, 0.0);
        players::teleport(id, &self.story_dim(), x, y, z, Some(yaw), Some(0.0));
    }
    /// True while `id`'s camera is live: they take no damage.
    pub(super) fn in_cutscene(&self, id: &str) -> bool {
        self.story.active(id)
    }
    /// Called from `player_joined`: fix a player a crash or disconnect left mid-show, and start the
    /// show for a brand-new one.
    pub(super) fn story_joined(&mut self, p: &Player, is_new: bool) {
        if self.state.story.restore.remove(&p.id) {
            self.story_put_back(&p.id);
            self.persist();
            players::tell(&p.id, "Your story was cut short. You are back at Spawn. Type /story to watch it again.");
        }
        if self.config.story.enabled && is_new && !self.is_out(&p.id) && !self.state.story.seen_intro.contains(&p.id) {
            self.story.queue(&p.id, self.now, JOIN_DELAY_TICKS);
        }
    }
    pub(super) fn story_left(&mut self, id: &str) {
        self.story.left(id);
        self.story_actor_off(id);
    }
    /// The Ancient Winter Guardian: a still, invulnerable, silent Stray with the mod's crown and hammer models.
    fn story_actor_snbt(uuid: [i32; 4]) -> String {
        let [a, b, c, d] = uuid;
        format!(
            r#"{{id:"minecraft:stray",UUID:[I;{a},{b},{c},{d}],CustomName:{{text:"The Ancient Winter Guardian"}},NoAI:1b,Invulnerable:1b,Silent:1b,PersistenceRequired:0b,equipment:{{head:{{id:"minecraft:iron_helmet",count:1,components:{{"minecraft:item_model":"leafsmp:ancient_winter_crown"}}}},mainhand:{{id:"minecraft:iron_axe",count:1,components:{{"minecraft:item_model":"leafsmp:ancient_winter_hammer"}}}}}},drop_chances:{{head:0.0f,mainhand:0.0f}}}}"#
        )
    }
    fn story_actor_on(&mut self, id: &str) {
        self.story_actor_off(id);
        let mut rng = temples::rules::Rng(self.now ^ (id.len() as u64).rotate_left(17) ^ id.bytes().fold(0u64, |h, b| h.wrapping_mul(131).wrapping_add(u64::from(b))));
        let data = Self::story_actor_snbt(temples::rules::uuid_ints(&mut rng));
        let [x, y, z] = ACTOR_AT;
        // spawn-mob needs a player within 128 blocks: the camera is a few blocks away. If the host refuses, the show goes on without him.
        if let Some(uuid) = players::spawn_mob(&self.story_dim(), x, y, z, &data) {
            self.story_actors.insert(id.to_owned(), uuid);
        }
    }
    fn story_actor_off(&mut self, id: &str) {
        let Some(uuid) = self.story_actors.remove(id) else { return };
        let [x, y, z] = ACTOR_AT;
        for m in players::mobs_near(&self.story_dim(), x, y, z, 32.0) {
            if m.uuid == uuid {
                players::remove_mob(m.id);
            }
        }
    }
    pub(super) fn story_command(&mut self, p: &Player) -> Result<Option<String>, String> {
        if self.is_out(&p.id) {
            return Err("You cannot watch the story while you are out of hearts.".into());
        }
        if !shrine::out_of_combat(self.last_combat.get(&p.id).copied(), self.now, 30 * TICKS_PER_SECOND) {
            return Err("You cannot watch the story in combat.".into());
        }
        if !self.story.queue(&p.id, self.now, 0) {
            return Err("The story is already playing. Type /skip to skip it.".into());
        }
        Ok(Some("§6The Shattered Seasons §7(42 seconds). Type /skip or sneak to skip.".into()))
    }
    pub(super) fn skip_command(&mut self, p: &Player) -> Result<Option<String>, String> {
        if !self.story.busy(&p.id) {
            return Err("There is nothing to skip.".into());
        }
        self.story_skip(&p.id);
        Ok(None)
    }
    pub(super) fn story_skip(&mut self, id: &str) {
        let fx = self.story.skip(id, self.now, &mut self.state.story);
        if !fx.is_empty() {
            self.story_apply(fx);
            self.persist();
        }
    }
    pub(super) fn tick_story(&mut self, tick: u64) {
        let any = !self.story.runs.is_empty();
        if !any && self.state.story.restore.is_empty() {
            return;
        }
        let online: Vec<String> = players::online().into_iter().map(|p| p.id).collect();
        // A player marked for restore who is online with no live show (a hot reload): put them back.
        if tick.is_multiple_of(20) {
            let stuck: Vec<String> = self.state.story.restore.iter().filter(|id| online.contains(id) && !self.story.active(id)).cloned().collect();
            for id in stuck {
                self.state.story.restore.remove(&id);
                self.story_put_back(&id);
                self.persist();
            }
        }
        let before = self.state.story.clone();
        let spawn = self.spawn_xyz();
        let fx = self.story.tick(tick, &mut self.state.story, spawn, &online);
        self.story_apply(fx);
        if self.state.story != before {
            self.persist();
        }
    }
    fn story_apply(&mut self, fx: Vec<Fx>) {
        let dim = self.story_dim();
        let spawn = self.spawn_xyz();
        let shots = shots(spawn);
        for f in fx {
            match f {
                Fx::Begin(id) => {
                    level::play_sound(&dim, INTRO_AT[0], INTRO_AT[1], INTRO_AT[2], INTRO_SOUND, 4.0, 1.0);
                    for e in CAMERA_EFFECTS {
                        players::apply_effect(&id, e, EFFECT_TICKS, if e.ends_with("resistance") { 4 } else { 0 }, false);
                    }
                }
                Fx::Camera(id, c) => {
                    players::set_velocity(&id, 0.0, 0.0, 0.0);
                    players::teleport(&id, &dim, c.x, c.y, c.z, Some(c.yaw), Some(c.pitch));
                }
                Fx::Beat(id, i) => {
                    let s = &shots[i];
                    // 10 ticks in, 60 stay, 10 out: each title fills its 80 tick shot and is gone before the next one starts.
                    players::send_title(&id, &format!("§6§l{}", s.title), Some(&format!("§7{}", s.subtitle)), Some(10), Some(60), Some(10));
                    let (x, y, z) = if i == BEATS - 1 { (spawn[0], spawn[1] + DIVE_HEIGHT, spawn[2]) } else { (s.from[0], s.from[1], s.from[2]) };
                    for (sound, vol, pitch) in s.sounds {
                        level::play_sound(&dim, x, y, z, sound, *vol, *pitch);
                    }
                    if i != BEATS - 1 {
                        for color in s.dust {
                            level::dust(&dim, s.look[0], s.look[1] + 1.0, s.look[2], *color, 1.4, 48, 1.8);
                        }
                    }
                }
                Fx::ActorOn(id) => self.story_actor_on(&id),
                Fx::ActorOff(id) => self.story_actor_off(&id),
                Fx::Flash(id) => {
                    players::apply_effect(&id, "minecraft:darkness", FLASH_TICKS, 0, false);
                }
                Fx::Dive(id, skipped) => {
                    // Whoever has not claimed the kit gets it now (with the Shield), whether they watched or skipped.
                    if let Some(me) = players::online().into_iter().find(|q| q.id == id) {
                        if !self.state.kit_cooldown.contains_key(&id) {
                            let _ = self.starter_kit(&me);
                        }
                    }
                    for e in CAMERA_EFFECTS {
                        players::clear_effect(&id, e);
                    }
                    players::clear_effect(&id, "minecraft:darkness");
                    // Resistance V for the whole guard; `incoming_damage` vetoes every hit as well (zero fall damage).
                    players::apply_effect(&id, "minecraft:resistance", DIVE_GUARD_TICKS as u32 + 20, 4, false);
                    let [x, y, z] = dive_point(spawn);
                    players::set_velocity(&id, 0.0, 0.0, 0.0);
                    players::teleport(&id, &dim, x, y, z, Some(self.config.spawn_zone.spawn[3] as f32), Some(DIVE_PITCH));
                    if skipped {
                        players::tell(&id, "Story skipped. Type /story to watch it again.");
                    }
                }
                Fx::Level(id) => {
                    // Same spot, same yaw: only the pitch moves, and only while the player still looks down from the dive.
                    let me = players::online().into_iter().find(|q| q.id == id);
                    let pose = players::get_pose(&id);
                    if let (Some(me), Some(pose)) = (me, pose) {
                        if pose.on_ground && pose.pitch > 8.0 {
                            let next = if pose.pitch * 0.5 < 8.0 { 0.0 } else { pose.pitch * 0.5 };
                            players::teleport(&id, &me.dimension, me.x, me.y, me.z, Some(pose.yaw), Some(next));
                        }
                    }
                }
                Fx::Landed(id) => {
                    for e in CAMERA_EFFECTS {
                        players::clear_effect(&id, e);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAWN: [f64; 3] = [-15.5, 71.0, -39.5];
    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    /// Runs the director tick by tick from `from` through `to` inclusive.
    fn run(d: &mut Director, st: &mut StoryState, from: u64, to: u64, online: &[String]) -> Vec<Fx> {
        (from..=to).flat_map(|t| d.tick(t, st, SPAWN, online)).collect()
    }

    fn beats(fx: &[Fx]) -> Vec<usize> {
        fx.iter().filter_map(|f| if let Fx::Beat(_, i) = f { Some(*i) } else { None }).collect()
    }

    #[test]
    fn ten_beats_play_in_order_then_the_dive_drops_the_player_and_the_guard_ends() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        assert!(d.queue("a", 0, 0));
        let fx = run(&mut d, &mut st, 0, TOTAL_TICKS + DIVE_GUARD_TICKS + 5, &ids(&["a"]));
        assert_eq!(beats(&fx), (0..10).collect::<Vec<_>>());
        assert_eq!(fx.iter().filter(|f| matches!(f, Fx::Begin(_))).count(), 1);
        assert_eq!(fx.iter().filter(|f| matches!(f, Fx::Dive(_, false))).count(), 1);
        assert_eq!(fx.last(), Some(&Fx::Landed("a".into())), "the guard ends last");
        // Nine camera shots at 10 steps a second: the camera runs until the dive at tick 720.
        assert_eq!(fx.iter().filter(|f| matches!(f, Fx::Camera(..))).count() as u64, DIVE_TICK / STEP_TICKS);
        assert!(st.restore.is_empty(), "a finished show leaves nobody marked");
        assert!(st.seen_intro.contains("a"));
        assert!(!d.busy("a") && !d.active("a"));
    }

    #[test]
    fn the_view_levels_in_five_steps_after_the_landing_and_before_the_guard_ends() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        assert!(d.queue("a", 0, 0));
        let mut at = Vec::new();
        for now in 0..TOTAL_TICKS + DIVE_GUARD_TICKS + 5 {
            if d.tick(now, &mut st, SPAWN, &ids(&["a"])).iter().any(|f| matches!(f, Fx::Level(_))) {
                at.push(now);
            }
        }
        let want: Vec<u64> = (0..LEVEL_STEPS).map(|k| DIVE_TICK + LEVEL_FROM + k * STEP_TICKS).collect();
        assert_eq!(at, want);
        assert!(*at.last().unwrap() < DIVE_TICK + DIVE_GUARD_TICKS);
    }

    #[test]
    fn the_show_lasts_forty_two_seconds_and_the_dive_is_the_last_six() {
        assert_eq!(TOTAL_TICKS, 42 * 20);
        assert_eq!(DIVE_TICK, 720);
        assert_eq!(DIVE_GUARD_TICKS, 6 * 20);
        let s = shots(SPAWN);
        let starts: Vec<u64> = s.iter().map(|x| x.start).collect();
        assert_eq!(starts, [0, 80, 160, 240, 320, 400, 480, 560, 640, 720]);
        assert!(s.windows(2).all(|w| w[0].end == w[1].start), "shots tile the timeline with no gap");
        assert_eq!(s[9].end, TOTAL_TICKS);
    }

    #[test]
    fn the_dive_drops_the_player_35_blocks_above_the_elevated_spawn_and_keeps_them_untouchable() {
        let spawn = [-447.5, 83.0, 1.5];
        assert_eq!(dive_point(spawn), [-447.5, 118.0, 1.5]);
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, 0);
        run(&mut d, &mut st, 0, DIVE_TICK - 1, &ids(&["a"]));
        assert!(d.filming("a") && st.restore.contains("a"));
        let fx = d.tick(DIVE_TICK, &mut st, spawn, &ids(&["a"]));
        assert_eq!(fx, vec![Fx::Beat("a".into(), 9), Fx::Dive("a".into(), false)], "title at the drop, then the drop; no camera");
        assert!(!d.filming("a") && !d.busy("a"));
        assert!(d.active("a"), "damage stays vetoed while falling (zero fall damage)");
        assert!(st.restore.contains("a"), "a disconnect in the air still puts them back at Spawn");
        // The guard lasts 120 ticks (a 35 block fall takes about 45), then the marker clears.
        assert!(d.tick(DIVE_TICK + DIVE_GUARD_TICKS - 1, &mut st, spawn, &ids(&["a"])).is_empty());
        assert!(d.active("a"));
        assert_eq!(d.tick(DIVE_TICK + DIVE_GUARD_TICKS, &mut st, spawn, &ids(&["a"])), vec![Fx::Landed("a".into())]);
        assert!(!d.active("a") && st.restore.is_empty());
    }

    #[test]
    fn a_free_fall_from_the_dive_height_lands_inside_the_guard() {
        // Vanilla gravity 0.08 blocks/tick^2, drag 0.98: ticks to fall 35 blocks.
        let (mut y, mut v, mut ticks) = (DIVE_HEIGHT, 0.0f64, 0u64);
        while y > 0.0 {
            v = (v - 0.08) * 0.98;
            y += v;
            ticks += 1;
        }
        assert!(ticks < DIVE_GUARD_TICKS, "landing takes {ticks} ticks");
    }

    #[test]
    fn the_guardian_stands_for_shots_four_to_six_and_leaves_with_the_flash_in_between() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, 0);
        let mut seen = Vec::new();
        for t in 0..=TOTAL_TICKS {
            for f in d.tick(t, &mut st, SPAWN, &ids(&["a"])) {
                match f {
                    Fx::ActorOn(_) => seen.push(("on", t)),
                    Fx::ActorOff(_) => seen.push(("off", t)),
                    Fx::Flash(_) => seen.push(("flash", t)),
                    _ => {}
                }
            }
        }
        assert_eq!(seen, [("on", ACTOR_SPAWN_TICK), ("flash", FLASH_TICK), ("off", 480)]);
        assert!(FLASH_TICK + u64::from(FLASH_TICKS) == 480, "the darkness flash ends the impact shot");
    }

    #[test]
    fn a_skip_dives_at_once_and_a_disconnect_cleans_the_actor() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, 0);
        run(&mut d, &mut st, 0, 250, &ids(&["a"]));
        let fx = d.skip("a", 250, &mut st);
        assert_eq!(fx, vec![Fx::ActorOff("a".into()), Fx::Beat("a".into(), 9), Fx::Dive("a".into(), true)]);
        assert!(d.active("a") && !d.busy("a") && st.restore.contains("a"));
        assert!(d.skip("a", 251, &mut st).is_empty(), "a second skip does nothing");
        // Leaving mid-run turns the actor off.
        let mut d = Director::default();
        d.queue("b", 0, 0);
        run(&mut d, &mut st, 0, 30, &ids(&["b"]));
        assert!(d.tick(31, &mut st, SPAWN, &ids(&[])).contains(&Fx::ActorOff("b".into())));
    }

    #[test]
    fn a_player_is_marked_for_restore_from_the_first_tick_of_the_show() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 10, JOIN_DELAY_TICKS);
        run(&mut d, &mut st, 10, 10 + JOIN_DELAY_TICKS - 1, &ids(&["a"]));
        assert!(st.restore.is_empty() && !d.active("a"), "nothing happens during the 3 second wait");
        run(&mut d, &mut st, 10 + JOIN_DELAY_TICKS, 10 + JOIN_DELAY_TICKS, &ids(&["a"]));
        assert!(st.restore.contains("a") && d.active("a"));
    }

    #[test]
    fn skipping_a_show_that_has_not_started_cancels_it_quietly() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, JOIN_DELAY_TICKS);
        assert!(d.skip("a", 0, &mut st).is_empty());
        assert!(!d.busy("a") && st.restore.is_empty());
        assert!(run(&mut d, &mut st, 0, 200, &ids(&["a"])).is_empty());
    }

    #[test]
    fn a_disconnect_mid_show_keeps_the_marker_so_the_next_join_restores_them() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, 0);
        run(&mut d, &mut st, 0, 100, &ids(&["a"]));
        d.left("a");
        assert!(!d.busy("a"), "the run is gone");
        assert!(st.restore.contains("a"), "but they are still marked, even after a restart (it is saved)");
        // The marker survives the state file.
        let back: State = serde_json::from_slice(&serde_json::to_vec(&State { story: st.clone(), ..State::default() }).unwrap()).unwrap();
        assert!(back.story.restore.contains("a"));
        // Next join: the marker is taken exactly once.
        let mut st = back.story;
        assert!(st.restore.remove("a"));
        assert!(!st.restore.remove("a"));
    }

    #[test]
    fn a_player_who_vanishes_from_the_online_list_ends_the_run_without_an_end_effect() {
        let (mut d, mut st) = (Director::default(), StoryState::default());
        d.queue("a", 0, 0);
        run(&mut d, &mut st, 0, 40, &ids(&["a"]));
        let fx = run(&mut d, &mut st, 41, 60, &ids(&[]));
        assert_eq!(fx, vec![Fx::ActorOff("a".into())], "nobody to move; only the actor is tidied");
        assert!(st.restore.contains("a"));
        assert!(!d.busy("a"));
    }

    #[test]
    fn a_show_cannot_be_queued_twice() {
        let mut d = Director::default();
        assert!(d.queue("a", 0, 0));
        assert!(!d.queue("a", 5, 0));
    }

    #[test]
    fn seen_intro_is_saved_and_an_old_state_file_loads_without_it() {
        let mut st = State::default();
        st.story.seen_intro.insert("a".into());
        let bytes = serde_json::to_vec(&st).unwrap();
        let back: State = serde_json::from_slice(&bytes).unwrap();
        assert!(back.story.seen_intro.contains("a"));
        // A state.json written before the cutscene existed has no `story` key at all.
        let old: State = serde_json::from_str(r#"{"shards":{"a":10},"gems":{}}"#).unwrap();
        assert!(old.story.seen_intro.is_empty() && old.story.restore.is_empty());
        assert_eq!(old.shards.get("a"), Some(&10));
    }

    #[test]
    fn the_camera_hits_every_shot_and_the_titles_and_points_are_exact() {
        let s = shots(SPAWN);
        let t: Vec<(&str, &str)> = s.iter().map(|x| (x.title, x.subtitle)).collect();
        assert_eq!(t, [
            ("THE FOUR SEASONS", "Long ago, they lived in balance."),
            ("HARMONY", "Every realm had its place..."),
            ("UNTIL WINTER", "...one guardian wanted it all."),
            ("WINTER GUARDIAN", "He marched on the Nether."),
            ("THE INVASION", "He tore into the fire for power."),
            ("FIRE MEETS ICE", "The realms collided."),
            ("IT SHATTERED", "And the world broke apart."),
            ("A FIFTH SEASON", "Something darker woke in the cracks."),
            ("YOUR CHOICE", "12,000 blocks to the Farlands. Ruins or caves?"),
            ("LEAF SMP", "Survive the shattered seasons."),
        ]);
        let from_to: [([f64; 3], [f64; 3], [f64; 3]); 9] = [
            ([-448.0, -32.0, -8.0], [-448.0, -35.0, -3.0], [-448.0, -37.5, 8.5]),
            ([-457.0, -33.0, 3.0], [-438.0, -37.0, 4.0], [-442.0, -40.0, 7.0]),
            ([-456.0, -34.0, 16.0], [-445.0, -34.0, 15.0], [-442.0, -33.0, 14.5]),
            ([-433.0, -39.0, 13.0], [-433.0, -39.0, 16.0], [-434.0, -38.0, 19.5]),
            ([-440.0, -40.0, 22.0], [-439.0, -41.0, 26.0], [-434.0, -41.0, 27.5]),
            ([-435.0, -35.0, 27.0], [-433.0, -35.0, 27.0], [-434.0, -41.0, 27.5]),
            ([-448.0, -35.0, 0.0], [-448.0, -26.0, -10.0], [-448.0, -37.5, 8.5]),
            ([-452.0, -36.0, 6.0], [-443.0, -36.0, 4.0], [-448.0, -38.0, 8.5]),
            ([-464.0, -39.0, 22.0], [-464.0, -43.0, 26.0], [-464.0, -40.0, 36.0]),
        ];
        for (i, (f, to, look)) in from_to.iter().enumerate() {
            assert_eq!((s[i].from, s[i].to, s[i].look), (*f, *to, *look), "shot {}", i + 1);
            let c = camera(&s, s[i].start).unwrap();
            assert!((c.x - f[0]).abs() < 1e-6 && (c.y - f[1]).abs() < 1e-6 && (c.z - f[2]).abs() < 1e-6, "shot {i} starts at its from point");
            let c = camera(&s, s[i].end - 1).unwrap();
            assert!((c.x - to[0]).abs() < 1e-6 && (c.z - to[2]).abs() < 1e-6, "shot {i} ends at its to point");
        }
        assert!(camera(&s, DIVE_TICK).is_none() && camera(&s, TOTAL_TICKS).is_none(), "no camera in the dive");
    }

    #[test]
    fn every_camera_shot_is_four_seconds_and_the_beats_and_effects_land_on_the_new_ticks() {
        let s = shots(SPAWN);
        assert!(s[..9].iter().all(|x| x.end - x.start == 80), "nine shots of 80 ticks (4.0 s)");
        assert_eq!((ACTOR_SPAWN_TICK, FLASH_TICK, DIVE_TICK, TOTAL_TICKS - DIVE_TICK), (230, 460, 720, DIVE_GUARD_TICKS));
    }

    #[test]
    fn camera_steps_are_small_so_nothing_jumps() {
        let s = shots(SPAWN);
        let mut prev = camera(&s, 0).unwrap();
        for e in (STEP_TICKS..DIVE_TICK).step_by(STEP_TICKS as usize) {
            if s.iter().any(|x| x.start == e) {
                prev = camera(&s, e).unwrap();
                continue;
            }
            let c = camera(&s, e).unwrap();
            let d = ((c.x - prev.x).powi(2) + (c.y - prev.y).powi(2) + (c.z - prev.z).powi(2)).sqrt();
            assert!(d < 4.0, "step {e} moved {d} blocks");
            let turn = ((c.yaw - prev.yaw + 540.0) % 360.0 - 180.0).abs(); // 180 and -180 are the same way
            assert!(turn < 20.0, "step {e} turned {turn} degrees");
            prev = c;
        }
    }

    #[test]
    fn look_angles_match_minecraft_axes() {
        // South is +z: yaw 0. West is -x: yaw 90. Looking straight down: pitch 90.
        assert!((look_angles([0.0; 3], [0.0, 0.0, 5.0]).0).abs() < 1e-4);
        assert!((look_angles([0.0; 3], [-5.0, 0.0, 0.0]).0 - 90.0).abs() < 1e-4);
        assert!((look_angles([0.0; 3], [0.0, -5.0, 0.0001]).1 - 90.0).abs() < 0.1);
        assert!((look_angles([0.0, 10.0, 0.0], [0.0, 0.0, 10.0]).1 - 45.0).abs() < 1e-4);
    }

    #[test]
    fn the_landing_snaps_to_the_surface_and_falls_back_when_unloaded() {
        let ground = |h: i32| Some(if h <= 64 { "minecraft:stone".to_owned() } else { "minecraft:air".to_owned() });
        assert_eq!(surface_y(ground, 90, 40, 71.0), 65.0);
        // Water and leaves are not floors.
        let lake = |h: i32| Some(match h { ..=60 => "minecraft:stone", 61..=64 => "minecraft:water[level=0]", _ => "minecraft:air" }.to_owned());
        assert_eq!(surface_y(lake, 90, 40, 71.0), 71.0, "no dry floor: the configured Spawn");
        assert_eq!(surface_y(|_| None, 90, 40, 71.0), 71.0, "unloaded chunk: the configured Spawn");
    }

    #[test]
    fn a_default_config_plays_the_story_and_only_known_keys_parse() {
        assert!(Story::default().enabled);
        assert!(!toml::from_str::<Story>("enabled = false").unwrap().enabled);
        assert!(toml::from_str::<Story>("nope = 1").is_err());
    }
}
