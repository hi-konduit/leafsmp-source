#!/usr/bin/env python3
"""Build the world datapack that enforces the Leaf SMP exclusive-reward rules from config.toml [temples.exclusive].

  python3 tools/leaf/gen_poi_datapack.py [--config mods-local/leafsmp/config.toml] [--vanilla <data/minecraft dir>]
                                          [--out mods-local/leafsmp/datapack/leafkeys]

What the pack does (everything is read from [temples.exclusive], so changing the lists and regenerating changes it):
  * enchantment tags: the exclusive enchants leave non_treasure/treasure (so villagers, loot, fishing, mobs lose
    them) and in_enchanting_table lists them explicitly (so the one Autumn table offers them);
  * loot tables: every vanilla table with an exclusive enchant, netherite item, ancient debris or exclusive rare item
    is copied with those entries removed; blocks/ancient_debris drops nothing;
  * recipes: blocked_crafts recipes become uncraftable (need a barrier);
  * rare totems: loot_table/entities/evoker.json drops a Totem of Undying only when a player kills the evoker, with
    --evoker-totem-chance (default 0.05; vanilla gives one every time, which makes raid farms a totem printer);
  * worldgen: ancient debris features can no longer place anything (existing chunks keep theirs, but drop nothing).
"""
import argparse, json, pathlib, shutil, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
ap = argparse.ArgumentParser()
ap.add_argument("--config", default=str(ROOT / "mods-local/leafsmp/config.toml"))
ap.add_argument("--vanilla", default=str(pathlib.Path.home() / "pumpkin-e2e-17/fresh/resources/data/minecraft"))
ap.add_argument("--out", default=str(ROOT / "mods-local/leafsmp/datapack/leafkeys"))
ap.add_argument("--evoker-totem-chance", type=float, default=0.05,
                help="chance a player-killed vanilla evoker drops a Totem of Undying (vanilla: always)")
a = ap.parse_args()

ex = tomllib.loads(pathlib.Path(a.config).read_text())["temples"]["exclusive"]
van = pathlib.Path(a.vanilla)
out = pathlib.Path(a.out)
if out.exists():
    shutil.rmtree(out)
data = out / "data/minecraft"

def put(rel, obj):
    p = data / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(obj, indent=2) + "\n")

(out).mkdir(parents=True)
(out / "pack.mcmeta").write_text(json.dumps({"pack": {"pack_format": 99, "min_format": [1, 0], "max_format": [999, 0], "description": "Leaf SMP exclusive rewards (generated)"}}) + "\n")

enchants = ex["enchants"]
banned_items = set(ex["rare_items"]) | set(ex["netherite_items"])
banned = set(enchants) | banned_items

# --- enchantment tags
def tag(name):
    return json.loads((van / "tags/enchantment" / f"{name}.json").read_text())["values"]
for name in ("non_treasure", "treasure"):
    put(f"tags/enchantment/{name}.json", {"replace": True, "values": [v for v in tag(name) if v not in enchants]})
put("tags/enchantment/in_enchanting_table.json", {"replace": True, "values": ["#minecraft:non_treasure", *enchants]})

# --- loot tables
def has(node):
    # Any netherite item or block (gear, blocks, templates) counts, not just the listed ones.
    text = json.dumps(node)
    return any(b in text for b in banned) or '"minecraft:netherite' in text
def prune(node):
    if isinstance(node, dict):
        return {k: prune(v) for k, v in node.items()}
    if isinstance(node, list):
        if node and all(isinstance(x, dict) for x in node):
            return [prune(x) for x in node if not has(x)]
        return [prune(x) for x in node if not (isinstance(x, str) and (x in banned or x.startswith('minecraft:netherite')))]
    return node
alt = van / "datapacks/trade_rebalance/data/minecraft"
changed = []
for base in [van, alt]:
    for f in sorted((base / "loot_table").rglob("*.json")):
        rel = f.relative_to(base)
        obj = json.loads(f.read_text())
        # Block drops (a netherite block a player crafted, an elytra-free anything) stay vanilla, except debris below.
        if rel.parts[1] != 'blocks' and has(obj):
            put(rel, prune(obj))
            changed.append(str(rel))
put("loot_table/blocks/ancient_debris.json", {"type": "minecraft:block", "pools": []})

# --- rare totems: vanilla evoker.json with the totem pool gated by killed_by_player + random_chance.
evoker = json.loads((van / "loot_table/entities/evoker.json").read_text())
assert "totem_of_undying" in json.dumps(evoker["pools"][0]), "evoker pool 0 is no longer the totem"
evoker["pools"][0]["condition"] = {"type": "minecraft:all_of", "terms": [
    {"type": "minecraft:killed_by_player"},
    {"type": "minecraft:random_chance", "chance": a.evoker_totem_chance}]}
put("loot_table/entities/evoker.json", evoker)

# --- recipes
for item in ex["blocked_crafts"]:
    name = item.split(":")[-1]
    put(f"recipe/{name}.json", {"type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:barrier"], "result": {"id": item}})

# --- worldgen
never = {"predicate_type": "minecraft:block_match", "block": "minecraft:barrier"}
for size, n in (("large", 3), ("small", 2)):
    put(f"worldgen/feature/ore_ancient_debris_{size}.json", {"type": "minecraft:scattered_ore", "discard_chance_on_air_exposure": 1.0, "size": n,
        "targets": [{"state": "minecraft:barrier", "target": never}]})

print(f"wrote {out}: tags non_treasure/treasure/in_enchanting_table, {len(changed)} loot tables pruned, ancient_debris drops nothing, recipes {ex['blocked_crafts']}")
for c in changed:
    print("  pruned", c)
