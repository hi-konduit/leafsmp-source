//! `config.toml`, copied into the mod's data folder on first start.
use horizon_mod_sdk::storage;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pickup {
    pub enabled: bool,
    pub ignore_items: Vec<String>,
    pub allow_babies: bool,
}
impl Default for Pickup {
    fn default() -> Self {
        Self {
            enabled: true,
            ignore_items: vec!["minecraft:name_tag".into(), "minecraft:lead".into()],
            allow_babies: true,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Anchor {
    pub enabled: bool,
    pub item: String,
}
impl Default for Anchor {
    fn default() -> Self {
        Self {
            enabled: true,
            item: "minecraft:shears".into(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaimConfig {
    pub enabled: bool,
    pub item_suffix: String,
    pub protect: bool,
    pub default_trading: String,
    pub max_partners: usize,
}
impl Default for ClaimConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            item_suffix: "_shovel".into(),
            protect: true,
            default_trading: "open".into(),
            max_partners: 16,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hopper {
    pub enabled: bool,
}
impl Default for Hopper {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TradeReset {
    pub enabled: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TooltipConfig {
    pub all_trades: bool,
    pub max_trade_lines: usize,
}
impl Default for TooltipConfig {
    fn default() -> Self {
        Self {
            all_trades: false,
            max_trade_lines: 8,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Head {
    pub texture: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub pickup: Pickup,
    pub anchor: Anchor,
    pub claim: ClaimConfig,
    pub hopper: Hopper,
    pub trade_reset: TradeReset,
    pub tooltip: TooltipConfig,
    pub head: Head,
}

impl Config {
    pub fn load() -> Result<Self, String> {
        let bytes = match storage::get("config.toml") {
            Some(bytes) => bytes,
            None => {
                let bytes = include_bytes!("../config.toml").to_vec();
                storage::set("config.toml", &bytes)?;
                bytes
            }
        };
        let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let config: Self = toml::from_str(text).map_err(|e| format!("config.toml: {e}"))?;
        if !["open", "partners", "closed"].contains(&config.claim.default_trading.as_str())
            || config.claim.max_partners == 0
            || config.claim.max_partners > 256
            || config.tooltip.max_trade_lines == 0
            || config.tooltip.max_trade_lines > 24
            || config.claim.item_suffix.is_empty()
            || config.head.texture.len() > 2048
        {
            return Err("invalid Click Villagers configuration".into());
        }
        Ok(config)
    }
}
