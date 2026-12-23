//! LS-25 player-facing pieces with no host calls: the right-click menu JSON,
//! Mailbox item detection, `/send` argument parsing and marker labels.
//! Pure so every piece is unit-tested natively.
use serde_json::{Value, json};

pub const MAILBOX_MODEL: &str = "leafmail:mailbox";
pub const MAILBOX_CMD: f32 = 7401.0;
/// Parrot `Variant` 4 is `grey` (Parrot.Variant ids: red_blue 0, blue 1, green 2, yellow_blue 3, grey 4).
pub const PIGEON_VARIANT: i32 = 4;
pub const BEDROCK_TIP: &str = "Quick: /send <player> (pigeon) | /bat <player> (2x night) | /mailbox inbox";

/// The crafting layout, one chat line each (`/mailbox recipe`).
pub const RECIPE: [&str; 5] = [
    "Mailbox recipe (crafting table):",
    "  P A P     P = any planks, A = paper",
    "  P B P     B = barrel (or chest)",
    "    P",
    "Place it to auto-register it. Right-click it for the Mail Menu.",
];

/// True when `stack` (ItemStack SNBT) is a crafted Mailbox: a barrel carrying
/// `leafmail_mailbox` custom data, or renamed exactly "Mailbox".
pub fn is_mailbox_item(stack: &str) -> bool {
    if !stack.contains("minecraft:barrel") {
        return false;
    }
    if stack.contains("leafmail_mailbox") {
        return true;
    }
    // custom_name component: its value runs to the next component key.
    let Some(i) = stack.find("custom_name") else { return false };
    let rest = &stack[i + "custom_name".len()..];
    let end = rest.find("minecraft:").unwrap_or(rest.len());
    rest[..end].contains("Mailbox")
}

/// Marker label: `<Player>'s Mailbox`, plus ` (N new!)` while parcels wait.
pub fn marker_label(owner: &str, waiting: usize) -> String {
    if waiting == 0 { format!("{owner}'s Mailbox") } else { format!("{owner}'s Mailbox ({waiting} new!)") }
}

pub fn marker_id(box_id: u64) -> String {
    format!("lm-{box_id}")
}

fn button(label: &str, color: &str, action: &str, command: &str, hover: &str) -> Value {
    json!({
        "text": format!("[{label}]"), "color": color, "bold": true,
        "click_event": {"action": action, "command": command},
        "hover_event": {"action": "show_text", "value": hover},
    })
}

/// The interactive chat menu (`players.tell-json`), one component per message.
/// Java clients click the buttons; Bedrock clients read the tip line.
pub fn menu_json(owner: &str, waiting: usize) -> Vec<String> {
    let head = json!({"text": "", "extra": [
        {"text": "[LeafMail] ", "color": "gold", "bold": true},
        {"text": format!("{owner}'s Mailbox ({waiting} waiting)"), "color": "yellow"},
    ]});
    let buttons = json!({"text": "", "extra": [
        button("Send Held Item", "green", "suggest_command", "/send ", "Type a player name after /send"),
        {"text": " "},
        button("Check Inbox", "aqua", "run_command", "/mailbox inbox", "List parcels waiting for you"),
        {"text": " "},
        button("Claim All", "yellow", "run_command", "/mail claim all", "Collect every open parcel"),
        {"text": " "},
        button("COD / Payback", "red", "suggest_command", "/mail send <player> pigeon cod diamond 1", "Ask for payment on delivery"),
    ]});
    let tip = json!({"text": BEDROCK_TIP, "color": "gray", "italic": true});
    vec![head.to_string(), buttons.to_string(), tip.to_string()]
}

/// `/send <player> [note...]` -> (player, note).
pub fn parse_send_args(args: &str) -> Result<(String, Option<String>), String> {
    let mut it = args.split_whitespace();
    let target = it.next().ok_or("usage: /send <player> [note...] (holds the item in your main hand)")?;
    let note: Vec<&str> = it.collect();
    Ok((target.to_string(), if note.is_empty() { None } else { Some(note.join(" ")) }))
}

/// Spawn data for a pigeon visual (grey parrot).
pub fn pigeon_snbt(x: f64, y: f64, z: f64, name: &str) -> String {
    format!(
        "{{id:\"minecraft:parrot\",Variant:{PIGEON_VARIANT},Pos:[{x}d,{y}d,{z}d],CustomName:'\"{name}\"',CustomNameVisible:1b,NoAI:1b,Silent:1b,Invulnerable:1b,PersistenceRequired:0b}}"
    )
}
