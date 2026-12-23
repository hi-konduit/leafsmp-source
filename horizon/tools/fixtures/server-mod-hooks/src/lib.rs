//! Dedicated-server integration fixture. Observations travel over the real protocol.
use horizon_mod_sdk::server::{BlockPos, Killer, Player, Registration, ServerMod, level, players};

struct Hooks {
    ticks: u64,
    cancel_swap: bool,
    incoming: std::collections::BTreeMap<String, String>,
    /// `/mobs mode ...`: what the entity, item-use and hopper hooks do.
    mobs: String,
}

fn parse_slot(s: &str) -> Option<players::InventorySlot> {
    if s == "offhand" {
        Some(players::InventorySlot::Offhand)
    } else if s == "cursor" {
        Some(players::InventorySlot::Cursor)
    } else if let Ok(idx) = s.parse::<u32>() {
        Some(players::InventorySlot::Main(idx))
    } else {
        None
    }
}

impl ServerMod for Hooks {
    fn init() -> Result<(Self, Registration), String> {
        Ok((
            Self {
                ticks: 0,
                cancel_swap: false,
                incoming: Default::default(),
                mobs: "log".into(),
            },
            Registration::new()
                .command("hooks")
                .command("inv")
                .command("control")
                .command("ui")
                .command("level")
                .command("store")
                .command("perm")
                .command("pose")
                .command("wx")
                .command("attr")
                .command("incoming")
                .command("mobs")
                .on_tick()
                .on_joins()
                .on_chat()
                .on_blocks()
                .on_deaths()
                .on_damage()
                .on_swaps()
                .on_sneaks()
                .on_consumes()
                .on_container_inserts()
                .on_item_removals()
                .on_entity_interactions()
                .on_item_uses()
                .hopper_mobs(["minecraft:villager"]),
        ))
    }
    fn incoming_damage(
        &mut self,
        p: &Player,
        attacker: Option<&Killer>,
        source: &str,
        amount: f32,
    ) -> f32 {
        let Some(mode) = self.incoming.get(&p.id) else {
            return amount;
        };
        players::tell(
            &p.id,
            &format!(
                "damage victim={} attacker={} source={source} amount={amount}",
                p.name,
                attacker.map_or("none", |a| a.name.as_str())
            ),
        );
        match mode.as_str() {
            "half" => amount / 2.0,
            "cancel" => 0.0,
            "nan" => f32::NAN,
            "negative" => -1.0,
            "infinite" => f32::INFINITY,
            "trap" => panic!("damage fixture trap"),
            _ => amount,
        }
    }
    fn tick(&mut self, _tick: u64) {
        self.ticks += 1;
    }
    fn player_joined(&mut self, p: &Player) {
        players::tell(
            &p.id,
            &format!("joined {} online={}", p.name, players::online().len()),
        );
    }
    fn player_left(&mut self, p: &Player) {
        players::broadcast(&format!(
            "left {} online={}",
            p.name,
            players::online().len()
        ));
    }
    fn chat(&mut self, p: &Player, text: &str) {
        players::tell(&p.id, &format!("chat {} {text}", p.name));
    }
    fn command(&mut self, p: &Player, name: &str, args: &horizon_mod_sdk::server::Args) -> Result<Option<String>, String> {
        let args = args.text();
        if name == "mobs" {
            // `mobs mode log|cancel|cycle|noai|head|hopper`: how the hooks react.
            let mode = args.trim().strip_prefix("mode ").unwrap_or("");
            if !["log", "cancel", "cycle", "noai", "head", "hopper"].contains(&mode) {
                return Err("usage: mobs mode log|cancel|cycle|noai|head|hopper".into());
            }
            self.mobs = mode.into();
            return Ok(Some(format!("mobs mode {mode}")));
        }
        if name == "incoming" {
            let mode = args.trim();
            if ![
                "pass", "half", "cancel", "nan", "negative", "infinite", "trap",
            ]
            .contains(&mode)
            {
                return Err("usage: incoming pass|half|cancel|nan|negative|infinite|trap".into());
            }
            self.incoming.insert(p.id.clone(), mode.into());
            return Ok(Some(format!("incoming {mode}")));
        }
        if name == "attr" {
            // A fall-damage modifier on the caller: `attr set` cancels it, `attr clear` removes it.
            let ok = match args.trim() {
                "set" => players::set_attribute_modifier(
                    &p.id,
                    "minecraft:fall_damage_multiplier",
                    "fixture:attr",
                    -1.0,
                    "add_multiplied_total",
                ),
                "clear" => players::remove_attribute_modifier(
                    &p.id,
                    "minecraft:fall_damage_multiplier",
                    "fixture:attr",
                ),
                _ => return Err("usage: attr set|clear".into()),
            };
            return Ok(Some(format!("attr {} ok={ok}", args.trim())));
        }
        if name == "pose" {
            return Ok(Some(match players::get_pose(&p.id) {
                Some(pose) => format!(
                    "pose self yaw={:.1} pitch={:.1} ground={}",
                    pose.yaw, pose.pitch, pose.on_ground
                ),
                None => "pose self none".into(),
            }));
        }
        if name == "wx" {
            let weather = level::get_weather();
            return Ok(Some(format!(
                "wx raining={} thundering={}",
                weather.raining, weather.thundering
            )));
        }
        if name == "perm" {
            let level = match players::permission_level(&p.id) {
                Some(level) => level.to_string(),
                None => "none".into(),
            };
            return Ok(Some(format!("perm self={level}")));
        }
        if name == "store" {
            if let Some(value) = args.strip_prefix("write ") {
                horizon_mod_sdk::storage::set("atomic-probe", value.as_bytes())?;
                return Ok(Some(format!("stored {value}")));
            }
            return Err("usage: /store write <value>".into());
        }
        if name == "inv" {
            let parts: Vec<&str> = args.split_whitespace().collect();
            if parts.is_empty() {
                return Err("missing inv subcommand".into());
            }
            match parts[0] {
                "get" if parts.len() >= 2 => {
                    let slot = parse_slot(parts[1]).ok_or_else(|| "invalid slot".to_string())?;
                    match players::get_slot(&p.id, slot) {
                        Some(s) => {
                            players::tell(
                                &p.id,
                                &format!(
                                    "inv get slot={} item={} count={} name={} lore={} data={} model={:?} cmd={:?}",
                                    parts[1],
                                    s.item,
                                    s.count,
                                    s.custom_name.as_deref().unwrap_or("none"),
                                    if s.lore.is_empty() {
                                        "none".to_string()
                                    } else {
                                        s.lore.join("|")
                                    },
                                    s.custom_data.as_deref().unwrap_or("none"),
                                    s.item_model,
                                    s.custom_model_data
                                ),
                            );
                        }
                        None => {
                            players::tell(&p.id, &format!("inv get slot={} empty", parts[1]));
                        }
                    }
                    return Ok(Some("got slot".into()));
                }
                "set" if parts.len() >= 4 => {
                    let slot = parse_slot(parts[1]).ok_or_else(|| "invalid slot".to_string())?;
                    let item = parts[2];
                    let count: u32 = parts[3]
                        .parse()
                        .map_err(|e| format!("invalid count: {e}"))?;
                    let custom_name = parts
                        .get(4)
                        .and_then(|&n| if n == "-" { None } else { Some(n.to_string()) });
                    let lore = parts
                        .get(5)
                        .and_then(|&l| {
                            if l == "-" {
                                None
                            } else {
                                Some(l.split('|').map(str::to_string).collect())
                            }
                        })
                        .unwrap_or_default();
                    let custom_data = parts
                        .get(6)
                        .and_then(|&d| if d == "-" { None } else { Some(d.to_string()) });
                    let stack = players::ItemStack {
                        item: item.to_string(),
                        count,
                        custom_name,
                        lore,
                        custom_data,
                        item_model: parts.get(7).filter(|s| **s != "-").map(|s| s.to_string()),
                        custom_model_data: parts.get(8).and_then(|s| s.parse().ok()),
                    };
                    let ok = players::set_slot(&p.id, slot, Some(&stack));
                    players::tell(&p.id, &format!("inv set slot={} ok={ok}", parts[1]));
                    return Ok(Some("set slot".into()));
                }
                "clear" if parts.len() >= 2 => {
                    let slot = parse_slot(parts[1]).ok_or_else(|| "invalid slot".to_string())?;
                    let ok = players::set_slot(&p.id, slot, None);
                    players::tell(&p.id, &format!("inv clear slot={} ok={ok}", parts[1]));
                    return Ok(Some("cleared slot".into()));
                }
                "give" if parts.len() >= 3 => {
                    let item = parts[1];
                    let count: u32 = parts[2]
                        .parse()
                        .map_err(|e| format!("invalid count: {e}"))?;
                    let custom_name = parts
                        .get(3)
                        .and_then(|&n| if n == "-" { None } else { Some(n.to_string()) });
                    let lore = parts
                        .get(4)
                        .and_then(|&l| {
                            if l == "-" {
                                None
                            } else {
                                Some(l.split('|').map(str::to_string).collect())
                            }
                        })
                        .unwrap_or_default();
                    let custom_data = parts
                        .get(5)
                        .and_then(|&d| if d == "-" { None } else { Some(d.to_string()) });
                    let stack = players::ItemStack {
                        item: item.to_string(),
                        count,
                        custom_name,
                        lore,
                        custom_data,
                        item_model: None,
                        custom_model_data: None,
                    };
                    let ok = players::give_item(&p.id, &stack);
                    players::tell(&p.id, &format!("inv give item={item} ok={ok}"));
                    return Ok(Some("gave item".into()));
                }
                "take" if parts.len() >= 3 => {
                    let slot = parse_slot(parts[1]).ok_or_else(|| "invalid slot".to_string())?;
                    let count: u32 = parts[2]
                        .parse()
                        .map_err(|e| format!("invalid count: {e}"))?;
                    match players::take_item(&p.id, slot, count) {
                        Some(s) => {
                            players::tell(
                                &p.id,
                                &format!(
                                    "inv take slot={} item={} count={}",
                                    parts[1], s.item, s.count
                                ),
                            );
                        }
                        None => {
                            players::tell(&p.id, &format!("inv take slot={} none", parts[1]));
                        }
                    }
                    return Ok(Some("took item".into()));
                }
                "drop" if parts.len() >= 7 => {
                    let dim = parts[1];
                    let x: f64 = parts[2].parse().map_err(|e| format!("invalid x: {e}"))?;
                    let y: f64 = parts[3].parse().map_err(|e| format!("invalid y: {e}"))?;
                    let z: f64 = parts[4].parse().map_err(|e| format!("invalid z: {e}"))?;
                    let item = parts[5];
                    let count: u32 = parts[6]
                        .parse()
                        .map_err(|e| format!("invalid count: {e}"))?;
                    let stack = players::ItemStack {
                        item: item.to_string(),
                        count,
                        custom_name: None,
                        lore: Vec::new(),
                        custom_data: None,
                        item_model: None,
                        custom_model_data: None,
                    };
                    let ok = players::drop_item(dim, x, y, z, &stack);
                    players::tell(&p.id, &format!("inv drop ok={ok}"));
                    return Ok(Some("dropped item".into()));
                }
                _ => return Err("unknown inv command".into()),
            }
        }
        if name == "control" {
            let parts: Vec<&str> = args.split_whitespace().collect();
            let action = parts.first().copied().unwrap_or("");
            match action {
                "vel" if parts.len() >= 4 => {
                    let vx: f64 = parts[1].parse().map_err(|e| format!("invalid vx: {e}"))?;
                    let vy: f64 = parts[2].parse().map_err(|e| format!("invalid vy: {e}"))?;
                    let vz: f64 = parts[3].parse().map_err(|e| format!("invalid vz: {e}"))?;
                    let ok = players::set_velocity(&p.id, vx, vy, vz);
                    players::tell(
                        &p.id,
                        &format!("control vel ok={ok} vx={vx} vy={vy} vz={vz}"),
                    );
                    return Ok(Some("set velocity".into()));
                }
                "damage" if parts.len() >= 4 => {
                    let amount: f32 = parts[1]
                        .parse()
                        .map_err(|e| format!("invalid amount: {e}"))?;
                    let source = parts[2];
                    let bypass: bool = parts[3]
                        .parse()
                        .map_err(|e| format!("invalid bypass: {e}"))?;
                    let ok = players::damage(&p.id, amount, source, bypass);
                    players::tell(
                        &p.id,
                        &format!(
                            "control damage ok={ok} amount={amount} source={source} bypass={bypass}"
                        ),
                    );
                    return Ok(Some("damaged".into()));
                }
                "maxhealth" if parts.len() >= 3 => {
                    let sub = parts[1];
                    let id = parts[2];
                    if sub == "add" && parts.len() >= 4 {
                        let amount: f64 = parts[3]
                            .parse()
                            .map_err(|e| format!("invalid amount: {e}"))?;
                        let ok = players::add_max_health_modifier(&p.id, id, amount);
                        players::tell(
                            &p.id,
                            &format!("control maxhealth add ok={ok} id={id} amount={amount}"),
                        );
                        return Ok(Some("added maxhealth".into()));
                    } else if sub == "remove" {
                        let ok = players::remove_max_health_modifier(&p.id, id);
                        players::tell(&p.id, &format!("control maxhealth remove ok={ok} id={id}"));
                        return Ok(Some("removed maxhealth".into()));
                    }
                    return Err("invalid maxhealth args".into());
                }
                "effect" if parts.len() >= 2 => {
                    let sub = parts[1];
                    if sub == "apply" && parts.len() >= 6 {
                        let effect = parts[2];
                        let duration: u32 = parts[3]
                            .parse()
                            .map_err(|e| format!("invalid duration: {e}"))?;
                        let amplifier: u8 = parts[4]
                            .parse()
                            .map_err(|e| format!("invalid amplifier: {e}"))?;
                        let particles: bool = parts[5]
                            .parse()
                            .map_err(|e| format!("invalid particles: {e}"))?;
                        let ok =
                            players::apply_effect(&p.id, effect, duration, amplifier, particles);
                        players::tell(
                            &p.id,
                            &format!("control effect apply ok={ok} effect={effect}"),
                        );
                        return Ok(Some("applied effect".into()));
                    } else if sub == "clear" && parts.len() >= 3 {
                        let effect = parts[2];
                        let ok = players::clear_effect(&p.id, effect);
                        players::tell(
                            &p.id,
                            &format!("control effect clear ok={ok} effect={effect}"),
                        );
                        return Ok(Some("cleared effect".into()));
                    } else if sub == "clearall" {
                        let ok = players::clear_all_effects(&p.id);
                        players::tell(&p.id, &format!("control effect clearall ok={ok}"));
                        return Ok(Some("cleared all effects".into()));
                    }
                    return Err("invalid effect args".into());
                }
                "freeze" if parts.len() >= 2 => {
                    let ticks: u32 = parts[1]
                        .parse()
                        .map_err(|e| format!("invalid ticks: {e}"))?;
                    let ok = players::freeze(&p.id, ticks);
                    players::tell(&p.id, &format!("control freeze ok={ok} ticks={ticks}"));
                    return Ok(Some("froze player".into()));
                }
                "tp" if parts.len() >= 5 => {
                    let dim = parts[1];
                    let x: f64 = parts[2].parse().map_err(|e| format!("invalid x: {e}"))?;
                    let y: f64 = parts[3].parse().map_err(|e| format!("invalid y: {e}"))?;
                    let z: f64 = parts[4].parse().map_err(|e| format!("invalid z: {e}"))?;
                    let yaw = parts.get(5).and_then(|s| s.parse::<f32>().ok());
                    let pitch = parts.get(6).and_then(|s| s.parse::<f32>().ok());
                    let ok = players::teleport(&p.id, dim, x, y, z, yaw, pitch);
                    players::tell(
                        &p.id,
                        &format!("control tp ok={ok} dim={dim} x={x} y={y} z={z}"),
                    );
                    return Ok(Some("teleported".into()));
                }
                _ => return Err("unknown control command".into()),
            }
        }
        if name == "ui" {
            let parts: Vec<&str> = args.split_whitespace().collect();
            let action = parts.first().copied().unwrap_or("");
            match action {
                "actionbar" if parts.len() >= 2 => {
                    let text = parts[1..].join(" ");
                    let ok = players::send_action_bar(&p.id, &text);
                    players::tell(&p.id, &format!("ui actionbar ok={ok} text={text}"));
                    return Ok(Some("actionbar".into()));
                }
                "title" if parts.len() >= 2 => {
                    let title = parts[1];
                    let sub = parts.get(2).copied().filter(|s| *s != "-");
                    let fade_in = parts.get(3).and_then(|s| s.parse().ok());
                    let stay = parts.get(4).and_then(|s| s.parse().ok());
                    let fade_out = parts.get(5).and_then(|s| s.parse().ok());
                    let ok = players::send_title(&p.id, title, sub, fade_in, stay, fade_out);
                    players::tell(&p.id, &format!("ui title ok={ok} title={title}"));
                    return Ok(Some("title".into()));
                }
                "cleartitle" => {
                    let reset = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(false);
                    let ok = players::clear_title(&p.id, reset);
                    players::tell(&p.id, &format!("ui cleartitle ok={ok}"));
                    return Ok(Some("cleartitle".into()));
                }
                "bossbar" if parts.len() >= 3 => {
                    let sub = parts[1];
                    let id = parts[2];
                    if (sub == "create" || sub == "update") && parts.len() >= 6 {
                        let title = parts[3];
                        let health: f32 = parts[4]
                            .parse()
                            .map_err(|e| format!("invalid health: {e}"))?;
                        let color_str = parts[5];
                        let division_str = parts.get(6).copied().unwrap_or("progress");
                        let color = match color_str {
                            "blue" => players::BossBarColor::Blue,
                            "red" => players::BossBarColor::Red,
                            "green" => players::BossBarColor::Green,
                            "yellow" => players::BossBarColor::Yellow,
                            "purple" => players::BossBarColor::Purple,
                            "white" => players::BossBarColor::White,
                            _ => players::BossBarColor::Pink,
                        };
                        let division = match division_str {
                            "notched-six" | "notched-6" => players::BossBarDivision::NotchedSix,
                            "notched-ten" | "notched-10" => players::BossBarDivision::NotchedTen,
                            "notched-twelve" | "notched-12" => {
                                players::BossBarDivision::NotchedTwelve
                            }
                            "notched-twenty" | "notched-20" => {
                                players::BossBarDivision::NotchedTwenty
                            }
                            _ => players::BossBarDivision::Progress,
                        };
                        let bar = players::BossBar {
                            id: id.into(),
                            title: title.into(),
                            health,
                            color,
                            division,
                            darken_sky: false,
                            dragon_music: false,
                            create_fog: false,
                        };
                        let ok = if sub == "create" {
                            players::create_boss_bar(&p.id, &bar)
                        } else {
                            players::update_boss_bar(&p.id, &bar)
                        };
                        players::tell(&p.id, &format!("ui bossbar {sub} ok={ok} id={id}"));
                        return Ok(Some("bossbar".into()));
                    } else if sub == "remove" {
                        let ok = players::remove_boss_bar(&p.id, id);
                        players::tell(&p.id, &format!("ui bossbar remove ok={ok} id={id}"));
                        return Ok(Some("bossbar remove".into()));
                    }
                    return Err("invalid bossbar args".into());
                }
                "sidebar" if parts.len() >= 2 => {
                    let sub = parts[1];
                    if sub == "set" && parts.len() >= 3 {
                        let title = parts[2];
                        let lines: Vec<String> = parts[3..].iter().map(|s| s.to_string()).collect();
                        let ok = players::set_sidebar(&p.id, title, &lines);
                        players::tell(&p.id, &format!("ui sidebar set ok={ok} title={title}"));
                        return Ok(Some("sidebar set".into()));
                    } else if sub == "clear" {
                        let ok = players::clear_sidebar(&p.id);
                        players::tell(&p.id, &format!("ui sidebar clear ok={ok}"));
                        return Ok(Some("sidebar clear".into()));
                    }
                    return Err("invalid sidebar args".into());
                }
                _ => return Err("unknown ui command".into()),
            }
        }
        if name == "level" {
            let parts: Vec<&str> = args.split_whitespace().collect();
            let dim = "minecraft:overworld";
            let pos = |x: &str, y: &str, z: &str| -> Result<level::BlockPos, String> {
                Ok(level::BlockPos {
                    x: x.parse().map_err(|e| format!("bad x: {e}"))?,
                    y: y.parse().map_err(|e| format!("bad y: {e}"))?,
                    z: z.parse().map_err(|e| format!("bad z: {e}"))?,
                })
            };
            match parts.as_slice() {
                ["dust-distant"] => {
                    let ok = level::dust_with_distance(
                        dim,
                        p.x,
                        p.y + 2.0,
                        p.z,
                        0x80DFFF,
                        1.0,
                        2,
                        0.1,
                        true,
                    );
                    return Ok(Some(format!("distant dust={ok}")));
                }
                ["visual", label] => {
                    let marker = level::ItemMarker {
                        item_model: None,
                        custom_model_data: None,
                        x: p.x + 2.0,
                        y: p.y + 1.5,
                        z: p.z,
                        item: "minecraft:amethyst_shard".into(),
                        label: (*label).into(),
                        yaw: 0.0,
                    };
                    let ok = level::set_item_marker("fixture", dim, &marker);
                    let dust =
                        level::dust(dim, marker.x, marker.y, marker.z, 0x80DFFF, 1.0, 12, 0.5);
                    let sound = level::play_sound(
                        dim,
                        marker.x,
                        marker.y,
                        marker.z,
                        "minecraft:entity.player.levelup",
                        1.0,
                        1.0,
                    );
                    let mut invalid = marker;
                    invalid.x = f64::NAN;
                    let rejected = !level::set_item_marker("fixture", dim, &invalid)
                        && !level::dust(dim, p.x, p.y, p.z, 0x1000000, 1.0, 1, 0.0)
                        && !level::play_sound(dim, p.x, p.y, p.z, "minecraft:test", 5.0, 1.0);
                    return Ok(Some(format!(
                        "visual marker={ok} dust={dust} sound={sound} rejected={rejected}"
                    )));
                }
                ["visual-remove"] => {
                    let ok = level::remove_item_marker("fixture", dim);
                    return Ok(Some(format!("visual remove={ok}")));
                }
                ["block", "get", x, y, z] => {
                    let value = level::get_block(dim, pos(x, y, z)?);
                    players::tell(
                        &p.id,
                        &format!("level block get value={}", value.unwrap_or_default()),
                    );
                    return Ok(Some("level block get".into()));
                }
                ["block", "set", x, y, z, state] => {
                    let ok = level::set_block(dim, pos(x, y, z)?, state);
                    players::tell(&p.id, &format!("level block set ok={ok}"));
                    return Ok(Some("level block set".into()));
                }
                ["sky", x, y, z] => {
                    let open = level::sky_visible(dim, pos(x, y, z)?);
                    players::tell(&p.id, &format!("level sky open={open}"));
                    return Ok(Some("level sky".into()));
                }
                ["time", "get"] => {
                    let ticks = level::get_time_of_day();
                    players::tell(&p.id, &format!("level time value={ticks}"));
                    return Ok(Some("level time get".into()));
                }
                ["time", "set", ticks] => {
                    let ticks: u64 = ticks.parse().map_err(|e| format!("bad ticks: {e}"))?;
                    let ok = level::set_time_of_day(ticks);
                    players::tell(&p.id, &format!("level time set ok={ok}"));
                    return Ok(Some("level time set".into()));
                }
                ["weather", raining, thundering, duration] => {
                    let raining: bool = raining.parse().map_err(|e| format!("bad raining: {e}"))?;
                    let thundering: bool = thundering
                        .parse()
                        .map_err(|e| format!("bad thundering: {e}"))?;
                    let duration: u32 =
                        duration.parse().map_err(|e| format!("bad duration: {e}"))?;
                    let ok = level::set_weather(raining, thundering, duration);
                    players::tell(&p.id, &format!("level weather ok={ok}"));
                    return Ok(Some("level weather".into()));
                }
                _ => return Err("unknown level command".into()),
            }
        }
        if args == "cancel" {
            self.cancel_swap = true;
            return Ok(Some("swap veto enabled".into()));
        }
        if args == "allow" {
            self.cancel_swap = false;
            return Ok(Some("swap veto disabled".into()));
        }
        if args == "error" {
            return Err("hook error".into());
        }
        Ok(Some(format!("ticks={}", self.ticks)))
    }
    fn player_died(&mut self, p: &Player, killer: Option<&Killer>) {
        let source = killer.map_or_else(
            || "none".into(),
            |k| {
                format!(
                    "{} {} {}",
                    k.name,
                    k.kind,
                    k.player_id.as_deref().unwrap_or("none")
                )
            },
        );
        players::tell(&p.id, &format!("died {} killer={source}", p.name));
    }
    fn player_respawned(&mut self, p: &Player) {
        players::tell(&p.id, &format!("respawned {} health={}", p.name, p.health));
    }
    fn swap_hands(&mut self, p: &Player) -> bool {
        // The offhand as it is before the swap; a mod reads it from the hook.
        let offhand = players::get_slot(&p.id, players::InventorySlot::Offhand)
            .map_or_else(|| "none".to_owned(), |stack| stack.item);
        players::tell(
            &p.id,
            &format!(
                "swap {} veto={} offhand={offhand}",
                p.name, self.cancel_swap
            ),
        );
        self.cancel_swap
    }
    fn sneak_changed(&mut self, p: &Player, sneaking: bool) {
        players::tell(&p.id, &format!("sneak {} {sneaking}", p.name));
    }
    fn item_consumed(&mut self, p: &Player, stack: &str) {
        players::tell(&p.id, &format!("consumed {} {stack}", p.name));
    }
    /// Dirt never goes into a block container; the veto is announced.
    fn container_insert(
        &mut self,
        player: Option<&Player>,
        pos: BlockPos,
        container: &str,
        stack: &str,
    ) -> bool {
        let veto = stack.contains("minecraft:dirt");
        if veto {
            let text = format!(
                "container veto {container} at {},{},{}",
                pos.x, pos.y, pos.z
            );
            match player {
                Some(p) => {
                    players::tell(&p.id, &text);
                }
                None => players::broadcast(&text),
            }
        }
        veto
    }
    fn item_entity_removed(&mut self, stack: &str, pos: BlockPos, reason: &str) {
        let item = if stack.contains("minecraft:cobblestone") {
            "cobblestone"
        } else {
            "other"
        };
        players::broadcast(&format!(
            "item removed reason={reason} item={item} at {},{},{}",
            pos.x, pos.y, pos.z
        ));
    }
    fn entity_interacted(
        &mut self,
        p: &Player,
        mob: u32,
        hand: &str,
        sneaking: bool,
        held: &str,
    ) -> bool {
        let data = players::mob_data(mob);
        let uuid = players::mob_uuid(mob);
        players::tell(
            &p.id,
            &format!(
                "mobhook mob={mob} hand={hand} sneak={sneaking} held={} uuid={} data={}",
                held.len(),
                uuid.as_deref().unwrap_or("none"),
                data.as_ref().map_or(0, |d| d.len())
            ),
        );
        if hand != "main" || !sneaking {
            return false;
        }
        match self.mobs.as_str() {
            "cancel" => true,
            // Take the mob out and put the same saved data back two blocks east.
            "cycle" => {
                let Some(data) = data else { return true };
                let near = players::mobs_near(&p.dimension, p.x, p.y, p.z, 8.0);
                let Some(m) = near.iter().find(|m| m.id == mob) else {
                    return true;
                };
                let removed = players::remove_mob(mob);
                let again = players::remove_mob(mob);
                let spawned = players::spawn_mob(&p.dimension, m.x + 2.0, m.y, m.z, &data);
                players::tell(
                    &p.id,
                    &format!(
                        "mobcycle removed={removed} again={again} spawned={}",
                        spawned.as_deref().unwrap_or("none")
                    ),
                );
                true
            }
            "noai" => {
                let ok = players::set_mob_no_ai(mob, true);
                players::tell(&p.id, &format!("mobnoai ok={ok}"));
                true
            }
            // A named head built from the mob's data: tests `give-stack` and `remove-mob`.
            "head" => {
                let ok = players::give_stack(
                    &p.id,
                    "{id:\"minecraft:player_head\",count:1,components:{\"minecraft:custom_name\":'\"Fixture head\"',\"minecraft:custom_data\":{fixture_mob:1b}}}",
                );
                let bad = players::give_stack(&p.id, "{id:\"minecraft:not_an_item\",count:1}");
                let removed = players::remove_mob(mob);
                players::tell(&p.id, &format!("mobhead given={ok} bad={bad} removed={removed}"));
                true
            }
            _ => false,
        }
    }
    fn item_used_on_block(
        &mut self,
        p: &Player,
        hand: &str,
        pos: BlockPos,
        face: &str,
        stack: &str,
    ) -> bool {
        players::tell(
            &p.id,
            &format!(
                "useblock hand={hand} at {},{},{} face={face} stack={}",
                pos.x,
                pos.y,
                pos.z,
                if stack.contains("fixture_mob") { "fixture_head" } else { "other" }
            ),
        );
        self.mobs == "cancel" || (self.mobs == "head" && stack.contains("fixture_mob"))
    }
    fn hopper_pickup(&mut self, pos: BlockPos, mob: u32, kind: &str) -> Option<String> {
        if self.mobs != "hopper" {
            return None;
        }
        players::broadcast(&format!(
            "hopperhook {kind} mob={mob} data={} at {},{},{}",
            players::mob_data(mob).map_or(0, |d| d.len()),
            pos.x,
            pos.y,
            pos.z
        ));
        Some("{id:\"minecraft:paper\",count:1,components:{\"minecraft:custom_name\":'\"Hopper villager\"'}}".into())
    }
    fn block_broken(&mut self, p: &Player, pos: BlockPos, state: &str) {
        players::tell(
            &p.id,
            &format!("broken {} {},{},{} {state}", p.name, pos.x, pos.y, pos.z),
        );
    }
    fn block_placed(&mut self, p: &Player, pos: BlockPos, state: &str) {
        players::tell(
            &p.id,
            &format!("placed {} {},{},{} {state}", p.name, pos.x, pos.y, pos.z),
        );
    }
}
horizon_mod_sdk::export_server_mod!(Hooks);
