//! The claimed villager's menu: a vanilla dialog (Java) that Geyser turns into a form (Bedrock).
use super::{Claim, Clicks, Info, snbt, tooltip};
use horizon_mod_sdk::server::{Player, players};
use serde_json::{Value, json};

pub const BIOMES: [&str; 7] = ["plains", "desert", "savanna", "snow", "jungle", "swamp", "taiga"];

/// The villager's saved data with another `VillagerData.type`.
pub fn with_biome(data: &str, kind: &str) -> Option<String> {
    snbt::set_path(
        data,
        &["VillagerData", "type"],
        Some(&snbt::quote(&format!("minecraft:{kind}"))),
    )
}

/// The saved data of a villager that forgot its trades: no offers, level 1, no experience.
pub fn without_trades(data: &str) -> Option<String> {
    let data = snbt::set_path(data, &["Offers"], None)?;
    let data = snbt::set_path(&data, &["VillagerData", "level"], Some("1"))?;
    snbt::set_path(&data, &["Xp"], Some("0"))
}

fn button(label: &str, command: &str) -> Value {
    json!({"label": label, "action": {"type": "minecraft:run_command", "command": command}})
}

impl Clicks {
    pub(super) fn menu(&self, p: &Player, info: &Info, claim: &Claim, page: &str) -> Result<Option<String>, String> {
        let uuid = &info.uuid;
        let mut body = vec![format!(
            "{} - {} ({})",
            tooltip::title(info),
            tooltip::level_name(info.level),
            tooltip::pretty(&info.biome)
        )];
        let mut actions = Vec::new();
        let mut inputs = Vec::new();
        let heading = match page {
            "biomes" => {
                body.push("Choose the villager's type (its clothes and trades stay).".into());
                for kind in BIOMES {
                    let mark = if info.biome == format!("minecraft:{kind}") { " (current)" } else { "" };
                    actions.push(button(
                        &format!("{}{mark}", tooltip::pretty(kind)),
                        &format!("/cv biome {uuid} {kind}"),
                    ));
                }
                "Villager type"
            }
            "partners" => {
                let list = self.state.partners.get(&p.id).cloned().unwrap_or_default();
                body.push(if list.is_empty() {
                    "You have no trading partners yet. Partners may trade with your villagers when trading is set to partners only.".into()
                } else {
                    format!(
                        "Trading partners: {}",
                        list.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")
                    )
                });
                inputs.push(json!({"key": "name", "type": "minecraft:text", "label": "Player name", "max_length": 16}));
                actions.push(json!({"label": "Add partner", "action": {"type": "minecraft:dynamic/run_command", "template": format!("/cv partner {uuid} add $(name)")}}));
                for (id, name) in &list {
                    actions.push(button(&format!("Remove {name}"), &format!("/cv partner {uuid} remove {id}")));
                }
                "Trading partners"
            }
            _ => {
                let (state, next) = match claim.trading.as_str() {
                    "open" => ("open to everyone", "partners"),
                    "partners" => ("partners only", "closed"),
                    _ => ("owner only", "open"),
                };
                body.push(format!("Trading: {state}. Anchored: {}.", if info.anchored { "yes" } else { "no" }));
                body.push("Shears anchor the villager, shovels claim it.".into());
                actions.push(button(&format!("Trading: {state} (change)"), &format!("/cv trade {uuid} {next}")));
                actions.push(button("Trading partners", &format!("/cv partners {uuid}")));
                actions.push(button("Villager type", &format!("/cv biomes {uuid}")));
                actions.push(button("Pick up", &format!("/cv pickup {uuid}")));
                actions.push(button("Give up claim", &format!("/cv unclaim {uuid}")));
                if self.config.trade_reset.enabled {
                    actions.push(button("Reset trades", &format!("/cv resettrades {uuid}")));
                }
                "Your villager"
            }
        };
        if page != "main" {
            actions.push(button("Back", &format!("/cv menu {uuid}")));
        }
        let dialog = json!({
            "type": "minecraft:multi_action",
            "title": {"text": heading, "color": "green"},
            "can_close_with_escape": true, "pause": false, "after_action": "close",
            "body": body.iter().map(|line| json!({"type": "minecraft:plain_message", "contents": line, "width": 300})).collect::<Vec<_>>(),
            "inputs": inputs, "columns": 1, "actions": actions,
            "exit_action": {"label": "Close", "action": {"type": "minecraft:run_command", "command": "/cv close"}}
        });
        if !players::show_dialog(&p.id, &dialog.to_string()) {
            for line in &body {
                players::tell(&p.id, line);
            }
            for action in dialog["actions"].as_array().into_iter().flatten() {
                if let Some(command) = action["action"]["command"].as_str() {
                    players::tell(&p.id, &format!("{}: {command}", action["label"].as_str().unwrap_or_default()));
                }
            }
        }
        Ok(None)
    }
}
