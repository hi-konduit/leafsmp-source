//! What the head item shows: the villager, its important trades, owner, trading and anchor status.
use super::{Claim, Info, State, snbt};
use crate::config::Config;

/// A text component with a colour and no italics, as SNBT.
pub fn component(text: &str, color: &str, bold: bool) -> String {
    format!(
        "{{text:{},color:\"{color}\",italic:false{}}}",
        snbt::quote(text),
        if bold { ",bold:true" } else { "" }
    )
}

/// `minecraft:wandering_trader`-style id as words: `Wandering Trader`.
pub fn pretty(id: &str) -> String {
    id.rsplit(':')
        .next()
        .unwrap_or(id)
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn roman(level: i64) -> String {
    const R: [(i64, &str); 5] = [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    if !(1..=39).contains(&level) {
        return level.to_string();
    }
    let mut n = level;
    let mut out = String::new();
    for (v, s) in R {
        while n >= v {
            out += s;
            n -= v;
        }
    }
    out
}

pub fn profession_name(info: &Info) -> String {
    if info.profession == "minecraft:none" {
        "Villager".into()
    } else {
        pretty(&info.profession)
    }
}

pub fn title(info: &Info) -> String {
    match &info.name {
        Some(name) => format!("{name} ({})", profession_name(info)),
        None => profession_name(info),
    }
}

/// The level word: Novice, Apprentice, Journeyman, Expert, Master.
pub fn level_name(level: i64) -> &'static str {
    match level {
        ..=1 => "Novice",
        2 => "Apprentice",
        3 => "Journeyman",
        4 => "Expert",
        _ => "Master",
    }
}

struct Trade {
    sell: String,
    sell_count: i64,
    enchants: Vec<(String, i64)>,
    buy: String,
    buy_b: Option<String>,
    uses: i64,
    max_uses: i64,
}

fn stack_text(stack: &str) -> (String, i64) {
    (
        snbt::get(stack, "id").map(snbt::unquote).unwrap_or_default(),
        snbt::get(stack, "count").and_then(snbt::number).unwrap_or(1.0) as i64,
    )
}

fn enchants(stack: &str) -> Vec<(String, i64)> {
    let Some(components) = snbt::get(stack, "components") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for key in ["minecraft:stored_enchantments", "minecraft:enchantments"] {
        let Some(found) = snbt::get(components, key) else {
            continue;
        };
        // 1.21.5 and later: `{id: level}`; before: `{levels: {id: level}}`.
        let map = snbt::get(found, "levels").unwrap_or(found);
        for (id, level) in snbt::entries(map).unwrap_or_default() {
            out.push((id, snbt::number(level).unwrap_or(1.0) as i64));
        }
    }
    out
}

fn trades(info: &Info) -> Vec<Trade> {
    let Some(recipes) = snbt::path(&info.data, &["Offers", "Recipes"]).and_then(snbt::items) else {
        return Vec::new();
    };
    recipes
        .into_iter()
        .filter_map(|r| {
            let (sell, sell_count) = stack_text(snbt::get(r, "sell")?);
            let (buy, buy_count) = stack_text(snbt::get(r, "buy")?);
            let buy_b = snbt::get(r, "buyB").map(stack_text);
            Some(Trade {
                enchants: enchants(snbt::get(r, "sell")?),
                sell,
                sell_count,
                buy: format!("{buy_count} {}", pretty(&buy)),
                buy_b: buy_b.map(|(id, n)| format!("{n} {}", pretty(&id))),
                uses: snbt::get(r, "uses").and_then(snbt::number).unwrap_or(0.0) as i64,
                max_uses: snbt::get(r, "maxUses").and_then(snbt::number).unwrap_or(4.0) as i64,
            })
        })
        .collect()
}

/// Whether a trade is worth showing on the head for this profession.
fn important(profession: &str, t: &Trade) -> bool {
    let id = t.sell.as_str();
    match profession {
        "minecraft:librarian" => id == "minecraft:enchanted_book",
        "minecraft:cleric" => matches!(id, "minecraft:ender_pearl" | "minecraft:experience_bottle"),
        "minecraft:cartographer" => matches!(id, "minecraft:filled_map" | "minecraft:globe_banner_pattern"),
        "minecraft:leatherworker" => id == "minecraft:saddle",
        "minecraft:armorer" | "minecraft:toolsmith" | "minecraft:weaponsmith" | "minecraft:fletcher" => {
            !t.enchants.is_empty() || id.contains("diamond") || id.contains("netherite")
        }
        _ => !t.enchants.is_empty() && id != "minecraft:enchanted_book" || id == "minecraft:enchanted_book",
    }
}

fn trade_line(t: &Trade) -> String {
    let what = if t.enchants.is_empty() {
        format!("{}{}", if t.sell_count > 1 { format!("{} ", t.sell_count) } else { String::new() }, pretty(&t.sell))
    } else {
        let list = t
            .enchants
            .iter()
            .map(|(id, level)| format!("{} {}", pretty(id), roman(*level)))
            .collect::<Vec<_>>()
            .join(", ");
        if t.sell == "minecraft:enchanted_book" {
            list
        } else {
            format!("{} ({list})", pretty(&t.sell))
        }
    };
    let cost = match &t.buy_b {
        Some(b) => format!("{} + {b}", t.buy),
        None => t.buy.clone(),
    };
    format!("{what}  <- {cost}")
}

/// The lore lines of a head, as component SNBT.
pub fn lore(config: &Config, info: &Info, claim: Option<&Claim>, state: &State) -> Vec<String> {
    let mut out = Vec::new();
    let gray = |text: &str| component(text, "gray", false);
    out.push(gray(&format!(
        "{} - {} ({})",
        profession_name(info),
        level_name(info.level),
        pretty(&info.biome)
    )));
    if info.baby {
        out.push(gray("Baby villager"));
    }
    let all = trades(info);
    if !all.is_empty() {
        let sold_out = all.iter().filter(|t| t.uses >= t.max_uses).count();
        out.push(component(
            &format!(
                "Trades: {} available{}",
                all.len() - sold_out,
                if sold_out > 0 { format!(", {sold_out} sold out") } else { String::new() }
            ),
            "yellow",
            false,
        ));
        let shown: Vec<&Trade> = all
            .iter()
            .filter(|t| config.tooltip.all_trades || important(&info.profession, t))
            .collect();
        for t in shown.iter().take(config.tooltip.max_trade_lines) {
            let color = if t.uses >= t.max_uses { "dark_gray" } else { "aqua" };
            out.push(component(&format!("  {}", trade_line(t)), color, false));
        }
        if shown.len() > config.tooltip.max_trade_lines {
            out.push(gray(&format!("  ...and {} more", shown.len() - config.tooltip.max_trade_lines)));
        }
    } else if info.profession != "minecraft:none" {
        out.push(gray("No trades yet"));
    }
    match claim {
        Some(c) => {
            out.push(component(&format!("Owner: {}", c.owner_name), "gold", false));
            let partners = state.partners.get(&c.owner).map_or(0, Vec::len);
            out.push(gray(&match c.trading.as_str() {
                "open" => "Trading: open to everyone".to_owned(),
                "partners" => format!("Trading: partners only ({partners})"),
                _ => "Trading: owner only".to_owned(),
            }));
        }
        None => out.push(gray("Not claimed")),
    }
    out.push(gray(if info.anchored { "Anchored: stays where it is" } else { "Anchored: no" }));
    out.push(component("Place the head to put the villager back.", "dark_gray", false));
    out
}
