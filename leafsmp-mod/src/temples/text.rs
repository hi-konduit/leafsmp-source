//! Everything a player reads about the temples. Numbers come from the config so the text never drifts from the rules.
use super::config::{Poi, Temples};

/// The Temples entry of the How to Play guide.
pub const GUIDE_LINE: &str = "Temples: four always-on PvP zones, one per season. Spring (iron, easiest), Summer (Nether combat loot), Autumn (speed enchants), Winter (totems, hardest). Kill the mobs there for the drops; more players inside means more mobs. Building is blocked. Summer's vault restocks every 48 hours. Open /leaf menu temples for coordinates and the countdown.";

/// The title and subtitle shown when a player steps into a POI, and the action-bar line.
pub fn entry_text(name: &str, poi: &Poi) -> (String, String, String) {
    (format!("§6{name}"), format!("§e{}", poi.hint), format!("§6{name}§7: §e{}", poi.hint))
}

/// Walking out and back in within this many seconds does not repeat the entry message.
pub const ENTRY_QUIET_SECONDS: u64 = 60;

/// The chat line of an entry: short enough for one or two chat lines; the loot details are on the /leaf page.
pub fn entry_chat(name: &str, poi: &Poi) -> String {
    format!("§6{name}§7 ({}): §f{} §7PvP is on here.", poi.difficulty, poi.hint)
}

/// The countdown line of a vault: how long until it refills, or that it is full.
pub fn vault_line(stocked: bool, left: u64) -> String {
    if stocked {
        "Vault: full - first to the chest takes it all".to_owned()
    } else {
        format!("Vault restocks in {}", super::rules::fmt_countdown(left))
    }
}

/// The vault state for the action bar, where every character counts: "Vault: full" or the countdown.
pub fn vault_short(stocked: bool, left: u64) -> String {
    if stocked { "Vault: full".to_owned() } else { format!("Vault restocks in {}", super::rules::fmt_countdown(left)) }
}

/// One line per POI for the guide page: name, difficulty, resource and where it is.
pub fn poi_line(name: &str, poi: &Poi, dimension: &str, center: [i32; 3]) -> String {
    let world = match dimension {
        "minecraft:the_nether" => " (Nether)",
        "minecraft:the_end" => " (End)",
        _ => "",
    };
    format!("{name} - {}: {}. At {} {} {}{world}.", poi.difficulty, poi.resource, center[0], center[1], center[2])
}

/// Everything the config says about a POI, for `/temples status`.
pub fn status_line(cfg: &Temples, poi: &Poi, players: usize, mobs: usize) -> String {
    let cap = super::rules::mob_cap(poi.base, players.max(1), cfg.cap_ceiling);
    format!("{} (base {}, cap now {cap}): {players} inside, {mobs} mobs", poi.id, poi.base)
}

/// The one short line players get on join: the tutorial lives behind /leaf.
pub fn welcome_line() -> &'static str {
    "Type /leaf to learn how to play."
}

/// The live line under a POI on the /leaf page.
pub fn live_line(players: usize) -> String {
    match players {
        0 => "Inside now: nobody".to_owned(),
        1 => "Inside now: 1 player".to_owned(),
        n => format!("Inside now: {n} players"),
    }
}

#[cfg(test)]
mod welcome_tests {
    use super::*;
    #[test]
    fn entry_chat_is_short_and_carries_the_hint() {
        let p = Poi { hint: "Iron. Kill Iron Zombies.".into(), difficulty: "Easiest".into(), ..Poi::default() };
        let line = entry_chat("Bloomhold Manor", &p);
        assert!(line.contains("Iron. Kill Iron Zombies.") && line.contains("PvP is on here") && line.len() < 100, "{line}");
    }
    #[test]
    fn join_line_is_one_short_pointer_to_leaf() {
        let l = welcome_line();
        assert!(l.contains("/leaf") && l.len() < 50 && !l.contains("Temples") && !l.contains("Spring"), "{l}");
    }
    #[test]
    fn live_line_counts() {
        assert_eq!(live_line(0), "Inside now: nobody");
        assert_eq!(live_line(1), "Inside now: 1 player");
        assert_eq!(live_line(3), "Inside now: 3 players");
    }
}
