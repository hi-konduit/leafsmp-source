//! Leaf audit log: a CoreProtect-style, permanent record of what happens on the server.
//!
//! Every block write of the world (`World::set`), plus the events the game reports (joins,
//! chat, commands, deaths, container moves, explosions), is queued on a bounded channel and
//! written by ONE background thread to an SQLite database (WAL, batched transactions), so the
//! tick thread only pays an atomic load and a channel push per event, and nothing at all while
//! the log is not started.
//!
//! Attribution: the game tells this module which guest is acting (`set_actor`), so a block
//! write made during a guest's turn belongs to them. Writes with nobody acting (fluid flow,
//! fire, explosions) are classified here, and fluid or fire changes are attributed to the
//! nearest recent player who emptied a bucket or lit a fire close by.
//!
//! Reading: [`lookup`] / [`rollback_rows`] open their own connection; both flush the queue
//! first so they see everything up to now.
use horizon_world::registry::{BlockRegistry, BlockStateId};
use rusqlite::{Connection, OpenFlags, params};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// "Nobody is acting" for [`set_actor`].
pub const NO_ACTOR: u32 = u32::MAX;
/// Events the queue holds before new ones are dropped (and counted).
const QUEUE: usize = 1 << 18;
/// How long the writer waits to gather a batch before it commits.
const BATCH_WINDOW: Duration = Duration::from_millis(250);
/// Largest batch per transaction.
const BATCH_MAX: usize = 4096;
/// A fluid / fire change is attributed to a player who did something this close (blocks)...
const ATTRIBUTION_RADIUS: i64 = 48;
/// ...this recently (ms).
const ATTRIBUTION_WINDOW_MS: i64 = 30 * 60 * 1000;
const ATTRIBUTION_CAP: usize = 2048;

const DIMENSIONS: [&str; 3] = ["overworld", "the_nether", "the_end"];

pub enum Msg {
    Block {
        t: i64,
        dim: u8,
        pos: [i32; 3],
        old: u32,
        new: u32,
        actor: u32,
        /// The explosion that made the write (0: none).
        explosion: u32,
        /// Made by a command (`/fill`, `/setblock`...), not by hand.
        cmd: bool,
    },
    Join {
        t: i64,
        conn: u32,
        name: String,
        uuid: u128,
        dim: u8,
        pos: [i32; 3],
    },
    Leave {
        t: i64,
        conn: u32,
        dim: u8,
        pos: [i32; 3],
        reason: String,
    },
    Row(Row),
    Explosion {
        t: i64,
        id: u32,
        desc: String,
        actor: u32,
        dim: u8,
        pos: [i32; 3],
    },
    /// Commit now and tell the sender.
    Flush(mpsc::Sender<()>),
}

/// A row the game reports whole.
pub struct Row {
    pub t: i64,
    pub actor: u32,
    pub action: &'static str,
    pub dim: u8,
    pub pos: [i32; 3],
    pub old: String,
    pub new: String,
    pub item: String,
    pub amount: i64,
    pub text: String,
}

struct Sink {
    tx: SyncSender<Msg>,
    actor: AtomicU32,
    dim: AtomicU8,
    explosion: AtomicU32,
    next_explosion: AtomicU32,
    in_command: AtomicBool,
    /// The player behind the explosion in progress, and the one the next explosion is
    /// pending for (primed TNT's owner).
    explosion_actor: AtomicU32,
    pending_igniter: AtomicU32,
    pending_label: Mutex<Option<&'static str>>,
    /// Rollback writes are not logged as new events.
    mute: AtomicBool,
    queued: AtomicU64,
    dropped: AtomicU64,
    path: PathBuf,
}

static SINK: OnceLock<Sink> = OnceLock::new();
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Start the log: open (create) the database at `path` and run the writer thread.
pub fn start(path: &Path, registry: &'static BlockRegistry) -> Result<(), String> {
    if SINK.get().is_some() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let conn = open_writer(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let sink = Sink {
        tx,
        actor: AtomicU32::new(NO_ACTOR),
        dim: AtomicU8::new(0),
        explosion: AtomicU32::new(0),
        next_explosion: AtomicU32::new(1),
        in_command: AtomicBool::new(false),
        explosion_actor: AtomicU32::new(NO_ACTOR),
        pending_igniter: AtomicU32::new(NO_ACTOR),
        pending_label: Mutex::new(None),
        mute: AtomicBool::new(false),
        queued: AtomicU64::new(0),
        dropped: AtomicU64::new(0),
        path: path.to_owned(),
    };
    if SINK.set(sink).is_err() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("Leaf audit log".into())
        .spawn(move || Writer::new(conn, registry).run(rx))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn active() -> bool {
    SINK.get().is_some()
}

fn open_writer(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS log (
            id INTEGER PRIMARY KEY,
            time INTEGER NOT NULL,       -- UTC milliseconds
            user TEXT NOT NULL,          -- player, or #water #lava #fire #explosion ... for the world
            uuid TEXT,
            action TEXT NOT NULL,
            dim TEXT NOT NULL,
            x INTEGER NOT NULL, y INTEGER NOT NULL, z INTEGER NOT NULL,
            old TEXT,                    -- block state before (container block for container rows)
            new TEXT,                    -- block state after
            item TEXT,                   -- item of a container move / bucket
            amount INTEGER,              -- container move: + added, - removed
            cause TEXT,                  -- why the world did it (attributed bucket, explosion source...)
            text TEXT,                   -- chat, command, death message, session info
            rolled_back INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS log_time ON log(time);
        CREATE INDEX IF NOT EXISTS log_pos ON log(dim, x, z, y);
        CREATE INDEX IF NOT EXISTS log_user ON log(user COLLATE NOCASE, time);
        CREATE INDEX IF NOT EXISTS log_action ON log(action, time);
        PRAGMA user_version = 1;",
    )?;
    Ok(conn)
}

fn open_reader() -> Result<Connection, String> {
    let sink = SINK.get().ok_or("the audit log is not running")?;
    let conn = Connection::open_with_flags(
        &sink.path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

fn push(msg: Msg) {
    let Some(sink) = SINK.get() else {
        return;
    };
    match sink.tx.try_send(msg) {
        Ok(()) => {
            sink.queued.fetch_add(1, Ordering::Relaxed);
        }
        Err(_) => {
            if sink.dropped.fetch_add(1, Ordering::Relaxed) == 0 {
                log::error!("audit log queue is full; events are being dropped");
            }
        }
    }
}

/// The guest whose turn it is (their connection id), or [`NO_ACTOR`].
pub fn set_actor(conn: u32) {
    if let Some(s) = SINK.get() {
        s.actor.store(conn, Ordering::Relaxed);
    }
}
pub fn actor() -> u32 {
    SINK.get()
        .map_or(NO_ACTOR, |s| s.actor.load(Ordering::Relaxed))
}
/// The dimension the world in play is (0 overworld, 1 nether, 2 end).
pub fn set_dim(dim: u8) {
    if let Some(s) = SINK.get() {
        s.dim.store(dim, Ordering::Relaxed);
    }
}
pub fn dim() -> u8 {
    SINK.get().map_or(0, |s| s.dim.load(Ordering::Relaxed))
}
/// A command is running (its block writes are the command's, not buckets or hands).
pub fn set_command(on: bool) {
    if let Some(s) = SINK.get() {
        s.in_command.store(on, Ordering::Relaxed);
    }
}
/// Suspend (true) / resume block logging, for rollbacks.
pub fn mute(on: bool) {
    if let Some(s) = SINK.get() {
        s.mute.store(on, Ordering::Relaxed);
    }
}

/// `World::set`'s hook.
#[inline]
pub fn block(pos: [i32; 3], old: u32, new: u32) {
    let Some(s) = SINK.get() else {
        return;
    };
    if s.mute.load(Ordering::Relaxed) {
        return;
    }
    push(Msg::Block {
        t: now_ms(),
        dim: s.dim.load(Ordering::Relaxed),
        pos,
        old,
        new,
        actor: s.actor.load(Ordering::Relaxed),
        explosion: s.explosion.load(Ordering::Relaxed),
        cmd: s.in_command.load(Ordering::Relaxed),
    });
}

/// The player a thing made now belongs to: the acting guest, else the one behind the
/// explosion in progress (a TNT chain).
pub fn causer() -> u32 {
    let Some(s) = SINK.get() else {
        return NO_ACTOR;
    };
    let a = s.actor.load(Ordering::Relaxed);
    if a != NO_ACTOR {
        a
    } else if s.explosion.load(Ordering::Relaxed) != 0 {
        s.explosion_actor.load(Ordering::Relaxed)
    } else {
        NO_ACTOR
    }
}
/// The next explosion belongs to `conn` and is called `label` (primed TNT going off).
pub fn igniter(conn: u32, label: &'static str) {
    if let Some(s) = SINK.get() {
        s.pending_igniter.store(conn, Ordering::Relaxed);
        *s.pending_label.lock().unwrap() = Some(label);
    }
}
/// An explosion begins; the block writes until [`end_explosion`] belong to it. `desc` names
/// the source ("tnt", "creeper", "respawn_anchor"...) unless [`igniter`] named it; the
/// player is the igniter, else the acting guest.
pub fn begin_explosion(desc: &str, pos: [i32; 3]) {
    let Some(s) = SINK.get() else {
        return;
    };
    let id = s.next_explosion.fetch_add(1, Ordering::Relaxed).max(1);
    let pending = s.pending_igniter.swap(NO_ACTOR, Ordering::Relaxed);
    let label = s.pending_label.lock().unwrap().take();
    let actor = if pending != NO_ACTOR {
        pending
    } else {
        s.actor.load(Ordering::Relaxed)
    };
    push(Msg::Explosion {
        t: now_ms(),
        id,
        desc: label.unwrap_or(desc).to_owned(),
        actor,
        dim: s.dim.load(Ordering::Relaxed),
        pos,
    });
    s.explosion_actor.store(actor, Ordering::Relaxed);
    s.explosion.store(id, Ordering::Relaxed);
}
pub fn end_explosion() {
    if let Some(s) = SINK.get() {
        s.explosion.store(0, Ordering::Relaxed);
    }
}

pub fn joined(conn: u32, name: &str, uuid: u128, pos: [i32; 3]) {
    if let Some(s) = SINK.get() {
        push(Msg::Join {
            t: now_ms(),
            conn,
            name: name.to_owned(),
            uuid,
            dim: s.dim.load(Ordering::Relaxed),
            pos,
        });
    }
}
pub fn left(conn: u32, reason: &str, pos: [i32; 3]) {
    if let Some(s) = SINK.get() {
        push(Msg::Leave {
            t: now_ms(),
            conn,
            dim: s.dim.load(Ordering::Relaxed),
            pos,
            reason: reason.to_owned(),
        });
    }
}

/// A row for `conn` (chat, command, death...) in dimension `dim`.
pub fn event_for(conn: u32, dim: u8, action: &'static str, pos: [i32; 3], text: &str) {
    if SINK.get().is_none() {
        return;
    }
    push(Msg::Row(Row {
        t: now_ms(),
        actor: conn,
        action,
        dim,
        pos,
        old: String::new(),
        new: String::new(),
        item: String::new(),
        amount: 0,
        text: text.to_owned(),
    }));
}
/// A container move: `amount` > 0 added, < 0 removed.
pub fn container(conn: u32, pos: [i32; 3], container: &str, item: &str, amount: i64) {
    let Some(s) = SINK.get() else {
        return;
    };
    push(Msg::Row(Row {
        t: now_ms(),
        actor: conn,
        action: if amount > 0 {
            "container_add"
        } else {
            "container_remove"
        },
        dim: s.dim.load(Ordering::Relaxed),
        pos,
        old: container.to_owned(),
        new: String::new(),
        item: item.to_owned(),
        amount,
        text: String::new(),
    }));
}

/// Wait (a moment) until everything queued so far is committed.
pub fn flush() {
    let Some(s) = SINK.get() else {
        return;
    };
    let (tx, rx) = mpsc::channel();
    if s.tx.send(Msg::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(5));
    }
}

pub fn status() -> String {
    let Some(s) = SINK.get() else {
        return "audit log: off".into();
    };
    flush();
    let rows = open_reader()
        .and_then(|c| {
            c.query_row("SELECT COUNT(*) FROM log", [], |r| r.get::<_, i64>(0))
                .map_err(|e| e.to_string())
        })
        .unwrap_or(-1);
    let size = std::fs::metadata(&s.path).map_or(0, |m| m.len());
    let err = LAST_ERROR.lock().unwrap().clone();
    format!(
        "audit log: {} rows, {:.1} MB, {} queued, {} dropped{}  ({})",
        rows,
        size as f64 / 1e6,
        s.queued.load(Ordering::Relaxed),
        s.dropped.load(Ordering::Relaxed),
        err.map(|e| format!(", last error: {e}"))
            .unwrap_or_default(),
        s.path.display()
    )
}

// ---------------------------------------------------------------------------------------
// The writer.
// ---------------------------------------------------------------------------------------

/// Something a player did that a later fluid / fire change can come from.
struct Attr {
    kind: Kind,
    dim: u8,
    pos: [i32; 3],
    t: i64,
    user: String,
    uuid: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Water,
    Lava,
    Fire,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Air,
    Water,
    Lava,
    Fire,
    /// What flowing water / lava turns into: cobblestone, stone, obsidian, basalt, concrete.
    Formed,
    Other,
}

type Explosions = HashMap<u32, (String, u32)>;

struct Writer {
    conn: Connection,
    registry: &'static BlockRegistry,
    players: HashMap<u32, (String, String)>,
    attrs: VecDeque<Attr>,
    explosions: Explosions,
    classes: HashMap<u32, Class>,
    /// Container moves, netted per (player, container, item) until a few seconds pass quietly
    /// (picking a stack up and putting some back is one row for what actually moved).
    pending: HashMap<PendingKey, Pending>,
}
type PendingKey = (u32, u8, [i32; 3], String);
struct Pending {
    amount: i64,
    last: i64,
    container: String,
}
const CONTAINER_QUIET_MS: i64 = 3000;

struct Out<'a> {
    t: i64,
    user: &'a str,
    uuid: Option<&'a str>,
    action: &'a str,
    dim: u8,
    pos: [i32; 3],
    old: Option<&'a str>,
    new: Option<&'a str>,
    item: Option<&'a str>,
    amount: Option<i64>,
    cause: Option<&'a str>,
    text: Option<&'a str>,
}

fn insert(tx: &Connection, o: &Out) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO log(time,user,uuid,action,dim,x,y,z,old,new,item,amount,cause,text)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
    )?
    .execute(params![
        o.t,
        o.user,
        o.uuid,
        o.action,
        DIMENSIONS
            .get(o.dim as usize)
            .copied()
            .unwrap_or("overworld"),
        o.pos[0],
        o.pos[1],
        o.pos[2],
        o.old,
        o.new,
        o.item,
        o.amount,
        o.cause,
        o.text
    ])?;
    Ok(())
}

fn state_string(registry: &BlockRegistry, id: u32) -> String {
    let Some(s) = registry.state(BlockStateId(id)) else {
        return "minecraft:air".into();
    };
    if s.properties.is_empty() {
        return s.name.clone();
    }
    let props: Vec<String> = s
        .properties
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    format!("{}[{}]", s.name, props.join(","))
}

fn class(registry: &BlockRegistry, classes: &mut HashMap<u32, Class>, id: u32) -> Class {
    *classes.entry(id).or_insert_with(|| {
        match registry.state(BlockStateId(id)).map(|s| s.name.as_str()) {
            Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air") | None => {
                Class::Air
            }
            Some("minecraft:water") => Class::Water,
            Some("minecraft:lava") => Class::Lava,
            Some("minecraft:fire" | "minecraft:soul_fire") => Class::Fire,
            Some(
                "minecraft:cobblestone"
                | "minecraft:stone"
                | "minecraft:obsidian"
                | "minecraft:basalt",
            ) => Class::Formed,
            Some(n) if n.ends_with("_concrete") => Class::Formed,
            _ => Class::Other,
        }
    })
}

/// The player a fluid / fire change at `pos` most plausibly comes from: the nearest recent
/// bucket / ignition of the same kind.
fn attribute(
    attrs: &mut VecDeque<Attr>,
    kind: Kind,
    dim: u8,
    pos: [i32; 3],
    t: i64,
) -> Option<usize> {
    let mut best: Option<(i64, usize)> = None;
    for (i, a) in attrs.iter().enumerate() {
        if a.dim != dim || a.kind != kind || t - a.t > ATTRIBUTION_WINDOW_MS {
            continue;
        }
        let d = (0..3)
            .map(|k| (i64::from(a.pos[k]) - i64::from(pos[k])).abs())
            .max()
            .unwrap_or(0);
        if d <= ATTRIBUTION_RADIUS && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

fn remember(attrs: &mut VecDeque<Attr>, a: Attr) {
    if let Some(e) = attrs
        .iter_mut()
        .find(|e| e.kind == a.kind && e.dim == a.dim && e.user == a.user && e.pos == a.pos)
    {
        e.t = a.t;
        return;
    }
    attrs.push_back(a);
    if attrs.len() > ATTRIBUTION_CAP {
        attrs.pop_front();
    }
}

impl Writer {
    fn new(conn: Connection, registry: &'static BlockRegistry) -> Self {
        Self {
            conn,
            registry,
            players: HashMap::new(),
            attrs: VecDeque::new(),
            explosions: HashMap::new(),
            classes: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    /// Write the container moves nobody has touched for a while (all, when `all`).
    fn drain_pending(
        tx: &Connection,
        players: &HashMap<u32, (String, String)>,
        pending: &mut HashMap<PendingKey, Pending>,
        all: bool,
    ) {
        let now = now_ms();
        let due: Vec<PendingKey> = pending
            .iter()
            .filter(|(_, p)| all || now - p.last >= CONTAINER_QUIET_MS)
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            let Some(p) = pending.remove(&key) else {
                continue;
            };
            if p.amount == 0 {
                continue;
            }
            let (name, uuid) = players
                .get(&key.0)
                .cloned()
                .unwrap_or_else(|| ("#world".into(), String::new()));
            let r = insert(
                tx,
                &Out {
                    t: p.last,
                    user: &name,
                    uuid: (!uuid.is_empty()).then_some(uuid.as_str()),
                    action: if p.amount > 0 {
                        "container_add"
                    } else {
                        "container_remove"
                    },
                    dim: key.1,
                    pos: key.2,
                    old: Some(&p.container),
                    new: None,
                    item: Some(&key.3),
                    amount: Some(p.amount),
                    cause: None,
                    text: None,
                },
            );
            if let Err(e) = r {
                *LAST_ERROR.lock().unwrap() = Some(e.to_string());
            }
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Msg>) {
        loop {
            let first = if self.pending.is_empty() {
                match rx.recv() {
                    Ok(m) => m,
                    Err(_) => return,
                }
            } else {
                match rx.recv_timeout(Duration::from_millis(1000)) {
                    Ok(m) => m,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Ok(tx) = self.conn.unchecked_transaction() {
                            Self::drain_pending(&tx, &self.players, &mut self.pending, false);
                            let _ = tx.commit();
                        }
                        continue;
                    }
                    Err(_) => return,
                }
            };
            let deadline = std::time::Instant::now() + BATCH_WINDOW;
            let mut acks = Vec::new();
            let tx = match self.conn.unchecked_transaction() {
                Ok(tx) => tx,
                Err(e) => {
                    *LAST_ERROR.lock().unwrap() = Some(e.to_string());
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            let mut n = 0;
            let mut msg = Some(first);
            while let Some(m) = msg.take() {
                let flush = matches!(m, Msg::Flush(_));
                if matches!(m, Msg::Leave { .. }) {
                    // Their container moves are written while their name is still known.
                    Self::drain_pending(&tx, &self.players, &mut self.pending, true);
                }
                if let Msg::Flush(ack) = m {
                    acks.push(ack);
                } else if let Msg::Row(r) = &m
                    && r.action.starts_with("container_")
                {
                    let key = (r.actor, r.dim, r.pos, r.item.clone());
                    let p = self.pending.entry(key).or_insert(Pending {
                        amount: 0,
                        last: r.t,
                        container: r.old.clone(),
                    });
                    p.amount += r.amount;
                    p.last = r.t;
                } else if let Err(e) = handle(
                    &tx,
                    self.registry,
                    &mut self.players,
                    &mut self.attrs,
                    &mut self.explosions,
                    &mut self.classes,
                    m,
                ) {
                    *LAST_ERROR.lock().unwrap() = Some(e.to_string());
                }
                n += 1;
                if flush || n >= BATCH_MAX {
                    break;
                }
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                msg = rx.recv_timeout(left).ok();
            }
            Self::drain_pending(&tx, &self.players, &mut self.pending, !acks.is_empty());
            if let Err(e) = tx.commit() {
                *LAST_ERROR.lock().unwrap() = Some(e.to_string());
            }
            for ack in acks {
                let _ = ack.send(());
            }
        }
    }
}

fn handle(
    tx: &Connection,
    registry: &'static BlockRegistry,
    players: &mut HashMap<u32, (String, String)>,
    attrs: &mut VecDeque<Attr>,
    explosions: &mut Explosions,
    classes: &mut HashMap<u32, Class>,
    m: Msg,
) -> rusqlite::Result<()> {
    match m {
        Msg::Join {
            t,
            conn,
            name,
            uuid,
            dim,
            pos,
        } => {
            let uuid = format!("{uuid:032x}");
            players.insert(conn, (name.clone(), uuid.clone()));
            insert(
                tx,
                &Out {
                    t,
                    user: &name,
                    uuid: Some(&uuid),
                    action: "session_join",
                    dim,
                    pos,
                    old: None,
                    new: None,
                    item: None,
                    amount: None,
                    cause: None,
                    text: Some("joined"),
                },
            )
        }
        Msg::Leave {
            t,
            conn,
            dim,
            pos,
            reason,
        } => {
            let (name, uuid) = players
                .remove(&conn)
                .unwrap_or_else(|| ("?".into(), String::new()));
            insert(
                tx,
                &Out {
                    t,
                    user: &name,
                    uuid: Some(&uuid),
                    action: "session_leave",
                    dim,
                    pos,
                    old: None,
                    new: None,
                    item: None,
                    amount: None,
                    cause: None,
                    text: Some(&reason),
                },
            )
        }
        Msg::Explosion {
            t,
            id,
            desc,
            actor,
            dim,
            pos,
        } => {
            explosions.insert(id, (desc.clone(), actor));
            if explosions.len() > 256 {
                explosions.retain(|k, _| *k + 128 >= id);
            }
            let (name, uuid) = players
                .get(&actor)
                .cloned()
                .unwrap_or_else(|| ("#explosion".into(), String::new()));
            insert(
                tx,
                &Out {
                    t,
                    user: &name,
                    uuid: (!uuid.is_empty()).then_some(uuid.as_str()),
                    action: "explosion",
                    dim,
                    pos,
                    old: None,
                    new: None,
                    item: None,
                    amount: None,
                    cause: Some(&desc),
                    text: None,
                },
            )
        }
        Msg::Row(r) => {
            let (name, uuid) = players
                .get(&r.actor)
                .cloned()
                .unwrap_or_else(|| ("#world".into(), String::new()));
            fn opt(s: &str) -> Option<&str> {
                (!s.is_empty()).then_some(s)
            }
            insert(
                tx,
                &Out {
                    t: r.t,
                    user: &name,
                    uuid: (!uuid.is_empty()).then_some(uuid.as_str()),
                    action: r.action,
                    dim: r.dim,
                    pos: r.pos,
                    old: opt(&r.old),
                    new: opt(&r.new),
                    item: opt(&r.item),
                    amount: (r.amount != 0).then_some(r.amount),
                    cause: None,
                    text: opt(&r.text),
                },
            )
        }
        Msg::Flush(_) => Ok(()),
        Msg::Block {
            t,
            dim,
            pos,
            old,
            new,
            actor,
            explosion,
            cmd,
        } => {
            let oc = class(registry, classes, old);
            let nc = class(registry, classes, new);
            // A command's write (`/fill`, `/setblock`): who ran it, plainly.
            if cmd && explosion == 0 {
                let (name, uuid) = players
                    .get(&actor)
                    .cloned()
                    .unwrap_or_else(|| ("#console".into(), String::new()));
                let action = match (oc, nc) {
                    (_, Class::Air) => "block_break",
                    (Class::Air, _) => "block_place",
                    _ => "block_change",
                };
                let (o, n) = (state_string(registry, old), state_string(registry, new));
                return insert(
                    tx,
                    &Out {
                        t,
                        user: &name,
                        uuid: (!uuid.is_empty()).then_some(uuid.as_str()),
                        action,
                        dim,
                        pos,
                        old: Some(&o),
                        new: Some(&n),
                        item: None,
                        amount: None,
                        cause: Some("command"),
                        text: None,
                    },
                );
            }
            // A player's own write.
            if let Some((name, uuid)) = players.get(&actor).cloned() {
                let (action, item): (&str, Option<&str>) = match (oc, nc) {
                    (_, Class::Water) if oc != Class::Water => ("bucket_empty", Some("water")),
                    (_, Class::Lava) if oc != Class::Lava => ("bucket_empty", Some("lava")),
                    (Class::Water, Class::Air) => ("bucket_fill", Some("water")),
                    (Class::Lava, Class::Air) => ("bucket_fill", Some("lava")),
                    (_, Class::Fire) if oc != Class::Fire => ("ignite", None),
                    (_, Class::Air) => ("block_break", None),
                    (Class::Air, _) => ("block_place", None),
                    _ => ("block_change", None),
                };
                let kind = match (nc, action) {
                    (Class::Water, "bucket_empty") => Some(Kind::Water),
                    (Class::Lava, "bucket_empty") => Some(Kind::Lava),
                    (Class::Fire, "ignite") => Some(Kind::Fire),
                    _ => None,
                };
                if let Some(kind) = kind {
                    remember(
                        attrs,
                        Attr {
                            kind,
                            dim,
                            pos,
                            t,
                            user: name.clone(),
                            uuid: uuid.clone(),
                        },
                    );
                }
                let (o, n) = (state_string(registry, old), state_string(registry, new));
                return insert(
                    tx,
                    &Out {
                        t,
                        user: &name,
                        uuid: Some(&uuid),
                        action,
                        dim,
                        pos,
                        old: Some(&o),
                        new: Some(&n),
                        item,
                        amount: None,
                        cause: None,
                        text: None,
                    },
                );
            }
            // An explosion's write.
            if explosion != 0 {
                let (desc, actor) = explosions
                    .get(&explosion)
                    .cloned()
                    .unwrap_or_else(|| ("explosion".into(), NO_ACTOR));
                let (name, uuid) = players
                    .get(&actor)
                    .cloned()
                    .unwrap_or_else(|| ("#explosion".into(), String::new()));
                let (o, n) = (state_string(registry, old), state_string(registry, new));
                return insert(
                    tx,
                    &Out {
                        t,
                        user: &name,
                        uuid: (!uuid.is_empty()).then_some(uuid.as_str()),
                        action: "explosion_block",
                        dim,
                        pos,
                        old: Some(&o),
                        new: Some(&n),
                        item: None,
                        amount: None,
                        cause: Some(&desc),
                        text: None,
                    },
                );
            }
            // The world's own writes: only the ones that matter for an investigation.
            let (action, kind) = match (oc, nc) {
                (Class::Water, Class::Formed) => ("fluid_form", Kind::Water),
                (Class::Lava, Class::Formed) => ("fluid_form", Kind::Lava),
                (o, Class::Lava) if o != Class::Lava => ("lava_flow", Kind::Lava),
                (o, Class::Water) if o != Class::Water => ("water_flow", Kind::Water),
                (Class::Air, Class::Fire) => ("fire_spread", Kind::Fire),
                (o, Class::Fire) if o != Class::Fire => ("fire_burn", Kind::Fire),
                _ => return Ok(()),
            };
            // A form (cobblestone where water met lava) is the work of whichever fluid a
            // player's bucket put nearby.
            let hit = attribute(attrs, kind, dim, pos, t).or_else(|| {
                (action == "fluid_form")
                    .then(|| {
                        let other = if kind == Kind::Water {
                            Kind::Lava
                        } else {
                            Kind::Water
                        };
                        attribute(attrs, other, dim, pos, t)
                    })
                    .flatten()
            });
            // Water nobody's bucket made flow is the ocean at work.
            if action == "water_flow" && hit.is_none() {
                return Ok(());
            }
            let (name, uuid, cause) = match hit {
                Some(i) => {
                    let a = &attrs[i];
                    (
                        a.user.clone(),
                        Some(a.uuid.clone()),
                        format!("{:?} from {}'s bucket/fire", a.kind, a.user).to_lowercase(),
                    )
                }
                None => (
                    format!(
                        "#{}",
                        match kind {
                            Kind::Water => "water",
                            Kind::Lava => "lava",
                            Kind::Fire => "fire",
                        }
                    ),
                    None,
                    "world".into(),
                ),
            };
            // The flow's new front carries its player on.
            if let Some(i) = hit
                && matches!(action, "lava_flow" | "water_flow" | "fire_spread")
            {
                let a = &attrs[i];
                let carry = Attr {
                    kind,
                    dim,
                    pos,
                    t,
                    user: a.user.clone(),
                    uuid: a.uuid.clone(),
                };
                remember(attrs, carry);
            }
            let (o, n) = (state_string(registry, old), state_string(registry, new));
            insert(
                tx,
                &Out {
                    t,
                    user: &name,
                    uuid: uuid.as_deref(),
                    action,
                    dim,
                    pos,
                    old: Some(&o),
                    new: Some(&n),
                    item: None,
                    amount: None,
                    cause: Some(&cause),
                    text: None,
                },
            )
        }
    }
}

// ---------------------------------------------------------------------------------------
// Lookup / rollback.
// ---------------------------------------------------------------------------------------

#[derive(Default, Debug)]
pub struct Query {
    pub users: Vec<String>,
    pub actions: Vec<String>,
    pub since_ms: Option<i64>,
    pub radius: Option<i64>,
    pub center: Option<[i32; 3]>,
    pub dim: Option<String>,
    pub block: Option<String>,
    pub limit: i64,
    pub page: i64,
}

/// `3d12h`, `90m`, `1w`, `45s`, `2h30m` -> milliseconds.
pub fn parse_duration(s: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let v: f64 = num.parse().ok()?;
            num.clear();
            let unit = match c.to_ascii_lowercase() {
                's' => 1_000.0,
                'm' => 60_000.0,
                'h' => 3_600_000.0,
                'd' => 86_400_000.0,
                'w' => 604_800_000.0,
                _ => return None,
            };
            total += (v * unit) as i64;
        }
    }
    if !num.is_empty() {
        return None;
    }
    (total > 0).then_some(total)
}

/// Parse `key:value` words (`radius:20 time:2h user:Steve action:block x:1 y:2 z:3 ...`).
/// `here` is the caller's position and dimension (in-game), the centre of `radius`.
pub fn parse_query(words: &[&str], here: Option<([i32; 3], u8)>) -> Result<Query, String> {
    let mut q = Query {
        limit: 30,
        page: 1,
        ..Default::default()
    };
    let (mut cx, mut cy, mut cz) = (None, None, None);
    for w in words {
        let (k, v) = w
            .split_once(':')
            .or_else(|| w.split_once('='))
            .ok_or_else(|| format!("expected key:value, got '{w}'"))?;
        match k.to_ascii_lowercase().as_str() {
            "user" | "u" => q.users.extend(v.split(',').map(str::to_owned)),
            "action" | "a" => q
                .actions
                .extend(v.split(',').map(|s| s.to_ascii_lowercase())),
            "time" | "t" => {
                q.since_ms = Some(
                    now_ms()
                        - parse_duration(v)
                            .ok_or_else(|| format!("bad time '{v}' (try 30m, 2h, 3d, 1w)"))?,
                )
            }
            "radius" | "r" => {
                q.radius = Some(
                    v.parse::<i64>()
                        .ok()
                        .filter(|r| *r >= 0)
                        .ok_or_else(|| format!("bad radius '{v}'"))?,
                )
            }
            "x" => cx = Some(v.parse::<i32>().map_err(|_| format!("bad x '{v}'"))?),
            "y" => cy = Some(v.parse::<i32>().map_err(|_| format!("bad y '{v}'"))?),
            "z" => cz = Some(v.parse::<i32>().map_err(|_| format!("bad z '{v}'"))?),
            "dim" | "dimension" | "world" => {
                let d = v.trim_start_matches("minecraft:").to_ascii_lowercase();
                q.dim = Some(
                    match d.as_str() {
                        "overworld" => "overworld",
                        "nether" | "the_nether" => "the_nether",
                        "end" | "the_end" => "the_end",
                        _ => return Err(format!("unknown dimension '{v}'")),
                    }
                    .into(),
                );
            }
            "block" | "b" | "item" => q.block = Some(v.to_ascii_lowercase()),
            "limit" | "n" => {
                q.limit = v
                    .parse::<i64>()
                    .ok()
                    .filter(|n| (1..=500).contains(n))
                    .ok_or("limit is 1-500")?
            }
            "page" | "p" => {
                q.page = v
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or("bad page")?
            }
            _ => return Err(format!("unknown filter '{k}'")),
        }
    }
    if cx.is_some() || cy.is_some() || cz.is_some() {
        let base = here.map_or([0, 0, 0], |h| h.0);
        q.center = Some([
            cx.unwrap_or(base[0]),
            cy.unwrap_or(base[1]),
            cz.unwrap_or(base[2]),
        ]);
    }
    if q.radius.is_some() && q.center.is_none() {
        match here {
            Some((pos, dim)) => {
                q.center = Some(pos);
                q.dim
                    .get_or_insert_with(|| DIMENSIONS[dim as usize % 3].to_owned());
            }
            None => {
                return Err(
                    "radius needs a place: give x:<n> y:<n> z:<n> (the console has no position)"
                        .into(),
                );
            }
        }
    }
    if q.center.is_some() && q.radius.is_none() {
        q.radius = Some(0);
    }
    Ok(q)
}

/// The actions each name stands for.
fn action_names(a: &str) -> Vec<String> {
    let s = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
    match a {
        "block" | "blocks" => s(&[
            "block_place",
            "block_break",
            "block_change",
            "explosion_block",
        ]),
        "place" | "placed" => s(&["block_place", "bucket_empty", "ignite"]),
        "break" | "broken" | "remove" => s(&["block_break", "bucket_fill"]),
        "bucket" | "buckets" => s(&["bucket_empty", "bucket_fill"]),
        "fluid" | "flow" | "liquid" => s(&[
            "lava_flow",
            "water_flow",
            "fluid_form",
            "bucket_empty",
            "bucket_fill",
        ]),
        "fire" => s(&["ignite", "fire_spread", "fire_burn"]),
        "explosion" | "explosions" | "tnt" => s(&["explosion", "explosion_block"]),
        "container" | "containers" | "chest" | "item" | "items" => {
            s(&["container_add", "container_remove"])
        }
        "session" | "join" | "leave" | "sessions" => s(&["session_join", "session_leave"]),
        "kill" | "kills" | "death" | "deaths" => s(&["death", "kill"]),
        "chat" => s(&["chat"]),
        "command" | "commands" | "cmd" => s(&["command"]),
        other => vec![other.to_owned()],
    }
}

fn where_clause(q: &Query) -> (String, Vec<rusqlite::types::Value>) {
    use rusqlite::types::Value as V;
    let mut parts = vec!["1=1".to_owned()];
    let mut args: Vec<V> = Vec::new();
    if !q.users.is_empty() {
        let marks = vec!["?"; q.users.len()].join(",");
        parts.push(format!("user COLLATE NOCASE IN ({marks})"));
        args.extend(q.users.iter().cloned().map(V::Text));
    }
    if !q.actions.is_empty() {
        let names: Vec<String> = q.actions.iter().flat_map(|a| action_names(a)).collect();
        parts.push(format!("action IN ({})", vec!["?"; names.len()].join(",")));
        args.extend(names.into_iter().map(V::Text));
    }
    if let Some(t) = q.since_ms {
        parts.push("time >= ?".into());
        args.push(V::Integer(t));
    }
    if let Some(d) = &q.dim {
        parts.push("dim = ?".into());
        args.push(V::Text(d.clone()));
    }
    if let (Some(c), Some(r)) = (q.center, q.radius) {
        parts.push("x BETWEEN ? AND ? AND y BETWEEN ? AND ? AND z BETWEEN ? AND ?".into());
        for k in 0..3 {
            args.push(V::Integer(i64::from(c[k]) - r));
            args.push(V::Integer(i64::from(c[k]) + r));
        }
    }
    if let Some(b) = &q.block {
        parts.push("(lower(old) LIKE ? OR lower(new) LIKE ? OR lower(item) LIKE ?)".into());
        let like = format!("%{b}%");
        for _ in 0..3 {
            args.push(V::Text(like.clone()));
        }
    }
    (parts.join(" AND "), args)
}

fn ago(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        0..=89 => format!("{s}s"),
        90..=5399 => format!("{:.1}m", s as f64 / 60.0),
        5400..=129_599 => format!("{:.1}h", s as f64 / 3600.0),
        _ => format!("{:.1}d", s as f64 / 86400.0),
    }
}

fn utc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn short(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// The lines `co lookup` prints: a header, then the rows newest first.
pub fn lookup(q: &Query) -> Result<Vec<String>, String> {
    flush();
    let conn = open_reader()?;
    let (w, args) = where_clause(q);
    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM log WHERE {w}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let mut args = args;
    args.push(rusqlite::types::Value::Integer(q.limit));
    args.push(rusqlite::types::Value::Integer((q.page - 1) * q.limit));
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id,time,user,action,dim,x,y,z,old,new,item,amount,cause,text,rolled_back
             FROM log WHERE {w} ORDER BY time DESC, id DESC LIMIT ? OFFSET ?"
        ))
        .map_err(|e| e.to_string())?;
    let now = now_ms();
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            let g = |i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            let (t, user, action, dim): (i64, String, String, String) =
                (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
            let (x, y, z): (i32, i32, i32) = (r.get(5)?, r.get(6)?, r.get(7)?);
            let (old, new, item, cause, text) = (g(8)?, g(9)?, g(10)?, g(12)?, g(13)?);
            let amount: Option<i64> = r.get(11)?;
            let rb: i64 = r.get(14)?;
            let detail = match action.as_str() {
                "container_add" | "container_remove" => {
                    format!(
                        "{} x{} ({})",
                        short(&item),
                        amount.unwrap_or(0).abs(),
                        short(&old)
                    )
                }
                "chat" | "command" | "death" | "kill" | "session_join" | "session_leave" => text,
                "bucket_empty" | "bucket_fill" => {
                    format!("{item} ({} -> {})", short(&old), short(&new))
                }
                _ if !old.is_empty() || !new.is_empty() => {
                    let mut d = format!("{} -> {}", short(&old), short(&new));
                    if !cause.is_empty() && cause != "world" {
                        d.push_str(&format!(" [{cause}]"));
                    }
                    d
                }
                _ => cause,
            };
            Ok(format!(
                "{} ({} ago) {user} {action} {dim} {x},{y},{z}: {detail}{}",
                utc(t),
                ago(now - t),
                if rb != 0 { " (rolled back)" } else { "" }
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let pages = (total + q.limit - 1) / q.limit.max(1);
    let mut out = vec![format!(
        "--- audit lookup: {total} rows, page {}/{} ---",
        q.page,
        pages.max(1)
    )];
    out.extend(rows);
    if total == 0 {
        out.push("no matching rows".into());
    }
    Ok(out)
}

pub struct RollbackRow {
    pub id: i64,
    pub dim: String,
    pub pos: [i32; 3],
    pub old: String,
    pub new: String,
}

/// Block rows matching `q` that can be reverted: newest first for a rollback (not yet rolled
/// back), oldest first for a restore (rolled back ones).
pub fn rollback_rows(q: &Query, restore: bool) -> Result<Vec<RollbackRow>, String> {
    flush();
    let conn = open_reader()?;
    let (w, args) = where_clause(q);
    let order = if restore { "ASC" } else { "DESC" };
    let sql = format!(
        "SELECT id,dim,x,y,z,old,new FROM log WHERE {w} AND old IS NOT NULL AND new IS NOT NULL
           AND action NOT IN ('container_add','container_remove')
           AND rolled_back = {} ORDER BY time {order}, id {order}",
        i32::from(restore),
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
        Ok(RollbackRow {
            id: r.get(0)?,
            dim: r.get(1)?,
            pos: [r.get(2)?, r.get(3)?, r.get(4)?],
            old: r.get(5)?,
            new: r.get(6)?,
        })
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| e.to_string())
}

pub fn mark_rolled_back(ids: &[i64], rolled_back: bool) -> Result<(), String> {
    let conn = open_reader()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for id in ids {
        tx.execute(
            "UPDATE log SET rolled_back = ?1 WHERE id = ?2",
            params![i32::from(rolled_back), id],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn dim_index(name: &str) -> u8 {
    DIMENSIONS.iter().position(|d| *d == name).unwrap_or(0) as u8
}
pub fn dim_name(dim: u8) -> &'static str {
    DIMENSIONS[dim as usize % 3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("90s"), Some(90_000));
        assert_eq!(parse_duration("1d2h"), Some(93_600_000));
        assert_eq!(parse_duration("2w"), Some(1_209_600_000));
        assert_eq!(parse_duration("5"), None);
        assert_eq!(parse_duration("x"), None);
    }

    #[test]
    fn queries_parse() {
        let q = parse_query(
            &["radius:20", "time:2h", "user:Steve,Alex", "action:bucket"],
            Some(([1, 2, 3], 1)),
        )
        .unwrap();
        assert_eq!(q.radius, Some(20));
        assert_eq!(q.center, Some([1, 2, 3]));
        assert_eq!(q.dim.as_deref(), Some("the_nether"));
        assert_eq!(q.users, ["Steve", "Alex"]);
        assert!(parse_query(&["radius:5"], None).is_err());
        assert!(parse_query(&["radius:5", "x:1", "y:2", "z:3"], None).is_ok());
        assert!(parse_query(&["bogus:1"], None).is_err());
    }
}
