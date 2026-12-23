# Click Villagers

A Horizon server mod: pick villagers up as items, anchor them, claim them, and let hoppers collect them.
It is a port of **ClickVillagers by Clickism** ([Modrinth](https://modrinth.com/mod/clickvillagers),
[GitHub](https://github.com/Clickism/ClickVillagers)) and, like the original, is licensed **GPL-3.0-only**
(see `LICENSE`). The behaviour follows the original's description; the code and the texts are new.

Needs mod API level 11 (entity interaction, mob data, remove/spawn mob, NoAI, give-stack, hopper pickup).

## What players do

| Action | Result |
| --- | --- |
| **Shift + right-click** a villager (any item except the ones in `pickup.ignore_items`) | The villager becomes a **villager head** in your inventory with all its data: profession, level, trades, gossip, name, biome type, health. A full inventory drops the head at your feet. |
| **Place the head** (right-click a block) | The same villager stands there again, with the same UUID. The head is used up. A copy of a head places nothing. |
| **Shift + right-click with shears** | **Anchor**: the villager cannot walk on its own but can be pushed. Again to release. |
| **Shift + right-click with any shovel** | **Claim**: you own the villager. Claimed villagers take no damage, only their owner picks them up, and the owner decides who trades. |
| **Shift + right-click** your claimed villager (with or without a shovel) | Its **menu**: trading (open to everyone, partners only, owner only), trading partners, villager type (biome), pick up, give up the claim. |
| A hopper with a villager in its pickup area | The hopper takes the villager as a head. Babies and claimed villagers are left alone. |

The head's description shows the profession and level, the **important trades** (librarians: enchanted books
with their level and price; armorers and smiths: enchanted and diamond gear; clerics, cartographers,
leatherworkers: their valuable trades), how many trades are available or sold out, the **owner**, the **trading
status** and whether it is **anchored**.

Java players see the menu as a vanilla dialog; Bedrock players (Geyser) get it as a form. Feedback appears in
the action bar.

## Configuration

`horizon-mods/.horizon-mod-data/clickvillagers/config.toml` is written with the defaults from `config.toml` on
first start. Edit it with the server stopped. Keys: `pickup.*`, `anchor.*`, `claim.*`, `hopper.enabled`,
`trade_reset.enabled` (off by default), `tooltip.*`, `head.texture`. Invalid values keep the mod from starting.

Hoppers taking villagers is on by default, as in the original; set `hopper.enabled = false` for villager breeders
that use hoppers under the villagers.

## How nothing is lost or duplicated

- The villager leaves the world in the same server call that puts its head in your inventory. If the head cannot be
  made, the villager is spawned back where it stood.
- Each head carries a one-use token kept in the mod's storage; placing a head spends it. A copied head (creative
  mode, an item duplication bug) is refused, so a villager never stands in the world twice.
- Claims and tokens live in `state.json` in the mod's data folder (atomic file replacement).

## Building

From this folder: `cargo-horizon-mod build`; copy `target/horizon-mod/clickvillagers.hmod` into the server's
`horizon-mods/` and add `mod.clickvillagers:true` to `horizon-mods.txt`. Checks in `checks/` run with the
Mineflayer harness (see `tools/fixtures/server-mod-hooks/README.md`).
