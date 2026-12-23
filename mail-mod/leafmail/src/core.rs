//! leafmail core: mailboxes, parcels, courier ETA, Cash-on-Delivery escrow.
//!
//! Pure Rust, no host calls. Time is injected (`now`, unix seconds) and the
//! host is reached only through the [`Wallet`] and [`Journal`] traits, so the
//! whole state machine is unit-testable natively.
//!
//! Parcel life: `Packing -> InTransit -> DeliveredLocked | DeliveredOpen -> Claimed`.
//! "Returned" is `InTransit { returning: true }` that lands as `DeliveredOpen`
//! at the sender's box. Every asset-moving step follows the same protocol:
//! snapshot -> validate -> move host items -> mutate -> persist; if persist
//! fails the snapshot is restored and host items are refunded. A crash can
//! only ever lose items (never duplicate them): see DESIGN.md "Crash safety".

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub const SCHEMA: u32 = 1;
pub const WHEAT_SEEDS: &str = "minecraft:wheat_seeds";
pub const SPIDER_EYE: &str = "minecraft:spider_eye";

// ---------------------------------------------------------------- basics

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Courier {
    Pigeon,
    Bat,
}

impl Courier {
    /// The postage item a sender pays.
    pub fn fee_item(self) -> &'static str {
        match self {
            Courier::Pigeon => WHEAT_SEEDS,
            Courier::Bat => SPIDER_EYE,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Courier::Pigeon => "Pigeon",
            Courier::Bat => "Night Bat",
        }
    }
    pub fn parse(s: &str) -> Option<Courier> {
        match s.to_ascii_lowercase().as_str() {
            "pigeon" | "wheat_seeds" => Some(Courier::Pigeon),
            "bat" | "night" | "spider_eye" => Some(Courier::Bat),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerRef {
    pub uuid: String,
    pub name: String,
}

impl PlayerRef {
    pub fn new(uuid: &str, name: &str) -> Self {
        Self { uuid: uuid.into(), name: name.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pos {
    pub dim: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Pos {
    pub fn new(dim: &str, x: i32, y: i32, z: i32) -> Self {
        Self { dim: dim.into(), x, y, z }
    }
}

/// Mirrors `players.item-stack` (horizon.wit:682-693): the fields the host lets
/// a mod read back and give. Enchantments etc. are NOT representable (HOST-GAPS #2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    pub item: String,
    pub count: u32,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub lore: Vec<String>,
    #[serde(default)]
    pub custom_data: Option<String>,
}

impl Stack {
    pub fn plain(item: &str, count: u32) -> Self {
        Self { item: item.into(), count, custom_name: None, lore: vec![], custom_data: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cod {
    pub item: String,
    pub count: u32,
}

// ---------------------------------------------------------------- config

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub pigeon_blocks_per_sec: f64,
    pub bat_blocks_per_sec: f64,
    pub min_eta_secs: u64,
    pub max_eta_secs: u64,
    /// Added to the distance when the two boxes are in different dimensions.
    pub cross_dim_penalty_blocks: f64,
    pub cod_timeout_secs: u64,
    pub max_item_lines: usize,
    pub max_boxes_per_player: usize,
    pub fee_count: u32,
    pub claimed_retention_secs: u64,
    /// Pigeons fly only while time-of-day (ticks) is below this.
    pub pigeon_day_end_ticks: u64,
    pub max_note_chars: usize,
    /// Items refused in a parcel (host cannot preserve their components).
    pub deny_items: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pigeon_blocks_per_sec: 25.0,
            bat_blocks_per_sec: 50.0,
            min_eta_secs: 5,
            max_eta_secs: 6 * 3600,
            cross_dim_penalty_blocks: 500.0,
            cod_timeout_secs: 72 * 3600,
            max_item_lines: 9,
            max_boxes_per_player: 3,
            fee_count: 1,
            claimed_retention_secs: 7 * 24 * 3600,
            pigeon_day_end_ticks: 12_000,
            max_note_chars: 120,
            deny_items: ["minecraft:shulker_box", "minecraft:bundle", "minecraft:written_book"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

impl Config {
    /// Parse `config.toml`; omitted keys keep their defaults.
    pub fn from_toml(text: &str) -> Result<Config, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------- errors

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailError {
    BadName(String),
    NameTaken(String),
    PosTaken,
    TooManyBoxes(usize),
    NoSuchBox(String),
    NotOwner,
    BoxBusy(usize),
    NoSuchPlayer(String),
    NoReturnBox,
    SelfSend,
    EmptyParcel,
    TooManyLines(usize),
    BadItem(String),
    DeniedItem(String),
    BadCod,
    Insufficient { item: String, have: u32, need: u32 },
    NoSuchParcel(u64),
    NotYours,
    WrongState(&'static str),
    Expired,
    HostRefused(String),
    Persist(String),
    Corrupt(String),
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use MailError::*;
        match self {
            BadName(n) => write!(f, "'{n}' is not a valid mailbox name (a-z 0-9 _ -, 2-24 chars)"),
            NameTaken(n) => write!(f, "a mailbox named '{n}' already exists"),
            PosTaken => write!(f, "there is already a mailbox on that block"),
            TooManyBoxes(n) => write!(f, "you already have {n} mailboxes (the limit)"),
            NoSuchBox(n) => write!(f, "no mailbox named '{n}'"),
            NotOwner => write!(f, "that mailbox is not yours"),
            BoxBusy(n) => write!(f, "{n} parcel(s) still use this mailbox; wait until they are claimed"),
            NoSuchPlayer(n) => write!(f, "no player or mailbox called '{n}'"),
            NoReturnBox => write!(f, "register a mailbox first: /mailbox set <name>"),
            SelfSend => write!(f, "you cannot mail yourself"),
            EmptyParcel => write!(f, "the parcel is empty"),
            TooManyLines(n) => write!(f, "a parcel holds at most {n} item lines"),
            BadItem(i) => write!(f, "'{i}' is not a valid item/count"),
            DeniedItem(i) => write!(f, "{i} cannot be mailed"),
            BadCod => write!(f, "invalid cash-on-delivery price"),
            Insufficient { item, have, need } => write!(f, "need {need} x {item}, you have {have}"),
            NoSuchParcel(id) => write!(f, "no parcel #{id}"),
            NotYours => write!(f, "that parcel is not yours"),
            WrongState(s) => write!(f, "parcel is not {s}"),
            Expired => write!(f, "this parcel already expired and is returning to the sender"),
            HostRefused(s) => write!(f, "server refused: {s}"),
            Persist(s) => write!(f, "could not save mail state: {s}"),
            Corrupt(s) => write!(f, "mail state is corrupt: {s}"),
        }
    }
}

impl std::error::Error for MailError {}
pub type R<T> = Result<T, MailError>;

// ---------------------------------------------------------------- host ports

/// The host inventory seen as a wallet. The WASM adapter implements it with
/// `players::get-slot / take-item / give-stack` (horizon.wit:723,732,866).
pub trait Wallet {
    fn count(&self, item: &str) -> u32;
    /// Remove up to `n` of `item`; return exactly the stacks removed.
    fn take(&mut self, item: &str, n: u32) -> Vec<Stack>;
    /// Give a stack back. False if the player is gone.
    fn give(&mut self, stack: &Stack) -> bool;
}

/// Durable write of the whole state (adapter: `storage::set`, atomic rename).
pub trait Journal {
    fn persist(&mut self, bytes: &[u8]) -> Result<(), String>;
}

// ---------------------------------------------------------------- model

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mailbox {
    pub id: u64,
    pub owner: PlayerRef,
    pub name: String,
    pub pos: Pos,
    /// True for a crafted Mailbox block (visual marker anchored on top).
    #[serde(default)]
    pub marker: bool,
    /// The block was broken but parcels still wait: kept virtual until empty
    /// or until the owner places a new Mailbox (which relocates it).
    #[serde(default)]
    pub broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Normal,
    /// COD payment travelling back to the seller.
    Payment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Write-ahead intent. `debited` is informational; recovery always discards.
    Packing { debited: bool },
    InTransit,
    DeliveredLocked,
    DeliveredOpen,
    Claimed { at: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parcel {
    pub id: u64,
    pub kind: Kind,
    pub sender: PlayerRef,
    pub recipient: PlayerRef,
    /// 0 = sent without a return mailbox (LS-25 `/send`); then `from_pos` is the origin.
    pub from_box: u64,
    pub to_box: u64,
    #[serde(default)]
    pub from_pos: Option<Pos>,
    pub items: Vec<Stack>,
    pub note: Option<String>,
    pub courier: Courier,
    pub cod: Option<Cod>,
    pub state: State,
    pub returning: bool,
    pub departed: bool,
    pub created_at: u64,
    pub depart_at: u64,
    pub arrive_at: u64,
    pub expires_at: Option<u64>,
    pub parent: Option<u64>,
    pub log: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreakOutcome {
    Unregistered(Mailbox),
    KeptBusy(Mailbox, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Departed,
    Arrived,
    ArrivedLocked,
    ReturnedHome,
    AutoReturned,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: EventKind,
    pub parcel: u64,
    pub courier: Courier,
    /// Who should hear about it.
    pub notify: PlayerRef,
    /// Where the courier visual belongs (departure box or arrival box).
    pub at: Pos,
    pub box_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendReq {
    pub sender: PlayerRef,
    pub from_box: u64,
    pub to_box: u64,
    pub lines: Vec<(String, u32)>,
    pub courier: Courier,
    pub cod: Option<Cod>,
    pub note: Option<String>,
    pub now: u64,
    pub tod_ticks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendOk {
    pub id: u64,
    pub depart_at: u64,
    pub arrive_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mail {
    pub schema: u32,
    pub next_id: u64,
    pub cfg: Config,
    pub boxes: BTreeMap<u64, Mailbox>,
    pub parcels: BTreeMap<u64, Parcel>,
    /// lowercase name -> (uuid, display name). Offline addressing (HOST-GAPS #4).
    pub directory: BTreeMap<String, PlayerRef>,
    /// Parcels whose Packing record was discarded after a crash (admin audit).
    pub recovery_log: Vec<String>,
}

// ---------------------------------------------------------------- helpers

pub fn valid_box_name(n: &str) -> bool {
    (2..=24).contains(&n.len())
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn valid_item_id(i: &str) -> bool {
    match i.split_once(':') {
        Some((ns, path)) => {
            !ns.is_empty()
                && !path.is_empty()
                && ns.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' || b == b'.')
                && path.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' || b == b'.' || b == b'/')
        }
        None => false,
    }
}

/// `diamond` -> `minecraft:diamond`.
pub fn normalize_item(i: &str) -> String {
    let i = i.trim().to_ascii_lowercase();
    if i.contains(':') { i } else { format!("minecraft:{i}") }
}

/// Pull a mailbox name out of an `ItemStack.CODEC` SNBT with a custom name
/// (`...minecraft:custom_name:'"Home"'...`). UNVERIFIED against a live server:
/// the exact quoting is not documented in horizon.wit (HOST-GAPS #7). Returns
/// a valid box name or None; the caller falls back to `/mailbox set`.
pub fn custom_name_from_snbt(snbt: &str) -> Option<String> {
    let key = "custom_name";
    let rest = &snbt[snbt.find(key)? + key.len()..];
    let start = rest.find(|c: char| c.is_ascii_alphanumeric())?;
    let raw: String = rest[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '_' || *c == '-')
        .collect();
    let name = raw.trim().to_ascii_lowercase().replace(' ', "-");
    valid_box_name(&name).then_some(name)
}

pub fn sanitize_note(s: &str, max: usize) -> Option<String> {
    let t: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
    let t = t.trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}

fn sum_count(stacks: &[Stack]) -> u32 {
    stacks.iter().map(|s| s.count).sum()
}

/// Split a count into stacks of at most 99 (horizon.wit:686).
fn chunk(item: &str, mut n: u32, meta: Option<&Stack>) -> Vec<Stack> {
    let mut out = vec![];
    while n > 0 {
        let c = n.min(99);
        let mut s = meta.cloned().unwrap_or_else(|| Stack::plain(item, c));
        s.count = c;
        out.push(s);
        n -= c;
    }
    out
}

fn refund(wallet: &mut dyn Wallet, stacks: &[Stack]) {
    for s in stacks {
        let _ = wallet.give(s);
    }
}

// ---------------------------------------------------------------- impl

impl Default for Mail {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

impl Mail {
    pub fn new(cfg: Config) -> Self {
        Self {
            schema: SCHEMA,
            next_id: 1,
            cfg,
            boxes: BTreeMap::new(),
            parcels: BTreeMap::new(),
            directory: BTreeMap::new(),
            recovery_log: vec![],
        }
    }

    // ---- persistence

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("mail state serialises")
    }

    /// Load, validate, and recover. Returns the state and the Packing
    /// intents that were discarded. Corrupt state is an error: the caller
    /// must NOT overwrite it with an empty state (fail-closed).
    pub fn from_bytes(bytes: &[u8]) -> R<(Mail, Vec<u64>)> {
        let mut m: Mail = serde_json::from_slice(bytes).map_err(|e| MailError::Corrupt(e.to_string()))?;
        if m.schema != SCHEMA {
            return Err(MailError::Corrupt(format!("schema {} unsupported", m.schema)));
        }
        let dropped = m.recover();
        m.validate()?;
        Ok((m, dropped))
    }

    /// Packing records never reached `InTransit`: the host debit may or may not
    /// have happened, so we discard (no duplication; worst case one lost send).
    fn recover(&mut self) -> Vec<u64> {
        let ids: Vec<u64> = self
            .parcels
            .values()
            .filter(|p| matches!(p.state, State::Packing { .. }))
            .map(|p| p.id)
            .collect();
        for id in &ids {
            if let Some(p) = self.parcels.remove(id) {
                self.recovery_log.push(format!(
                    "parcel #{} from {} discarded in Packing state (possible lost items: {})",
                    p.id,
                    p.sender.name,
                    p.items.iter().map(|s| format!("{}x{}", s.count, s.item)).collect::<Vec<_>>().join(",")
                ));
            }
        }
        ids
    }

    pub fn validate(&self) -> R<()> {
        let mut names = std::collections::BTreeSet::new();
        let mut poss = std::collections::BTreeSet::new();
        for b in self.boxes.values() {
            if !names.insert(b.name.clone()) {
                return Err(MailError::Corrupt(format!("duplicate box name {}", b.name)));
            }
            if !poss.insert((b.pos.dim.clone(), b.pos.x, b.pos.y, b.pos.z)) {
                return Err(MailError::Corrupt("duplicate box position".into()));
            }
            if b.id >= self.next_id {
                return Err(MailError::Corrupt("box id >= next_id".into()));
            }
        }
        for p in self.parcels.values() {
            if p.id >= self.next_id {
                return Err(MailError::Corrupt(format!("parcel {} id >= next_id", p.id)));
            }
            if !matches!(p.state, State::Claimed { .. })
                && ((p.from_box != 0 && !self.boxes.contains_key(&p.from_box)) || !self.boxes.contains_key(&p.to_box))
            {
                return Err(MailError::Corrupt(format!("parcel {} references a missing box", p.id)));
            }
        }
        Ok(())
    }

    // ---- directory

    pub fn note_player(&mut self, uuid: &str, name: &str) {
        self.directory.insert(name.to_ascii_lowercase(), PlayerRef::new(uuid, name));
    }

    pub fn player_by_name(&self, name: &str) -> Option<&PlayerRef> {
        self.directory.get(&name.to_ascii_lowercase())
    }

    // ---- mailboxes

    pub fn register_box(&mut self, owner: &PlayerRef, name: &str, pos: Pos) -> R<u64> {
        let name = name.to_ascii_lowercase();
        if !valid_box_name(&name) {
            return Err(MailError::BadName(name));
        }
        if self.boxes.values().any(|b| b.name == name) {
            return Err(MailError::NameTaken(name));
        }
        if self.boxes.values().any(|b| b.pos == pos) {
            return Err(MailError::PosTaken);
        }
        let mine = self.boxes.values().filter(|b| b.owner.uuid == owner.uuid).count();
        if mine >= self.cfg.max_boxes_per_player {
            return Err(MailError::TooManyBoxes(mine));
        }
        // A name that is another known player's name is reserved for that player's
        // mailbox: it keeps `/send <player>` unambiguous.
        if self.directory.get(&name).is_some_and(|p| p.uuid != owner.uuid) {
            return Err(MailError::NameTaken(name));
        }
        let id = self.alloc_id();
        self.boxes.insert(id, Mailbox { id, owner: owner.clone(), name, pos, marker: false, broken: false });
        self.note_player(&owner.uuid, &owner.name);
        Ok(id)
    }

    /// Default mailbox id for a player: lowercase name reduced to `a-z 0-9 _ -`.
    pub fn base_box_name(owner: &PlayerRef) -> String {
        let mut b: String = owner.name.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(22).collect();
        while b.len() < 2 {
            b.push('x');
        }
        b
    }

    /// LS-25: a placed Mailbox block. Names are `<player>`, `<player>2`, `<player>3`, ...
    /// (globally unique, never `home`), skipping taken names. If the owner has a
    /// broken-but-busy box, it is relocated here instead of creating a new one.
    pub fn auto_register_box(&mut self, owner: &PlayerRef, pos: Pos) -> R<(u64, String)> {
        self.note_player(&owner.uuid, &owner.name);
        if self.boxes.values().any(|b| b.pos == pos) {
            return Err(MailError::PosTaken);
        }
        if let Some(id) = self.boxes.values().find(|b| b.owner.uuid == owner.uuid && b.broken).map(|b| b.id) {
            let b = self.boxes.get_mut(&id).expect("exists");
            b.pos = pos;
            b.broken = false;
            b.marker = true;
            return Ok((id, b.name.clone()));
        }
        let mine = self.boxes.values().filter(|b| b.owner.uuid == owner.uuid).count();
        if mine >= self.cfg.max_boxes_per_player {
            return Err(MailError::TooManyBoxes(mine));
        }
        let base = Self::base_box_name(owner);
        let mut n = 1u32;
        let name = loop {
            let cand = if n == 1 { base.clone() } else { format!("{base}{n}") };
            if !self.boxes.values().any(|b| b.name == cand) && self.directory.get(&cand).is_none_or(|p| p.uuid == owner.uuid) {
                break cand;
            }
            n += 1;
            if n > 99 {
                return Err(MailError::NameTaken(base));
            }
        };
        let id = self.alloc_id();
        self.boxes.insert(id, Mailbox { id, owner: owner.clone(), name: name.clone(), pos, marker: true, broken: false });
        Ok((id, name))
    }

    /// Parcels waiting (delivered, unclaimed) at one box.
    pub fn waiting_at(&self, box_id: u64) -> usize {
        self.parcels.values().filter(|p| p.to_box == box_id && matches!(p.state, State::DeliveredOpen | State::DeliveredLocked)).count()
    }

    /// The block of a Mailbox was broken. Returns what happened.
    pub fn block_broken(&mut self, pos: &Pos) -> Option<BreakOutcome> {
        let b = self.boxes.values().find(|b| &b.pos == pos && !b.broken)?.clone();
        if self.box_busy(b.id) == 0 {
            self.boxes.remove(&b.id);
            Some(BreakOutcome::Unregistered(b))
        } else {
            let busy = self.box_busy(b.id);
            self.boxes.get_mut(&b.id).expect("exists").broken = true;
            Some(BreakOutcome::KeptBusy(b, busy))
        }
    }

    /// Drop broken boxes that no longer hold or expect parcels.
    pub fn gc_broken(&mut self) -> bool {
        let dead: Vec<u64> = self.boxes.values().filter(|b| b.broken && self.box_busy(b.id) == 0).map(|b| b.id).collect();
        for id in &dead {
            self.boxes.remove(id);
        }
        !dead.is_empty()
    }

    pub fn find_box(&self, name: &str) -> Option<&Mailbox> {
        let name = name.to_ascii_lowercase();
        self.boxes.values().find(|b| b.name == name)
    }

    pub fn box_at(&self, pos: &Pos) -> Option<&Mailbox> {
        self.boxes.values().find(|b| &b.pos == pos)
    }

    pub fn boxes_of(&self, uuid: &str) -> Vec<&Mailbox> {
        self.boxes.values().filter(|b| b.owner.uuid == uuid).collect()
    }

    fn owned_box(&self, uuid: &str, name: &str) -> R<u64> {
        let b = self.find_box(name).ok_or_else(|| MailError::NoSuchBox(name.into()))?;
        if b.owner.uuid != uuid {
            return Err(MailError::NotOwner);
        }
        Ok(b.id)
    }

    fn box_busy(&self, id: u64) -> usize {
        self.parcels
            .values()
            .filter(|p| !matches!(p.state, State::Claimed { .. }) && (p.from_box == id || p.to_box == id))
            .count()
    }

    pub fn rename_box(&mut self, uuid: &str, old: &str, new: &str) -> R<()> {
        let id = self.owned_box(uuid, old)?;
        let new = new.to_ascii_lowercase();
        if !valid_box_name(&new) {
            return Err(MailError::BadName(new));
        }
        if self.boxes.values().any(|b| b.name == new && b.id != id) {
            return Err(MailError::NameTaken(new));
        }
        self.boxes.get_mut(&id).expect("exists").name = new;
        Ok(())
    }

    pub fn remove_box(&mut self, uuid: &str, name: &str) -> R<()> {
        self.remove_box_inner(uuid, name).map(|_| ())
    }

    /// Like [`Mail::remove_box`], returning the removed box (so a caller can clean its marker).
    pub fn remove_box_inner(&mut self, uuid: &str, name: &str) -> R<Mailbox> {
        let id = self.owned_box(uuid, name)?;
        let busy = self.box_busy(id);
        if busy > 0 {
            return Err(MailError::BoxBusy(busy));
        }
        Ok(self.boxes.remove(&id).expect("exists"))
    }

    /// `/mail send <target>`: a mailbox name, else a player (their first box).
    pub fn resolve_target(&self, target: &str) -> R<&Mailbox> {
        // A player's name always means that player (their primary box); other
        // players cannot register a box under it (see `register_box`).
        if let Some(p) = self.player_by_name(target) {
            let lname = Self::base_box_name(p);
            let mut mine: Vec<&Mailbox> = self.boxes_of(&p.uuid).into_iter().filter(|b| !b.broken).collect();
            mine.sort_by_key(|b| (b.name != lname, b.name != "home", b.id));
            if let Some(b) = mine.into_iter().next() {
                return Ok(b);
            }
        }
        if let Some(b) = self.find_box(target) {
            return Ok(b);
        }
        Err(MailError::NoSuchPlayer(target.into()))
    }

    // ---- ETA

    fn overworld_xz(pos: &Pos) -> (f64, f64) {
        let s = if pos.dim.ends_with("the_nether") { 8.0 } else { 1.0 };
        (pos.x as f64 * s, pos.z as f64 * s)
    }

    /// Virtual distance in blocks; independent of chunk loading.
    pub fn distance(&self, a: &Pos, b: &Pos) -> f64 {
        let (ax, az) = Self::overworld_xz(a);
        let (bx, bz) = Self::overworld_xz(b);
        let dy = (a.y - b.y) as f64;
        let mut d = ((ax - bx).powi(2) + (az - bz).powi(2) + dy.powi(2)).sqrt();
        if a.dim != b.dim {
            d += self.cfg.cross_dim_penalty_blocks;
        }
        d
    }

    pub fn eta_secs(&self, a: &Pos, b: &Pos, c: Courier) -> u64 {
        let speed = match c {
            Courier::Pigeon => self.cfg.pigeon_blocks_per_sec,
            Courier::Bat => self.cfg.bat_blocks_per_sec,
        };
        let secs = (self.distance(a, b) / speed).ceil() as u64;
        secs.clamp(self.cfg.min_eta_secs, self.cfg.max_eta_secs)
    }

    /// Seconds a pigeon waits before departing (24000 ticks per day, 20 tps).
    pub fn pigeon_wait_secs(&self, tod_ticks: u64) -> u64 {
        let t = tod_ticks % 24_000;
        if t < self.cfg.pigeon_day_end_ticks { 0 } else { (24_000 - t).div_ceil(20) }
    }

    pub fn departure_delay(&self, c: Courier, tod_ticks: u64) -> u64 {
        match c {
            Courier::Pigeon => self.pigeon_wait_secs(tod_ticks),
            Courier::Bat => 0,
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn commit(&self, j: &mut dyn Journal) -> R<()> {
        j.persist(&self.to_bytes()).map_err(MailError::Persist)
    }

    // ---- send

    pub fn send(&mut self, req: SendReq, wallet: &mut dyn Wallet, j: &mut dyn Journal) -> R<SendOk> {
        let from = self.boxes.get(&req.from_box).ok_or(MailError::NoReturnBox)?.clone();
        if from.owner.uuid != req.sender.uuid {
            return Err(MailError::NotOwner);
        }
        self.send_from(req, from.id, from.pos, wallet, j)
    }

    /// LS-25 `/send`: a simple (non-COD) parcel from wherever the sender stands,
    /// no return mailbox needed. COD still needs one (the payment must return).
    pub fn send_simple(&mut self, req: SendReq, origin: Pos, wallet: &mut dyn Wallet, j: &mut dyn Journal) -> R<SendOk> {
        if req.cod.is_some() {
            return Err(MailError::NoReturnBox);
        }
        self.send_from(req, 0, origin, wallet, j)
    }

    fn send_from(&mut self, req: SendReq, from_id: u64, from_pos: Pos, wallet: &mut dyn Wallet, j: &mut dyn Journal) -> R<SendOk> {
        let cfg = self.cfg.clone();
        let to = self.boxes.get(&req.to_box).ok_or_else(|| MailError::NoSuchBox("?".into()))?.clone();
        if to.broken {
            return Err(MailError::NoSuchBox(to.name));
        }
        if to.owner.uuid == req.sender.uuid {
            return Err(MailError::SelfSend);
        }
        if req.lines.is_empty() {
            return Err(MailError::EmptyParcel);
        }
        if req.lines.len() > cfg.max_item_lines {
            return Err(MailError::TooManyLines(cfg.max_item_lines));
        }
        let mut need: BTreeMap<String, u32> = BTreeMap::new();
        for (item, n) in &req.lines {
            if !valid_item_id(item) || *n == 0 || *n > 99 {
                return Err(MailError::BadItem(format!("{item} x{n}")));
            }
            if cfg.deny_items.contains(item) {
                return Err(MailError::DeniedItem(item.clone()));
            }
            *need.entry(item.clone()).or_default() += n;
        }
        if let Some(c) = &req.cod {
            if !valid_item_id(&c.item) || c.count == 0 || c.count > 2304 {
                return Err(MailError::BadCod);
            }
        }
        *need.entry(req.courier.fee_item().into()).or_default() += cfg.fee_count;
        for (item, n) in &need {
            let have = wallet.count(item);
            if have < *n {
                return Err(MailError::Insufficient { item: item.clone(), have, need: *n });
            }
        }

        let snapshot = self.clone();
        let delay = self.departure_delay(req.courier, req.tod_ticks);
        let depart_at = req.now + delay;
        let arrive_at = depart_at + self.eta_secs(&from_pos, &to.pos, req.courier);
        let id = self.alloc_id();
        self.parcels.insert(
            id,
            Parcel {
                id,
                kind: Kind::Normal,
                sender: req.sender.clone(),
                recipient: to.owner.clone(),
                from_box: from_id,
                to_box: to.id,
                from_pos: if from_id == 0 { Some(from_pos.clone()) } else { None },
                // Planned lines, so a discarded intent is auditable; replaced by the real stacks on commit.
                items: req.lines.iter().map(|(i, n)| Stack::plain(i, *n)).collect(),
                note: req.note.as_deref().and_then(|n| sanitize_note(n, cfg.max_note_chars)),
                courier: req.courier,
                cod: req.cod.clone(),
                state: State::Packing { debited: false },
                returning: false,
                departed: false,
                created_at: req.now,
                depart_at,
                arrive_at,
                expires_at: None,
                parent: None,
                log: vec![format!("created t={}", req.now)],
            },
        );
        // Write-ahead intent.
        if let Err(e) = self.commit(j) {
            *self = snapshot;
            return Err(e);
        }
        // Debit host items.
        let mut taken_all: Vec<Stack> = vec![];
        let fee_taken = wallet.take(req.courier.fee_item(), cfg.fee_count);
        taken_all.extend(fee_taken.clone());
        let mut packed: Vec<Stack> = vec![];
        let mut ok = sum_count(&fee_taken) == cfg.fee_count;
        if ok {
            for (item, n) in &req.lines {
                let got = wallet.take(item, *n);
                taken_all.extend(got.clone());
                if sum_count(&got) != *n {
                    ok = false;
                    break;
                }
                packed.extend(got);
            }
        }
        if !ok {
            refund(wallet, &taken_all);
            *self = snapshot;
            let _ = self.commit(j);
            return Err(MailError::HostRefused("could not take every item".into()));
        }
        {
            let p = self.parcels.get_mut(&id).expect("just inserted");
            p.items = packed;
            p.state = State::InTransit;
        }
        if let Err(e) = self.commit(j) {
            refund(wallet, &taken_all);
            *self = snapshot;
            return Err(e);
        }
        Ok(SendOk { id, depart_at, arrive_at })
    }

    // ---- views

    pub fn get(&self, id: u64) -> R<&Parcel> {
        self.parcels.get(&id).ok_or(MailError::NoSuchParcel(id))
    }

    /// Parcels a player can act on (arrived, not claimed).
    pub fn inbox(&self, uuid: &str) -> Vec<&Parcel> {
        self.parcels
            .values()
            .filter(|p| p.recipient.uuid == uuid && matches!(p.state, State::DeliveredLocked | State::DeliveredOpen))
            .collect()
    }

    /// Parcels a player sent that are still moving or waiting.
    pub fn outgoing(&self, uuid: &str) -> Vec<&Parcel> {
        self.parcels
            .values()
            .filter(|p| p.sender.uuid == uuid && matches!(p.state, State::InTransit | State::DeliveredLocked))
            .collect()
    }

    // ---- accept / reject / claim

    fn mine_locked(&self, id: u64, uuid: &str, now: u64) -> R<&Parcel> {
        let p = self.get(id)?;
        if p.recipient.uuid != uuid {
            return Err(MailError::NotYours);
        }
        if p.state != State::DeliveredLocked {
            return Err(MailError::WrongState("awaiting your payment decision"));
        }
        if p.expires_at.is_some_and(|e| now >= e) {
            return Err(MailError::Expired);
        }
        Ok(p)
    }

    /// Start a return leg for a locked parcel (reject or timeout).
    fn start_return(&mut self, id: u64, now: u64, why: &str) {
        let p = self.parcels.get(&id).expect("exists").clone();
        let from = self.boxes[&p.to_box].pos.clone();
        let to = self.boxes[&p.from_box].pos.clone();
        let eta = self.eta_secs(&from, &to, p.courier);
        let q = self.parcels.get_mut(&id).expect("exists");
        std::mem::swap(&mut q.from_box, &mut q.to_box);
        std::mem::swap(&mut q.sender, &mut q.recipient);
        q.state = State::InTransit;
        q.returning = true;
        q.cod = None;
        q.expires_at = None;
        q.departed = false;
        q.depart_at = now;
        q.arrive_at = now + eta;
        q.log.push(format!("{why} t={now}"));
    }

    pub fn reject(&mut self, id: u64, uuid: &str, now: u64, j: &mut dyn Journal) -> R<()> {
        self.mine_locked(id, uuid, now)?;
        let snap = self.clone();
        self.start_return(id, now, "rejected");
        if let Err(e) = self.commit(j) {
            *self = snap;
            return Err(e);
        }
        Ok(())
    }

    /// Pay the COD price: atomically swap. The recipient's items stay in
    /// `DeliveredOpen` until `claim`; the payment leaves on a new courier.
    pub fn accept(&mut self, id: u64, uuid: &str, now: u64, wallet: &mut dyn Wallet, j: &mut dyn Journal) -> R<u64> {
        let p = self.mine_locked(id, uuid, now)?.clone();
        let cod = p.cod.clone().ok_or(MailError::WrongState("cash-on-delivery"))?;
        let have = wallet.count(&cod.item);
        if have < cod.count {
            return Err(MailError::Insufficient { item: cod.item, have, need: cod.count });
        }
        let snap = self.clone();
        let paid = wallet.take(&cod.item, cod.count);
        if sum_count(&paid) != cod.count {
            refund(wallet, &paid);
            return Err(MailError::HostRefused("could not take the payment".into()));
        }
        let from = self.boxes[&p.to_box].pos.clone();
        let to = self.boxes[&p.from_box].pos.clone();
        let eta = self.eta_secs(&from, &to, p.courier);
        let pay_id = self.alloc_id();
        let items: Vec<Stack> = paid.iter().flat_map(|s| chunk(&s.item, s.count, Some(s))).collect();
        self.parcels.insert(
            pay_id,
            Parcel {
                id: pay_id,
                kind: Kind::Payment,
                sender: p.recipient.clone(),
                recipient: p.sender.clone(),
                from_box: p.to_box,
                to_box: p.from_box,
                from_pos: None,
                items,
                note: Some(format!("COD payment for parcel #{id}")),
                courier: p.courier,
                cod: None,
                state: State::InTransit,
                returning: false,
                departed: false,
                created_at: now,
                depart_at: now,
                arrive_at: now + eta,
                expires_at: None,
                parent: Some(id),
                log: vec![format!("payment for #{id} t={now}")],
            },
        );
        let q = self.parcels.get_mut(&id).expect("exists");
        q.state = State::DeliveredOpen;
        q.expires_at = None;
        q.log.push(format!("accepted t={now}, payment #{pay_id}"));
        if let Err(e) = self.commit(j) {
            refund(wallet, &paid);
            *self = snap;
            return Err(e);
        }
        Ok(pay_id)
    }

    /// Mark claimed and hand back the items to give. Caller gives them; on
    /// failure it MUST call [`Mail::unclaim`].
    pub fn claim(&mut self, id: u64, uuid: &str, now: u64, j: &mut dyn Journal) -> R<Vec<Stack>> {
        let p = self.get(id)?;
        if p.recipient.uuid != uuid {
            return Err(MailError::NotYours);
        }
        if p.state != State::DeliveredOpen {
            return Err(MailError::WrongState("ready to claim"));
        }
        let snap = self.clone();
        let q = self.parcels.get_mut(&id).expect("exists");
        let items = std::mem::take(&mut q.items);
        q.state = State::Claimed { at: now };
        q.log.push(format!("claimed t={now}"));
        if let Err(e) = self.commit(j) {
            *self = snap;
            return Err(e);
        }
        Ok(items)
    }

    /// Undo a claim whose host `give` failed (player left mid-command).
    pub fn unclaim(&mut self, id: u64, items: Vec<Stack>, j: &mut dyn Journal) -> R<()> {
        let q = self.parcels.get_mut(&id).ok_or(MailError::NoSuchParcel(id))?;
        if !matches!(q.state, State::Claimed { .. }) || !q.items.is_empty() {
            return Err(MailError::WrongState("claimed"));
        }
        q.items = items;
        q.state = State::DeliveredOpen;
        q.log.push("claim reverted".into());
        self.commit(j)
    }

    // ---- time

    /// Advance transit/timeouts. Idempotent; persists once if anything moved.
    pub fn tick(&mut self, now: u64, j: &mut dyn Journal) -> Vec<Event> {
        let mut ev = vec![];
        let ids: Vec<u64> = self.parcels.keys().copied().collect();
        let mut dirty = false;
        for id in ids {
            // Departure.
            let (dep, courier) = {
                let p = &self.parcels[&id];
                (p.state == State::InTransit && !p.departed && now >= p.depart_at, p.courier)
            };
            if dep {
                let p = self.parcels.get_mut(&id).expect("exists");
                p.departed = true;
                let (from, to_name, fpos) = (p.from_box, p.to_box, p.from_pos.clone());
                let at = if from == 0 { fpos.expect("simple parcel has an origin") } else { self.boxes[&from].pos.clone() };
                let nm = self.boxes[&to_name].name.clone();
                let notify = self.parcels[&id].sender.clone();
                ev.push(Event { kind: EventKind::Departed, parcel: id, courier, notify, at, box_name: nm });
                dirty = true;
            }
            // Arrival.
            let arrive = {
                let p = &self.parcels[&id];
                p.state == State::InTransit && p.departed && now >= p.arrive_at
            };
            if arrive {
                let (cod_lock, returning, to, recipient) = {
                    let p = &self.parcels[&id];
                    (p.cod.is_some() && !p.returning, p.returning, p.to_box, p.recipient.clone())
                };
                let timeout = self.cfg.cod_timeout_secs;
                let p = self.parcels.get_mut(&id).expect("exists");
                if cod_lock {
                    p.state = State::DeliveredLocked;
                    p.expires_at = Some(now + timeout);
                    p.log.push(format!("arrived locked t={now}"));
                } else {
                    p.state = State::DeliveredOpen;
                    p.log.push(format!("arrived t={now}"));
                }
                let kind = if cod_lock {
                    EventKind::ArrivedLocked
                } else if returning {
                    EventKind::ReturnedHome
                } else {
                    EventKind::Arrived
                };
                let b = &self.boxes[&to];
                ev.push(Event { kind, parcel: id, courier, notify: recipient, at: b.pos.clone(), box_name: b.name.clone() });
                dirty = true;
            }
            // COD timeout.
            let expired = {
                let p = &self.parcels[&id];
                p.state == State::DeliveredLocked && p.expires_at.is_some_and(|e| now >= e)
            };
            if expired {
                let notify = self.parcels[&id].sender.clone();
                self.start_return(id, now, "auto-return (COD timeout)");
                let p = &self.parcels[&id];
                let b = &self.boxes[&p.to_box];
                ev.push(Event { kind: EventKind::AutoReturned, parcel: id, courier, notify, at: b.pos.clone(), box_name: b.name.clone() });
                dirty = true;
            }
        }
        // Prune old claimed parcels.
        let keep = self.cfg.claimed_retention_secs;
        let before = self.parcels.len();
        self.parcels.retain(|_, p| !matches!(p.state, State::Claimed { at } if now >= at + keep));
        dirty |= before != self.parcels.len();
        if dirty {
            let _ = self.commit(j); // transitions are time-derived: retried next tick on failure
        }
        ev
    }
}
