//! Click Villagers: pick villagers up as head items, anchor and claim them, hopper pickup.
//! A port of ClickVillagers by Clickism (GPL-3.0) as a Horizon server mod.
//!
//! A picked-up villager is a player head whose `custom_data` carries the villager's whole saved
//! data. A one-use nonce, kept in storage, makes sure a head can be placed once: a copied head
//! (creative mode, an item duplication bug) places nothing the second time, and a villager is never
//! in the world twice. Claims (owner, trading mode) live in storage by villager UUID.
use horizon_mod_sdk::{
    server::{
        Args, BlockPos, InventorySlot, Player, Registration, ServerMod, level,
        players::{self, Mob},
    },
    storage,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod config;
mod menu;
mod snbt;
mod tooltip;
use config::Config;

const VILLAGER: &str = "minecraft:villager";
/// How close a player must be to a villager for a menu action on it (blocks).
const REACH: f64 = 8.0;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Claim {
    pub owner: String,
    pub owner_name: String,
    /// "open", "partners" or "closed".
    pub trading: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Villagers that are heads now (UUID) and the nonce their head must carry to be placed.
    heads: BTreeMap<String, String>,
    /// Claimed villagers by UUID.
    claims: BTreeMap<String, Claim>,
    /// Each owner's trading partners: (UUID, name).
    partners: BTreeMap<String, Vec<(String, String)>>,
    serial: u64,
}

/// Where a head is used.
enum Target<'a> {
    /// Next to the block at this position, on the face (`up`, `north`, ...) that was clicked.
    Ground(BlockPos, &'a str),
    /// Into the boat or minecart with this id.
    Vehicle(u32),
}

pub struct Clicks {
    config: Config,
    state: State,
    ticks: u64,
    /// (player, villager) -> tick of the last shift-click action, against repeated packets.
    recent: BTreeMap<(String, String), u64>,
}

/// What the game saved about a villager, read for the parts the mod needs.
pub struct Info {
    pub uuid: String,
    pub data: String,
    pub profession: String,
    pub level: i64,
    pub biome: String,
    pub name: Option<String>,
    pub baby: bool,
    pub anchored: bool,
    pub pos: [f64; 3],
}

impl Info {
    fn read(id: u32) -> Option<Self> {
        let data = players::mob_data(id)?;
        let uuid = players::mob_uuid(id)?;
        let top = snbt::entries(&data)?;
        let field = |k: &str| top.iter().find(|(key, _)| key == k).map(|(_, v)| *v);
        if snbt::unquote(field("id")?) != VILLAGER {
            return None;
        }
        // A villager in its death animation is not one to pick up, claim or anchor.
        if field("Health").and_then(snbt::number).is_some_and(|h| h <= 0.0) {
            return None;
        }
        let vd = field("VillagerData");
        let vget = |k: &str| vd.and_then(|v| snbt::get(v, k));
        let pos = field("Pos")
            .and_then(snbt::items)
            .map(|v| v.iter().map(|n| snbt::number(n).unwrap_or(0.0)).collect::<Vec<_>>())
            .filter(|v| v.len() == 3)?;
        Some(Self {
            uuid,
            profession: vget("profession")
                .map(snbt::unquote)
                .unwrap_or_else(|| "minecraft:none".into()),
            level: vget("level").and_then(snbt::number).unwrap_or(1.0) as i64,
            biome: vget("type")
                .map(snbt::unquote)
                .unwrap_or_else(|| "minecraft:plains".into()),
            name: field("CustomName").map(snbt::plain).filter(|n| !n.is_empty()),
            baby: field("Age").and_then(snbt::number).unwrap_or(0.0) < 0.0,
            anchored: field("LeafAnchored").is_some_and(snbt::flag),
            pos: [pos[0], pos[1], pos[2]],
            data,
        })
    }
}

fn say(p: &Player, text: &str) {
    players::send_action_bar(&p.id, text);
}

fn item_id(stack: &str) -> String {
    if stack == "-" {
        return String::new();
    }
    snbt::get(stack, "id").map(snbt::unquote).unwrap_or_default()
}

impl Clicks {
    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(&self.state).map_err(|e| e.to_string())?;
        storage::set("state.json", &bytes)
    }

    fn sound(&self, at: [f64; 3], dimension: &str, sound: &str) {
        level::play_sound(dimension, at[0], at[1], at[2], sound, 1.0, 1.0);
    }

    fn may_trade(&self, claim: &Claim, who: &str) -> bool {
        claim.owner == who
            || match claim.trading.as_str() {
                "open" => true,
                "partners" => self
                    .state
                    .partners
                    .get(&claim.owner)
                    .is_some_and(|list| list.iter().any(|(id, _)| id == who)),
                _ => false,
            }
    }

    fn debounced(&mut self, p: &Player, uuid: &str) -> bool {
        let key = (p.id.clone(), uuid.to_owned());
        let now = self.ticks;
        if self.recent.get(&key).is_some_and(|t| now.saturating_sub(*t) < 8) {
            return true;
        }
        self.recent.insert(key, now);
        if self.recent.len() > 256 {
            self.recent.retain(|_, t| now.saturating_sub(*t) < 40);
        }
        false
    }

    /// Turn the villager `mob` into a head in `p`'s inventory.
    /// Nothing is lost: the villager leaves only with its head given in the same call, and goes
    /// back where it stood when the head could not be built.
    fn pick_up(&mut self, p: &Player, mob: u32, info: &Info) -> Result<(), String> {
        let uuid = info.uuid.clone();
        let nonce = match self.state.heads.get(&uuid) {
            Some(n) => n.clone(),
            None => {
                self.state.serial += 1;
                format!("{:x}-{:x}", self.state.serial, self.ticks)
            }
        };
        let claim = self.state.claims.get(&uuid).cloned();
        let head = self.head(info, &nonce, claim.as_ref());
        // The nonce is stored before the villager leaves: a head always finds its record.
        let had = self.state.heads.insert(uuid.clone(), nonce.clone());
        let had_claim = self.state.claims.remove(&uuid);
        if let Err(e) = self.save() {
            self.state.heads.remove(&uuid);
            if let Some(c) = had_claim {
                self.state.claims.insert(uuid, c);
            }
            return Err(format!("could not save ({e})"));
        }
        if !players::remove_mob(mob) {
            // Gone already (another player was quicker): undo the record.
            if had.is_none() {
                self.state.heads.remove(&uuid);
            }
            if let Some(c) = had_claim {
                self.state.claims.insert(uuid, c);
            }
            let _ = self.save();
            return Err("that villager is gone".into());
        }
        if !players::give_stack(&p.id, &head) {
            // The head is not a valid item (a bug, or data too big): put the villager back.
            let back = players::spawn_mob(&p.dimension, info.pos[0], info.pos[1], info.pos[2], &info.data);
            self.state.heads.remove(&uuid);
            if let Some(c) = had_claim {
                self.state.claims.insert(uuid, c);
            }
            let _ = self.save();
            return Err(if back.is_some() {
                "the villager could not be turned into an item".into()
            } else {
                "the villager could not be turned into an item (it stays where it was)".into()
            });
        }
        Ok(())
    }

    /// The villager head item as `ItemStack.CODEC` SNBT.
    fn head(&self, info: &Info, nonce: &str, claim: Option<&Claim>) -> String {
        let mut data = format!(
            "v:1,uuid:{},nonce:{}",
            snbt::quote(&info.uuid),
            snbt::quote(nonce)
        );
        if let Some(c) = claim {
            data += &format!(
                ",owner:{},owner_name:{},trading:{}",
                snbt::quote(&c.owner),
                snbt::quote(&c.owner_name),
                snbt::quote(&c.trading)
            );
        }
        data += &format!(",mob:{}", info.data);
        let lore = tooltip::lore(&self.config, info, claim, &self.state);
        let profile = if self.config.head.texture.is_empty() {
            String::new()
        } else {
            format!(
                ",\"minecraft:profile\":{{properties:[{{name:\"textures\",value:{}}}]}}",
                snbt::quote(&self.config.head.texture)
            )
        };
        format!(
            "{{id:\"minecraft:player_head\",count:1,components:{{\"minecraft:custom_name\":{},\"minecraft:lore\":[{}],\"minecraft:custom_data\":{{clickvillagers:{{{data}}}}}{profile}}}}}",
            tooltip::component(&tooltip::title(info), "green", true),
            lore.join(",")
        )
    }

    /// Put the villager of the head `stack` where `p` clicked: on the ground next to the block at
    /// `pos` (`face` is the face clicked), or into the boat or minecart `vehicle`. True when the
    /// click is used up (also when the head was refused): the vanilla head placing never happens
    /// for these heads.
    fn place(&mut self, p: &Player, hand: &str, target: Target, stack: &str) -> bool {
        let Some(cv) = snbt::path(stack, &["components", "minecraft:custom_data", "clickvillagers"]) else {
            return false;
        };
        let (Some(uuid), Some(nonce), Some(mob)) = (
            snbt::get(cv, "uuid").map(snbt::unquote),
            snbt::get(cv, "nonce").map(snbt::unquote),
            snbt::get(cv, "mob").and_then(snbt::normalize),
        ) else {
            return false;
        };
        let mob = mob.as_str();
        if self.state.heads.get(&uuid) != Some(&nonce) {
            say(p, "§cThis villager head was already used. It does nothing.");
            return true;
        }
        let selected = players::selected_slot(&p.id);
        let slot = move || match (hand, selected) {
            ("off", _) => Some(InventorySlot::Offhand),
            (_, Some(i)) => Some(InventorySlot::Main(i)),
            _ => None,
        };
        let Some(in_hand) = slot().and_then(|s| players::get_slot(&p.id, s)) else {
            return true;
        };
        // The head leaves the hand only if it is the one used.
        if !in_hand.custom_data.as_deref().is_some_and(|d| d.contains(&nonce)) {
            return true;
        }
        let (spawned, spot) = match target {
            Target::Ground(pos, face) => {
                let (dx, dy, dz) = match face {
                    "down" => (0, -1, 0),
                    "up" => (0, 1, 0),
                    "north" => (0, 0, -1),
                    "south" => (0, 0, 1),
                    "west" => (-1, 0, 0),
                    _ => (1, 0, 0),
                };
                let at = BlockPos {
                    x: pos.x + dx,
                    y: pos.y + dy,
                    z: pos.z + dz,
                };
                if !self.room(&p.dimension, at) {
                    say(p, "§cThere is no room for the villager there.");
                    return true;
                }
                let spot = [f64::from(at.x) + 0.5, f64::from(at.y), f64::from(at.z) + 0.5];
                (players::spawn_mob(&p.dimension, spot[0], spot[1], spot[2], mob), spot)
            }
            Target::Vehicle(id) => (players::spawn_mob_riding(&p.dimension, id, mob), [p.x, p.y, p.z]),
        };
        let Some(spawned) = spawned else {
            say(p, "§cThe villager could not be placed there.");
            return true;
        };
        self.state.heads.remove(&uuid);
        if let Some(owner) = snbt::get(cv, "owner").map(snbt::unquote) {
            self.state.claims.insert(
                spawned.clone(),
                Claim {
                    owner,
                    owner_name: snbt::get(cv, "owner_name").map(snbt::unquote).unwrap_or_default(),
                    trading: snbt::get(cv, "trading")
                        .map(snbt::unquote)
                        .unwrap_or_else(|| self.config.claim.default_trading.clone()),
                },
            );
        }
        if let Err(e) = self.save() {
            // Without the record the head could never be used again: keep it in the hand.
            players::tell(&p.id, &format!("§cClick Villagers could not save ({e}); the villager was placed, keep the head."));
            return true;
        }
        if let Some(slot) = slot() {
            players::set_slot(&p.id, slot, None);
        }
        self.sound(spot, &p.dimension, "minecraft:entity.villager.yes");
        say(p, "Villager placed.");
        true
    }

    /// A block a villager can stand in: air, water, plants.
    fn room(&self, dimension: &str, at: BlockPos) -> bool {
        let free = |pos: BlockPos| {
            level::get_block(dimension, level::BlockPos { x: pos.x, y: pos.y, z: pos.z }).is_some_and(|b| {
                let name = b.split('[').next().unwrap_or("");
                matches!(
                    name,
                    "minecraft:air"
                        | "minecraft:cave_air"
                        | "minecraft:void_air"
                        | "minecraft:water"
                        | "minecraft:short_grass"
                        | "minecraft:tall_grass"
                        | "minecraft:fern"
                        | "minecraft:large_fern"
                        | "minecraft:dead_bush"
                        | "minecraft:vine"
                        | "minecraft:light"
                        | "minecraft:snow"
                )
            })
        };
        free(at) && free(BlockPos { y: at.y + 1, ..at })
    }

    fn claim_villager(&mut self, p: &Player, mob: u32, info: &Info) {
        self.state.claims.insert(
            info.uuid.clone(),
            Claim {
                owner: p.id.clone(),
                owner_name: p.name.clone(),
                trading: self.config.claim.default_trading.clone(),
            },
        );
        if let Err(e) = self.save() {
            self.state.claims.remove(&info.uuid);
            say(p, &format!("§cCould not claim ({e})."));
            return;
        }
        if self.config.claim.protect && !players::set_mob_invulnerable(mob, true) {
            // Never a claim without its protection.
            self.state.claims.remove(&info.uuid);
            let _ = self.save();
            let known = players::mobs_near(&p.dimension, p.x, p.y, p.z, 16.0).iter().any(|m| m.id == mob);
            say(p, &format!("§cCould not protect this villager, so it was not claimed. Try again. (mob {mob}, listed near: {known})"));
            return;
        }
        self.sound(info.pos, &p.dimension, "minecraft:entity.villager.celebrate");
        say(p, "§aYou claimed this villager. Shift + right-click it to open its menu.");
    }

    fn toggle_anchor(&mut self, p: &Player, mob: u32, info: &Info) {
        let anchor = !info.anchored;
        if players::set_mob_anchored(mob, anchor) {
            self.sound(info.pos, &p.dimension, "minecraft:entity.villager.work_cartographer");
            say(
                p,
                if anchor {
                    "§aVillager anchored: it will stay put (you can still push it)."
                } else {
                    "§aVillager released: it walks again."
                },
            );
        }
    }

    /// The nearby villager with this UUID, for a command.
    fn near(&self, p: &Player, uuid: &str) -> Option<(u32, Info)> {
        players::mobs_near(&p.dimension, p.x, p.y, p.z, REACH)
            .into_iter()
            .filter(|m: &Mob| m.kind == VILLAGER)
            .find(|m| players::mob_uuid(m.id).as_deref() == Some(uuid))
            .and_then(|m| Info::read(m.id).map(|i| (m.id, i)))
    }

    fn command_action(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let mut words = args.split_whitespace();
        let action = words.next().unwrap_or("help");
        let uuid = words.next().unwrap_or("").to_owned();
        let rest: Vec<&str> = words.collect();
        match action {
            "menu" => {
                let claim = self.state.claims.get(&uuid).cloned();
                let Some((_, info)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                match claim {
                    Some(c) if c.owner == p.id => self.menu(p, &info, &c, "main"),
                    _ => Err("That villager is not yours.".into()),
                }
            }
            "biomes" | "partners" => {
                let claim = self.owned(p, &uuid)?;
                let Some((_, info)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                self.menu(p, &info, &claim, action)
            }
            "trade" => {
                let mode = rest.first().copied().unwrap_or("");
                if !["open", "partners", "closed"].contains(&mode) {
                    return Err("Trading is open, partners or closed.".into());
                }
                let mut claim = self.owned(p, &uuid)?;
                claim.trading = mode.into();
                self.state.claims.insert(uuid.clone(), claim.clone());
                self.save()?;
                if let Some((_, info)) = self.near(p, &uuid) {
                    return self.menu(p, &info, &claim, "main");
                }
                Ok(None)
            }
            "unclaim" => {
                self.owned(p, &uuid)?;
                let Some((mob, _)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                self.state.claims.remove(&uuid);
                self.save()?;
                players::set_mob_invulnerable(mob, false);
                players::clear_dialog(&p.id);
                Ok(Some("You gave up this villager's claim.".into()))
            }
            "pickup" => {
                self.owned(p, &uuid)?;
                let Some((mob, info)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                players::clear_dialog(&p.id);
                self.pick_up(p, mob, &info)?;
                Ok(Some("Villager picked up.".into()))
            }
            "biome" => {
                let kind = rest.first().copied().unwrap_or("");
                if !menu::BIOMES.contains(&kind) {
                    return Err("Unknown villager type.".into());
                }
                let claim = self.owned(p, &uuid)?;
                let Some((mob, info)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                self.retype(p, mob, &info, kind)?;
                let _ = claim;
                Ok(Some(format!("The villager is now a {kind} villager.")))
            }
            "partner" => {
                let sub = rest.first().copied().unwrap_or("");
                let who = rest.get(1).copied().unwrap_or("");
                self.partner(p, sub, who)?;
                let claim = self.owned(p, &uuid)?;
                if let Some((_, info)) = self.near(p, &uuid) {
                    return self.menu(p, &info, &claim, "partners");
                }
                Ok(None)
            }
            "resettrades" => {
                if !self.config.trade_reset.enabled {
                    return Err("Resetting trades is turned off.".into());
                }
                self.owned(p, &uuid)?;
                let Some((mob, info)) = self.near(p, &uuid) else {
                    return Err("That villager is not near you.".into());
                };
                self.reset_trades(p, mob, &info)?;
                Ok(Some("The villager forgot its trades.".into()))
            }
            "close" => Ok(None),
            _ => Ok(Some(
                "Shift + right-click a villager to pick it up; with shears to anchor it, with a shovel to claim it.".into(),
            )),
        }
    }

    fn owned(&self, p: &Player, uuid: &str) -> Result<Claim, String> {
        match self.state.claims.get(uuid) {
            Some(c) if c.owner == p.id => Ok(c.clone()),
            _ => Err("That villager is not yours.".into()),
        }
    }

    /// Respawn the villager with another biome type, keeping everything else.
    fn retype(&mut self, p: &Player, mob: u32, info: &Info, kind: &str) -> Result<(), String> {
        let data = menu::with_biome(&info.data, kind).ok_or("could not change the villager")?;
        if !players::remove_mob(mob) {
            return Err("that villager is gone".into());
        }
        if players::spawn_mob(&p.dimension, info.pos[0], info.pos[1], info.pos[2], &data).is_none() {
            // Put it back unchanged.
            players::spawn_mob(&p.dimension, info.pos[0], info.pos[1], info.pos[2], &info.data);
            return Err("could not change the villager".into());
        }
        Ok(())
    }

    fn reset_trades(&mut self, p: &Player, mob: u32, info: &Info) -> Result<(), String> {
        let data = menu::without_trades(&info.data).ok_or("could not reset the villager")?;
        if !players::remove_mob(mob) {
            return Err("that villager is gone".into());
        }
        if players::spawn_mob(&p.dimension, info.pos[0], info.pos[1], info.pos[2], &data).is_none() {
            players::spawn_mob(&p.dimension, info.pos[0], info.pos[1], info.pos[2], &info.data);
            return Err("could not reset the villager".into());
        }
        Ok(())
    }

    fn partner(&mut self, p: &Player, sub: &str, who: &str) -> Result<(), String> {
        let list = self.state.partners.entry(p.id.clone()).or_default();
        match sub {
            "add" => {
                let target = players::online()
                    .into_iter()
                    .find(|o| o.name.eq_ignore_ascii_case(who))
                    .ok_or("That player must be online.")?;
                if target.id == p.id {
                    return Err("You always trade with your own villagers.".into());
                }
                if list.iter().any(|(id, _)| *id == target.id) {
                    return Err("They are your trading partner already.".into());
                }
                if list.len() >= self.config.claim.max_partners {
                    return Err("You have the most trading partners allowed.".into());
                }
                list.push((target.id, target.name));
            }
            "remove" => {
                let before = list.len();
                list.retain(|(id, name)| id != who && !name.eq_ignore_ascii_case(who));
                if list.len() == before {
                    return Err("That is not one of your trading partners.".into());
                }
            }
            _ => return Err("Add or remove a partner.".into()),
        }
        self.save()
    }
}

impl ServerMod for Clicks {
    fn init() -> Result<(Self, Registration), String> {
        let config = Config::load()?;
        let state: State = match storage::get("state.json") {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid Click Villagers state: {e}"))?,
            None => State::default(),
        };
        let mut registration = Registration::new()
            .command("clickvillagers")
            .command("cv")
            .on_tick()
            .on_entity_interactions()
            .on_item_uses()
            .command_mobs([VILLAGER]);
        if config.hopper.enabled {
            registration = registration.hopper_mobs([VILLAGER]);
        }
        Ok((
            Self {
                config,
                state,
                ticks: 0,
                recent: BTreeMap::new(),
            },
            registration,
        ))
    }

    fn tick(&mut self, tick: u64) {
        self.ticks = tick;
    }

    fn command(&mut self, p: &Player, _name: &str, args: &Args) -> Result<Option<String>, String> {
        self.command_action(p, args.text())
    }

    fn entity_interacted(&mut self, p: &Player, mob: u32, hand: &str, sneaking: bool, held: &str) -> bool {
        let Some(info) = Info::read(mob) else {
            return false;
        };
        let claim = self.state.claims.get(&info.uuid).cloned();
        if !sneaking {
            // Plain right-click: trading, unless the owner closed it to this player.
            if let Some(c) = claim
                && !self.may_trade(&c, &p.id)
            {
                if hand == "main" {
                    say(p, &format!("§c{}'s villager is not trading with you.", c.owner_name));
                }
                return true;
            }
            return false;
        }
        if hand != "main" {
            return false;
        }
        let item = item_id(held);
        let cfg = &self.config;
        let shovel = cfg.claim.enabled && item.ends_with(&cfg.claim.item_suffix);
        let shears = cfg.anchor.enabled && item == cfg.anchor.item;
        let pickup = cfg.pickup.enabled && !cfg.pickup.ignore_items.contains(&item);
        let allow_babies = cfg.pickup.allow_babies;
        if !(shovel || shears || pickup) && claim.is_none() {
            return false;
        }
        if self.debounced(p, &info.uuid) {
            return true;
        }
        if let Some(c) = claim {
            // Claimed: only the owner does anything with it; shift-click opens the menu.
            if c.owner != p.id {
                say(p, &format!("§cThis villager belongs to {}.", c.owner_name));
                return true;
            }
            if shears {
                self.toggle_anchor(p, mob, &info);
                return true;
            }
            if let Err(e) = self.menu(p, &info, &c, "main") {
                say(p, &format!("§c{e}"));
            }
            return true;
        }
        if shears {
            self.toggle_anchor(p, mob, &info);
        } else if shovel {
            self.claim_villager(p, mob, &info);
        } else if pickup {
            if info.baby && !allow_babies {
                say(p, "§cBaby villagers cannot be picked up.");
                return true;
            }
            match self.pick_up(p, mob, &info) {
                Ok(()) => {
                    self.sound(info.pos, &p.dimension, "minecraft:entity.villager.yes");
                    say(p, "Villager picked up. Place the head to put it back.");
                }
                Err(e) => say(p, &format!("§cCould not pick up the villager: {e}.")),
            }
        }
        true
    }

    fn item_used_on_block(&mut self, p: &Player, hand: &str, pos: BlockPos, face: &str, stack: &str) -> bool {
        if !stack.contains("clickvillagers") {
            return false;
        }
        self.place(p, hand, Target::Ground(pos, face), stack)
    }

    fn vehicle_interacted(&mut self, p: &Player, vehicle: u32, _kind: &str, hand: &str, _sneaking: bool, held: &str) -> bool {
        if !held.contains("clickvillagers") {
            return false;
        }
        self.place(p, hand, Target::Vehicle(vehicle), held)
    }

    fn hopper_pickup(&mut self, _pos: BlockPos, mob: u32, _kind: &str) -> Option<String> {
        let info = Info::read(mob)?;
        if info.baby || self.state.claims.contains_key(&info.uuid) {
            return None;
        }
        let nonce = match self.state.heads.get(&info.uuid) {
            Some(n) => n.clone(),
            None => {
                self.state.serial += 1;
                let n = format!("h{:x}{:x}", self.state.serial, self.ticks);
                self.state.heads.insert(info.uuid.clone(), n.clone());
                // The record is on disk before the hopper can take the villager.
                if self.save().is_err() {
                    self.state.heads.remove(&info.uuid);
                    return None;
                }
                n
            }
        };
        Some(self.head(&info, &nonce, None))
    }
}

horizon_mod_sdk::export_server_mod!(Clicks);
