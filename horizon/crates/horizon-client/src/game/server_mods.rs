//! Server mods in the game (`docs/mods.md`, "Server mods"): the game that
//! simulates the world (in-frame single player, the server thread, a LAN
//! host, the dedicated server) runs them. At the end of each tick it tells
//! them who joined and left, then what players said, broke and placed since
//! the last one, then ticks them; a player's command reaches them at once.
//! Their lines go to the players they name. With no server mod on, each hook
//! here is one check.
use super::{Game, lan::LanHost};
#[cfg(not(feature = "mods"))]
use horizon_world::registry::BlockStateId;

/// Who did something a server mod hears about, resolved at the tick's end.
#[cfg_attr(not(feature = "mods"), allow(dead_code))]
pub(super) enum Who {
    /// The window's own player, in-frame.
    Local,
    /// A connection's player (the server thread's owner is one).
    Conn(u32),
    Uuid(u128),
}

/// What players did during a tick, for the server mods at its end.
#[cfg_attr(not(feature = "mods"), allow(dead_code))]
pub(super) enum ModEvent {
    #[cfg(feature = "mods")]
    Died(horizon_mods::ServerPlayer, Option<horizon_mods::Killer>),
    #[cfg(feature = "mods")]
    Respawned(horizon_mods::ServerPlayer),
    #[cfg(feature = "mods")]
    Sneak(horizon_mods::ServerPlayer, bool),
    #[cfg(feature = "mods")]
    Consumed(horizon_mods::ServerPlayer, String),
    #[cfg(feature = "mods")]
    MobKilled(horizon_mods::ServerPlayer, String),
    #[cfg(feature = "mods")]
    FishCaught(horizon_mods::ServerPlayer, String),
    Chat(Who, String),
    Block {
        who: Who,
        pos: [i32; 3],
        state: String,
        placed: bool,
    },
    #[cfg(feature = "mods")]
    ItemRemoved {
        stack: String,
        pos: [i32; 3],
        reason: &'static str,
    },
}

#[cfg(not(feature = "mods"))]
impl Game<'_> {
    pub(super) fn mod_guest_died(&mut self, _host: &LanHost, _conn: u32) {}
    pub(super) fn mod_guest_combat_logged(&mut self, _g: &mut horizon_client::lan::guest::Guest) {}
    pub(super) fn mod_guest_respawned(&mut self, _host: &LanHost, _conn: u32) {}
    pub(super) fn mod_guest_sneak(&mut self, _host: &LanHost, _conn: u32, _sneak: bool) {}
    pub(super) fn mod_consumed(&mut self, _stack: &horizon_client::items::ItemStack) {}
    pub(super) fn mod_mob_killed(&mut self, _kind: &str) {}
    pub(super) fn mod_fish_caught(&mut self, _item: &str) {}
    pub(super) fn mod_swap_hands(
        &mut self,
        _host: Option<&mut LanHost>,
        _conn: Option<u32>,
    ) -> bool {
        false
    }
    pub(super) fn mod_hopper_vetoes(
        &mut self,
        _target: (i32, i32, i32),
        _stack: &horizon_client::items::ItemStack,
    ) -> bool {
        false
    }
    pub(super) fn mod_item_removed(
        &mut self,
        _stack: &horizon_client::items::ItemStack,
        _pos: [i32; 3],
        _reason: &'static str,
    ) {
    }
    pub(super) fn mod_entity_interact(
        &mut self,
        _host: &mut LanHost,
        _conn: u32,
        _mob: u32,
        _off_hand: bool,
        _sneaking: bool,
    ) -> bool {
        false
    }
    pub(super) fn mod_vehicle_interact(
        &mut self,
        _host: &mut LanHost,
        _conn: u32,
        _vehicle: u32,
        _off_hand: bool,
        _sneaking: bool,
    ) -> bool {
        false
    }
    pub(super) fn mod_item_used_on_block(
        &mut self,
        _host: &mut LanHost,
        _conn: u32,
        _off_hand: bool,
        _pos: [i32; 3],
        _face: &str,
    ) -> bool {
        false
    }
    pub(super) fn mod_hopper_mob(
        &mut self,
        _hopper: (i32, i32, i32),
        _min: [f64; 3],
        _max: [f64; 3],
    ) -> Option<(u32, Option<horizon_client::items::ItemStack>)> {
        None
    }
    pub(super) fn mod_take_mob(&mut self, _id: u32) {}
    pub(super) fn tick_server_mods(&mut self) {}
    pub(super) fn tick_server_mods_level(&mut self) {}
    pub(super) fn mod_block_event(&mut self, _pos: [i32; 3], _state: BlockStateId, _placed: bool) {}
    pub(super) fn mod_player_chat(&mut self, _who: Who, _text: &str) {}
    pub(super) fn local_server_mod_command(&mut self, _line: &str) -> bool {
        false
    }
    pub(super) fn guest_server_mod_command(
        &mut self,
        _host: &mut LanHost,
        _conn: u32,
        _line: &str,
    ) -> bool {
        false
    }
    pub(super) fn route_mod_output(&mut self, _host: Option<&mut LanHost>) {}
    pub(super) fn apply_mod_block_writes(&mut self) {}
}

#[cfg(feature = "mods")]
mod run {
    use super::{Game, LanHost, ModEvent, Who};
    use horizon_client::chunk_map::ChunkMap;
    use horizon_client::items::ItemStack;
    use horizon_client::motion::PlayerMotion;
    use horizon_client::{
        command::args::GameMode as Mode,
        lan::data::component_nbt,
        text::{self, Text},
    };
    use horizon_core::geometry::Vec3;
    use horizon_mods::{
        ArgumentKind, BlockPos, BossBar, BossBarColor, BossBarDivision, GameMode, InventorySlot,
        ItemStack as ModItemStack, LevelView, Output, PlayerInventoryView, ServerCommand,
        ServerMob, ServerPlayer, WorldView,
    };
    use horizon_protocol::packets::play::{self, Clientbound as C};
    use horizon_world::registry::{BlockRegistry, BlockStateId};
    use serde_json::{Value, json};

    /// Blocks queued for levels that don't tick (another dimension, in-frame)
    /// are kept up to this many; the oldest go first.
    const MAX_QUEUED_WRITES: usize = 1 << 16;

    /// Capability `world`'s view during a call: the levels' chunks, moved out
    /// of the game for the call and back after it (no copy).
    struct LentWorld {
        registry: &'static BlockRegistry,
        biomes: std::sync::Arc<horizon_client::biome::Biomes>,
        dims: Vec<(&'static str, ChunkMap)>,
    }
    impl WorldView for LentWorld {
        fn block(&self, dimension: &str, x: i32, y: i32, z: i32) -> Option<String> {
            let (_, chunks) = self.dims.iter().find(|(d, _)| *d == dimension)?;
            let chunk = chunks.get(&(x >> 4, z >> 4))?;
            Some(state_string(self.registry, chunk.block(x & 15, y, z & 15)))
        }
        fn biome(&self, dimension: &str, x: i32, y: i32, z: i32) -> Option<String> {
            let (_, chunks) = self.dims.iter().find(|(d, _)| *d == dimension)?;
            let chunk = chunks.get(&(x >> 4, z >> 4))?;
            Some(self.biomes.get(chunk.biome(x, y, z)).name.clone())
        }
        fn has_dimension(&self, dimension: &str) -> bool {
            matches!(
                dimension,
                "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end"
            )
        }
        fn check_state(&self, state: &str) -> Result<(), String> {
            crate::game::render_control::parse_state(self.registry, state)
                .map(drop)
                .map_err(|e| format!("{state}: {e}"))
        }
    }

    /// Server mods' commands as a root of the commands report
    /// (`lan::commands`): a literal per command, then its arguments in a
    /// chain, each node runnable where only optional arguments follow.
    fn command_tree<'a>(commands: impl Iterator<Item = &'a ServerCommand>) -> Value {
        let mut root = serde_json::Map::new();
        for c in commands {
            let mut next: Option<(String, Value)> = None;
            for (i, a) in c.arguments.iter().enumerate().rev() {
                let executable = c.arguments.get(i + 1).is_none_or(|b| b.optional);
                let (parser, properties) = match a.kind {
                    ArgumentKind::Word => ("brigadier:string", json!({"type": "word"})),
                    ArgumentKind::Text => ("brigadier:string", json!({"type": "greedy"})),
                    ArgumentKind::Integer((min, max)) => {
                        let mut p = serde_json::Map::new();
                        if let Some(min) = min {
                            p.insert("min".into(), min.into());
                        }
                        if let Some(max) = max {
                            p.insert("max".into(), max.into());
                        }
                        ("brigadier:integer", Value::Object(p))
                    }
                    ArgumentKind::Number => ("brigadier:double", Value::Null),
                    ArgumentKind::Boolean => ("brigadier:bool", Value::Null),
                    ArgumentKind::Player => (
                        "minecraft:entity",
                        json!({"amount": "single", "type": "players"}),
                    ),
                    ArgumentKind::BlockPos => ("minecraft:block_pos", Value::Null),
                };
                let mut node = json!({
                    "type": "argument",
                    "parser": parser,
                    "properties": properties,
                    "executable": executable,
                });
                if let Some((name, child)) = next.take() {
                    node["children"] = json!({ name: child });
                }
                next = Some((a.name.clone(), node));
            }
            let executable = c.arguments.first().is_none_or(|a| a.optional);
            let mut literal = json!({"type": "literal", "executable": executable});
            if let Some((name, child)) = next {
                literal["children"] = json!({ name: child });
            }
            root.insert(c.name.clone(), literal);
        }
        // The Discord bridge's own commands complete in the chat box too.
        if horizon_client::lan::bridge::get().is_some() {
            for name in ["link", "unlink"] {
                root.entry(name)
                    .or_insert_with(|| json!({"type": "literal", "executable": true}));
            }
        }
        if root.is_empty() {
            return Value::Null;
        }
        json!({"type": "root", "children": root})
    }

    /// `minecraft:oak_log[axis=y]`.
    fn state_string(registry: &BlockRegistry, state: BlockStateId) -> String {
        let Some(s) = registry.state(state) else {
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

    /// A guest's menu click into a block container, as the mods see it.
    /// `container` is `None` when the menu has no block position (for
    /// example the player's own inventory); only item containers are vetoed then.
    pub(in crate::game) struct InsertCheck {
        player: ServerPlayer,
        pos: [i32; 3],
        container: Option<String>,
    }

    impl InsertCheck {
        /// Whether a mod vetoes `stack` going into this block container.
        pub(in crate::game) fn vetoes(
            &self,
            mods: &mut horizon_mods::Mods,
            stack: &ItemStack,
        ) -> bool {
            let Some(container) = &self.container else {
                return false;
            };
            let snbt = horizon_client::item_data::canon_stack(Some(stack));
            mods.container_insert(Some(&self.player), self.pos, container, &snbt)
        }
        pub(in crate::game) fn vetoes_item(
            &self,
            mods: &mut horizon_mods::Mods,
            container: &str,
            stack: &ItemStack,
        ) -> bool {
            let snbt = horizon_client::item_data::canon_stack(Some(stack));
            mods.container_insert(Some(&self.player), self.pos, container, &snbt)
        }
    }

    /// `UUID.toString()`.
    pub(in crate::game) fn uuid_string(u: u128) -> String {
        let h = format!("{u:032x}");
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }

    fn mode(id: i32) -> GameMode {
        match id {
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => GameMode::Survival,
        }
    }

    impl Game<'_> {
        /// The players on this game's server: the window's own player
        /// in-frame, then every connection's. `host` is the hub when it is
        /// out of `self.lan`.
        pub(in crate::game) fn server_players(&self, host: Option<&LanHost>) -> Vec<ServerPlayer> {
            let mut out = Vec::new();
            if self.options.execution_role.is_client()
                && self.remote.is_none()
                && let Some(p) = &self.player
            {
                out.push(ServerPlayer {
                    id: self.player_uuid_string(),
                    name: crate::game::chat::PLAYER_NAME.to_owned(),
                    x: p.position.x,
                    y: p.position.y,
                    z: p.position.z,
                    dimension: self.dim.id().to_owned(),
                    game_mode: match self.mode {
                        Mode::Survival => GameMode::Survival,
                        Mode::Creative => GameMode::Creative,
                        Mode::Adventure => GameMode::Adventure,
                        Mode::Spectator => GameMode::Spectator,
                    },
                    health: p.health.health(),
                });
            }
            let guests = host
                .or(self.lan.as_ref())
                .into_iter()
                .flat_map(|h| &h.hub.guests);
            out.extend(guests.filter(|g| g.placed).map(|g| ServerPlayer {
                id: uuid_string(g.uuid),
                name: g.name.clone(),
                x: g.position[0],
                y: g.position[1],
                z: g.position[2],
                dimension: g.dimension.clone(),
                game_mode: mode(g.game_mode),
                health: g.health,
            }));
            out
        }

        /// The permission level of each player on this game's server, as
        /// `server_players` lists them. The in-frame player owns their world.
        pub(in crate::game) fn server_permissions(
            &self,
            host: Option<&LanHost>,
        ) -> std::collections::BTreeMap<String, u8> {
            let mut out = std::collections::BTreeMap::new();
            if self.options.execution_role.is_client()
                && self.remote.is_none()
                && self.player.is_some()
            {
                out.insert(self.player_uuid_string(), 4);
            }
            let guests = host
                .or(self.lan.as_ref())
                .into_iter()
                .flat_map(|h| &h.hub.guests);
            out.extend(
                guests
                    .filter(|g| g.placed)
                    .map(|g| (uuid_string(g.uuid), g.permission)),
            );
            out
        }

        /// The pose of each player on this game's server, as `server_players`
        /// lists them. The in-frame player's footing is the local motion's.
        pub(in crate::game) fn server_poses(
            &self,
            host: Option<&LanHost>,
        ) -> std::collections::BTreeMap<String, horizon_mods::ServerPose> {
            let mut out = std::collections::BTreeMap::new();
            if self.options.execution_role.is_client()
                && self.remote.is_none()
                && let Some(p) = &self.player
            {
                out.insert(
                    self.player_uuid_string(),
                    horizon_mods::ServerPose {
                        yaw: self.yaw,
                        pitch: self.pitch,
                        on_ground: p.ground.on_ground,
                    },
                );
            }
            let guests = host
                .or(self.lan.as_ref())
                .into_iter()
                .flat_map(|h| &h.hub.guests);
            out.extend(guests.filter(|g| g.placed).map(|g| {
                (
                    uuid_string(g.uuid),
                    horizon_mods::ServerPose {
                        yaw: g.yaw,
                        pitch: g.pitch,
                        on_ground: g.on_ground,
                    },
                )
            }));
            out
        }

        /// Whether what players do now reaches server mods: one is running
        /// and this game simulates the world.
        fn hears_players(&self) -> bool {
            self.mods.server && self.remote.is_none()
        }

        /// The tick's end: joins and leaves, the tick's events, the tick hook.
        pub(in crate::game) fn tick_server_mods(&mut self) {
            if !self.options.execution_role.is_client() {
                // A server has no frames to check its dev mods in.
                self.reload_dev_mods();
            }
            self.send_server_mod_commands();
            if !self.mods.server {
                return;
            }
            let players = self.server_players(None);
            if self.lan_acting.is_none()
                && let Some(victim) = players
                    .iter()
                    .find(|p| p.id == self.player_uuid_string())
                    .cloned()
                && let Some(body) = self.player.as_mut()
            {
                body.damage_hook = Some(super::damage_hook(self.mods.mods.clone(), victim));
            }
            self.mods.permissions = self.server_permissions(None);
            self.mods.poses = self.server_poses(None);
            let snapshot = self.mod_snapshot_with(players.clone());
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.lend_player_inventories(None);
            self.lend_level();
            self.lend_world();
            let before = std::mem::take(&mut self.mods.players);
            for p in before
                .iter()
                .filter(|p| !players.iter().any(|q| q.id == p.id))
            {
                self.mods.mods.lock().unwrap().player_left(p);
            }
            for p in players
                .iter()
                .filter(|p| !before.iter().any(|q| q.id == p.id))
            {
                self.mods.mods.lock().unwrap().player_joined(p);
            }
            for event in std::mem::take(&mut self.mods.events) {
                let who = |w: &Who| {
                    let id = match w {
                        Who::Local => self.player_uuid_string(),
                        Who::Uuid(u) => uuid_string(*u),
                        Who::Conn(c) => {
                            let guests = self.lan.iter().flat_map(|h| &h.hub.guests);
                            let g = guests.into_iter().find(|g| g.conn == *c);
                            g.map_or_else(String::new, |g| uuid_string(g.uuid))
                        }
                    };
                    players.iter().chain(&before).find(|p| p.id == id).cloned()
                };
                match event {
                    ModEvent::Died(p, killer) => self
                        .mods
                        .mods
                        .lock()
                        .unwrap()
                        .player_died(&p, killer.as_ref()),
                    ModEvent::Respawned(p) => self.mods.mods.lock().unwrap().player_respawned(&p),
                    ModEvent::Sneak(p, sneak) => {
                        self.mods.mods.lock().unwrap().sneak_changed(&p, sneak)
                    }
                    ModEvent::Consumed(p, stack) => {
                        self.mods.mods.lock().unwrap().item_consumed(&p, &stack)
                    }
                    ModEvent::MobKilled(p, kind) => {
                        self.mods.mods.lock().unwrap().mob_killed(&p, &kind)
                    }
                    ModEvent::FishCaught(p, item) => {
                        self.mods.mods.lock().unwrap().fish_caught(&p, &item)
                    }
                    ModEvent::Chat(w, text) => {
                        if let Some(p) = who(&w) {
                            self.mods.mods.lock().unwrap().player_chat(&p, &text);
                        }
                    }
                    ModEvent::Block {
                        who: w,
                        pos,
                        state,
                        placed,
                    } => {
                        let Some(p) = who(&w) else { continue };
                        let pos = BlockPos {
                            x: pos[0],
                            y: pos[1],
                            z: pos[2],
                        };
                        if placed {
                            self.mods.mods.lock().unwrap().block_placed(&p, pos, &state);
                        } else {
                            self.mods.mods.lock().unwrap().block_broken(&p, pos, &state);
                        }
                    }
                    ModEvent::ItemRemoved { stack, pos, reason } => self
                        .mods
                        .mods
                        .lock()
                        .unwrap()
                        .item_entity_removed(&stack, pos, reason),
                }
            }
            self.mods.mods.lock().unwrap().server_tick(self.ticks);
            self.return_world();
            self.return_player_inventories(None);
            self.return_level();
            self.mods.players = players;
            self.show_mod_output();
            self.apply_mod_block_writes();
        }

        /// A level after the first: the mods that asked for it (they call
        /// `level.active-dimension`) tick once more with this level lent, so
        /// their mobs, blocks and drops reach it.
        pub(in crate::game) fn tick_server_mods_level(&mut self) {
            if !self.mods.server || !self.mods.mods.lock().unwrap().wants_level_passes() {
                return;
            }
            self.lend_player_inventories(None);
            self.lend_level();
            self.lend_world();
            self.mods.mods.lock().unwrap().server_tick_level(self.ticks);
            self.return_world();
            self.return_player_inventories(None);
            self.return_level();
            self.show_mod_output();
            self.apply_mod_block_writes();
        }

        /// Players' command trees list the running server mods' commands
        /// after vanilla's, whenever they change (or a hub opens).
        fn send_server_mod_commands(&mut self) {
            let key = self.mods.mods.lock().unwrap().generation();
            let Some(host) = self.lan.as_mut() else {
                return;
            };
            if host.hub.mod_commands_key() == Some(key) {
                return;
            }
            let tree = command_tree(self.mods.mods.lock().unwrap().server_commands());
            host.hub.set_mod_commands(key, tree);
        }

        /// Lends the levels' chunks to capability `world` for the calls up to
        /// [`Game::return_world`], when a running server mod has it.
        fn lend_world(&mut self) {
            if !self.mods.world {
                return;
            }
            let mut dims = vec![(self.dim.id(), std::mem::take(&mut self.world.chunks))];
            for (dim, chunks) in self.levels.parked_chunks() {
                dims.push((dim.id(), std::mem::take(chunks)));
            }
            let registry = self.pack.assets.registry;
            let biomes = self.res.biomes().clone();
            self.mods
                .mods
                .lock()
                .unwrap()
                .lend_world(Box::new(LentWorld {
                    registry,
                    biomes,
                    dims,
                }));
        }

        /// Puts back the chunks [`Game::lend_world`] lent.
        fn return_world(&mut self) {
            let Some(view) = self.mods.mods.lock().unwrap().take_world() else {
                return;
            };
            let view: Box<dyn std::any::Any> = view;
            let Ok(lent) = view.downcast::<LentWorld>() else {
                return;
            };
            let mut dims = lent.dims;
            if let Some(i) = dims.iter().position(|(d, _)| *d == self.dim.id()) {
                self.world.chunks = dims.swap_remove(i).1;
            }
            for (dim, chunks) in self.levels.parked_chunks() {
                if let Some(i) = dims.iter().position(|(d, _)| *d == dim.id()) {
                    *chunks = dims.swap_remove(i).1;
                }
            }
        }

        /// Makes the blocks server mods set in the level in place, in order,
        /// as `/setblock` does. Those of other dimensions wait for their level.
        pub(in crate::game) fn apply_mod_block_writes(&mut self) {
            if self.mods.block_writes.is_empty() {
                return;
            }
            let dim = self.dim.id();
            let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.mods.block_writes)
                .into_iter()
                .partition(|(d, _)| d == dim);
            self.mods.block_writes = later;
            let registry = self.pack.assets.registry;
            for (_, b) in now {
                let state = match crate::game::render_control::parse_state(registry, &b.state) {
                    Ok(state) => state,
                    Err(e) => {
                        log::warn!("Horizon: a server mod set {}: {e}", b.state);
                        continue;
                    }
                };
                if let Err(e) = self.place_state([b.x, b.y, b.z], state, false) {
                    log::debug!(
                        "Horizon: a server mod's block at {} {} {}: {e:?}",
                        b.x,
                        b.y,
                        b.z
                    );
                    continue;
                }
                // A mod putting back a block a player broke this tick leaves no net
                // change to diff, and the breaker's client keeps its predicted air:
                // tell this level's players the block outright.
                if let Some(host) = self.lan.as_mut() {
                    let packet = C::BlockUpdate(play::BlockUpdate {
                        pos: [b.x, b.y, b.z],
                        state: state.0 as i32,
                    });
                    let conns: Vec<u32> = host
                        .hub
                        .guests
                        .iter()
                        .filter(|g| g.placed && g.dimension == dim)
                        .map(|g| g.conn)
                        .collect();
                    for conn in conns {
                        host.hub.send_to(conn, &packet);
                    }
                }
            }
        }

        fn mod_guest(&self, host: &LanHost, conn: u32) -> Option<ServerPlayer> {
            let id = uuid_string(host.hub.guest(conn)?.uuid);
            self.server_players(Some(host))
                .into_iter()
                .find(|p| p.id == id)
        }
        pub(in crate::game) fn mod_guest_died(&mut self, host: &LanHost, conn: u32) {
            if !self.hears_players() {
                return;
            }
            let Some(p) = self.mod_guest(host, conn) else {
                return;
            };
            let killer = self
                .guest_combat
                .get(&conn)
                .and_then(|t| t.mod_kill_credit(self.world.game_time))
                .map(|(entity_id, name, kind, uuid)| horizon_mods::Killer {
                    entity_id,
                    name,
                    kind,
                    player_id: uuid.map(uuid_string),
                });
            self.mods.events.push(ModEvent::Died(p, killer));
        }
        /// A combat-logged guest (already out of the hub): the mod hears the death with the body as it was.
        pub(in crate::game) fn mod_guest_combat_logged(&mut self, g: &mut horizon_client::lan::guest::Guest) {
            if !self.hears_players() {
                return;
            }
            // Hold what they carry (and the experience a death drops) for the mod's death hook: the body is
            // saved empty, and `take-death-loot` / `take-death-xp` give the mod the stash.
            use horizon_client::item_data::snbt_stack;
            let mut stacks = Vec::new();
            for stack in g.inventory.iter_mut().chain(g.armor.iter_mut()).chain(std::iter::once(&mut g.offhand)).chain(std::iter::once(&mut g.carried)) {
                if let Some(s) = stack.take() {
                    stacks.push(snbt_stack(&s));
                }
            }
            let xp = horizon_client::entities::Experience { level: g.xp_level, progress: g.xp_progress, total: g.xp_total }.death_reward(false);
            (g.xp_level, g.xp_progress, g.xp_total) = (0, 0.0, 0);
            horizon_client::lan::death_policy::stash_put(&uuid_string(g.uuid), horizon_client::lan::death_policy::Stash { stacks, xp });
            let p = ServerPlayer {
                id: uuid_string(g.uuid),
                name: g.name.clone(),
                x: g.position[0],
                y: g.position[1],
                z: g.position[2],
                dimension: g.dimension.clone(),
                game_mode: mode(g.game_mode),
                health: 0.0,
            };
            self.mods.events.push(ModEvent::Died(p, None));
        }
        pub(in crate::game) fn mod_guest_respawned(&mut self, host: &LanHost, conn: u32) {
            if self.hears_players()
                && let Some(p) = self.mod_guest(host, conn)
            {
                self.mods.events.push(ModEvent::Respawned(p));
            }
        }
        pub(in crate::game) fn mod_guest_sneak(
            &mut self,
            host: &LanHost,
            conn: u32,
            sneaking: bool,
        ) {
            if self.hears_players()
                && let Some(p) = self.mod_guest(host, conn)
            {
                self.mods.events.push(ModEvent::Sneak(p, sneaking));
            }
        }
        pub(in crate::game) fn mod_consumed(&mut self, stack: &horizon_client::items::ItemStack) {
            let Some(p) = self.mod_acting_player() else {
                return;
            };
            let stack = horizon_client::item_data::canon_stack(Some(stack));
            self.mods.events.push(ModEvent::Consumed(p, stack));
        }
        /// The player whose turn it is (the host, or the guest being run), at their body now.
        fn mod_acting_player(&self) -> Option<ServerPlayer> {
            if !self.hears_players() {
                return None;
            }
            let id = self
                .lan_acting_uuid
                .map_or_else(|| self.player_uuid_string(), uuid_string);
            let mut p = self.mods.players.iter().find(|p| p.id == id).cloned()?;
            if let Some(body) = &self.player {
                p.x = body.position.x;
                p.y = body.position.y;
                p.z = body.position.z;
                p.health = body.health.health();
                p.dimension = self.dim.id().to_owned();
            }
            Some(p)
        }
        pub(in crate::game) fn mod_mob_killed(&mut self, kind: &str) {
            if let Some(p) = self.mod_acting_player() {
                self.mods.events.push(ModEvent::MobKilled(p, kind.to_owned()));
            }
        }
        pub(in crate::game) fn mod_fish_caught(&mut self, item: &str) {
            if let Some(p) = self.mod_acting_player() {
                self.mods.events.push(ModEvent::FishCaught(p, item.to_owned()));
            }
        }
        pub(in crate::game) fn mod_swap_hands(
            &mut self,
            mut host: Option<&mut LanHost>,
            conn: Option<u32>,
        ) -> bool {
            if !self.hears_players() {
                return false;
            }
            let players = self.server_players(host.as_deref());
            let id = conn
                .and_then(|c| host.as_deref()?.hub.guest(c))
                .map(|g| uuid_string(g.uuid))
                .unwrap_or_else(|| self.player_uuid_string());
            let Some(p) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            // Inventories and the level are only usable while lent, and the hook may change them.
            self.lend_player_inventories(host.as_deref());
            self.lend_level();
            let veto = self.mods.mods.lock().unwrap().swap_hands(&p);
            self.return_level();
            self.return_player_inventories(host.as_deref_mut());
            veto
        }
        /// A player broke (or placed) `state` at `pos`: the player acting now.
        pub(in crate::game) fn mod_block_event(
            &mut self,
            pos: [i32; 3],
            state: BlockStateId,
            placed: bool,
        ) {
            if !self.hears_players() {
                return;
            }
            let who = self.lan_acting.map_or(Who::Local, Who::Conn);
            let state = self.state_string(state);
            self.mods.events.push(ModEvent::Block {
                who,
                pos,
                state,
                placed,
            });
        }

        /// A chat message a player sent.
        /// The saved data of mob `id`, as the hook about it hands it to mods.
        fn hook_mob_for(&mut self, id: u32) -> Option<(u32, String, String)> {
            let i = self.mobs.iter().position(|m| m.id == id && !m.removed)?;
            let uuid = self.uuid_for(id);
            let tag = self.mob_tree_nbt(i);
            Some((
                id,
                uuid_string(horizon_client::lan::playerdata::ints_uuid(uuid)),
                horizon_client::snbt::to_snbt(&tag),
            ))
        }

        /// The saved data of the mobs of the kinds mods' commands read within
        /// 8 blocks of `player` (the nearest 16).
        fn command_mobs_near(&mut self, player: &ServerPlayer) -> Vec<(u32, String, String)> {
            let kinds = self.mods.mods.lock().unwrap().command_mob_kinds();
            if kinds.is_empty() {
                return Vec::new();
            }
            let mut near: Vec<(f64, u32)> = self
                .mobs
                .iter()
                .filter(|m| m.alive() && !m.removed && kinds.iter().any(|k| k == &*m.kind.id))
                .map(|m| {
                    let (dx, dy, dz) = (m.position.x - player.x, m.position.y - player.y, m.position.z - player.z);
                    (dx * dx + dy * dy + dz * dz, m.id)
                })
                .filter(|(d, _)| *d <= 64.0)
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            near.into_iter()
                .take(16)
                .filter_map(|(_, id)| self.hook_mob_for(id))
                .collect()
        }

        /// A guest right-clicked mob `mob`: whether a mod cancels the use.
        pub(in crate::game) fn mod_entity_interact(
            &mut self,
            host: &mut LanHost,
            conn: u32,
            mob: u32,
            off_hand: bool,
            sneaking: bool,
        ) -> bool {
            if !self.hears_players() || !self.mods.mods.lock().unwrap().hooks_entities() {
                return false;
            }
            let players = self.server_players(Some(host));
            let Some(id) = host.hub.guest(conn).map(|g| uuid_string(g.uuid)) else {
                return false;
            };
            let Some(p) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let Some(data) = self.hook_mob_for(mob) else {
                return false;
            };
            let held = host.hub.guest(conn).and_then(|g| {
                if off_hand {
                    g.offhand.clone()
                } else {
                    g.inventory.get(g.selected).cloned().flatten()
                }
            });
            let held = horizon_client::item_data::canon_stack(held.as_ref());
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.mods.hook_mobs = vec![data];
            self.lend_player_inventories(Some(&*host));
            self.lend_level();
            let cancelled = self.mods.mods.lock().unwrap().entity_interacted(
                &p,
                mob,
                if off_hand { "off" } else { "main" },
                sneaking,
                &held,
            );
            self.return_level();
            self.return_player_inventories(Some(host));
            self.mods.hook_mobs.clear();
            cancelled
        }

        /// A guest right-clicked boat or minecart `vehicle`: whether a mod cancels the boarding.
        pub(in crate::game) fn mod_vehicle_interact(
            &mut self,
            host: &mut LanHost,
            conn: u32,
            vehicle: u32,
            off_hand: bool,
            sneaking: bool,
        ) -> bool {
            let kind = if self.boats.iter().any(|b| b.id == vehicle) {
                "boat"
            } else if self
                .carts
                .iter()
                .any(|c| c.id == vehicle && c.kind == crate::game::minecarts::CartKind::Rideable)
            {
                "minecart"
            } else {
                return false;
            };
            if !self.hears_players() || !self.mods.mods.lock().unwrap().hooks_entities() {
                return false;
            }
            let players = self.server_players(Some(host));
            let Some(id) = host.hub.guest(conn).map(|g| uuid_string(g.uuid)) else {
                return false;
            };
            let Some(p) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let held = host.hub.guest(conn).and_then(|g| {
                if off_hand {
                    g.offhand.clone()
                } else {
                    g.inventory.get(g.selected).cloned().flatten()
                }
            });
            let held = horizon_client::item_data::canon_stack(held.as_ref());
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.lend_player_inventories(Some(&*host));
            self.lend_level();
            let cancelled = self.mods.mods.lock().unwrap().vehicle_interacted(
                &p,
                vehicle,
                kind,
                if off_hand { "off" } else { "main" },
                sneaking,
                &held,
            );
            self.return_level();
            self.return_player_inventories(Some(host));
            cancelled
        }

        /// A guest used their `hand` item on the block at `pos`: whether a
        /// mod cancels it.
        pub(in crate::game) fn mod_item_used_on_block(
            &mut self,
            host: &mut LanHost,
            conn: u32,
            off_hand: bool,
            pos: [i32; 3],
            face: &str,
        ) -> bool {
            if !self.hears_players() || !self.mods.mods.lock().unwrap().hooks_item_uses() {
                return false;
            }
            let players = self.server_players(Some(host));
            let Some(id) = host.hub.guest(conn).map(|g| uuid_string(g.uuid)) else {
                return false;
            };
            let Some(p) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let held = host.hub.guest(conn).and_then(|g| {
                if off_hand {
                    g.offhand.clone()
                } else {
                    g.inventory.get(g.selected).cloned().flatten()
                }
            });
            // An empty hand is offered too (`-`): opening a chest is a use.
            let held = horizon_client::item_data::canon_stack(held.as_ref());
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.lend_player_inventories(Some(&*host));
            self.lend_level();
            let cancelled = self.mods.mods.lock().unwrap().item_used_on_block(
                &p,
                if off_hand { "off" } else { "main" },
                pos,
                face,
                &held,
            );
            self.return_level();
            self.return_player_inventories(Some(host));
            cancelled
        }

        /// A guest's `action` (`use-item`, `attack`, `interact`, `drop`): whether a
        /// mod cancels it. `target` is the entity id for an attack or interaction.
        pub(in crate::game) fn mod_player_action(
            &mut self,
            host: &mut LanHost,
            conn: u32,
            action: &str,
            target: u32,
            off_hand: bool,
        ) -> bool {
            if !self.hears_players() || !self.mods.mods.lock().unwrap().hooks_item_uses() {
                return false;
            }
            let players = self.server_players(Some(host));
            let Some(id) = host.hub.guest(conn).map(|g| uuid_string(g.uuid)) else {
                return false;
            };
            let Some(p) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let held = host.hub.guest(conn).and_then(|g| {
                if off_hand {
                    g.offhand.clone()
                } else {
                    g.inventory.get(g.selected).cloned().flatten()
                }
            });
            let held = horizon_client::item_data::canon_stack(held.as_ref());
            let pos = [p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32];
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.lend_player_inventories(Some(&*host));
            self.lend_level();
            let cancelled = self
                .mods
                .mods
                .lock()
                .unwrap()
                .player_action(&p, action, pos, target, &held);
            self.return_level();
            self.return_player_inventories(Some(host));
            cancelled
        }

        /// A mob of a kind mods offer hoppers is in the hopper's suck box
        /// (`min`..`max`): the mob and the stack a mod would take it for.
        pub(in crate::game) fn mod_hopper_mob(
            &mut self,
            hopper: (i32, i32, i32),
            min: [f64; 3],
            max: [f64; 3],
        ) -> Option<(u32, Option<ItemStack>)> {
            if !self.hears_players() {
                return None;
            }
            let kinds = self.mods.mods.lock().unwrap().hopper_kinds();
            if kinds.is_empty() {
                return None;
            }
            let (id, kind) = self
                .mobs
                .iter()
                .filter(|m| {
                    (m.position.x - min[0]).abs() < 3.0
                        && (m.position.z - min[2]).abs() < 3.0
                        && (m.position.y - min[1]).abs() < 4.0
                })
                .filter(|m| {
                    m.alive() && !m.removed && kinds.iter().any(|k| k == &*m.kind.id)
                })
                .filter(|m| {
                    m.bounds().intersects_corners(
                        Vec3::new(min[0], min[1], min[2]),
                        Vec3::new(max[0], max[1], max[2]),
                    )
                })
                .map(|m| (m.id, m.kind.id.to_string()))
                .next()?;
            let data = self.hook_mob_for(id)?;
            let players = self.server_players(None);
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.mods.hook_mobs = vec![data];
            self.lend_player_inventories(None);
            self.lend_level();
            let offer = self.mods.mods.lock().unwrap().hopper_pickup(
                [hopper.0, hopper.1, hopper.2],
                id,
                &kind,
            );
            self.return_level();
            self.return_player_inventories(None);
            self.mods.hook_mobs.clear();
            let stack = offer
                .and_then(|snbt| horizon_client::item_data::parse_stack(&snbt).ok().flatten());
            Some((id, stack))
        }

        /// The mob a hopper took: out of the world, no drops, no death.
        pub(in crate::game) fn mod_take_mob(&mut self, id: u32) {
            self.take_mob_out(id);
        }

        /// Put the new mob `id` into boat or minecart `vehicle` when a seat is free.
        fn seat_spawned_mob(&mut self, id: u32, vehicle: u32) {
            let room = if let Some(i) = self.boats.iter().position(|b| b.id == vehicle) {
                self.boat_has_room(i)
            } else if let Some(c) = self.carts.iter().find(|c| c.id == vehicle) {
                c.kind == crate::game::minecarts::CartKind::Rideable
                    && self.riding != Some(vehicle)
                    && !self.guest_vehicles().contains(&vehicle)
                    && !self.mobs.iter().any(|m| m.extra.mount == Some(vehicle) && !m.removed)
            } else {
                false
            };
            if !room {
                return;
            }
            if let Some(m) = self.mobs.iter_mut().find(|m| m.id == id) {
                m.extra.mount = Some(vehicle);
                m.extra.passenger = true;
                m.ai.nav.stop();
            }
            self.position_riders();
        }

        /// A mob a mod took out of the world: no drops, no death.
        fn take_mob_out(&mut self, id: u32) {
            let Some(i) = self.mobs.iter().position(|m| m.id == id && !m.removed) else {
                return;
            };
            self.break_leash(id, true, false);
            for m in &mut self.mobs {
                if m.extra.mount == Some(id) {
                    m.extra.mount = None;
                    m.extra.passenger = false;
                }
            }
            let m = &mut self.mobs[i];
            m.extra.mount = None;
            m.extra.passenger = false;
            m.removed = true;
            self.forget_entity(id);
        }

        /// A mob a mod spawns from saved data; a UUID that is alive already
        /// is replaced.
        fn spawn_mod_mob(&mut self, at: [f64; 3], data: &str, vehicle: Option<u32>) {
            let Ok((mut tag, _)) = horizon_world::nbt::parse_snbt(data) else {
                return;
            };
            if let Some(uuid) = horizon_client::entity_nbt::uuid(&tag)
                && self.mob_by_uuid(uuid).is_some()
            {
                eprintln!("Horizon: mod spawned a mob with a live UUID; giving it a new one");
                if let horizon_world::nbt::Tag::Compound(c) = &mut tag {
                    c.remove(&"UUID".into());
                }
            }
            let kind = horizon_client::entity_nbt::kind(&tag).unwrap_or_default();
            // `Pos`, with a clean motion and no stale riding or leash links.
            if let horizon_world::nbt::Tag::Compound(c) = &mut tag {
                c.remove(&"Passengers".into());
                c.remove(&"leash".into());
                c.remove(&"Leash".into());
            }
            let pos = at.map(|v| horizon_world::nbt::Tag::Double(v.to_bits()));
            if let horizon_world::nbt::Tag::Compound(c) = &mut tag {
                c.insert("Pos".into(), horizon_world::nbt::Tag::List(pos.to_vec()));
                c.insert(
                    "Motion".into(),
                    horizon_world::nbt::Tag::List(vec![
                        horizon_world::nbt::Tag::Double(0f64.to_bits());
                        3
                    ]),
                );
            }
            let Some(target) = self.spawn_entity_from_nbt(tag) else {
                eprintln!("Horizon: a mod's {kind} could not be spawned");
                return;
            };
            // In a boat or minecart with a free seat; otherwise it stays beside it.
            if let (Some(vehicle), crate::game::commands::Target::Mob(id)) = (vehicle, target) {
                self.seat_spawned_mob(id, vehicle);
            }
        }

        /// A hopper is about to move `stack` into the block container at `target`.
        pub(in crate::game) fn mod_hopper_vetoes(
            &mut self,
            target: (i32, i32, i32),
            stack: &ItemStack,
        ) -> bool {
            if !self.hears_players() {
                return false;
            }
            let (x, y, z) = target;
            let container = self
                .res
                .facts()
                .get(self.world.block(x, y, z))
                .name
                .to_string();
            let players = self.server_players(None);
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            let snbt = horizon_client::item_data::canon_stack(Some(stack));
            self.mods
                .mods
                .lock()
                .unwrap()
                .container_insert(None, [x, y, z], &container, &snbt)
        }

        /// What a guest's menu click into the block container at `menu_pos`
        /// needs for the mods' veto. None when no block container is open,
        /// or the guest is not known.
        pub(in crate::game) fn mod_guest_insert_check(
            &mut self,
            host: &LanHost,
            conn: u32,
            menu_pos: Option<(i32, i32, i32)>,
        ) -> Option<InsertCheck> {
            if !self.hears_players() {
                return None;
            }
            let player = self.mod_guest(host, conn)?;
            let (x, y, z) = menu_pos.unwrap_or((
                player.x.floor() as i32,
                player.y.floor() as i32,
                player.z.floor() as i32,
            ));
            let container = menu_pos.map(|_| {
                self.res
                    .facts()
                    .get(self.world.block(x, y, z))
                    .name
                    .to_string()
            });
            let players = self.server_players(Some(host));
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            Some(InsertCheck {
                player,
                pos: [x, y, z],
                container,
            })
        }

        /// An item entity was removed by `reason` at its block `pos`.
        pub(in crate::game) fn mod_item_removed(
            &mut self,
            stack: &ItemStack,
            pos: [i32; 3],
            reason: &'static str,
        ) {
            if !self.hears_players() {
                return;
            }
            let stack = horizon_client::item_data::canon_stack(Some(stack));
            self.mods
                .events
                .push(ModEvent::ItemRemoved { stack, pos, reason });
        }

        pub(in crate::game) fn mod_player_chat(&mut self, who: Who, text: &str) {
            if self.hears_players() {
                self.mods.events.push(ModEvent::Chat(who, text.to_owned()));
            }
        }

        /// `/line` typed by the window's own player in-frame: true when a
        /// server mod owns it.
        pub(in crate::game) fn local_server_mod_command(&mut self, line: &str) -> bool {
            if !self.hears_players() {
                return false;
            }
            let players = self.server_players(None);
            let Some(me) = players.first().cloned() else {
                return false;
            };
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.lend_player_inventories(None);
            self.lend_level();
            self.lend_world();
            let owned = self.mods.mods.lock().unwrap().server_command(&me, line);
            self.return_world();
            self.return_level();
            self.return_player_inventories(None);
            self.show_mod_output();
            self.apply_mod_block_writes();
            owned
        }

        /// `/line` typed by a connection's player: true when a server mod
        /// owns it, whatever the player's permission level.
        pub(in crate::game) fn guest_server_mod_command(
            &mut self,
            host: &mut LanHost,
            conn: u32,
            line: &str,
        ) -> bool {
            if !self.hears_players() {
                return false;
            }
            let Some(g) = host.hub.guest(conn) else {
                return false;
            };
            let id = uuid_string(g.uuid);
            let players = self.server_players(Some(host));
            let Some(me) = players.iter().find(|p| p.id == id).cloned() else {
                return false;
            };
            let snapshot = self.mod_snapshot_with(players);
            self.mods.mods.lock().unwrap().set_snapshot(snapshot);
            self.mods.hook_mobs = self.command_mobs_near(&me);
            self.lend_player_inventories(Some(&*host));
            self.lend_level();
            self.lend_world();
            let owned = self.mods.mods.lock().unwrap().server_command(&me, line);
            self.mods.hook_mobs.clear();
            self.return_world();
            self.return_level();
            self.return_player_inventories(Some(host));
            if !owned {
                return false;
            }
            self.route_mod_output(Some(host));
            self.apply_mod_block_writes();
            true
        }

        /// Sends a server mod's line to the player with this id: the
        /// window's own chat for the local player, a system message for a
        /// connection's. `host` is the hub when it is out of `self.lan`.
        pub(in crate::game) fn tell_server_player(
            &mut self,
            host: Option<&mut LanHost>,
            id: &str,
            line: Text,
        ) {
            let local = self.options.execution_role.is_client()
                && self.remote.is_none()
                && self.player.is_some();
            if local && self.player_uuid_string() == id {
                self.add_mod_chat_line(line);
                return;
            }
            let Some(host) = host.or(self.lan.as_mut()) else {
                return;
            };
            let to = host
                .hub
                .guests
                .iter()
                .find(|g| g.placed && uuid_string(g.uuid) == id);
            if let Some(conn) = to.map(|g| g.conn) {
                host.hub.send_to(
                    conn,
                    &C::SystemChat(play::SystemChat {
                        content: component_nbt(&line.component()),
                        overlay: false,
                    }),
                );
            }
        }

        /// Routes a server mod's output: `Tell` and `Reply` to their player,
        /// `Broadcast` to everyone and the log.
        pub(in crate::game) fn route_server_output(
            &mut self,
            mut host: Option<&mut LanHost>,
            output: Output,
        ) {
            let named = |name: &str, text: String| {
                let mut line = Text::literal(format!("[{name}] ")).with_color(text::GRAY);
                line.push(Text::literal(text));
                line
            };
            match output {
                output @ (Output::ItemMarker { .. }
                | Output::Dust { .. }
                | Output::Sound { .. }) => {
                    self.mod_cosmetic(host, output);
                }
                Output::Tell { name, player, text } => {
                    self.tell_server_player(host, &player, named(&name, text));
                }
                Output::TellJson { player, json } => {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) {
                        let line = Text::literal(plain_component(&value)).with_component(value);
                        self.tell_server_player(host, &player, line);
                    }
                }
                Output::Reply {
                    player,
                    text,
                    error,
                } => {
                    let line = Text::literal(text);
                    let line = if error {
                        line.with_color(text::RED)
                    } else {
                        line
                    };
                    self.tell_server_player(host, &player, line);
                }
                Output::Broadcast { name, text } => {
                    let plain = format!("[{name}] {text}");
                    if self.options.dedicated.is_some() {
                        super::super::dedicated::log("INFO", &plain);
                    } else {
                        log::info!("{plain}");
                    }
                    if name == "leafsmp" {
                        if let Some(bridge) = horizon_client::lan::bridge::get() {
                            bridge.announce(&name, &text);
                        }
                    }
                    for p in self.server_players(host.as_deref()) {
                        let line = named(&name, text.clone());
                        self.tell_server_player(host.as_deref_mut(), &p.id, line);
                    }
                }
                Output::SetBlocks {
                    name,
                    dimension,
                    blocks,
                } => {
                    let queued = &mut self.mods.block_writes;
                    queued.extend(blocks.into_iter().map(|b| (dimension.clone(), b)));
                    if queued.len() > MAX_QUEUED_WRITES {
                        let over = queued.len() - MAX_QUEUED_WRITES;
                        queued.drain(..over);
                        log::warn!(
                            "Horizon: mod {name} set more blocks than wait for their level: {over} dropped"
                        );
                    }
                }
                _ => {}
            }
        }
    }

    impl Game<'_> {
        fn mod_cosmetic(&mut self, mut host: Option<&mut LanHost>, output: Output) {
            use horizon_core::random::RandomSource;
            use horizon_world::nbt::Tag;
            let dimension = match &output {
                Output::ItemMarker { dimension, .. }
                | Output::Dust { dimension, .. }
                | Output::Sound { dimension, .. } => dimension,
                _ => return,
            };
            let previous = self.dim;
            let target = crate::game::Dim::from_id(dimension);
            if self.enter_level(host.as_deref_mut(), target).is_err() {
                return;
            }
            match output {
                Output::ItemMarker { key, marker, .. } => {
                    let matches = |a: &horizon_client::entities::ArmorStand| {
                        self.persist
                            .raw
                            .get(&a.id)
                            .and_then(|t| t.get("HorizonModMarker"))
                            .is_some_and(
                                |t| matches!(t, Tag::String(s) if s.to_string_lossy() == key),
                            )
                    };
                    // A marker can be recreated before its saved chunk loads. Keep
                    // only one copy, and remove every copy when the altar ends.
                    let ids: Vec<u32> = self
                        .armor_stands
                        .iter()
                        .filter(|a| matches(a))
                        .map(|a| a.id)
                        .collect();
                    let remove_from = if marker.is_some() { 1 } else { 0 };
                    for id in ids.iter().skip(remove_from) {
                        if let Some(index) = self.armor_stands.iter().position(|a| a.id == *id) {
                            let stand = self.armor_stands.remove(index);
                            self.persist.raw.remove(id);
                            self.persist.uuids.remove(id);
                            self.world.modified.insert((
                                stand.position.x.floor() as i32 >> 4,
                                stand.position.z.floor() as i32 >> 4,
                            ));
                        }
                    }
                    let index = ids
                        .first()
                        .and_then(|id| self.armor_stands.iter().position(|a| a.id == *id));
                    if let Some(marker) = marker {
                        let owner = key.split(':').next().unwrap_or("");
                        let count = self.armor_stands.iter().filter(|a| {
                            self.persist.raw.get(&a.id).and_then(|t| t.get("HorizonModMarker"))
                                .is_some_and(|t| matches!(t, Tag::String(s) if s.to_string_lossy().starts_with(&format!("{owner}:"))))
                        }).count();
                        if index.is_some() || count < 64 {
                            let index = index.unwrap_or_else(|| {
                                self.next_entity += 1;
                                let id = self.next_entity;
                                self.armor_stands
                                    .push(horizon_client::entities::ArmorStand::new(
                                        id,
                                        Vec3::new(marker.x, marker.y, marker.z),
                                        marker.yaw,
                                    ));
                                self.persist.raw.insert(
                                    id,
                                    Tag::compound([
                                        ("HorizonModMarker", Tag::String(key.as_str().into())),
                                        ("NoGravity", Tag::Byte(1)),
                                        ("Invulnerable", Tag::Byte(1)),
                                    ]),
                                );
                                self.armor_stands.len() - 1
                            });
                            let stand = &mut self.armor_stands[index];
                            // Moving a persistent marker must invalidate its old chunk too.
                            self.world.modified.insert((
                                stand.position.x.floor() as i32 >> 4,
                                stand.position.z.floor() as i32 >> 4,
                            ));
                            stand.position = Vec3::new(marker.x, marker.y, marker.z);
                            stand.yaw = marker.yaw;
                            stand.marker = true;
                            stand.small = true;
                            stand.invisible = true;
                            stand.no_base_plate = true;
                            stand.name_visible = true;
                            stand.custom_name = Some(Text::literal(marker.label));
                            let mut stack = ItemStack::new(&marker.item, 1);
                            set_model_components(
                                &mut stack,
                                marker.item_model,
                                marker.custom_model_data,
                            );
                            stand.equipment[5] = Some(stack);
                            self.world.modified.insert((
                                marker.x.floor() as i32 >> 4,
                                marker.z.floor() as i32 >> 4,
                            ));
                        }
                    } else if let Some(index) = index {
                        let stand = self.armor_stands.remove(index);
                        self.persist.raw.remove(&stand.id);
                        self.persist.uuids.remove(&stand.id);
                        self.world.modified.insert((
                            stand.position.x.floor() as i32 >> 4,
                            stand.position.z.floor() as i32 >> 4,
                        ));
                    }
                }
                Output::Dust {
                    pos,
                    color,
                    scale,
                    count,
                    spread,
                    long_distance,
                    ..
                } => {
                    use horizon_client::particles::ParticleOptions;
                    let rgb = [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.0);
                    let options = ParticleOptions::dust(rgb, scale);
                    for _ in 0..count {
                        let at = pos.map(|v| {
                            v + self.particles.random().next_gaussian() * f64::from(spread)
                        });
                        self.particles.create(&options, at, [0.0; 3]);
                    }
                    if let Some(host) = host.as_deref().or(self.lan.as_ref()) {
                        if let Some(id) = host
                            .hub
                            .registry_id("minecraft:particle_type", "minecraft:dust")
                        {
                            host.hub
                                .broadcast_level(&C::LevelParticles(play::LevelParticles {
                                    particle: horizon_protocol::entity_data::Particle {
                                        id,
                                        data: Some(
                                            horizon_protocol::entity_data::ParticleData::ColorScale(
                                                color as i32,
                                                scale,
                                            ),
                                        ),
                                    },
                                    override_limiter: long_distance,
                                    always_show: long_distance,
                                    pos,
                                    dist: [spread; 3],
                                    max_speed: [0.0; 3],
                                    count: count as i32,
                                    randomization: 0,
                                }));
                        }
                    }
                }
                Output::Sound {
                    pos,
                    sound,
                    volume,
                    pitch,
                    ..
                } => {
                    self.audio.play(&sound, Some(pos), volume, pitch);
                    if let Some(host) = host.as_deref().or(self.lan.as_ref()) {
                        host.hub.sound(&sound, pos, volume, pitch, 0, None);
                    }
                }
                _ => {}
            }
            if let Err(error) = self.enter_level(host, previous) {
                log::warn!("mod cosmetic restore level: {error}");
            }
        }
    }

    /// The text of a chat component without its styling, for the window's own chat.
    fn plain_component(value: &Value) -> String {
        match value {
            Value::String(s) => s.clone(),
            Value::Array(a) => a.iter().map(plain_component).collect(),
            Value::Object(o) => {
                let mut out = o.get("text").map(plain_component).unwrap_or_default();
                if let Some(extra) = o.get("extra") {
                    out.push_str(&plain_component(extra));
                }
                out
            }
            _ => String::new(),
        }
    }

    /// `Player.giveExperienceLevels`: below level 0 the player has none left.
    fn give_levels(level: &mut i32, progress: &mut f32, total: &mut i32, levels: i32) {
        *level = level.saturating_add(levels);
        if *level < 0 {
            *level = 0;
            *progress = 0.0;
            *total = 0;
        }
    }

    struct PlayerInvData {
        selected: u32,
        uuid_str: String,
        dimension: String,
        position: [f64; 3],
        conn: Option<u32>,
        inventory: Vec<Option<ItemStack>>,
        offhand: Option<ItemStack>,
        cursor: Option<ItemStack>,
        armor: [Option<ItemStack>; 4],
        xp_level: i32,
    }

    #[derive(Clone, Debug)]
    struct QueuedDamage {
        player: String,
        amount: f32,
        source: String,
        bypass_armor: bool,
    }

    #[derive(Clone, Debug)]
    struct QueuedEffect {
        player: String,
        effect: String,
        duration_ticks: u32,
        amplifier: u8,
        show_particles: bool,
    }

    #[derive(Clone, Debug)]
    struct QueuedTeleport {
        player: String,
        dimension: String,
        x: f64,
        y: f64,
        z: f64,
        yaw: Option<f32>,
        pitch: Option<f32>,
    }

    /// The world as one server tick lends it to capability `level`. The chunks
    /// are a snapshot, so reads see the tick's start; writes wait for `return_level`.
    struct LentLevel {
        dimension: String,
        air: BlockStateId,
        chunks: horizon_client::fast_hash::FxHashMap<
            (i32, i32),
            std::sync::Arc<horizon_client::chunk::Chunk>,
        >,
        tables: std::sync::Arc<crate::game::mods::LevelTables>,
        day_time: i64,
        sets: Vec<([i32; 3], String)>,
        /// Entities to remove silently: (min, max, kind).
        removals: Vec<([i32; 3], [i32; 3], String)>,
        time: Option<u64>,
        weather: Option<(bool, bool, u32)>,
        raining: bool,
        thundering: bool,
    }

    impl LentLevel {
        fn block_at(&self, x: i32, y: i32, z: i32) -> BlockStateId {
            self.chunks
                .get(&(x >> 4, z >> 4))
                .map_or(self.air, |chunk| chunk.block(x & 15, y, z & 15))
        }
    }

    impl LevelView for LentLevel {
        fn get_block(&self, dimension: &str, pos: [i32; 3]) -> Option<String> {
            if dimension != self.dimension || !self.chunks.contains_key(&(pos[0] >> 4, pos[2] >> 4))
            {
                return None;
            }
            let state = self.block_at(pos[0], pos[1], pos[2]);
            self.tables.names.get(state.0 as usize).cloned()
        }
        fn set_block(&mut self, dimension: &str, pos: [i32; 3], state: &str) -> bool {
            if dimension != self.dimension {
                return false;
            }
            self.sets.push((pos, state.to_owned()));
            true
        }
        fn sky_visible(&self, dimension: &str, pos: [i32; 3]) -> bool {
            dimension == self.dimension
                && (pos[1] + 1..pos[1] + 256).all(|y| {
                    let state = self.block_at(pos[0], y, pos[2]);
                    !self
                        .tables
                        .blocks_sky
                        .get(state.0 as usize)
                        .copied()
                        .unwrap_or(false)
                })
        }
        fn dimension(&self) -> String {
            self.dimension.clone()
        }
        fn remove_entities(
            &mut self,
            dimension: &str,
            min: [i32; 3],
            max: [i32; 3],
            kind: &str,
        ) -> bool {
            if dimension != self.dimension || !matches!(kind, "end_crystal" | "minecart") {
                return false;
            }
            self.removals.push((min, max, kind.to_owned()));
            true
        }
        fn time_of_day(&self) -> u64 {
            self.day_time.max(0) as u64
        }
        fn weather(&self) -> (bool, bool) {
            (self.raining, self.thundering)
        }
        fn set_time_of_day(&mut self, ticks: u64) -> bool {
            self.time = Some(ticks);
            true
        }
        fn set_weather(&mut self, raining: bool, thundering: bool, duration_ticks: u32) -> bool {
            self.weather = Some((raining, thundering && raining, duration_ticks));
            true
        }
    }

    struct LentPlayerInventories {
        players: Vec<PlayerInvData>,
        /// The living mobs of the host's level when lent, and that level.
        mobs: Vec<ServerMob>,
        mob_dimension: String,
        mob_damages: Vec<(u32, f32, [f64; 2])>,
        /// The mobs a hook or command is about: id, UUID and saved data.
        hook_mobs: Vec<(u32, String, String)>,
        /// Entity types `spawn-mob` accepts.
        mob_kinds: std::collections::HashSet<String>,
        /// Items `give-stack` accepts.
        item_ids: std::sync::Arc<std::collections::HashSet<String>>,
        removed_mobs: Vec<u32>,
        spawned_mobs: Vec<(String, [f64; 3], String, Option<u32>)>,
        /// Boats and rideable minecarts when lent: id and feet position.
        vehicles: Vec<(u32, [f64; 3])>,
        no_ai: Vec<(u32, bool)>,
        anchored: Vec<(u32, bool)>,
        mob_teleports: Vec<(u32, [f64; 3])>,
        invulnerable: Vec<(u32, bool)>,
        dropped: Vec<(String, [f64; 3], ItemStack)>,
        /// `set-death-keep`: player UUID and the custom_data key whose stacks still drop.
        death_keeps: Vec<(String, Option<String>)>,
        velocities: Vec<(String, [f64; 3])>,
        xp_levels: Vec<(String, i32)>,
        /// `take-death-xp`: players whose experience is cleared.
        xp_clears: Vec<String>,
        /// `give-experience`: players and the points they get.
        xp_points: Vec<(String, i32)>,
        damages: Vec<QueuedDamage>,
        add_max_health: Vec<(String, String, f64)>,
        remove_max_health: Vec<(String, String)>,
        set_attribute: Vec<(String, String, String, f64, String)>,
        remove_attribute: Vec<(String, String, String)>,
        effects: Vec<QueuedEffect>,
        clear_effects: Vec<(String, String)>,
        clear_all_effects: Vec<String>,
        freezes: Vec<(String, u32)>,
        teleports: Vec<QueuedTeleport>,
        action_bars: Vec<(String, String)>,
        titles: Vec<(
            String,
            String,
            Option<String>,
            Option<u32>,
            Option<u32>,
            Option<u32>,
        )>,
        clear_titles: Vec<(String, bool)>,
        create_boss_bars: Vec<(String, BossBar)>,
        update_boss_bars: Vec<(String, BossBar)>,
        remove_boss_bars: Vec<(String, String)>,
        set_sidebars: Vec<(String, String, Vec<String>, bool)>,
        dialogs: Vec<(String, Option<horizon_world::nbt::Tag>)>,
        clear_sidebars: Vec<String>,
    }

    fn to_mod_stack(stack: &Option<ItemStack>) -> Option<ModItemStack> {
        let s = stack.as_ref()?;
        let custom_name = s.data().and_then(|d| d.custom_name.as_ref()).map(|tag| {
            horizon_client::scoreboard::comp_text(&horizon_client::scoreboard::tag_to_json(tag))
                .plain()
        });
        let lore = s
            .data()
            .and_then(|d| d.other("minecraft:lore"))
            .map(|tag| match tag {
                horizon_world::nbt::Tag::List(entries) => entries
                    .iter()
                    .map(|e| match e {
                        horizon_world::nbt::Tag::String(s) => {
                            let s_str = s.to_string_lossy();
                            if s_str.starts_with('{') {
                                serde_json::from_str::<serde_json::Value>(&s_str)
                                    .map(|v| horizon_client::scoreboard::comp_text(&v).plain())
                                    .unwrap_or_else(|_| s_str.clone())
                            } else {
                                s_str.clone()
                            }
                        }
                        _ => {
                            let json = horizon_client::scoreboard::tag_to_json(e);
                            horizon_client::scoreboard::comp_text(&json).plain()
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .unwrap_or_default();
        let custom_data = s
            .data()
            .and_then(|d| d.other("minecraft:custom_data"))
            .map(horizon_client::snbt::to_snbt);
        Some(ModItemStack {
            item: s.item.to_string(),
            count: s.count,
            custom_name,
            lore,
            custom_data,
            item_model: s
                .data()
                .and_then(|d| d.other("minecraft:item_model"))
                .and_then(|t| {
                    if let horizon_world::nbt::Tag::String(value) = t {
                        Some(value.to_string_lossy())
                    } else {
                        None
                    }
                }),
            custom_model_data: s
                .data()
                .and_then(|d| d.other("minecraft:custom_model_data"))
                .and_then(|t| t.get("floats"))
                .and_then(|t| {
                    if let horizon_world::nbt::Tag::List(values) = t {
                        if let Some(horizon_world::nbt::Tag::Float(bits)) = values.first() {
                            return Some(f32::from_bits(*bits));
                        }
                    }
                    None
                }),
        })
    }

    fn from_mod_stack(stack: ModItemStack) -> Option<ItemStack> {
        if stack.count == 0 || stack.item.is_empty() {
            return None;
        }
        let item_name = if stack.item.contains(':') {
            stack.item
        } else {
            format!("minecraft:{}", stack.item)
        };
        let mut s = ItemStack::new(&item_name, stack.count);
        if stack.custom_name.is_some() || !stack.lore.is_empty() || stack.custom_data.is_some() {
            let data = s.data_mut();
            data.custom_name = stack
                .custom_name
                .map(|name| horizon_world::nbt::Tag::String(name.as_str().into()));
            if !stack.lore.is_empty() {
                let tags = stack
                    .lore
                    .into_iter()
                    .map(|l| horizon_world::nbt::Tag::String(l.as_str().into()))
                    .collect();
                data.set_other("minecraft:lore", Some(horizon_world::nbt::Tag::List(tags)));
            }
            if let Some(snbt) = stack.custom_data
                && let Ok((tag, _)) = horizon_world::nbt::parse_snbt(&snbt)
            {
                data.set_other("minecraft:custom_data", Some(tag));
            }
            s.tidy();
        }
        set_model_components(&mut s, stack.item_model, stack.custom_model_data);
        Some(s)
    }

    fn set_model_components(stack: &mut ItemStack, model: Option<String>, custom: Option<f32>) {
        use horizon_world::nbt::Tag;
        if let Some(model) = model {
            stack.data_mut().set_other(
                "minecraft:item_model",
                Some(Tag::String(model.as_str().into())),
            );
        }
        if let Some(value) = custom.filter(|v| v.is_finite()) {
            stack.data_mut().set_other(
                "minecraft:custom_model_data",
                Some(Tag::compound([(
                    "floats",
                    Tag::List(vec![Tag::Float(value.to_bits())]),
                )])),
            );
        }
    }

    impl LentPlayerInventories {
        /// Validate and queue a mob spawn; the UUID it will have.
        fn queue_spawn(
            &mut self,
            dimension: &str,
            at: [f64; 3],
            data: &str,
            vehicle: Option<u32>,
        ) -> Option<String> {
            if dimension != self.mob_dimension || self.spawned_mobs.len() >= 8 {
                return None;
            }
            let (tag, _) = horizon_world::nbt::parse_snbt(data).ok()?;
            let horizon_world::nbt::Tag::Compound(_) = &tag else {
                return None;
            };
            let kind = horizon_client::entity_nbt::kind(&tag)?;
            if !self.mob_kinds.contains(&kind) {
                return None;
            }
            let near = self.players.iter().any(|p| {
                p.dimension == dimension
                    && (p.position[0] - at[0]).powi(2) + (p.position[2] - at[2]).powi(2)
                        <= 128.0 * 128.0
            });
            if !near {
                return None;
            }
            let uuid = horizon_client::entity_nbt::uuid(&tag)?;
            self.spawned_mobs
                .push((dimension.to_owned(), at, data.to_owned(), vehicle));
            Some(uuid_string(horizon_client::lan::playerdata::ints_uuid(uuid)))
        }

        /// `Inventory.add`: onto matching stacks, then free slots; what is left
        /// drops at the player's feet.
        fn give_parsed(&mut self, player: &str, mut item: ItemStack) -> bool {
            let Some(p) = self.players.iter_mut().find(|p| p.uuid_str == player) else {
                return false;
            };
            let max = 64;
            for i in 0..36 {
                if let Some(slot) = &mut p.inventory[i]
                    && slot.same_item_same_components(&item)
                    && slot.count < max
                {
                    let moved = (max - slot.count).min(item.count);
                    slot.count += moved;
                    item.count -= moved;
                    if item.count == 0 {
                        return true;
                    }
                }
            }
            for i in 0..36 {
                if p.inventory[i].is_none() {
                    let moved = item.count.min(max);
                    p.inventory[i] = Some(ItemStack {
                        count: moved,
                        ..item.clone()
                    });
                    item.count -= moved;
                    if item.count == 0 {
                        return true;
                    }
                }
            }
            if item.count > 0 {
                self.dropped.push((p.dimension.clone(), p.position, item));
            }
            true
        }
    }

    impl PlayerInventoryView for LentPlayerInventories {
        fn selected_slot(&self, player: &str) -> Option<u32> {
            self.players
                .iter()
                .find(|p| p.uuid_str == player)
                .map(|p| p.selected)
        }
        fn get_slot(&self, player: &str, slot: &InventorySlot) -> Option<ModItemStack> {
            let p = self.players.iter().find(|p| p.uuid_str == player)?;
            match slot {
                InventorySlot::Main(idx) => {
                    let i = *idx as usize;
                    if i < 36 {
                        to_mod_stack(&p.inventory.get(i).cloned().flatten())
                    } else {
                        None
                    }
                }
                InventorySlot::Offhand => to_mod_stack(&p.offhand),
                InventorySlot::Cursor => to_mod_stack(&p.cursor),
            }
        }

        fn set_slot(
            &mut self,
            player: &str,
            slot: InventorySlot,
            stack: Option<ModItemStack>,
        ) -> bool {
            let Some(p) = self.players.iter_mut().find(|p| p.uuid_str == player) else {
                return false;
            };
            let client_stack = stack.and_then(from_mod_stack);
            match slot {
                InventorySlot::Main(idx) => {
                    let i = idx as usize;
                    if i < 36 {
                        p.inventory[i] = client_stack;
                        true
                    } else {
                        false
                    }
                }
                InventorySlot::Offhand => {
                    p.offhand = client_stack;
                    true
                }
                InventorySlot::Cursor => {
                    p.cursor = client_stack;
                    true
                }
            }
        }

        fn give_item(&mut self, player: &str, stack: ModItemStack) -> bool {
            let Some(item) = from_mod_stack(stack) else {
                return true;
            };
            self.give_parsed(player, item)
        }

        fn take_item(
            &mut self,
            player: &str,
            slot: InventorySlot,
            count: u32,
        ) -> Option<ModItemStack> {
            if count == 0 {
                return None;
            }
            let p = self.players.iter_mut().find(|p| p.uuid_str == player)?;
            let slot_ref = match slot {
                InventorySlot::Main(idx) => {
                    let i = idx as usize;
                    if i < 36 {
                        &mut p.inventory[i]
                    } else {
                        return None;
                    }
                }
                InventorySlot::Offhand => &mut p.offhand,
                InventorySlot::Cursor => &mut p.cursor,
            };
            let current = slot_ref.as_mut()?;
            let taken_count = current.count.min(count);
            current.count -= taken_count;
            let mut taken = ItemStack {
                count: taken_count,
                ..current.clone()
            };
            if current.count == 0 {
                *slot_ref = None;
            }
            taken.tidy();
            to_mod_stack(&Some(taken))
        }

        fn drop_item(
            &mut self,
            dimension: &str,
            x: f64,
            y: f64,
            z: f64,
            stack: ModItemStack,
        ) -> bool {
            let Some(item) = from_mod_stack(stack) else {
                return true;
            };
            self.dropped.push((dimension.to_owned(), [x, y, z], item));
            true
        }

        fn set_velocity(&mut self, player: &str, vx: f64, vy: f64, vz: f64) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.velocities.push((player.to_owned(), [vx, vy, vz]));
            true
        }

        fn xp_level(&self, player: &str) -> Option<u32> {
            self.players
                .iter()
                .find(|p| p.uuid_str == player)
                .map(|p| p.xp_level.max(0) as u32)
        }

        fn add_xp_levels(&mut self, player: &str, levels: i32) -> bool {
            let Some(p) = self.players.iter_mut().find(|p| p.uuid_str == player) else {
                return false;
            };
            p.xp_level = p.xp_level.saturating_add(levels).max(0);
            self.xp_levels.push((player.to_owned(), levels));
            true
        }

        fn damage(&mut self, player: &str, amount: f32, source: &str, bypass_armor: bool) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.damages.push(QueuedDamage {
                player: player.to_owned(),
                amount,
                source: source.to_owned(),
                bypass_armor,
            });
            true
        }

        fn mobs_near(&self, dimension: &str, at: [f64; 3], radius: f64) -> Vec<ServerMob> {
            if dimension != self.mob_dimension {
                return Vec::new();
            }
            let r2 = radius * radius;
            self.mobs
                .iter()
                .filter(|m| {
                    let (dx, dy, dz) = (m.x - at[0], m.y - at[1], m.z - at[2]);
                    dx * dx + dy * dy + dz * dz <= r2
                })
                .cloned()
                .collect()
        }

        fn damage_mob(&mut self, id: u32, amount: f32, _source: &str, from: [f64; 2]) -> bool {
            if !self.mobs.iter().any(|m| m.id == id) {
                return false;
            }
            self.mob_damages.push((id, amount, from));
            true
        }

        fn mob_uuid(&self, id: u32) -> Option<String> {
            self.hook_mobs
                .iter()
                .find(|(hooked, _, _)| *hooked == id)
                .map(|(_, uuid, _)| uuid.clone())
        }

        fn mob_data(&self, id: u32) -> Option<String> {
            self.hook_mobs
                .iter()
                .find(|(hooked, _, _)| *hooked == id)
                .map(|(_, _, data)| data.clone())
        }

        fn remove_mob(&mut self, id: u32) -> bool {
            // A mob already taken out (or never lent) can't be taken again:
            // two clicks in one tick must not both get the villager.
            if !self.mobs.iter().any(|m| m.id == id) || self.removed_mobs.contains(&id) {
                return false;
            }
            self.removed_mobs.push(id);
            true
        }

        fn spawn_mob(&mut self, dimension: &str, at: [f64; 3], data: &str) -> Option<String> {
            self.queue_spawn(dimension, at, data, None)
        }

        fn spawn_mob_riding(&mut self, dimension: &str, vehicle: u32, data: &str) -> Option<String> {
            let at = self.vehicles.iter().find(|(id, _)| *id == vehicle)?.1;
            self.queue_spawn(dimension, at, data, Some(vehicle))
        }

        fn set_mob_no_ai(&mut self, id: u32, no_ai: bool) -> bool {
            if !self.mobs.iter().any(|m| m.id == id) || self.removed_mobs.contains(&id) {
                return false;
            }
            self.no_ai.push((id, no_ai));
            true
        }

        fn set_mob_anchored(&mut self, id: u32, anchored: bool) -> bool {
            if !self.mobs.iter().any(|m| m.id == id) || self.removed_mobs.contains(&id) {
                return false;
            }
            self.anchored.push((id, anchored));
            true
        }

        fn teleport_mob(&mut self, id: u32, at: [f64; 3]) -> bool {
            if !at.iter().all(|v| v.is_finite()) || !self.mobs.iter().any(|m| m.id == id) || self.removed_mobs.contains(&id) {
                return false;
            }
            self.mob_teleports.push((id, at));
            true
        }

        fn set_mob_invulnerable(&mut self, id: u32, invulnerable: bool) -> bool {
            if !self.mobs.iter().any(|m| m.id == id) || self.removed_mobs.contains(&id) {
                return false;
            }
            self.invulnerable.push((id, invulnerable));
            true
        }

        fn give_stack(&mut self, player: &str, stack: &str) -> bool {
            let Ok(Some(item)) = horizon_client::item_data::parse_stack(stack) else {
                return false;
            };
            if !self.item_ids.contains(&*item.item) {
                return false;
            }
            self.give_parsed(player, item)
        }

        fn drop_stack(&mut self, dimension: &str, at: [f64; 3], stack: &str) -> bool {
            if dimension != self.mob_dimension {
                return false;
            }
            let Ok(Some(item)) = horizon_client::item_data::parse_stack(stack) else {
                return false;
            };
            if !self.item_ids.contains(&*item.item) {
                return false;
            }
            self.dropped.push((dimension.to_owned(), at, item));
            true
        }

        fn take_death_loot(&mut self, player: &str) -> Vec<String> {
            use horizon_client::item_data::snbt_stack;
            if horizon_client::lan::death_policy::stash_has(player) {
                return horizon_client::lan::death_policy::stash_take_stacks(player);
            }
            let Some(p) = self.players.iter_mut().find(|p| p.uuid_str == player) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for slot in p
                .inventory
                .iter_mut()
                .chain(p.armor.iter_mut())
                .chain(std::iter::once(&mut p.offhand))
                .chain(std::iter::once(&mut p.cursor))
            {
                if let Some(stack) = slot.take() {
                    out.push(snbt_stack(&stack));
                }
            }
            out
        }

        fn take_death_xp(&mut self, player: &str) -> u32 {
            if horizon_client::lan::death_policy::stash_has(player) {
                return horizon_client::lan::death_policy::stash_take_xp(player);
            }
            let Some(p) = self.players.iter_mut().find(|p| p.uuid_str == player) else {
                return 0;
            };
            let reward = horizon_client::entities::Experience { level: p.xp_level, progress: 0.0, total: 0 }.death_reward(false);
            p.xp_level = 0;
            self.xp_clears.push(player.to_owned());
            reward
        }

        fn give_experience(&mut self, player: &str, points: u32) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.xp_points.push((player.to_owned(), i32::try_from(points).unwrap_or(i32::MAX)));
            true
        }

        fn set_death_keep(&mut self, player: &str, drop_key: Option<String>) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.death_keeps.push((player.to_owned(), drop_key));
            true
        }

        fn add_max_health_modifier(&mut self, player: &str, id: &str, amount: f64) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.add_max_health
                .push((player.to_owned(), id.to_owned(), amount));
            true
        }

        fn remove_max_health_modifier(&mut self, player: &str, id: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.remove_max_health
                .push((player.to_owned(), id.to_owned()));
            true
        }

        fn set_attribute_modifier(
            &mut self,
            player: &str,
            attribute: &str,
            id: &str,
            amount: f64,
            operation: &str,
        ) -> bool {
            if !matches!(
                operation,
                "add_value" | "add_multiplied_base" | "add_multiplied_total"
            ) || !self.players.iter().any(|p| p.uuid_str == player)
            {
                return false;
            }
            self.set_attribute.push((
                player.to_owned(),
                attribute.to_owned(),
                id.to_owned(),
                amount,
                operation.to_owned(),
            ));
            true
        }

        fn remove_attribute_modifier(&mut self, player: &str, attribute: &str, id: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.remove_attribute
                .push((player.to_owned(), attribute.to_owned(), id.to_owned()));
            true
        }

        fn apply_effect(
            &mut self,
            player: &str,
            effect: &str,
            duration_ticks: u32,
            amplifier: u8,
            show_particles: bool,
        ) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.effects.push(QueuedEffect {
                player: player.to_owned(),
                effect: effect.to_owned(),
                duration_ticks,
                amplifier,
                show_particles,
            });
            true
        }

        fn clear_effect(&mut self, player: &str, effect: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.clear_effects
                .push((player.to_owned(), effect.to_owned()));
            true
        }

        fn clear_all_effects(&mut self, player: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.clear_all_effects.push(player.to_owned());
            true
        }

        fn freeze(&mut self, player: &str, ticks: u32) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.freezes.push((player.to_owned(), ticks));
            true
        }

        fn teleport(
            &mut self,
            player: &str,
            dimension: &str,
            x: f64,
            y: f64,
            z: f64,
            yaw: Option<f32>,
            pitch: Option<f32>,
        ) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.teleports.push(QueuedTeleport {
                player: player.to_owned(),
                dimension: dimension.to_owned(),
                x,
                y,
                z,
                yaw,
                pitch,
            });
            true
        }

        fn send_action_bar(&mut self, player: &str, text: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.action_bars.push((player.to_owned(), text.to_owned()));
            true
        }

        fn send_title(
            &mut self,
            player: &str,
            title: &str,
            subtitle: Option<&str>,
            fade_in: Option<u32>,
            stay: Option<u32>,
            fade_out: Option<u32>,
        ) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.titles.push((
                player.to_owned(),
                title.to_owned(),
                subtitle.map(str::to_owned),
                fade_in,
                stay,
                fade_out,
            ));
            true
        }

        fn clear_title(&mut self, player: &str, reset_times: bool) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.clear_titles.push((player.to_owned(), reset_times));
            true
        }

        fn create_boss_bar(&mut self, player: &str, bar: &BossBar) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.create_boss_bars.push((player.to_owned(), bar.clone()));
            true
        }

        fn update_boss_bar(&mut self, player: &str, bar: &BossBar) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.update_boss_bars.push((player.to_owned(), bar.clone()));
            true
        }

        fn remove_boss_bar(&mut self, player: &str, id: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.remove_boss_bars
                .push((player.to_owned(), id.to_owned()));
            true
        }

        fn set_sidebar(&mut self, player: &str, title: &str, lines: &[String]) -> bool {
            self.set_sidebar_formatted(player, title, lines, false)
        }

        fn set_sidebar_formatted(
            &mut self,
            player: &str,
            title: &str,
            lines: &[String],
            blank_numbers: bool,
        ) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.set_sidebars.push((
                player.to_owned(),
                title.to_owned(),
                lines.to_vec(),
                blank_numbers,
            ));
            true
        }

        fn show_dialog(&mut self, player: &str, dialog_json: &str) -> bool {
            if dialog_json.len() > 65536 || !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            let Ok(value) = serde_json::from_str::<serde_json::Value>(dialog_json) else {
                return false;
            };
            if !value.is_object() || !value["type"].is_string() || value.get("title").is_none() {
                return false;
            }
            self.dialogs.push((
                player.to_owned(),
                Some(horizon_client::lan::data::json_to_nbt(&value)),
            ));
            true
        }

        fn clear_dialog(&mut self, player: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.dialogs.push((player.to_owned(), None));
            true
        }

        fn clear_sidebar(&mut self, player: &str) -> bool {
            if !self.players.iter().any(|p| p.uuid_str == player) {
                return false;
            }
            self.clear_sidebars.push(player.to_owned());
            true
        }
    }

    impl Game<'_> {
        /// The per-state tables `level` reads, built once per game.
        fn level_tables(&mut self) -> std::sync::Arc<crate::game::mods::LevelTables> {
            if let Some(tables) = &self.mods.level_tables {
                return tables.clone();
            }
            let count = self.pack.assets.registry.len();
            let names: Vec<String> = (0..count)
                .map(|i| self.state_string(BlockStateId(i as u32)))
                .collect();
            let facts = self.res.facts();
            let blocks_sky: Vec<bool> = (0..count)
                .map(|i| {
                    let f = facts.get(BlockStateId(i as u32));
                    f.full_collision || f.fluid != horizon_client::blocks::Fluid::None
                })
                .collect();
            let tables = std::sync::Arc::new(crate::game::mods::LevelTables { names, blocks_sky });
            self.mods.level_tables = Some(tables.clone());
            tables
        }

        fn lend_level(&mut self) {
            let tables = self.level_tables();
            let air = self.res.facts().air;
            self.mods
                .mods
                .lock()
                .unwrap()
                .lend_level(Box::new(LentLevel {
                    dimension: self.dim.id().to_owned(),
                    air,
                    chunks: (*self.world.chunks).clone(),
                    tables,
                    day_time: self.world.day_time,
                    sets: Vec::new(),
                    removals: Vec::new(),
                    time: None,
                    weather: None,
                    raining: self.world.weather.raining,
                    thundering: self.world.weather.thundering,
                }));
        }

        /// Applies what the mods wrote to the level, after every mod has run.
        fn return_level(&mut self) {
            let Some(view) = self.mods.mods.lock().unwrap().take_level() else {
                return;
            };
            let view: Box<dyn std::any::Any> = view;
            let Ok(lent) = view.downcast::<LentLevel>() else {
                return;
            };
            let LentLevel {
                chunks,
                sets,
                removals,
                time,
                weather,
                ..
            } = *lent;
            // The snapshot's chunk handles go before the level changes, so the
            // writes don't copy every chunk they touch.
            drop(chunks);
            for (pos, state) in sets {
                match self.parse_state(&state) {
                    Ok(id) => {
                        if let Err(e) = self.level_set(pos, id) {
                            log::warn!("level set-block at {pos:?} failed: {e}");
                        }
                    }
                    Err(e) => log::warn!("level set-block {state:?} refused: {e}"),
                }
            }
            for (min, max, kind) in removals {
                let inside = |p: Vec3| {
                    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
                    (min[0]..=max[0]).contains(&x)
                        && (min[1]..=max[1]).contains(&y)
                        && (min[2]..=max[2]).contains(&z)
                };
                if kind == "end_crystal" {
                    self.crystals.retain(|c| !inside(c.position));
                } else {
                    let ids: Vec<u32> = self
                        .carts
                        .iter()
                        .filter(|c| inside(c.position))
                        .map(|c| c.id)
                        .collect();
                    for id in ids {
                        self.release_vehicle_container(id);
                        self.carts.retain(|c| c.id != id);
                    }
                }
            }
            if let Some(ticks) = time {
                self.world.day_time = ticks.min(i64::MAX as u64) as i64;
            }
            if let Some((raining, thundering, duration)) = weather {
                let duration = duration.min(i32::MAX as u32) as i32;
                let w = &mut self.world.weather;
                w.raining = raining;
                w.thundering = thundering;
                if raining {
                    w.clear_time = 0;
                    w.rain_time = duration;
                    w.thunder_time = duration;
                } else {
                    w.clear_time = duration;
                    w.rain_time = 0;
                    w.thunder_time = 0;
                }
            }
        }

        fn lend_player_inventories(&mut self, host: Option<&LanHost>) {
            if !self.hears_players() {
                return;
            }
            let mut players = Vec::new();
            if self.options.execution_role.is_client()
                && self.remote.is_none()
                && let Some(p) = &self.player
            {
                let mut inv = vec![None; 36];
                for i in 0..36 {
                    inv[i] = self.inventory.get(i).cloned().flatten();
                }
                players.push(PlayerInvData {
                    selected: self.selected as u32,
                    uuid_str: self.player_uuid_string(),
                    dimension: self.dim.id().to_owned(),
                    position: [p.position.x, p.position.y, p.position.z],
                    conn: None,
                    inventory: inv,
                    offhand: self.offhand.clone(),
                    cursor: self.carried.clone(),
                    armor: self.armor.clone(),
                    xp_level: self.experience.level,
                });
            }
            let guests = host
                .or(self.lan.as_ref())
                .into_iter()
                .flat_map(|h| &h.hub.guests);
            for g in guests.filter(|g| g.placed) {
                let mut inv = vec![None; 36];
                for i in 0..36 {
                    inv[i] = g.inventory.get(i).cloned().flatten();
                }
                players.push(PlayerInvData {
                    selected: g.selected as u32,
                    uuid_str: uuid_string(g.uuid),
                    dimension: g.dimension.clone(),
                    position: g.position,
                    conn: Some(g.conn),
                    inventory: inv,
                    offhand: g.offhand.clone(),
                    cursor: g.carried.clone(),
                    armor: g.armor.clone(),
                    xp_level: g.xp_level,
                });
            }
            self.mods
                .mods
                .lock()
                .unwrap()
                .lend_player_inventories(Box::new(LentPlayerInventories {
                    mobs: {
                        let riders: std::collections::HashMap<u32, String> = host
                            .or(self.lan.as_ref())
                            .into_iter()
                            .flat_map(|h| &h.hub.guests)
                            .filter_map(|g| Some((g.vehicle?, uuid_string(g.uuid))))
                            .collect();
                        self.mobs
                            .iter()
                            .filter(|m| m.alive())
                            .map(|m| ServerMob {
                                id: m.id,
                                kind: m.kind.id.to_string(),
                                x: m.position.x,
                                y: m.position.y,
                                z: m.position.z,
                                width: f64::from(m.width()),
                                height: f64::from(m.height()),
                                owner: m.extra.owner.filter(|_| m.extra.tame).map(|o| {
                                    uuid_string(horizon_client::lan::playerdata::ints_uuid(o))
                                }),
                                ridden_by: riders.get(&m.id).cloned(),
                                uuid: self
                                    .persist
                                    .uuids
                                    .get(&m.id)
                                    .map(|u| {
                                        uuid_string(horizon_client::lan::playerdata::ints_uuid(*u))
                                    })
                                    .unwrap_or_default(),
                                health: m.health,
                            })
                            .collect()
                    },
                    players,
                    mob_dimension: self.dim.id().to_owned(),
                    mob_damages: Vec::new(),
                    hook_mobs: self.mods.hook_mobs.clone(),
                    mob_kinds: self.res.mob_types().keys().cloned().collect(),
                    item_ids: self
                        .mods
                        .item_ids
                        .get_or_init(|| {
                            std::sync::Arc::new(
                                self.res.items().items.keys().map(|k| k.to_string()).collect(),
                            )
                        })
                        .clone(),
                    removed_mobs: Vec::new(),
                    spawned_mobs: Vec::new(),
                    vehicles: self
                        .boats
                        .iter()
                        .map(|b| (b.id, [b.position.x, b.position.y, b.position.z]))
                        .chain(
                            self.carts
                                .iter()
                                .filter(|c| c.kind == crate::game::minecarts::CartKind::Rideable)
                                .map(|c| (c.id, [c.position.x, c.position.y, c.position.z])),
                        )
                        .collect(),
                    no_ai: Vec::new(),
                    anchored: Vec::new(),
                    mob_teleports: Vec::new(),
                    invulnerable: Vec::new(),
                    dropped: Vec::new(),
                    death_keeps: Vec::new(),
                    velocities: Vec::new(),
                    xp_levels: Vec::new(),
                    xp_clears: Vec::new(),
                    xp_points: Vec::new(),
                    damages: Vec::new(),
                    add_max_health: Vec::new(),
                    remove_max_health: Vec::new(),
                    set_attribute: Vec::new(),
                    remove_attribute: Vec::new(),
                    effects: Vec::new(),
                    clear_effects: Vec::new(),
                    clear_all_effects: Vec::new(),
                    freezes: Vec::new(),
                    teleports: Vec::new(),
                    action_bars: Vec::new(),
                    titles: Vec::new(),
                    clear_titles: Vec::new(),
                    create_boss_bars: Vec::new(),
                    update_boss_bars: Vec::new(),
                    remove_boss_bars: Vec::new(),
                    set_sidebars: Vec::new(),
                    dialogs: Vec::new(),
                    clear_sidebars: Vec::new(),
                }));
        }

        fn return_player_inventories(&mut self, mut host: Option<&mut LanHost>) {
            let Some(view) = self.mods.mods.lock().unwrap().take_player_inventories() else {
                return;
            };
            let view: Box<dyn std::any::Any> = view;
            let Ok(lent) = view.downcast::<LentPlayerInventories>() else {
                return;
            };
            for p in lent.players {
                if let Some(conn) = p.conn {
                    let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) else {
                        continue;
                    };
                    let Some(guest_idx) = host_ref.hub.guests.iter().position(|g| g.conn == conn)
                    else {
                        continue;
                    };
                    let cursor_changed = host_ref.hub.guests[guest_idx].carried != p.cursor;
                    let cursor_net = if cursor_changed {
                        Some(host_ref.hub.stack(&p.cursor))
                    } else {
                        None
                    };
                    let g = &mut host_ref.hub.guests[guest_idx];
                    let mut dirty = false;
                    if g.inventory != p.inventory {
                        g.inventory = p.inventory;
                        dirty = true;
                    }
                    if g.offhand != p.offhand {
                        g.offhand = p.offhand;
                        dirty = true;
                    }
                    if g.armor != p.armor {
                        g.armor = p.armor;
                        dirty = true;
                    }
                    if let Some(net) = cursor_net {
                        g.carried = p.cursor.clone();
                        g.send(&C::SetCursorItem(play::SetCursorItem { item: net }));
                    }
                    if dirty {
                        host_ref.hub.send_inventory(guest_idx);
                    }
                } else {
                    if self.inventory != p.inventory {
                        self.inventory = p.inventory;
                    }
                    if self.offhand != p.offhand {
                        self.offhand = p.offhand;
                    }
                    if self.armor != p.armor {
                        self.armor = p.armor;
                    }
                    if self.carried != p.cursor {
                        self.carried = p.cursor;
                    }
                }
            }
            for (_dim, pos, stack) in lent.dropped {
                self.spawn_item(stack, pos, [0.0, 0.0, 0.0], 10);
            }
            for (player, key) in lent.death_keeps {
                horizon_client::lan::death_policy::set(&player, key);
            }
            for (player, [vx, vy, vz]) in lent.velocities {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::SetEntityMotion(play::SetEntityMotion {
                        id: g.entity_id,
                        velocity: [vx, vy, vz],
                    }));
                    if let Some(m) = g.motion.as_mut() {
                        m.velocity = Vec3::new(vx, vy, vz);
                    }
                    continue;
                }
                if self.player_uuid_string() == player
                    && let Some(p) = self.player.as_mut()
                {
                    p.velocity = Vec3::new(vx, vy, vz);
                }
            }
            for (player, levels) in lent.xp_levels {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    give_levels(&mut g.xp_level, &mut g.xp_progress, &mut g.xp_total, levels);
                    continue;
                }
                if self.player_uuid_string() == player {
                    let e = &mut self.experience;
                    give_levels(&mut e.level, &mut e.progress, &mut e.total, levels);
                }
            }
            for player in lent.xp_clears {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref.hub.guests.iter_mut().find(|g| uuid_string(g.uuid) == player)
                {
                    (g.xp_level, g.xp_progress, g.xp_total) = (0, 0.0, 0);
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.experience = horizon_client::entities::Experience::default();
                }
            }
            for (player, points) in lent.xp_points {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref.hub.guests.iter_mut().find(|g| uuid_string(g.uuid) == player)
                {
                    let mut e = horizon_client::entities::Experience { level: g.xp_level, progress: g.xp_progress, total: g.xp_total };
                    e.give(points);
                    (g.xp_level, g.xp_progress, g.xp_total) = (e.level, e.progress, e.total);
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.experience.give(points);
                }
            }
            for mut damage in lent.damages {
                if let Some(victim) = self.mods.players.iter().find(|p| p.id == damage.player) {
                    damage.amount = self.mods.mods.lock().unwrap().incoming_damage(
                        victim,
                        None,
                        &damage.source,
                        damage.amount,
                    );
                }
                if damage.amount <= 0.0 {
                    continue;
                }
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) {
                    let guest_opt = host_ref
                        .hub
                        .guests
                        .iter()
                        .position(|g| uuid_string(g.uuid) == damage.player);
                    if let Some(i) = guest_opt {
                        let conn = host_ref.hub.guests[i].conn;
                        let g = &mut host_ref.hub.guests[i];
                        let final_damage = if damage.bypass_armor {
                            damage.amount
                        } else {
                            let (armor, toughness) = g
                                .armor
                                .iter()
                                .flatten()
                                .map(|s| horizon_client::mobs::spawning::armor_stats(&s.item))
                                .fold((0.0f32, 0.0f32), |(a, t), (x, y)| (a + x, t + y));
                            let divisor = 2.0 + toughness / 4.0;
                            let effective =
                                (armor - damage.amount / divisor).clamp(armor * 0.2, 20.0);
                            damage.amount * (1.0 - effective / 25.0)
                        };
                        g.health = (g.health - final_damage).max(0.0);
                        g.sent_health = None;
                        g.send(&C::HurtAnimation(play::HurtAnimation {
                            id: g.entity_id,
                            yaw: 0.0,
                        }));
                        host_ref.play.entry(conn).or_default().death_cause =
                            Some(format!("death.attack.{}", damage.source));
                        continue;
                    }
                }
                if self.player_uuid_string() == damage.player
                    && let Some(p) = self.player.as_mut()
                {
                    let _ = p.set_health((p.health.health() - damage.amount).max(0.0), false);
                }
            }
            for (id, amount, from) in lent.mob_damages {
                let Some(index) = self.mobs.iter().position(|m| m.id == id && m.alive()) else {
                    continue;
                };
                let at = self.mobs[index].position;
                let source = horizon_client::mobs::Damage {
                    kind: horizon_client::mobs::DamageKind::Magic,
                    attacker: None,
                    from: Some([from[0], at.y, from[1]]),
                };
                let old_health = self.mobs[index].health;
                if self.mobs[index].damage(amount, source) && self.mobs[index].health != old_health
                {
                    self.mob_damage_event(id);
                }
            }
            for id in lent.removed_mobs {
                self.take_mob_out(id);
            }
            for (_dim, at, data, vehicle) in lent.spawned_mobs {
                self.spawn_mod_mob(at, &data, vehicle);
            }
            for (id, no_ai) in lent.no_ai {
                if let Some(m) = self.mobs.iter_mut().find(|m| m.id == id && !m.removed) {
                    m.no_ai = no_ai;
                    if no_ai {
                        // Goals stop with the flag; the mob keeps no stale path.
                        m.ai.target = None;
                    }
                }
            }
            for (id, anchored) in lent.anchored {
                if let Some(m) = self.mobs.iter_mut().find(|m| m.id == id && !m.removed) {
                    m.anchored = anchored;
                    if anchored {
                        m.ai.nav.stop();
                    }
                }
            }
            for (id, at) in lent.mob_teleports {
                if let Some(m) = self.mobs.iter_mut().find(|m| m.id == id && !m.removed) {
                    m.position = Vec3::new(at[0], at[1], at[2]);
                    m.ai.nav.stop();
                }
            }
            for (id, invulnerable) in lent.invulnerable {
                if let Some(m) = self.mobs.iter_mut().find(|m| m.id == id && !m.removed) {
                    m.invulnerable_flag = invulnerable;
                }
            }
            for (player, id, amount) in lent.add_max_health {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    if g.motion.is_none() {
                        let pos = Vec3::new(g.position[0], g.position[1], g.position[2]);
                        g.motion = PlayerMotion::new(self.motion, pos).ok().map(Box::new);
                    }
                    let dirty = if let Some(m) = g.motion.as_mut() {
                        let _ =
                            m.set_modifier("minecraft:max_health", &id, amount, "add_value", true);
                        horizon_client::lan::attributes::take_dirty(&mut m.attributes)
                    } else {
                        Vec::new()
                    };
                    if !dirty.is_empty() {
                        g.send(&C::UpdateAttributes(play::UpdateAttributes {
                            id: g.entity_id,
                            values: dirty,
                        }));
                    }
                    continue;
                }
                if self.player_uuid_string() == player
                    && let Some(p) = self.player.as_mut()
                {
                    let _ = p.set_modifier("minecraft:max_health", &id, amount, "add_value", true);
                }
            }
            for (player, id) in lent.remove_max_health {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    let current_health = g.health;
                    let (dirty, clamped) = if let Some(m) = g.motion.as_mut() {
                        let _ =
                            m.set_modifier("minecraft:max_health", &id, 0.0, "add_value", false);
                        let dirty = horizon_client::lan::attributes::take_dirty(&mut m.attributes);
                        let clamped = m
                            .attributes
                            .key("minecraft:max_health")
                            .and_then(|k| {
                                m.attributes
                                    .value(
                                        Some(k),
                                        horizon_world::attribute_map::ValueKind::Computed,
                                    )
                                    .ok()
                            })
                            .and_then(|max| (current_health > max as f32).then_some(max as f32));
                        (dirty, clamped)
                    } else {
                        (Vec::new(), None)
                    };
                    if !dirty.is_empty() {
                        g.send(&C::UpdateAttributes(play::UpdateAttributes {
                            id: g.entity_id,
                            values: dirty,
                        }));
                    }
                    if let Some(max) = clamped {
                        g.health = max;
                        g.sent_health = None;
                    }
                    continue;
                }
                if self.player_uuid_string() == player
                    && let Some(p) = self.player.as_mut()
                {
                    let _ = p.set_modifier("minecraft:max_health", &id, 0.0, "add_value", false);
                }
            }
            for (player, attribute, id, amount, operation) in lent.set_attribute {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    if g.motion.is_none() {
                        let pos = Vec3::new(g.position[0], g.position[1], g.position[2]);
                        g.motion = PlayerMotion::new(self.motion, pos).ok().map(Box::new);
                    }
                    let dirty = if let Some(m) = g.motion.as_mut() {
                        let _ = m.set_modifier(&attribute, &id, amount, &operation, true);
                        horizon_client::lan::attributes::take_dirty(&mut m.attributes)
                    } else {
                        Vec::new()
                    };
                    if !dirty.is_empty() {
                        g.send(&C::UpdateAttributes(play::UpdateAttributes {
                            id: g.entity_id,
                            values: dirty,
                        }));
                    }
                    continue;
                }
                if self.player_uuid_string() == player
                    && let Some(p) = self.player.as_mut()
                {
                    let _ = p.set_modifier(&attribute, &id, amount, &operation, true);
                }
            }
            for (player, attribute, id) in lent.remove_attribute {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    let dirty = if let Some(m) = g.motion.as_mut() {
                        let _ = m.set_modifier(&attribute, &id, 0.0, "add_value", false);
                        horizon_client::lan::attributes::take_dirty(&mut m.attributes)
                    } else {
                        Vec::new()
                    };
                    if !dirty.is_empty() {
                        g.send(&C::UpdateAttributes(play::UpdateAttributes {
                            id: g.entity_id,
                            values: dirty,
                        }));
                    }
                    continue;
                }
                if self.player_uuid_string() == player
                    && let Some(p) = self.player.as_mut()
                {
                    let _ = p.set_modifier(&attribute, &id, 0.0, "add_value", false);
                }
            }
            for eff in lent.effects {
                if let Some(def) = horizon_client::brewing::effect(&eff.effect) {
                    if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) {
                        let guest_idx = host_ref
                            .hub
                            .guests
                            .iter()
                            .position(|g| uuid_string(g.uuid) == eff.player);
                        if let Some(i) = guest_idx {
                            let mut inst = horizon_client::effects::EffectInstance::new(
                                def.id,
                                eff.duration_ticks as i32,
                                eff.amplifier as i32,
                            );
                            inst.visible = eff.show_particles;
                            host_ref.hub.guests[i].effects.add(inst);
                            host_ref.hub.sync_effects(i);
                            continue;
                        }
                    }
                    if self.player_uuid_string() == eff.player {
                        let mut inst = horizon_client::effects::EffectInstance::new(
                            def.id,
                            eff.duration_ticks as i32,
                            eff.amplifier as i32,
                        );
                        inst.visible = eff.show_particles;
                        self.add_player_effect(inst);
                    }
                }
            }
            for (player, effect) in lent.clear_effects {
                let name = effect.trim_start_matches("minecraft:");
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) {
                    let guest_idx = host_ref
                        .hub
                        .guests
                        .iter()
                        .position(|g| uuid_string(g.uuid) == player);
                    if let Some(i) = guest_idx {
                        host_ref.hub.guests[i].effects.list.retain(|e| e.id != name);
                        host_ref.hub.sync_effects(i);
                        continue;
                    }
                }
                if self.player_uuid_string() == player {
                    self.potions.effects.list.retain(|e| e.id != name);
                    self.apply_effect_status();
                }
            }
            for player in lent.clear_all_effects {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) {
                    let guest_idx = host_ref
                        .hub
                        .guests
                        .iter()
                        .position(|g| uuid_string(g.uuid) == player);
                    if let Some(i) = guest_idx {
                        host_ref.hub.guests[i].effects.clear();
                        host_ref.hub.sync_effects(i);
                        continue;
                    }
                }
                if self.player_uuid_string() == player {
                    self.potions.effects.clear();
                    self.apply_effect_status();
                }
            }
            for (player, ticks) in lent.freezes {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.freeze_ticks = ticks;
                    g.freeze_pos = Some(g.position);
                    g.send(&C::SetEntityMotion(play::SetEntityMotion {
                        id: g.entity_id,
                        velocity: [0.0, 0.0, 0.0],
                    }));
                    continue;
                }
            }
            for tp in lent.teleports {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut()) {
                    let guest_idx = host_ref
                        .hub
                        .guests
                        .iter()
                        .position(|g| uuid_string(g.uuid) == tp.player);
                    if let Some(i) = guest_idx {
                        let pos = [tp.x, tp.y, tp.z];
                        let g = &mut host_ref.hub.guests[i];
                        g.dimension = tp.dimension;
                        g.position = pos;
                        g.previous_position = pos;
                        if let Some(yaw) = tp.yaw {
                            g.yaw = yaw;
                        }
                        if let Some(pitch) = tp.pitch {
                            g.pitch = pitch;
                        }
                        host_ref.hub.teleport(i, Some(pos));
                        continue;
                    }
                }
                if self.player_uuid_string() == tp.player {
                    if let Some(p) = self.player.as_mut() {
                        p.position = Vec3::new(tp.x, tp.y, tp.z);
                    }
                    if let Some(yaw) = tp.yaw {
                        self.yaw = yaw;
                    }
                    if let Some(pitch) = tp.pitch {
                        self.pitch = pitch;
                    }
                }
            }
            for (player, text) in lent.action_bars {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::SetActionBarText(play::Text {
                        text: component_nbt(&Text::literal(&text).component()),
                    }));
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.titles.set_overlay(Text::literal(&text), false);
                }
            }
            for (player, title, subtitle, fade_in, stay, fade_out) in lent.titles {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    if fade_in.is_some() || stay.is_some() || fade_out.is_some() {
                        g.send(&C::SetTitlesAnimation(play::TitlesAnimation {
                            fade_in: fade_in.unwrap_or(10) as i32,
                            stay: stay.unwrap_or(70) as i32,
                            fade_out: fade_out.unwrap_or(20) as i32,
                        }));
                    }
                    if let Some(sub) = &subtitle {
                        g.send(&C::SetSubtitleText(play::Text {
                            text: component_nbt(&Text::literal(sub).component()),
                        }));
                    }
                    g.send(&C::SetTitleText(play::Text {
                        text: component_nbt(&Text::literal(&title).component()),
                    }));
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.titles.set_times(
                        fade_in.unwrap_or(10) as i32,
                        stay.unwrap_or(70) as i32,
                        fade_out.unwrap_or(20) as i32,
                    );
                    if let Some(sub) = &subtitle {
                        self.titles.set_subtitle(Text::literal(sub));
                    }
                    self.titles.set_title(Text::literal(&title));
                }
            }
            for (player, reset_times) in lent.clear_titles {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::ClearTitles(play::Bool1 { value: reset_times }));
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.titles.clear();
                    if reset_times {
                        self.titles.reset_times();
                    }
                }
            }
            for (player, bar) in lent.create_boss_bars {
                let id_u128 = boss_bar_id_to_u128(&bar.id);
                let color = match bar.color {
                    BossBarColor::Pink => 0,
                    BossBarColor::Blue => 1,
                    BossBarColor::Red => 2,
                    BossBarColor::Green => 3,
                    BossBarColor::Yellow => 4,
                    BossBarColor::Purple => 5,
                    BossBarColor::White => 6,
                };
                let overlay = match bar.division {
                    BossBarDivision::Progress => 0,
                    BossBarDivision::NotchedSix => 1,
                    BossBarDivision::NotchedTen => 2,
                    BossBarDivision::NotchedTwelve => 3,
                    BossBarDivision::NotchedTwenty => 4,
                };
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::Add {
                            name: component_nbt(&Text::literal(&bar.title).component()),
                            progress: bar.health.clamp(0.0, 1.0),
                            color,
                            overlay,
                            darken: bar.darken_sky,
                            music: bar.dragon_music,
                            fog: bar.create_fog,
                        },
                    }));
                    continue;
                }
            }
            for (player, bar) in lent.update_boss_bars {
                let id_u128 = boss_bar_id_to_u128(&bar.id);
                let color = match bar.color {
                    BossBarColor::Pink => 0,
                    BossBarColor::Blue => 1,
                    BossBarColor::Red => 2,
                    BossBarColor::Green => 3,
                    BossBarColor::Yellow => 4,
                    BossBarColor::Purple => 5,
                    BossBarColor::White => 6,
                };
                let overlay = match bar.division {
                    BossBarDivision::Progress => 0,
                    BossBarDivision::NotchedSix => 1,
                    BossBarDivision::NotchedTen => 2,
                    BossBarDivision::NotchedTwelve => 3,
                    BossBarDivision::NotchedTwenty => 4,
                };
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::UpdateName {
                            name: component_nbt(&Text::literal(&bar.title).component()),
                        },
                    }));
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::UpdateProgress {
                            progress: bar.health.clamp(0.0, 1.0),
                        },
                    }));
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::UpdateStyle { color, overlay },
                    }));
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::UpdateProperties {
                            darken: bar.darken_sky,
                            music: bar.dragon_music,
                            fog: bar.create_fog,
                        },
                    }));
                    continue;
                }
            }
            for (player, id) in lent.remove_boss_bars {
                let id_u128 = boss_bar_id_to_u128(&id);
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::BossEvent(play::BossEvent {
                        id: id_u128,
                        action: play::BossAction::Remove,
                    }));
                    continue;
                }
            }
            for (player, dialog) in lent.dialogs {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    match dialog {
                        Some(dialog) => g.send(&C::ShowDialog(play::ShowDialog {
                            dialog: play::DialogHolder::Direct(dialog),
                        })),
                        None => g.send(&C::ClearDialog(horizon_protocol::packets::Empty)),
                    }
                }
            }
            for (player, title, lines, blank_numbers) in lent.set_sidebars {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    let obj_name = "sidebar".to_string();
                    g.send(&C::SetObjective(play::SetObjective {
                        name: obj_name.clone(),
                        method: 1,
                        display: None,
                    }));
                    g.send(&C::SetObjective(play::SetObjective {
                        name: obj_name.clone(),
                        method: 0,
                        display: Some((
                            component_nbt(&if blank_numbers {
                                serde_json::from_str::<serde_json::Value>(&title)
                                    .ok()
                                    .filter(|v| v.is_object())
                                    .unwrap_or_else(|| Text::literal(&title).component())
                            } else {
                                Text::literal(&title).component()
                            }),
                            0,
                            blank_numbers.then_some(play::NumberFormat::Blank),
                        )),
                    }));
                    g.send(&C::SetDisplayObjective(play::SetDisplayObjective {
                        slot: 1,
                        objective: obj_name.clone(),
                    }));
                    for (idx, line) in lines.iter().enumerate() {
                        let score = (lines.len() - idx) as i32;
                        g.send(&C::SetScore(play::SetScore {
                            owner: line.clone(),
                            objective: obj_name.clone(),
                            score,
                            display: None,
                            number_format: blank_numbers.then_some(play::NumberFormat::Blank),
                        }));
                    }
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.load_scoreboard();
                    self.score
                        .board
                        .display
                        .insert("sidebar".into(), "sidebar".into());
                }
            }
            for player in lent.clear_sidebars {
                if let Some(host_ref) = host.as_deref_mut().or(self.lan.as_mut())
                    && let Some(g) = host_ref
                        .hub
                        .guests
                        .iter_mut()
                        .find(|g| uuid_string(g.uuid) == player)
                {
                    g.send(&C::SetDisplayObjective(play::SetDisplayObjective {
                        slot: 1,
                        objective: String::new(),
                    }));
                    g.send(&C::SetObjective(play::SetObjective {
                        name: "sidebar".to_string(),
                        method: 1,
                        display: None,
                    }));
                    continue;
                }
                if self.player_uuid_string() == player {
                    self.load_scoreboard();
                    self.score.board.display.remove("sidebar");
                }
            }
        }
    }

    fn boss_bar_id_to_u128(id: &str) -> u128 {
        if let Some(ints) = horizon_client::save::uuid_from_text(id) {
            let b0 = (ints[0] as u32 as u128) << 96;
            let b1 = (ints[1] as u32 as u128) << 64;
            let b2 = (ints[2] as u32 as u128) << 32;
            let b3 = ints[3] as u32 as u128;
            return b0 | b1 | b2 | b3;
        }
        let mut h1: u64 = 0xcbf29ce484222325;
        let mut h2: u64 = 0x100000001b3;
        for &b in id.as_bytes() {
            h1 = (h1 ^ (b as u64)).wrapping_mul(0x100000001b3);
            h2 = (h2 ^ (b as u64)).wrapping_mul(0x517cc1b727220a95);
        }
        ((h1 as u128) << 64) | (h2 as u128)
    }
}

/// The body's synchronous damage path shares the server-owned runtime. No
/// inventories or world writes are lent here, preventing recursive mutation.
#[cfg(feature = "mods")]
pub(super) fn damage_hook(
    mods: std::sync::Arc<std::sync::Mutex<horizon_mods::Mods>>,
    mut victim: horizon_mods::ServerPlayer,
) -> horizon_client::health::DamageHook {
    horizon_client::health::DamageHook::new(move |event| {
        [victim.x, victim.y, victim.z] = event.position;
        victim.health = event.health;
        // `try_lock`, not `lock`: a mod call that damages a player runs this
        // hook while `Mods` is already locked on this thread, and blocking
        // there would deadlock. In that re-entrant case the damage goes
        // through unfiltered (no fall or frozen immunity or team protection).
        match mods.try_lock() {
            Ok(mut runtime) => {
                let dealt =
                    runtime.incoming_damage(&victim, event.attacker, event.source, event.amount);
                // Leaf L23: a hit that landed between two players tags both (combat logging).
                if dealt > 0.0
                    && let Some(hitter) = event.attacker.and_then(|a| a.player_id.as_deref())
                {
                    horizon_client::lan::combat_tag::tag(hitter, &victim.id);
                }
                dealt
            }
            Err(_) => event.amount,
        }
    })
}

#[cfg(feature = "mods")]
pub(super) use run::uuid_string;
