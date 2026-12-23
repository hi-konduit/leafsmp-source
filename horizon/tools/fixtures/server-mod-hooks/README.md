# Server-mod integration fixture

**Test servers only.** This mod chats every hook to players ("[Server hooks] sneak <player> true") and adds `/inv`.
A live server must run with `mod.server_hooks:false`; leafsmp does not depend on it (see LEAF.md, Deploy).

This SDK mod observes every API 0.3 hook over vanilla system-chat packets. It
uses no game-specific test bypass. `/hooks` reports the number of tick calls;
`/hooks error` exercises red command feedback. Events include the acting player's
name, the canonical block state and position, or the online-player count.

Build with the source tree's `cargo-horizon-mod build` from this directory, then
install `target/horizon-mod/server_hooks.hmod` and the SDK's `welcome.hmod` in the
dedicated server's `horizon-mods/`. Enable both in `horizon-mods.txt`:

```text
mod.server_hooks:true
mod.welcome:true
```

Build the dedicated engine with `--no-default-features --features mods`. Start
`horizon-server` with that engine configured in `server.toml`. The tests use
Mineflayer through ViaProxy, exercising the same vanilla protocol as players.

The two JavaScript checks are meant to be copied into an agent-harness e2e
`bot/checks/` folder, beside its other checks. They use that harness's `../lib`
and `../slot` modules. `LEAF-SERVER-MODS` tests all hooks plus the SDK example;
`LEAF-MODS-PERSISTENCE` runs after a server restart and requires the first check
to have populated the example's storage. Run with `E2E_SLOT=15` and Node 22.
The slot must contain a living, operator `HarnessBot` for the vanilla arena setup.
The second client, `LeafGuest`, is not an operator.

Local evidence and scope are recorded in `docs/leaf-mods/REPORT.md`.

`LEAF-MOD-VISUALS` exercises the generic level cosmetics over the client protocol:
`/level visual <label>` creates or updates one item marker and emits dust and a
positional sound; `/level visual-remove` removes it. The check verifies equipment,
metadata, stable identity on update, removal, and invalid argument rejection.
