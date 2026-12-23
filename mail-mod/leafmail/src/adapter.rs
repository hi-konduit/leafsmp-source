//! Horizon `horizon-server-mod` adapter. Compiled for wasm32 only.
//! Every host call used here is listed in HOST-GAPS.md with its horizon.wit line.
use crate::core::*;
use crate::ux::*;
use horizon_mod_sdk::{
    server::{
        BlockPos, InventorySlot, ItemStack, Player, Registration, ServerMod, level, players,
    },
    storage,
};
use std::collections::{HashMap, HashSet};

const KEY: &str = "mail.json";
const CONFIG_KEY: &str = "config.toml";
const VISUAL_SECS: u64 = 6;
/// Re-issue every marker this often (they are keyed per run) and drop boxes whose block is gone.
const RESYNC_SECS: u64 = 60;
/// A placed Mailbox item is matched to its `block-placed` within this window.
const PLACE_WINDOW_SECS: u64 = 5;

struct StorageJournal;
impl Journal for StorageJournal {
    fn persist(&mut self, bytes: &[u8]) -> Result<(), String> {
        storage::set(KEY, bytes) // atomic tmp+rename: runtime.rs:3252
    }
}

/// `prefer`: a main-inventory slot visited first, so `/send` takes the held stack itself.
struct HostWallet<'a>(&'a str, Option<u32>);
fn slots(prefer: Option<u32>) -> impl Iterator<Item = InventorySlot> {
    prefer.map(InventorySlot::Main).into_iter().chain((0..36).filter(move |i| Some(*i) != prefer).map(InventorySlot::Main)).chain(std::iter::once(InventorySlot::Offhand))
}
fn to_stack(s: &ItemStack) -> Stack {
    Stack { item: s.item.clone(), count: s.count, custom_name: s.custom_name.clone(), lore: s.lore.clone(), custom_data: s.custom_data.clone() }
}
impl Wallet for HostWallet<'_> {
    fn count(&self, item: &str) -> u32 {
        slots(self.1).filter_map(|s| players::get_slot(self.0, s)).filter(|s| s.item == item).map(|s| s.count).sum()
    }
    fn take(&mut self, item: &str, n: u32) -> Vec<Stack> {
        let mut out = vec![];
        let mut left = n;
        for slot in slots(self.1) {
            if left == 0 {
                break;
            }
            let Some(here) = players::get_slot(self.0, slot) else { continue };
            if here.item != item {
                continue;
            }
            if let Some(t) = players::take_item(self.0, slot, left.min(here.count)) {
                left -= t.count;
                out.push(to_stack(&t));
            }
        }
        out
    }
    fn give(&mut self, s: &Stack) -> bool {
        players::give_item(
            self.0,
            &ItemStack {
                item: s.item.clone(),
                count: s.count,
                custom_name: s.custom_name.clone(),
                lore: s.lore.clone(),
                custom_data: s.custom_data.clone(),
                ..Default::default()
            },
        )
    }
}

struct Visual {
    uuid: String,
    dim: String,
    at: (f64, f64, f64),
    until: u64,
}

pub struct LeafMail {
    mail: Mail,
    drafts: HashMap<String, Vec<(String, u32)>>,
    sneaking: HashSet<String>,
    visuals: Vec<Visual>,
    last_secs: u64,
    /// Player id -> (clicked block, face, unix secs): a Mailbox item was used; the next `block-placed` finishes it.
    pending: HashMap<String, (Pos, String, u64)>,
    /// Marker label state per box id: waiting count last drawn.
    drawn: HashMap<u64, usize>,
    last_resync: u64,
    last_menu: HashMap<String, u64>,
}

fn is_container(state: &str) -> bool {
    ["minecraft:barrel", "minecraft:chest", "minecraft:trapped_chest"].iter().any(|b| state == *b || state.starts_with(&format!("{b}[")))
}
fn pref(p: &Player) -> PlayerRef {
    PlayerRef::new(&p.id, &p.name)
}
fn tell(p: &PlayerRef, text: &str) {
    players::tell(&p.uuid, text);
}

impl LeafMail {
    fn save(&mut self) -> Result<(), String> {
        StorageJournal.persist(&self.mail.to_bytes())
    }

    /// The container within 2 blocks of the player's feet (nearest first).
    fn nearby_container(p: &Player) -> Option<Pos> {
        let (bx, by, bz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let mut best: Option<(i32, Pos)> = None;
        for dx in -2..=2 {
            for dy in -2..=1 {
                for dz in -2..=2 {
                    let pos = BlockPos { x: bx + dx, y: by + dy, z: bz + dz };
                    let lp = level::BlockPos { x: pos.x, y: pos.y, z: pos.z };
                    if level::get_block(&p.dimension, lp).is_some_and(|s| is_container(&s)) {
                        let d = dx * dx + dy * dy + dz * dz;
                        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                            best = Some((d, Pos::new(&p.dimension, pos.x, pos.y, pos.z)));
                        }
                    }
                }
            }
        }
        best.map(|(_, pos)| pos)
    }

    // ---- LS-25 Mailbox block marker

    fn marker_up(&mut self, b: &Mailbox) {
        let waiting = self.mail.waiting_at(b.id);
        let m = level::ItemMarker {
            x: f64::from(b.pos.x) + 0.5,
            y: f64::from(b.pos.y) + 1.05,
            z: f64::from(b.pos.z) + 0.5,
            item: "minecraft:barrel".into(),
            item_model: Some(MAILBOX_MODEL.into()),
            custom_model_data: Some(MAILBOX_CMD),
            label: marker_label(&b.owner.name, waiting),
            yaw: 0.0,
        };
        if level::set_item_marker(&marker_id(b.id), &b.pos.dim, &m) {
            self.drawn.insert(b.id, waiting);
        }
    }

    fn marker_down(&mut self, b: &Mailbox) {
        level::remove_item_marker(&marker_id(b.id), &b.pos.dim);
        self.drawn.remove(&b.id);
    }

    /// Draw every Mailbox marker (restart restore + periodic refresh), refresh
    /// "(N new!)" labels, and drop boxes whose block vanished (explosion, piston).
    fn sync_markers(&mut self, now: u64) {
        let resync = now.saturating_sub(self.last_resync) >= RESYNC_SECS || self.last_resync == 0;
        if resync {
            self.last_resync = now;
            let gone: Vec<Pos> = self
                .mail
                .boxes
                .values()
                .filter(|b| !b.broken)
                .filter(|b| level::get_block(&b.pos.dim, level::BlockPos { x: b.pos.x, y: b.pos.y, z: b.pos.z }).is_some_and(|st| !is_container(&st)))
                .map(|b| b.pos.clone())
                .collect();
            for pos in gone {
                self.box_block_gone(&pos, "its block disappeared");
            }
        }
        let boxes: Vec<Mailbox> = self.mail.boxes.values().filter(|b| b.marker && !b.broken).cloned().collect();
        for b in boxes {
            if resync || self.drawn.get(&b.id) != Some(&self.mail.waiting_at(b.id)) {
                self.marker_up(&b);
            }
        }
        if self.mail.gc_broken() {
            let _ = self.save();
        }
    }

    /// The block of a registered box was broken or is gone: clean marker, unregister if idle.
    fn box_block_gone(&mut self, pos: &Pos, why: &str) {
        let Some(out) = self.mail.block_broken(pos) else { return };
        let (b, msg) = match out {
            BreakOutcome::Unregistered(b) => {
                let m = format!("Your mailbox '{}' was removed ({why}).", b.name);
                (b, m)
            }
            BreakOutcome::KeptBusy(b, n) => {
                let m = format!("Your mailbox '{}' lost its block ({why}) but {n} parcel(s) still use it. Place a new Mailbox to restore it.", b.name);
                (b, m)
            }
        };
        self.marker_down(&b);
        let _ = self.save();
        players::tell(&b.owner.uuid, &msg);
    }

    fn show_menu(&self, p: &Player, b: &Mailbox) {
        for json in menu_json(&b.owner.name, self.mail.waiting_at(b.id)) {
            players::tell_json(&p.id, &json);
        }
    }

    /// `/send`, `/pigeon`, `/bat`: the main-hand stack + 1 postage item, to a player's mailbox.
    fn quick_send(&mut self, p: &Player, args: &str, courier: Courier) -> Result<Option<String>, String> {
        let (target, note) = parse_send_args(args)?;
        let sel = players::selected_slot(&p.id).ok_or("no slot")?;
        let st = players::get_slot(&p.id, InventorySlot::Main(sel)).ok_or("Hold the item you want to send in your main hand.")?;
        let now = level::unix_seconds();
        let to = self.mail.resolve_target(&target).map_err(|e| e.to_string())?.id;
        let me = pref(p);
        let ret = self.mail.boxes_of(&p.id).into_iter().find(|b| !b.broken).map(|b| b.id);
        let req = SendReq {
            sender: me,
            from_box: ret.unwrap_or(0),
            to_box: to,
            lines: vec![(st.item.clone(), st.count)],
            courier,
            cod: None,
            note,
            now,
            tod_ticks: level::get_time_of_day(),
        };
        let mut wallet = HostWallet(&p.id, Some(sel));
        let ok = match ret {
            Some(_) => self.mail.send(req, &mut wallet, &mut StorageJournal),
            None => {
                let here = Pos::new(&p.dimension, p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
                self.mail.send_simple(req, here, &mut wallet, &mut StorageJournal)
            }
        }
        .map_err(|e| e.to_string())?;
        let who = self.mail.boxes.get(&to).map(|b| b.owner.name.clone()).unwrap_or(target);
        Ok(Some(format!("{} took {}x {} to {who}; arrives in ~{}s. (parcel #{})", courier.label(), st.count, st.item.trim_start_matches("minecraft:"), ok.arrive_at.saturating_sub(now), ok.id)))
    }

    fn mailbox_cmd(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let w: Vec<&str> = args.split_whitespace().collect();
        let me = pref(p);
        let reply = match w.as_slice() {
            ["set", name] => {
                let pos = Self::nearby_container(p).ok_or("Stand next to a Barrel or Chest first.")?;
                self.mail.register_box(&me, name, pos).map_err(|e| e.to_string())?;
                format!("Mailbox '{}' registered.", name.to_ascii_lowercase())
            }
            ["list"] => {
                let v: Vec<String> = self.mail.boxes_of(&p.id).iter().map(|b| format!("{} @ {} {} {}", b.name, b.pos.x, b.pos.y, b.pos.z)).collect();
                if v.is_empty() { "You have no mailboxes. /mailbox set <name>".into() } else { v.join("\n") }
            }
            ["remove", name] => {
                let b = self.mail.remove_box_inner(&p.id, name).map_err(|e| e.to_string())?;
                self.marker_down(&b);
                format!("Mailbox '{name}' removed.")
            }
            ["recipe"] => return Ok(Some(RECIPE.join("\n"))),
            ["rename", old, new] => {
                self.mail.rename_box(&p.id, old, new).map_err(|e| e.to_string())?;
                format!("Renamed to '{}'.", new.to_ascii_lowercase())
            }
            ["inbox"] => return self.inbox_text(p),
            _ => return Err("usage: /mailbox list | inbox | recipe | remove <name> | rename <old> <new> | set <name>".into()),
        };
        self.save().map_err(|e| format!("could not save: {e}"))?;
        Ok(Some(reply))
    }

    fn inbox_text(&self, p: &Player) -> Result<Option<String>, String> {
        let inbox = self.mail.inbox(&p.id);
        if inbox.is_empty() {
            return Ok(Some("No parcels waiting.".into()));
        }
        let now = level::unix_seconds();
        let mut out = vec![];
        for q in inbox {
            let what = q.items.iter().map(|s| format!("{}x {}", s.count, s.item.trim_start_matches("minecraft:"))).collect::<Vec<_>>().join(", ");
            let tag = match (&q.state, &q.cod) {
                (State::DeliveredLocked, Some(c)) => format!(
                    "LOCKED, COD {}x {} ({}h left) -> /mail accept {id} or /mail reject {id}",
                    c.count,
                    c.item.trim_start_matches("minecraft:"),
                    q.expires_at.unwrap_or(now).saturating_sub(now) / 3600,
                    id = q.id,
                ),
                _ => format!("ready -> /mail claim {}", q.id),
            };
            let note = q.note.as_deref().map(|n| format!(" note: \"{n}\"")).unwrap_or_default();
            out.push(format!("#{} from {}: {what}{note} [{tag}]", q.id, q.sender.name));
        }
        Ok(Some(out.join("\n")))
    }

    fn claim(&mut self, p: &Player, id: u64) -> Result<String, String> {
        let now = level::unix_seconds();
        let items = self.mail.claim(id, &p.id, now, &mut StorageJournal).map_err(|e| e.to_string())?;
        let mut w = HostWallet(&p.id, None);
        let mut given = 0;
        for s in &items {
            if !w.give(s) {
                break;
            }
            given += 1;
        }
        if given < items.len() {
            // Player vanished mid-command: undo only if NOTHING was given (no dupe).
            if given == 0 {
                let _ = self.mail.unclaim(id, items, &mut StorageJournal);
            }
            return Err("could not hand over every item; try again".into());
        }
        Ok(format!("Parcel #{id} claimed ({} stacks; overflow drops at your feet).", items.len()))
    }

    fn mail_cmd(&mut self, p: &Player, args: &str) -> Result<Option<String>, String> {
        let w: Vec<&str> = args.split_whitespace().collect();
        let now = level::unix_seconds();
        let me = pref(p);
        let id_arg = |s: &&str| s.parse::<u64>().map_err(|_| "parcel id must be a number".to_string());
        match w.as_slice() {
            ["pack", "held"] => {
                let sel = players::selected_slot(&p.id).ok_or("no slot")?;
                let st = players::get_slot(&p.id, InventorySlot::Main(sel)).ok_or("Your main hand is empty.")?;
                self.drafts.entry(p.id.clone()).or_default().push((st.item.clone(), st.count));
                Ok(Some(format!("Packed {}x {} (not removed until /mail send).", st.count, st.item)))
            }
            ["pack", item, n] => {
                let n: u32 = n.parse().map_err(|_| "count must be a number")?;
                self.drafts.entry(p.id.clone()).or_default().push((normalize_item(item), n));
                Ok(Some("Added to your draft parcel. /mail draft shows it.".into()))
            }
            ["unpack"] => {
                self.drafts.remove(&p.id);
                Ok(Some("Draft cleared.".into()))
            }
            ["draft"] => Ok(Some(match self.drafts.get(&p.id) {
                Some(d) if !d.is_empty() => d.iter().map(|(i, n)| format!("{n}x {i}")).collect::<Vec<_>>().join(", "),
                _ => "Draft is empty. /mail pack held | pack <item> <count>".into(),
            })),
            ["send", target, courier, rest @ ..] => {
                let courier = Courier::parse(courier).ok_or("courier must be pigeon or bat")?;
                let mut cod = None;
                let mut note_words: &[&str] = rest;
                if let ["cod", item, n, tail @ ..] = rest {
                    cod = Some(Cod { item: normalize_item(item), count: n.parse().map_err(|_| "cod count must be a number")? });
                    note_words = tail;
                }
                let note = if note_words.is_empty() { None } else { Some(note_words.join(" ")) };
                let lines = self.drafts.get(&p.id).cloned().unwrap_or_default();
                let from = self.mail.boxes_of(&p.id).first().map(|b| b.id).ok_or(MailError::NoReturnBox.to_string())?;
                let to = self.mail.resolve_target(target).map_err(|e| e.to_string())?.id;
                let ok = self
                    .mail
                    .send(
                        SendReq { sender: me, from_box: from, to_box: to, lines, courier, cod, note, now, tod_ticks: level::get_time_of_day() },
                        &mut HostWallet(&p.id, None),
                        &mut StorageJournal,
                    )
                    .map_err(|e| e.to_string())?;
                self.drafts.remove(&p.id);
                Ok(Some(format!("Parcel #{} sent by {}; arrives in ~{}s.", ok.id, courier.label(), ok.arrive_at.saturating_sub(now))))
            }
            ["inbox"] => self.inbox_text(p),
            ["outbox"] => {
                let v: Vec<String> = self.mail.outgoing(&p.id).iter().map(|q| format!("#{} -> {} ({:?})", q.id, q.recipient.name, q.state)).collect();
                Ok(Some(if v.is_empty() { "Nothing in flight.".into() } else { v.join("\n") }))
            }
            ["accept", id] => {
                let id = id_arg(id)?;
                self.mail.accept(id, &p.id, now, &mut HostWallet(&p.id, None), &mut StorageJournal).map_err(|e| e.to_string())?;
                let got = self.claim(p, id)?;
                Ok(Some(format!("Paid. {got} The seller's payment is on its way.")))
            }
            ["reject", id] => {
                self.mail.reject(id_arg(id)?, &p.id, now, &mut StorageJournal).map_err(|e| e.to_string())?;
                Ok(Some("Parcel is flying back to the sender.".into()))
            }
            ["claim", "all"] => {
                let ids: Vec<u64> = self.mail.inbox(&p.id).iter().filter(|q| q.state == State::DeliveredOpen).map(|q| q.id).collect();
                if ids.is_empty() {
                    return Ok(Some("Nothing ready to claim.".into()));
                }
                let mut out = vec![];
                for id in ids {
                    out.push(self.claim(p, id)?);
                }
                Ok(Some(out.join("\n")))
            }
            ["claim", id] => self.claim(p, id_arg(id)?).map(Some),
            _ => Err("usage: /mail pack held|<item> <n> | draft | unpack | send <player|box> <pigeon|bat> [cod <item> <n>] [note] | inbox | outbox | accept <id> | reject <id> | claim <id|all>".into()),
        }
    }

    fn visual(&mut self, kind: Courier, label: &str, at: &Pos, now: u64) {
        let (id, color, sound) = match kind {
            Courier::Pigeon => ("minecraft:parrot", 0xE0D6C0, "minecraft:entity.parrot.ambient"),
            Courier::Bat => ("minecraft:bat", 0x5B2A86, "minecraft:entity.bat.takeoff"),
        };
        let (x, y, z) = (at.x as f64 + 0.5, at.y as f64 + 1.5, at.z as f64 + 0.5);
        level::dust(&at.dim, x, y, z, color, 1.5, 24, 0.6);
        level::play_sound(&at.dim, x, y, z, sound, 1.0, 1.0);
        let name = format!("{} -> {label}", kind.label());
        // Pigeons are grey parrots (Variant 4), the only variant our resource pack repaints.
        let snbt = match kind {
            Courier::Pigeon => pigeon_snbt(x, y, z, &name),
            Courier::Bat => format!(
                "{{id:\"{id}\",Pos:[{x}d,{y}d,{z}d],CustomName:'\"{name}\"',CustomNameVisible:1b,NoAI:1b,Silent:1b,Invulnerable:1b,PersistenceRequired:0b}}"
            ),
        };
        // None when no player is within 128 blocks (server_mods.rs:1990-1996): visual skipped, mail unaffected.
        if let Some(uuid) = players::spawn_mob(&at.dim, x, y, z, &snbt) {
            self.visuals.push(Visual { uuid, dim: at.dim.clone(), at: (x, y, z), until: now + VISUAL_SECS });
        }
    }

    fn reap_visuals(&mut self, now: u64) {
        self.visuals.retain(|v| {
            if now < v.until {
                return true;
            }
            match players::mobs_near(&v.dim, v.at.0, v.at.1, v.at.2, 4.0).into_iter().find(|m| m.uuid == v.uuid) {
                Some(m) => {
                    players::remove_mob(m.id);
                    false
                }
                None => now < v.until + 60, // chunk unloaded: retry for a minute, then give up (HOST-GAPS #6)
            }
        });
    }
}

impl ServerMod for LeafMail {
    fn init() -> Result<(Self, Registration), String> {
        let cfg = match storage::get(CONFIG_KEY) {
            Some(b) => Config::from_toml(&String::from_utf8_lossy(&b)).map_err(|e| format!("config.toml: {e}"))?,
            None => {
                let d = toml::to_string_pretty(&Config::default()).map_err(|e| e.to_string())?;
                storage::set(CONFIG_KEY, d.as_bytes())?;
                Config::default()
            }
        };
        let mail = match storage::get(KEY) {
            Some(bytes) => {
                // Corrupt state keeps the mod OFF; never overwrite it with an empty one.
                let (mut m, dropped) = Mail::from_bytes(&bytes).map_err(|e| e.to_string())?;
                m.cfg = cfg;
                for id in dropped {
                    horizon_mod_sdk::warn(&format!("leafmail: discarded Packing intent #{id} after restart (see recovery_log)"));
                }
                m
            }
            None => Mail::new(cfg),
        };
        let mut me = LeafMail { mail, drafts: HashMap::new(), sneaking: HashSet::new(), visuals: vec![], last_secs: 0, pending: HashMap::new(), drawn: HashMap::new(), last_resync: 0, last_menu: HashMap::new() };
        let _ = me.save();
        Ok((me, Registration::new().command("mail").command("mailbox").command("send").command("pigeon").command("bat").on_tick().on_joins().on_sneaks().on_item_uses().on_blocks()))
    }

    fn tick(&mut self, tick: u64) {
        if tick % 20 != 0 {
            return;
        }
        let now = level::unix_seconds();
        if now == self.last_secs {
            return; // several dimension passes in one tick (horizon.wit:1022-1026)
        }
        self.last_secs = now;
        self.reap_visuals(now);
        self.pending.retain(|_, (_, _, t)| now.saturating_sub(*t) <= PLACE_WINDOW_SECS);
        self.sync_markers(now);
        for e in self.mail.tick(now, &mut StorageJournal) {
            let (msg, show) = match e.kind {
                EventKind::Departed => (format!("Your {} took off with parcel #{}.", e.courier.label(), e.parcel), true),
                EventKind::Arrived => (format!("Parcel #{} arrived at '{}'. /mail claim {}", e.parcel, e.box_name, e.parcel), true),
                EventKind::ArrivedLocked => (format!("COD parcel #{} arrived at '{}'. /mailbox inbox to see the price.", e.parcel, e.box_name), true),
                EventKind::ReturnedHome => (format!("Parcel #{} came back to '{}'. /mail claim {}", e.parcel, e.box_name, e.parcel), true),
                EventKind::AutoReturned => (format!("COD parcel #{} timed out and is flying back.", e.parcel), true),
            };
            tell(&e.notify, &msg);
            if show && matches!(e.kind, EventKind::Departed | EventKind::Arrived | EventKind::ArrivedLocked | EventKind::ReturnedHome) {
                self.visual(e.courier, &e.box_name, &e.at, now);
            }
        }
    }

    fn player_joined(&mut self, p: &Player) {
        self.mail.note_player(&p.id, &p.name);
        let _ = self.save();
        let n = self.mail.inbox(&p.id).len();
        if n > 0 {
            players::tell(&p.id, &format!("You have {n} parcel(s) waiting. /mailbox inbox"));
        }
    }

    fn sneak_changed(&mut self, p: &Player, sneaking: bool) {
        if sneaking { self.sneaking.insert(p.id.clone()); } else { self.sneaking.remove(&p.id); }
    }

    /// Right-click a registered Mailbox: chat menu, no barrel GUI (sneak opens it).
    /// Using a Mailbox item: remember it so `block_placed` can register the block.
    /// Sneak + paper/stick named in an anvil on a container: legacy registration.
    fn item_used_on_block(&mut self, p: &Player, _hand: &str, pos: BlockPos, face: &str, stack: &str) -> bool {
        let here = Pos::new(&p.dimension, pos.x, pos.y, pos.z);
        let sneaking = self.sneaking.contains(&p.id);
        let now = level::unix_seconds();
        if !sneaking {
            if let Some(b) = self.mail.box_at(&here).filter(|b| !b.broken).cloned() {
                // Main and off hand can both report one click: show the menu once a second.
                if self.last_menu.get(&p.id).is_none_or(|t| *t != now) {
                    self.last_menu.insert(p.id.clone(), now);
                    self.show_menu(p, &b);
                }
                return true;
            }
        }
        if is_mailbox_item(stack) {
            self.pending.insert(p.id.clone(), (here, face.to_string(), now));
            return false;
        }
        if !sneaking || !(stack.contains("minecraft:paper") || stack.contains("minecraft:stick")) {
            return false;
        }
        let Some(name) = custom_name_from_snbt(stack) else { return false };
        let lp = level::BlockPos { x: pos.x, y: pos.y, z: pos.z };
        if !level::get_block(&p.dimension, lp).is_some_and(|s| is_container(&s)) {
            return false;
        }
        let msg = match self.mail.register_box(&pref(p), &name, here) {
            Ok(_) => { let _ = self.save(); format!("Mailbox '{name}' registered.") }
            Err(e) => e.to_string(),
        };
        players::tell(&p.id, &msg);
        false // never cancel: the chest still opens
    }

    fn block_placed(&mut self, p: &Player, pos: BlockPos, state: &str) {
        let Some((clicked, face, _)) = self.pending.remove(&p.id) else { return };
        if !(state == "minecraft:barrel" || state.starts_with("minecraft:barrel[")) {
            return;
        }
        let placed = Pos::new(&p.dimension, pos.x, pos.y, pos.z);
        let (dx, dy, dz) = match face.as_str() {
            "up" => (0, 1, 0),
            "down" => (0, -1, 0),
            "north" => (0, 0, -1),
            "south" => (0, 0, 1),
            "west" => (-1, 0, 0),
            _ => (1, 0, 0),
        };
        let off = Pos::new(&clicked.dim, clicked.x + dx, clicked.y + dy, clicked.z + dz);
        if placed != off && placed != clicked {
            return; // a different block: not the Mailbox item
        }
        let msg = match self.mail.auto_register_box(&pref(p), placed) {
            Ok((id, name)) => {
                let _ = self.save();
                if let Some(b) = self.mail.boxes.get(&id).cloned() {
                    self.marker_up(&b);
                }
                format!("Mailbox registered as '{name}'. Right-click it for the Mail Menu. Mail the item in your hand: /send <player>")
            }
            Err(e) => format!("Mailbox not registered: {e}"),
        };
        players::tell(&p.id, &msg);
    }

    fn block_broken(&mut self, p: &Player, pos: BlockPos, _state: &str) {
        let at = Pos::new(&p.dimension, pos.x, pos.y, pos.z);
        self.box_block_gone(&at, &format!("broken by {}", p.name));
    }

    fn command(&mut self, p: &Player, name: &str, args: &horizon_mod_sdk::server::Args) -> Result<Option<String>, String> {
        match name {
            "mail" => self.mail_cmd(p, args.text()),
            "mailbox" => self.mailbox_cmd(p, args.text()),
            "send" | "pigeon" => self.quick_send(p, args.text(), Courier::Pigeon),
            "bat" => self.quick_send(p, args.text(), Courier::Bat),
            _ => Err("unknown command".into()),
        }
    }
}

horizon_mod_sdk::export_server_mod!(LeafMail);
