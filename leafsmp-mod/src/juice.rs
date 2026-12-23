//! Transient presentation only: never delay payment, power, or persistent state.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Juice {
    pub enabled: bool,
    pub volume_scale: f32,
    pub burst_count: u32,
    pub burst_spread: f32,
    pub title_stay_ticks: u32,
    pub ambient_interval_ticks: u64,
    pub ambient_count: u32,
    pub altar_charge_seconds: u64,
    pub reroll_ticks: u64,
    pub reroll_step_ticks: u64,
    pub shard_sound: String,
    pub shard_pitch_start: f32,
    pub shard_pitch_step: f32,
    pub milestone_sound: String,
    pub ready_sound: String,
    pub menu_sound: String,
    pub tick_sound: String,
    pub charge_sound: String,
    pub claim_sound: String,
    pub season_sounds: BTreeMap<String, String>,
    pub shard_text: String,
    pub tier_text: String,
    pub ready_text: String,
    /// No longer shown (the welcome is broadcast by `welcome_chat`), but kept so a stored config that still has the
    /// key loads: this struct rejects unknown keys.
    #[allow(dead_code)]
    pub welcome_text: String,
    pub gem_text: String,
    pub reroll_text: String,
}
impl Default for Juice {
    fn default() -> Self {
        // One source of truth: defaults also stage as the deployable config.
        #[derive(Deserialize)]
        struct Defaults {
            juice: Juice,
        }
        // All fields are present, so serde never recurses into this Default.
        toml::from_str::<Defaults>(include_str!("../config.toml"))
            .expect("bundled juice configuration")
            .juice
    }
}
impl Juice {
    pub fn valid(&self) -> bool {
        self.volume_scale.is_finite()
            && (0.0..=2.0).contains(&self.volume_scale)
            && self.burst_count <= 128
            && self.ambient_count <= 8
            && self.burst_spread.is_finite()
            && (0.0..=4.0).contains(&self.burst_spread)
            && self.title_stay_ticks <= 200
            && self.ambient_interval_ticks >= 20
            && self.altar_charge_seconds <= 60
            && (1..=100).contains(&self.reroll_ticks)
            && self.reroll_step_ticks > 0
            && self.reroll_step_ticks <= self.reroll_ticks
            && self.shard_pitch_start.is_finite()
            && self.shard_pitch_step.is_finite()
            && (0.5..=2.0).contains(&self.shard_pitch_start)
            && (0.0..=0.2).contains(&self.shard_pitch_step)
            && SEASONS.iter().all(|s| self.season_sounds.contains_key(*s))
    }
}

impl Leaf {
    pub(super) fn juice_sound(&self, p: &Player, sound: &str, pitch: f32) {
        if self.config.juice.enabled {
            level::play_sound(
                &p.dimension,
                p.x,
                p.y,
                p.z,
                sound,
                self.config.juice.volume_scale * 0.7,
                pitch.clamp(0.5, 2.0),
            );
        }
    }
    pub(super) fn juice_title(&self, p: &Player, text: &str, subtitle: &str, _season: &str) {
        if !self.config.juice.enabled {
            return;
        }
        players::send_title(
            &p.id,
            text,
            Some(subtitle),
            Some(4),
            Some(self.config.juice.title_stay_ticks),
            Some(12),
        );
    }
    pub(super) fn juice_burst(&self, p: &Player, season: &str, count: u32) {
        if !self.config.juice.enabled {
            return;
        }
        level::dust(
            &p.dimension,
            p.x,
            p.y + 1.0,
            p.z,
            self.config.altar_visuals.seasons[season].color,
            1.0,
            count,
            self.config.juice.burst_spread,
        );
    }
    pub(super) fn juice_shard(&self, p: &Player, old: i32, n: i32) {
        if !self.config.juice.enabled {
            return;
        }
        let j = &self.config.juice;
        let season = self.season(&p.id);
        let text = j
            .shard_text
            .replace("{gain}", &(n - old).to_string())
            .replace("{shards}", &n.to_string())
            .replace("{max}", &self.config.shard_max.to_string());
        players::send_action_bar(&p.id, &text);
        self.juice_sound(
            p,
            &j.shard_sound,
            j.shard_pitch_start + n.max(0) as f32 * j.shard_pitch_step,
        );
        self.juice_burst(p, season, j.burst_count / 4);
        if old < self.config.full_power_shards && n >= self.config.full_power_shards {
            self.juice_title(p, &j.tier_text, &title(season), season);
            self.juice_sound(p, &j.milestone_sound, 1.0);
            self.juice_burst(p, season, j.burst_count);
        }
    }
    pub(super) fn juice_gem(&self, p: &Player, season: &str) {
        if !self.config.juice.enabled {
            return;
        }
        let j = &self.config.juice;
        let text = j
            .gem_text
            .replace("{season}", &title(season))
            .replace("{player}", &p.name);
        self.juice_title(p, &text, "", season);
        self.juice_sound(p, &j.claim_sound, 1.0);
        self.juice_burst(p, season, j.burst_count);
    }
    pub(super) fn tick_juice(&mut self) {
        // Remove each expired cooldown exactly once. Offline players get no delayed spam.
        let expired: Vec<String> = self
            .cooldowns
            .iter()
            .filter(|(_, t)| **t <= self.now)
            .map(|(key, _)| key.clone())
            .collect();
        let online = players::online();
        for key in expired {
            self.cooldowns.remove(&key);
            if self.config.juice.enabled
                && let Some((id, ability)) = key.rsplit_once(':')
                    && let Some(p) = online.iter().find(|p| p.id == id) {
                        let text = self
                            .config
                            .juice
                            .ready_text
                            .replace("{ability}", &title(ability));
                        players::send_action_bar(id, &text);
                        self.juice_sound(p, &self.config.juice.ready_sound, 1.5);
                    }
        }
        let mut finished = Vec::new();
        for (id, (start, season)) in &self.rerolls {
            let elapsed = self.now.saturating_sub(*start);
            let Some(p) = online.iter().find(|p| &p.id == id) else {
                finished.push(id.clone());
                continue;
            };
            let j = &self.config.juice;
            if elapsed >= j.reroll_ticks {
                self.juice_title(
                    p,
                    &j.reroll_text.replace("{season}", &title(season)),
                    "",
                    season,
                );
                self.juice_sound(p, &j.milestone_sound, 1.2);
                self.juice_burst(p, season, j.burst_count);
                finished.push(id.clone());
            } else if elapsed.is_multiple_of(j.reroll_step_ticks) && j.enabled {
                let preview = SEASONS[(elapsed / j.reroll_step_ticks) as usize % SEASONS.len()];
                players::send_action_bar(id, &title(preview));
                self.juice_sound(
                    p,
                    &j.tick_sound,
                    0.8 + elapsed as f32 / j.reroll_ticks as f32,
                );
            }
        }
        for id in finished {
            self.rerolls.remove(&id);
        }
        if self.config.juice.enabled
            && self
                .now
                .is_multiple_of(self.config.juice.ambient_interval_ticks)
        {
            for (season, gem) in &self.state.gems {
                if let Location::Held { player } = &gem.location
                    && let Some(p) = online.iter().find(|p| &p.id == player) {
                        self.juice_burst(p, season, self.config.juice.ambient_count);
                    }
            }
        }
    }
}
