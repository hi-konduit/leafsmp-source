//! Leaf audit log, the game's side (`horizon_client_render::audit` does the storing): the
//! hooks that report joins, chat, commands, deaths, kills and container moves, and the `co`
//! command (`lookup`, `rollback`, `restore`, `status`).
use super::{Dim, Game, lan::LanHost};
use horizon_client_render::audit;
use horizon_protocol::packets::play::{self, Clientbound as C};

fn block_pos(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

const HELP: &[&str] = &[
    "Leaf audit log: /co lookup [radius:<n>] [time:<30m|2h|3d|1w>] [user:<name,..>] [action:<a,..>] [block:<id>] [x:<n> y:<n> z:<n>] [dim:<overworld|nether|end>] [limit:<n>] [page:<n>]",
    "  actions: block place break bucket fluid fire explosion container chat command session death kill (or an exact one, e.g. bucket_empty)",
    "  /co rollback <same filters, time: required> - put the old blocks back; /co restore - undo a rollback; /co status",
    "  radius needs a position: in game it is yours, from the console give x:<n> y:<n> z:<n>",
];

impl Game<'_> {
    pub(super) fn audit_joined(&self, host: &LanHost, conn: u32) {
        if let Some(g) = host.hub.guest(conn) {
            audit::joined(conn, &g.name, g.uuid, block_pos(g.position));
        }
    }

    pub(super) fn audit_left(&self, guest: &horizon_client::lan::guest::Guest) {
        audit::left(guest.conn, &guest.left_reason, block_pos(guest.position));
    }

    fn audit_guest_row(&self, host: &LanHost, conn: u32, action: &'static str, text: &str) {
        if !audit::active() {
            return;
        }
        if let Some(g) = host.hub.guest(conn) {
            let dim = audit::dim_index(g.dimension.trim_start_matches("minecraft:"));
            audit::event_for(conn, dim, action, block_pos(g.position), text);
        }
    }

    pub(super) fn audit_chat(&self, host: &LanHost, sender: u128, text: &str) {
        if let Some(g) = host.hub.guests.iter().find(|g| g.uuid == sender) {
            self.audit_guest_row(host, g.conn, "chat", text);
        }
    }

    pub(super) fn audit_command(&self, host: &LanHost, conn: u32, command: &str) {
        // Passwords of login plugins never go in a log.
        let word = command
            .trim_start_matches('/')
            .split(' ')
            .next()
            .unwrap_or("");
        let text = if matches!(word, "login" | "l" | "register" | "reg" | "changepassword") {
            format!("/{word} <hidden>")
        } else {
            format!("/{}", command.trim_start_matches('/'))
        };
        self.audit_guest_row(host, conn, "command", &text);
    }

    pub(super) fn audit_death(&self, host: &LanHost, conn: u32, message: &str) {
        self.audit_guest_row(host, conn, "death", message);
    }

    /// A player's click changed a chest-like container: one row per item whose count changed.
    pub(super) fn audit_container(
        &self,
        conn: u32,
        key: (i32, i32, i32),
        before: &[Option<horizon_client::items::ItemStack>],
        after: &[Option<horizon_client::items::ItemStack>],
    ) {
        if !audit::active() {
            return;
        }
        let mut delta: std::collections::BTreeMap<String, i64> = Default::default();
        for s in before.iter().flatten() {
            *delta.entry(s.item.to_string()).or_default() -= i64::from(s.count);
        }
        for s in after.iter().flatten() {
            *delta.entry(s.item.to_string()).or_default() += i64::from(s.count);
        }
        if delta.values().all(|d| *d == 0) {
            return;
        }
        let container = self.block_name([key.0, key.1, key.2]);
        for (item, d) in delta {
            if d != 0 {
                audit::container(conn, [key.0, key.1, key.2], &container, &item, d);
            }
        }
    }

    /// A mob a player killed.
    pub(super) fn audit_kill(&self, host: Option<&LanHost>, conn: u32, what: &str, at: [f64; 3]) {
        if !audit::active() {
            return;
        }
        let dim = self.dim.audit_index();
        let _ = host;
        audit::event_for(conn, dim, "kill", block_pos(at), what);
    }

    /// `/co ...` for the guest `conn` (their lines go back to them), when they may.
    pub(super) fn guest_audit_command(
        &mut self,
        host: &mut LanHost,
        conn: u32,
        command: &str,
    ) -> bool {
        let line = command.trim_start_matches('/');
        let mut words = line.split_whitespace();
        if !matches!(words.next(), Some("co" | "coreprotect")) {
            return false;
        }
        let words: Vec<&str> = words.collect();
        let Some(g) = host.hub.guest(conn) else {
            return false;
        };
        // Operators only (permission level 2, as game-master commands).
        let lines = if g.permission >= 2 {
            let here = (
                block_pos(g.position),
                audit::dim_index(g.dimension.trim_start_matches("minecraft:")),
            );
            // As the guest, whose level and chunks are in place for it.
            self.as_guest(host, conn, |game| game.co_command(&words, Some(here)))
                .unwrap_or_default()
        } else {
            vec!["You need to be an operator to use /co".to_owned()]
        };
        for l in lines {
            let text = horizon_client::text::Text::literal(l);
            host.hub.send_to(
                conn,
                &C::SystemChat(play::SystemChat {
                    content: horizon_client::lan::data::component_nbt(&text.component()),
                    overlay: false,
                }),
            );
        }
        true
    }

    /// `co <lookup|rollback|restore|status|help> ...`: the lines it prints.
    pub(super) fn co_command(
        &mut self,
        words: &[&str],
        here: Option<([i32; 3], u8)>,
    ) -> Vec<String> {
        if !audit::active() {
            return vec!["the audit log is not running (dedicated servers only)".into()];
        }
        let Some((sub, rest)) = words.split_first() else {
            return HELP.iter().map(|s| (*s).to_owned()).collect();
        };
        match *sub {
            "status" => vec![audit::status()],
            "lookup" | "l" | "search" => {
                match audit::parse_query(rest, here).and_then(|q| audit::lookup(&q)) {
                    Ok(lines) => lines,
                    Err(e) => vec![format!("co lookup: {e}")],
                }
            }
            "rollback" | "rb" | "restore" => {
                let restore = *sub == "restore";
                let q = match audit::parse_query(rest, here) {
                    Ok(q) => q,
                    Err(e) => return vec![format!("co {sub}: {e}")],
                };
                if q.since_ms.is_none() && !restore {
                    return vec!["co rollback needs time:<span> (for example time:30m)".into()];
                }
                if q.users.is_empty() && q.radius.is_none() && q.actions.is_empty() {
                    return vec!["co rollback needs user:, radius: or action: to limit it".into()];
                }
                self.co_rollback(&q, restore)
            }
            _ => HELP.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn co_rollback(&mut self, q: &audit::Query, restore: bool) -> Vec<String> {
        let rows = match audit::rollback_rows(q, restore) {
            Ok(r) => r,
            Err(e) => return vec![format!("co: {e}")],
        };
        let first_dim = self.dim;
        let (mut done, mut other_dim, mut failed, mut unloaded) = (Vec::new(), 0, 0, 0);
        audit::mute(true);
        for r in &rows {
            let want = [Dim::Overworld, Dim::Nether, Dim::End]
                .into_iter()
                .find(|d| audit::dim_name(d.audit_index()) == r.dim);
            let Some(want) = want else {
                other_dim += 1;
                continue;
            };
            if want != self.dim && self.enter_level(None, want).is_err() {
                other_dim += 1;
                continue;
            }
            if !self
                .world
                .chunks
                .contains_key(&(r.pos[0] >> 4, r.pos[2] >> 4))
            {
                unloaded += 1;
                continue;
            }
            let text = if restore { &r.new } else { &r.old };
            let Ok(state) = self.parse_state(text) else {
                failed += 1;
                continue;
            };
            match self.place_state(r.pos, state, false) {
                // Ok(false): the block already is what it should be.
                Ok(_) => done.push(r.id),
                Err(_) => failed += 1,
            }
        }
        let _ = self.enter_level(None, first_dim);
        audit::mute(false);
        let marked = audit::mark_rolled_back(&done, !restore);
        let verb = if restore { "restored" } else { "rolled back" };
        let mut out = Vec::new();
        out.push(format!(
            "co: {verb} {} of {} block changes ({failed} failed, {unloaded} in chunks that are not loaded - stand near them, {other_dim} in another dimension)",
            done.len(),
            rows.len()
        ));
        if let Err(e) = marked {
            out.push(format!("co: could not mark rows: {e}"));
        }
        out
    }
}
