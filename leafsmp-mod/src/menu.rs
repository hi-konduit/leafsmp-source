//! Vanilla dialogs use command actions; all authority remains in existing commands.
use super::*;
use serde_json::{Value, json};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Ui {
    pub title: String,
    pub sidebar_title: String,
    /// The long sidebar (a player option); the compact one is the default.
    pub sidebar_lines: Vec<String>,
    pub compact_sidebar_lines: Vec<String>,
    pub refresh_ticks: u64,
    pub labels: BTreeMap<String, String>,
    pub icons: BTreeMap<String, String>,
    pub guide: Vec<String>,
}
impl Default for Ui {
    fn default() -> Self {
        Self {
            title: "Leaf SMP".into(),
            sidebar_title: "LEAF SMP".into(),
            sidebar_lines: ["Season: {season}", "Hearts: {shards}/{max}", "Power: {power}", "Base: {base}", "{gem}: {gem_cooldown}", "{team}"].map(String::from).to_vec(),
            compact_sidebar_lines: ["{season}", "Hearts {shards}/{max}  {power}", "Base: {base}"].map(String::from).to_vec(),
            refresh_ticks: 20,
            labels: [("withdraw", "Withdraw"), ("shrine", "Season Shrine"), ("trigger", "Ability Trigger"), ("team", "Team"), ("altars", "Altars"), ("teleport", "Teleport"), ("guide", "How to Play"), ("base", "Base"), ("kit", "Kit"), ("challenges", "Challenges"), ("temples", "Temples"), ("market", "Market"), ("referrals", "Referrals"), ("settings", "Settings"), ("back", "Back"), ("confirm", "Confirm"), ("cancel", "Cancel"), ("close", "Close"), ("all", "All"), ("create", "Create"), ("invite", "Invite"), ("join", "Join"), ("leave", "Leave"), ("team_name", "Team name"), ("player_name", "Player name"), ("spawn", "Spawn"), ("swap", "Swap key (F)"), ("double_sneak", "Double-sneak"), ("both", "Both"), ("redeem", "Redeem Fragments"), ("leaderboard", "Leaderboard"), ("rush", "Temple Rush"), ("start", "Start Waves")].into_iter().map(|(k,v)| (k.into(),v.into())).collect(),
            icons: BTreeMap::new(),
            guide: vec![
                "Hearts: you start with 10 and can hold 20. Eat a Heart to gain one. Dying to a player gives your killer one of yours. At 0 you are out until someone revives you.".into(),
                "Seasons: you have a season power. Winter slows enemies, Summer clears bad effects, Spring heals, Fall dashes. Cooldown: {base_seconds}s.".into(),
                "Gems: claim a seasonal gem at an altar. Hold it in your offhand to use its power.".into(),
                "Teams: up to {team_max} players. Teammates cannot hurt each other.".into(),
                crate::temples::GUIDE_LINE.into(),
                "Daily: if you are under 10 hearts, talk to the Leaf SMP guy at spawn once a day for a heart.".into(),
            ],
        }
    }
}
impl Leaf {
    fn label(&self, key: &str) -> String {
        self.config
            .ui
            .labels
            .get(key)
            .cloned()
            .or_else(|| Ui::default().labels.remove(key))
            .unwrap_or_else(|| key.into())
    }
    fn icon(&self, key: &str) -> String {
        self.config.ui.icons.get(key).cloned().unwrap_or_default()
    }
    pub(super) fn render_ui(&self, p: &Player, template: &str) -> String {
        let season = self.season(&p.id);
        let gem = self.offhand_gem(p);
        let ready = |seconds| {
            if seconds == 0 {
                "Ready".into()
            } else {
                format!("{seconds}s")
            }
        };
        let replacements = [
            ("season", title(season)),
            ("season_icon", self.icon(season)),
            ("shards", self.shards(&p.id).to_string()),
            ("max", self.config.shard_max.to_string()),
            (
                "power",
                if self.shards(&p.id) >= self.config.full_power_shards {
                    "Full"
                } else if self.shards(&p.id) > 0 {
                    "Weak"
                } else {
                    "None"
                }
                .into(),
            ),
            (
                "base",
                ready(self.remaining_cooldown(&format!("{}:base", p.id))),
            ),
            (
                "gem",
                gem.as_ref()
                    .map(|s| format!("{} Gem", title(s)))
                    .unwrap_or_else(|| "No gem".into()),
            ),
            (
                "gem_cooldown",
                ready(
                    gem.as_ref()
                        .map(|s| self.remaining_cooldown(&format!("{}:{s}", p.id)))
                        .unwrap_or(0),
                ),
            ),
            (
                "team",
                self.team_key_of(&p.id)
                    .map(|k| self.state.teams[&k].name.clone())
                    .unwrap_or_else(|| "No team".into()),
            ),
            ("full", self.config.full_power_shards.to_string()),
            ("death_loss", self.config.shards_lost_on_death.to_string()),
            (
                "base_seconds",
                self.config.gameplay.base_cooldown_seconds.to_string(),
            ),
            (
                "match_percent",
                self.config
                    .gameplay
                    .matching_gem_cooldown_percent
                    .to_string(),
            ),
            ("reroll_cost", self.config.gameplay.reroll_cost.to_string()),
            ("team_max", self.config.team_max_size.to_string()),
            (
                "tp_cost",
                format!(
                    "{} level{}",
                    self.config.teleport.level_cost,
                    if self.config.teleport.level_cost == 1 { "" } else { "s" }
                ),
            ),
            ("tp_warmup", self.config.teleport.warmup_seconds.to_string()),
        ];
        let mut text = template.to_owned();
        for (key, value) in replacements {
            text = text.replace(&format!("{{{key}}}"), &value);
        }
        for key in ["shard", "power", "clock", "gem", "team"] {
            text = text.replace(&format!("{{{key}_icon}}"), &self.icon(key));
        }
        text
    }
    pub(super) fn button(&self, label: &str, command: &str) -> Value {
        json!({"label": self.label(label), "action": {"type": "minecraft:run_command", "command": command}})
    }
    pub(super) fn menu(&self, p: &Player, page: &str) -> Result<Option<String>, String> {
        let (page, arg) = page.split_once(' ').map_or((page, ""), |(a, b)| (a, b.trim()));
        self.juice_sound(p, &self.config.juice.menu_sound, 1.0);
        let mut actions = Vec::new();
        let mut inputs = Vec::new();
        let mut body = Vec::new();
        let mut heading = self.label(page);
        match page {
            "main" => {
                heading = self.config.ui.title.clone();
                body.push(format!(
                    "{} | Held: {}",
                    self.status(p),
                    self.render_ui(p, "{gem}")
                ));
                for (key, icon) in [("withdraw", "shard"), ("team", "team"), ("temples", "gem"), ("guide", "clock")] {
                    let mut button = self.button(key, &format!("/leaf menu {key}"));
                    button["label"] = json!(format!("{} {}", self.icon(icon), self.label(key)).trim().to_string());
                    actions.push(button);
                }
            }
            "withdraw" => {
                body.push(format!(
                    "Bank: {}/{}. Withdraw items from your bank.",
                    self.shards(&p.id),
                    self.config.shard_max
                ));
                for n in ["1", "3"] {
                    actions.push(self.button(n, &format!("/leaf withdraw {n}")));
                }
                actions.push(self.button("all", "/leaf withdraw all"));
            }
            "shrine" => {
                body.push(format!("Pick a season. You can only swap at a shrine, out of combat. Cooldown: {} min.", self.config.hearts.shrine_cooldown_minutes));
                for season in SEASONS {
                    actions.push(json!({"label": format!("{} {}", self.icon(season), title(season)).trim().to_string(), "action": {"type": "minecraft:run_command", "command": format!("/leaf season {season}")}}));
                }
            }
            "trigger" => {
                body.push(format!("Selected: {}. Rebind Swap Item With Offhand in Java Controls (default F); sneak + F swaps hands normally. Bedrock double-sneak always works.", self.trigger(p)));
                for mode in ["swap", "double_sneak", "both"] {
                    actions.push(self.button(mode, &format!("/leaf trigger {mode}")));
                }
            }
            "team" => {
                body.push(self.team_list(&p.id));
                if let Some(key) = self.team_key_of(&p.id) {
                    let team = &self.state.teams[&key];
                    if team.leader == p.id {
                        actions.push(self.button("invite", "/leaf menu invite"));
                    }
                    actions.push(self.button("leave", "/leafteam leave"));
                } else {
                    actions.push(self.button("create", "/leaf menu create"));
                    if let Some(team) = self
                        .invites
                        .get(&p.id)
                        .and_then(|key| self.state.teams.get(key))
                    {
                        actions.push(self.button("join", &format!("/leafteam join {}", team.name)));
                    }
                    actions.push(self.button("join", "/leaf menu join"));
                }
            }
            "create" | "invite" | "join" => {
                let key = if page == "invite" {
                    "player_name"
                } else {
                    "team_name"
                };
                let max = if page == "invite" {
                    32
                } else {
                    self.config.team_name_max_chars.min(64)
                };
                inputs.push(json!({"key": "name", "type": "minecraft:text", "label": self.label(key), "max_length": max}));
                actions.push(json!({"label": self.label(page), "action": {"type": "minecraft:dynamic/run_command", "template": format!("/leafteam {page} $(name)")}}));
                body.push(
                    if page == "invite" {
                        "Enter an online player's name."
                    } else {
                        "Team names use letters, digits and underscores."
                    }
                    .into(),
                );
            }
            "altars" => {
                body.push(self.list_altars());
                if self.is_admin(&p.id) {
                    for season in SEASONS {
                        if self.state.altars.contains_key(season) {
                            actions.push(json!({"label": format!("{} {} {}", self.icon(season), self.label("cancel"), title(season)), "action": {"type": "minecraft:run_command", "command": format!("/altar cancel {season}")}}));
                        } else {
                            actions.push(json!({"label": format!("{} {} {}", self.icon(season), self.label("spawn"), title(season)), "action": {"type": "minecraft:run_command", "command": format!("/spawn altar:{season}")}}));
                        }
                    }
                }
            }
            "temples" => self.tm_page(p, &mut body, &mut actions),
            "guide" => {
                body.extend(
                    self.config
                        .ui
                        .guide
                        .iter()
                        .map(|line| self.render_ui(p, line)),
                );
                for mode in ["wall", "bridge", "shelter"] {
                    actions.push(self.button(mode, &format!("/leaf spring {mode}")));
                }
                actions.push(self.button("trigger", "/leaf menu trigger"));
                actions.push(self.button("altars", "/leaf menu altars"));
            }
            "settings" | "kit" | "base" => {
                self.social_page(p, page, arg, &mut heading, &mut body, &mut actions, &mut inputs)?
            }
            _ => return Err("Unknown menu.".into()),
        }
        if page != "main" {
            actions.push(self.button("back", "/leaf menu main"));
        }
        let color = format!(
            "#{:06x}",
            self.config.altar_visuals.seasons[self.season(&p.id)].color
        );
        let dialog = json!({
            "type": "minecraft:multi_action", "title": {"text": heading, "color": color, "extra": [{"text": format!(" {}", self.icon(self.season(&p.id)))}]},
            "can_close_with_escape": true, "pause": false, "after_action": "close",
            "body": body.iter().map(|line| json!({"type": "minecraft:plain_message", "contents": line, "width": 360})).collect::<Vec<_>>(),
            "inputs": inputs, "columns": 2, "actions": actions,
            "exit_action": {"label": self.label("close"), "action": {"type": "minecraft:run_command", "command": "/leaf menu close"}}
        });
        if !players::show_dialog(&p.id, &dialog.to_string()) {
            // A usable command list also helps clients without dialog rendering.
            for line in body {
                players::tell(&p.id, &line);
            }
            for action in dialog["actions"].as_array().into_iter().flatten() {
                if let Some(command) = action["action"]["command"]
                    .as_str()
                    .or(action["action"]["template"].as_str())
                {
                    players::tell(
                        &p.id,
                        &format!(
                            "{}: {command}",
                            action["label"].as_str().unwrap_or_default()
                        ),
                    );
                }
            }
        }
        Ok(None)
    }
}
