//! Leaf's Discord bridge: a small authenticated HTTP API on the dedicated server for the Discord bot.
//!
//! The server writes game events (chat, joins, leaves, deaths, advancements) into a ring buffer the bot reads by
//! long polling `GET /v1/events`; the bot posts Discord messages with `POST /v1/say`, and links accounts with
//! `POST /v1/link`. The same word list filters game chat, Discord to game and game to Discord (`filter`).
//! Off unless `leaf-bridge.json` exists in the server directory. Every request carries
//! `Authorization: Bearer <secret>`, the secret being the contents of the file the config names.
//!
//! Files (paths relative to the server directory, set in `leaf-bridge.json`):
//! `secret_file` the shared secret, `censor_file` and `block_file` the word lists (created with defaults when
//! missing, re-read when they change), `links_file` the persistent Minecraft UUID to Discord id map.

mod filter;
mod http;

pub use filter::{Filter, Verdict};

use horizon_protocol::crypto::uuid_string;
use horizon_world::nbt::Tag;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const CONFIG_FILE: &str = "leaf-bridge.json";
const MAX_EVENTS: usize = 2000;
const MAX_TEXT: usize = 256;
const MAX_NAME: usize = 32;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const DEFAULT_CENSOR: &str = include_str!("default_censor.txt");
const DEFAULT_BLOCK: &str = include_str!("default_block.txt");

#[derive(Clone, Debug, Deserialize)]
struct Config {
    /// `ip:port` the API listens on (the LAN address, or 0.0.0.0).
    bind: String,
    secret_file: String,
    #[serde(default = "default_censor_file")]
    censor_file: String,
    #[serde(default = "default_block_file")]
    block_file: String,
    #[serde(default = "default_links_file")]
    links_file: String,
    /// How long a `/link` code lives, seconds.
    #[serde(default = "default_code_ttl")]
    code_ttl_seconds: u64,
    /// The Leaf SMP mod's storage folder: it holds `feed.json` (the mod writes) and `linked.json` (the bridge writes).
    #[serde(default = "default_leaf_dir")]
    leaf_dir: String,
    /// Mojang-style name cache, to show names for the UUIDs in the feed.
    #[serde(default = "default_usercache")]
    usercache_file: String,
}
fn default_leaf_dir() -> String {
    "horizon-mods/.horizon-mod-data/leafsmp".into()
}
fn default_usercache() -> String {
    "usercache.json".into()
}
fn default_code_ttl() -> u64 {
    600
}
fn default_censor_file() -> String {
    "leaf-bridge/censor.txt".into()
}
fn default_block_file() -> String {
    "leaf-bridge/block.txt".into()
}
fn default_links_file() -> String {
    "leaf-bridge/links.json".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub uuid: String,
    pub name: String,
}

struct Code {
    uuid: String,
    name: String,
    expires: Instant,
}

/// A Discord message to show in game.
pub struct Inbound {
    pub name: String,
    pub text: String,
}

struct Loaded {
    filter: Arc<Filter>,
    mtimes: (Option<SystemTime>, Option<SystemTime>),
    checked: Instant,
}

struct State {
    boot: String,
    next_id: u64,
    events: VecDeque<Value>,
    players: Vec<(String, String)>,
    max_players: u32,
    motd: String,
    started: Instant,
    codes: HashMap<String, Code>,
    /// Discord user id to the linked Minecraft account.
    links: BTreeMap<String, Link>,
    inbound: VecDeque<Inbound>,
}

pub struct Bridge {
    config: Config,
    secret: String,
    state: Mutex<State>,
    wake: Condvar,
    filter: Mutex<Loaded>,
}

static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();

/// The running bridge, when `start` found a config.
pub fn get() -> Option<&'static Arc<Bridge>> {
    BRIDGE.get()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    if fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_err()
    {
        // No urandom: mix the clock and address-space layout.
        use sha2::{Digest, Sha256};
        let t = now_ms().to_le_bytes();
        let x = &b as *const _ as usize;
        let h = Sha256::digest([&t[..], &x.to_le_bytes()[..]].concat());
        b.iter_mut().zip(h.iter()).for_each(|(d, s)| *d = *s);
    }
    b
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Reads a list, writing `default` there first when the file is missing.
fn read_list(path: &Path, default: &str) -> String {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(path, default);
    }
    fs::read_to_string(path).unwrap_or_else(|_| default.to_owned())
}

fn load_filter(config: &Config) -> Loaded {
    let (c, b) = (PathBuf::from(&config.censor_file), PathBuf::from(&config.block_file));
    Loaded {
        filter: Arc::new(Filter::new(
            &read_list(&c, DEFAULT_CENSOR),
            &read_list(&b, DEFAULT_BLOCK),
        )),
        mtimes: (mtime(&c), mtime(&b)),
        checked: Instant::now(),
    }
}

/// Strips control characters and section signs, folds whitespace, cuts to `max` characters.
fn clean_text(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        if c == '§' || (c.is_control() && !c.is_whitespace()) {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
        if out.chars().count() >= max {
            break;
        }
    }
    out
}

/// Starts the bridge from `leaf-bridge.json` in the working directory. `Ok(None)`: no config, bridge off.
pub fn start() -> Result<Option<String>, String> {
    let Ok(text) = fs::read_to_string(CONFIG_FILE) else {
        return Ok(None);
    };
    let config: Config =
        serde_json::from_str(&text).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
    let secret = fs::read_to_string(&config.secret_file)
        .map_err(|e| format!("secret file {}: {e}", config.secret_file))?
        .trim()
        .to_owned();
    if secret.len() < 16 {
        return Err(format!("secret file {} is shorter than 16 characters", config.secret_file));
    }
    let links: BTreeMap<String, Link> = match fs::read_to_string(&config.links_file) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", config.links_file))?,
        Err(_) => BTreeMap::new(),
    };
    let listener = std::net::TcpListener::bind(&config.bind)
        .map_err(|e| format!("bridge cannot listen on {}: {e}", config.bind))?;
    let boot: String = random_bytes::<8>().iter().map(|b| format!("{b:02x}")).collect();
    let bridge = Arc::new(Bridge {
        filter: Mutex::new(load_filter(&config)),
        config,
        secret,
        wake: Condvar::new(),
        state: Mutex::new(State {
            boot,
            next_id: 1,
            events: VecDeque::new(),
            players: Vec::new(),
            max_players: 0,
            motd: String::new(),
            started: Instant::now(),
            codes: HashMap::new(),
            links,
            inbound: VecDeque::new(),
        }),
    });
    bridge.write_linked(&bridge.state.lock().unwrap());
    let bind = bridge.config.bind.clone();
    BRIDGE
        .set(bridge.clone())
        .map_err(|_| "bridge already started".to_owned())?;
    http::serve(bridge, listener);
    Ok(Some(bind))
}

fn component(v: Value) -> Tag {
    crate::scoreboard::component_tag(&v)
}

/// `[Discord] name: message`, Discord blurple.
pub fn discord_tag(name: &str, text: &str) -> Tag {
    component(json!({"text": "", "extra": [
        {"text": "[Discord] ", "color": "#5865F2", "bold": true},
        {"text": format!("{name}: "), "color": "#B9BBBE"},
        {"text": text, "color": "white"},
    ]}))
}

fn reply_tag(text: &str, ok: bool) -> Tag {
    component(json!({"text": text, "color": if ok { "green" } else { "red" }}))
}

impl Bridge {
    pub fn filter(&self) -> Arc<Filter> {
        let mut l = self.filter.lock().unwrap();
        if l.checked.elapsed() > Duration::from_secs(5) {
            let m = (
                mtime(Path::new(&self.config.censor_file)),
                mtime(Path::new(&self.config.block_file)),
            );
            if m != l.mtimes {
                *l = load_filter(&self.config);
            }
            l.checked = Instant::now();
        }
        l.filter.clone()
    }

    fn push(&self, s: &mut State, kind: &str, mut fields: Value) {
        let id = s.next_id;
        s.next_id += 1;
        fields["id"] = id.into();
        fields["t"] = kind.into();
        fields["ts"] = now_ms().into();
        s.events.push_back(fields);
        while s.events.len() > MAX_EVENTS {
            s.events.pop_front();
        }
        self.wake.notify_all();
    }

    pub fn publish(&self, kind: &str, fields: Value) {
        let mut s = self.state.lock().unwrap();
        self.push(&mut s, kind, fields);
    }

    fn discord_of(s: &State, uuid: &str) -> Option<String> {
        s.links
            .iter()
            .find(|(_, l)| l.uuid == uuid)
            .map(|(d, _)| d.clone())
    }

    /// Filters a line that is about to be shown in game and sent to Discord; publishes the filter hit for staff.
    fn screen(&self, source: &str, who: &str, uuid: &str, text: &str) -> String {
        let v = self.filter().check(text);
        if v.changed() {
            self.publish(
                "filter",
                json!({"source": source, "name": who, "uuid": uuid, "original": text,
                       "text": v.text, "censored": v.censored, "blocked": v.blocked}),
            );
        }
        v.text
    }

    /// A chat message in game. Returns the text to show: the filtered one.
    pub fn chat(&self, uuid: u128, name: &str, text: &str) -> String {
        let uuid = uuid_string(uuid);
        let shown = self.screen("game", name, &uuid, text);
        let mut s = self.state.lock().unwrap();
        let discord = Self::discord_of(&s, &uuid);
        self.push(
            &mut s,
            "chat",
            json!({"uuid": uuid, "name": name, "text": shown, "discord_id": discord}),
        );
        shown
    }

    pub fn joined(&self, uuid: u128, name: &str) {
        let uuid = uuid_string(uuid);
        let mut s = self.state.lock().unwrap();
        let discord = Self::discord_of(&s, &uuid);
        self.push(&mut s, "join", json!({"uuid": uuid, "name": name, "discord_id": discord}));
    }

    pub fn left(&self, uuid: u128, name: &str) {
        let uuid = uuid_string(uuid);
        let mut s = self.state.lock().unwrap();
        let discord = Self::discord_of(&s, &uuid);
        self.push(&mut s, "leave", json!({"uuid": uuid, "name": name, "discord_id": discord}));
    }

    pub fn death(&self, uuid: u128, name: &str, message: &str) {
        let uuid = uuid_string(uuid);
        let message = self.screen("game", name, &uuid, message);
        self.publish("death", json!({"uuid": uuid, "name": name, "message": message}));
    }

    /// `message` is the whole announcement, `Steve has made the advancement [Stone Age]`.
    pub fn advancement(&self, message: &str) {
        let name = message.split(' ').next().unwrap_or("").to_owned();
        let message = self.screen("game", &name, "", message);
        self.publish("advancement", json!({"name": name, "message": message}));
    }

    /// A server-wide announcement a mod made (`players.broadcast`), forwarded to Discord.
    pub fn announce(&self, mod_id: &str, message: &str) {
        let message = self.screen("game", mod_id, "", message);
        self.publish("announce", json!({"mod": mod_id, "message": message}));
    }

    /// Once per server tick: records the player list and takes the Discord messages waiting.
    pub fn tick(&self, players: Vec<(u128, String)>, max_players: u32, motd: &str) -> Vec<Inbound> {
        let players: Vec<(String, String)> =
            players.into_iter().map(|(u, n)| (uuid_string(u), n)).collect();
        let mut s = self.state.lock().unwrap();
        if s.players != players {
            // A linked player who renamed keeps the link under the new name.
            let mut changed = false;
            for (uuid, name) in &players {
                for l in s.links.values_mut().filter(|l| &l.uuid == uuid && &l.name != name) {
                    l.name = name.clone();
                    changed = true;
                }
            }
            if changed {
                self.save_links(&s);
            }
            s.players = players;
        }
        s.max_players = max_players;
        if s.motd != motd {
            s.motd = motd.to_owned();
        }
        s.inbound.drain(..).collect()
    }

    fn save_links(&self, s: &State) {
        let path = Path::new(&self.config.links_file);
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(&s.links).unwrap_or_default();
        if fs::write(&tmp, body).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
        self.write_linked(s);
    }

    /// Tells the Leaf SMP mod who is linked: `linked.json` in its storage folder, UUID to Discord id and name.
    fn write_linked(&self, s: &State) {
        let dir = Path::new(&self.config.leaf_dir);
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        let map: BTreeMap<&str, Value> = s
            .links
            .iter()
            .map(|(d, l)| (l.uuid.as_str(), json!({"discord_id": d, "name": l.name})))
            .collect();
        let tmp = dir.join("linked.json.tmp");
        if fs::write(&tmp, serde_json::to_vec(&map).unwrap_or_default()).is_ok() {
            let _ = fs::rename(&tmp, dir.join("linked.json"));
        }
    }

    /// UUID (as `xxxxxxxx-xxxx-...`) to name, from the server's name cache.
    fn names(&self) -> BTreeMap<String, String> {
        let v: Value = fs::read_to_string(&self.config.usercache_file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| Some((e["uuid"].as_str()?.to_owned(), e["name"].as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The mod's `feed.json`, or `Null` when it has not written one yet.
    fn leaf_feed(&self) -> Value {
        fs::read_to_string(Path::new(&self.config.leaf_dir).join("feed.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    }

    /// `GET /v1/leaf/feed`: seasons, altars, temples and the week's challenges, for the Discord seasons channel.
    fn leaf_feed_api(&self) -> (u16, Value) {
        let feed = self.leaf_feed();
        if feed.is_null() {
            return (503, json!({"error": "no_feed_yet"}));
        }
        let names = self.names();
        let online: Vec<String> = self.state.lock().unwrap().players.iter().map(|(u, _)| u.clone()).collect();
        let mut players = Vec::new();
        if let Some(map) = feed["players"].as_object() {
            for (uuid, p) in map {
                let name = names.get(uuid).cloned().unwrap_or_else(|| uuid.chars().take(8).collect());
                players.push(json!({"uuid": uuid, "name": name, "season": p["season"],
                                    "online": online.contains(uuid)}));
            }
        }
        let cfg = horizon_world::leaf_rules::temples();
        let mut sites = horizon_world::leaf_rules::temple_sites();
        if sites.is_empty() {
            // The planner fills the list lazily; the server writes `leaf-temples.txt` (`season x y z` per line).
            let text = fs::read_to_string("leaf-temples.txt").unwrap_or_default();
            for l in text.lines() {
                let w: Vec<&str> = l.split_whitespace().collect();
                if let [name, x, y, z] = w[..]
                    && let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse())
                {
                    sites.push((name.to_owned(), x, y, z));
                }
            }
        }
        let temples: Vec<Value> = sites
            .into_iter()
            .map(|(season, x, y, z)| {
                let respawn = if season == "winter" { cfg.respawn_seconds * 5 } else { cfg.respawn_seconds };
                let guardian = if season == "winter" { cfg.winter_boss.clone() } else { "season guardians".into() };
                json!({"season": season, "x": x, "y": y, "z": z, "guardian": guardian, "respawn_s": respawn})
            })
            .collect();
        (
            200,
            json!({"updated": feed["updated"], "week": feed["week"], "challenges": feed["challenges"],
                   "shards_per_challenge": feed["shards_per_challenge"], "altars": feed["altars"],
                   "players": players, "temples": temples, "temples_enabled": cfg.enabled}),
        )
    }

    /// `GET /v1/me?discord_id=`: the linked player's own stats.
    fn me_api(&self, query: &HashMap<String, String>) -> (u16, Value) {
        let discord = query.get("discord_id").map(String::as_str).unwrap_or("");
        let Some(link) = self.state.lock().unwrap().links.get(discord).cloned() else {
            return (404, json!({"error": "not_linked"}));
        };
        let feed = self.leaf_feed();
        if feed.is_null() {
            return (503, json!({"error": "no_feed_yet"}));
        }
        let online = self.state.lock().unwrap().players.iter().any(|(u, _)| u == &link.uuid);
        let p = &feed["players"][&link.uuid];
        if p.is_null() {
            return (200, json!({"name": link.name, "uuid": link.uuid, "online": online, "known": false,
                                "week": feed["week"], "shards_per_challenge": feed["shards_per_challenge"]}));
        }
        (
            200,
            json!({"name": link.name, "uuid": link.uuid, "online": online, "known": true, "season": p["season"],
                   "shards": p["shards"], "playtime_min": p["playtime_min"], "challenges": p["challenges"],
                   "week": feed["week"], "shards_per_challenge": feed["shards_per_challenge"]}),
        )
    }

    fn new_code(s: &State) -> String {
        loop {
            let b = random_bytes::<6>();
            let code: String = b
                .iter()
                .map(|x| CODE_ALPHABET[(*x & 31) as usize] as char)
                .collect();
            if !s.codes.contains_key(&code) {
                return code;
            }
        }
    }

    /// `/link` and `/unlink` typed in game (`line` has no slash). `None`: not a bridge command.
    pub fn command(&self, uuid: u128, name: &str, line: &str) -> Option<Tag> {
        let mut words = line.split_whitespace();
        let cmd = words.next()?;
        let uuid = uuid_string(uuid);
        let mut s = self.state.lock().unwrap();
        match cmd {
            "link" => {
                if let Some(d) = Self::discord_of(&s, &uuid) {
                    return Some(reply_tag(
                        &format!("Already linked to Discord account {d}. Use /unlink first to link another."),
                        false,
                    ));
                }
                s.codes.retain(|_, c| c.uuid != uuid && c.expires > Instant::now());
                let code = Self::new_code(&s);
                s.codes.insert(
                    code.clone(),
                    Code { uuid, name: name.to_owned(), expires: Instant::now() + Duration::from_secs(self.config.code_ttl_seconds) },
                );
                Some(reply_tag(
                    &format!(
                        "Your link code is {code}. In Discord run /link {code} within {} minutes (one use).",
                        self.config.code_ttl_seconds.div_ceil(60)
                    ),
                    true,
                ))
            }
            "unlink" => {
                let before = s.links.len();
                s.links.retain(|_, l| l.uuid != uuid);
                s.codes.retain(|_, c| c.uuid != uuid);
                if s.links.len() == before {
                    return Some(reply_tag("Your account is not linked to Discord.", false));
                }
                self.save_links(&s);
                self.push(&mut s, "unlinked", json!({"uuid": uuid, "name": name}));
                Some(reply_tag("Unlinked from Discord.", true))
            }
            _ => None,
        }
    }

    // ---- HTTP API -------------------------------------------------------------------------------------

    fn status(&self) -> Value {
        let s = self.state.lock().unwrap();
        let players: Vec<Value> = s
            .players
            .iter()
            .map(|(u, n)| json!({"uuid": u, "name": n, "discord_id": Self::discord_of(&s, u)}))
            .collect();
        json!({"online": true, "boot": s.boot, "uptime_s": s.started.elapsed().as_secs(),
               "motd": s.motd, "max_players": s.max_players, "players": players,
               "last_event": s.next_id - 1})
    }

    fn events(&self, boot: Option<&str>, after: u64, wait: Duration) -> Value {
        let deadline = Instant::now() + wait;
        let mut s = self.state.lock().unwrap();
        if boot != Some(s.boot.as_str()) {
            return json!({"boot": s.boot, "reset": true, "next": s.next_id - 1, "events": []});
        }
        loop {
            let events: Vec<Value> = s
                .events
                .iter()
                .filter(|e| e["id"].as_u64().unwrap_or(0) > after)
                .take(200)
                .cloned()
                .collect();
            let now = Instant::now();
            if !events.is_empty() || now >= deadline {
                let next = events.last().and_then(|e| e["id"].as_u64()).unwrap_or(after);
                return json!({"boot": s.boot, "reset": false, "next": next, "events": events});
            }
            s = self.wake.wait_timeout(s, deadline - now).unwrap().0;
        }
    }

    fn say(&self, body: &Value) -> (u16, Value) {
        let text = clean_text(body["text"].as_str().unwrap_or(""), MAX_TEXT);
        if text.is_empty() {
            return (400, json!({"error": "empty_text"}));
        }
        let discord = body["discord_id"].as_str().unwrap_or("");
        let linked = self.state.lock().unwrap().links.get(discord).map(|l| l.name.clone());
        let fallback = clean_text(body["name"].as_str().unwrap_or("Discord"), MAX_NAME);
        let name = linked.clone().unwrap_or(if fallback.is_empty() { "Discord".into() } else { fallback });
        let filter = self.filter();
        let mut v = filter.check(&text);
        let nv = filter.check(&name);
        let name = nv.text.clone();
        v.censored.extend(nv.censored.iter().cloned());
        v.blocked.extend(nv.blocked.iter().cloned());
        let hit = json!({"censored": v.censored, "blocked": v.blocked});
        if !v.blocked.is_empty() && body["deny_blocked"].as_bool().unwrap_or(false) {
            return (
                200,
                json!({"delivered": false, "name": name, "linked": linked.is_some(),
                       "text": v.text, "censored": hit["censored"], "blocked": hit["blocked"]}),
            );
        }
        self.state
            .lock()
            .unwrap()
            .inbound
            .push_back(Inbound { name: name.clone(), text: v.text.clone() });
        (
            200,
            json!({"delivered": true, "name": name, "linked": linked.is_some(), "text": v.text,
                   "censored": hit["censored"], "blocked": hit["blocked"]}),
        )
    }

    fn link(&self, body: &Value) -> (u16, Value) {
        let code = body["code"].as_str().unwrap_or("").trim().to_uppercase();
        let discord = body["discord_id"].as_str().unwrap_or("").to_owned();
        if discord.is_empty() || !discord.bytes().all(|b| b.is_ascii_digit()) {
            return (400, json!({"error": "bad_discord_id"}));
        }
        let mut s = self.state.lock().unwrap();
        let Some(c) = s.codes.remove(&code) else {
            return (404, json!({"error": "invalid_or_expired_code"}));
        };
        if c.expires <= Instant::now() {
            return (410, json!({"error": "invalid_or_expired_code"}));
        }
        s.links.retain(|d, l| d != &discord && l.uuid != c.uuid);
        s.links.insert(discord.clone(), Link { uuid: c.uuid.clone(), name: c.name.clone() });
        self.save_links(&s);
        self.push(
            &mut s,
            "linked",
            json!({"uuid": c.uuid, "name": c.name, "discord_id": discord}),
        );
        (200, json!({"ok": true, "uuid": c.uuid, "name": c.name}))
    }

    fn unlink(&self, body: &Value) -> (u16, Value) {
        let discord = body["discord_id"].as_str().unwrap_or("");
        let mut s = self.state.lock().unwrap();
        let Some(l) = s.links.remove(discord) else {
            return (404, json!({"error": "not_linked"}));
        };
        self.save_links(&s);
        self.push(
            &mut s,
            "unlinked",
            json!({"uuid": l.uuid, "name": l.name, "discord_id": discord}),
        );
        (200, json!({"ok": true, "uuid": l.uuid, "name": l.name}))
    }

    /// Routes one authenticated request.
    fn handle(&self, method: &str, path: &str, query: &HashMap<String, String>, body: &Value) -> (u16, Value) {
        match (method, path) {
            ("GET", "/v1/status") => (200, self.status()),
            ("GET", "/v1/events") => {
                let after = query.get("after").and_then(|v| v.parse().ok()).unwrap_or(0);
                let wait = query.get("wait").and_then(|v| v.parse().ok()).unwrap_or(0u64).min(25);
                (200, self.events(query.get("boot").map(String::as_str), after, Duration::from_secs(wait)))
            }
            ("GET", "/v1/leaf/feed") => self.leaf_feed_api(),
            ("GET", "/v1/me") => self.me_api(query),
            ("GET", "/v1/links") => {
                let s = self.state.lock().unwrap();
                (200, json!({"links": s.links}))
            }
            ("GET", "/v1/filter") => {
                let f = self.filter();
                (200, json!({"censor": f.censor_lines, "block": f.block_lines}))
            }
            ("POST", "/v1/filter") => {
                let v = self.filter().check(body["text"].as_str().unwrap_or(""));
                (200, json!({"text": v.text, "censored": v.censored, "blocked": v.blocked}))
            }
            ("POST", "/v1/say") => self.say(body),
            ("POST", "/v1/link") => self.link(body),
            ("POST", "/v1/unlink") => self.unlink(body),
            _ => (404, json!({"error": "not_found"})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge(dir: &Path) -> Bridge {
        let config = Config {
            bind: "127.0.0.1:0".into(),
            secret_file: String::new(),
            censor_file: dir.join("censor.txt").to_string_lossy().into(),
            block_file: dir.join("block.txt").to_string_lossy().into(),
            links_file: dir.join("links.json").to_string_lossy().into(),
            code_ttl_seconds: 600,
            leaf_dir: dir.join("leaf").to_string_lossy().into(),
            usercache_file: dir.join("usercache.json").to_string_lossy().into(),
        };
        Bridge {
            filter: Mutex::new(load_filter(&config)),
            config,
            secret: "x".repeat(32),
            wake: Condvar::new(),
            state: Mutex::new(State {
                boot: "b".into(),
                next_id: 1,
                events: VecDeque::new(),
                players: Vec::new(),
                max_players: 20,
                motd: String::new(),
                started: Instant::now(),
                codes: HashMap::new(),
                links: BTreeMap::new(),
                inbound: VecDeque::new(),
            }),
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("leaf-bridge-{name}-{}", now_ms()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn code_of(b: &Bridge, uuid: &str) -> String {
        b.state.lock().unwrap().codes.iter().find(|(_, c)| c.uuid == uuid).unwrap().0.clone()
    }

    #[test]
    fn announce_event_is_queued() {
        let b = bridge(&tmp("announce"));
        b.announce("leafsmp", "The summer altar is at 1,2,3");
        let s = b.state.lock().unwrap();
        let e = s.events.back().unwrap();
        assert_eq!(e["t"], "announce");
        assert_eq!(e["mod"], "leafsmp");
        assert_eq!(e["message"], "The summer altar is at 1,2,3");
    }

    #[test]
    fn link_code_works_once_and_expires() {
        let b = bridge(&tmp("link"));
        let u = 0x1234u128;
        assert!(b.command(u, "Steve", "link").is_some());
        let code = code_of(&b, &uuid_string(u));
        assert_eq!(code.len(), 6);
        let (st, r) = b.link(&json!({"code": code.to_lowercase(), "discord_id": "42"}));
        assert_eq!(st, 200, "{r}");
        assert_eq!(r["name"], "Steve");
        let (st, _) = b.link(&json!({"code": code, "discord_id": "43"}));
        assert_eq!(st, 404);
        assert_eq!(b.state.lock().unwrap().links["42"].name, "Steve");
        // expiry
        b.command(0x99, "Alex", "link");
        let code = code_of(&b, &uuid_string(0x99));
        b.state.lock().unwrap().codes.get_mut(&code).unwrap().expires = Instant::now() - Duration::from_secs(1);
        assert_eq!(b.link(&json!({"code": code, "discord_id": "44"})).0, 410);
        // persisted
        let saved: BTreeMap<String, Link> =
            serde_json::from_str(&fs::read_to_string(&b.config.links_file).unwrap()).unwrap();
        assert_eq!(saved["42"].uuid, uuid_string(u));
        // unlink from either side
        assert_eq!(b.unlink(&json!({"discord_id": "42"})).0, 200);
        assert_eq!(b.unlink(&json!({"discord_id": "42"})).0, 404);
        b.command(u, "Steve", "link");
        let code = code_of(&b, &uuid_string(u));
        b.link(&json!({"code": code, "discord_id": "42"}));
        assert!(b.command(u, "Steve", "unlink").is_some());
        assert!(b.state.lock().unwrap().links.is_empty());
    }

    #[test]
    fn say_uses_linked_name_and_filters() {
        let b = bridge(&tmp("say"));
        b.command(7, "Steve", "link");
        let code = code_of(&b, &uuid_string(7));
        b.link(&json!({"code": code, "discord_id": "9"}));
        let (_, r) = b.say(&json!({"discord_id": "9", "name": "Disc", "text": "hi  what the fuck\n"}));
        assert_eq!(r["name"], "Steve");
        assert_eq!(r["text"], "hi what the ***");
        let (_, r) = b.say(&json!({"discord_id": "1", "name": "Disc", "text": "class assassin"}));
        assert_eq!(r["name"], "Disc");
        assert_eq!(r["text"], "class assassin");
        let (_, r) = b.say(&json!({"discord_id": "1", "name": "Disc", "text": "nigger", "deny_blocked": true}));
        assert_eq!(r["delivered"], false);
        assert_eq!(b.tick(vec![], 20, "m").len(), 2);
    }

    #[test]
    fn game_chat_is_filtered_and_published() {
        let b = bridge(&tmp("chat"));
        assert_eq!(b.chat(1, "Steve", "fuck class"), "*** class");
        let s = b.state.lock().unwrap();
        let kinds: Vec<_> = s.events.iter().map(|e| e["t"].as_str().unwrap().to_owned()).collect();
        assert_eq!(kinds, ["filter", "chat"]);
    }

    #[test]
    fn events_resume_after_the_cursor() {
        let b = bridge(&tmp("ev"));
        b.joined(1, "Steve");
        b.chat(1, "Steve", "hello");
        let r = b.events(Some("b"), 0, Duration::ZERO);
        assert_eq!(r["events"].as_array().unwrap().len(), 2);
        let r = b.events(Some("b"), 1, Duration::ZERO);
        assert_eq!(r["events"][0]["text"], "hello");
        assert_eq!(b.events(Some("old"), 5, Duration::ZERO)["reset"], true);
    }
}
