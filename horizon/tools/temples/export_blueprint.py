#!/usr/bin/env python3
"""Turn a gen.py `--dump-model` file into the compact blueprint the leafsmp mod loads (auto-repair).

  python3 -I export_blueprint.py --model winter-model.json.gz --out mods-local/leafsmp/blueprints/winter.bin

Natural blocks are left out (the same ones the generators treat as natural in verify: grass, dirt, water, vines,
lily pads, cactus, bamboo and ground plants) and so is air. Boxes of blocks that need a neighbour (torches,
rails, ...) come last so they are put back after what holds them. Format (all integers LEB128 varints, zigzag for
signed): "LBP1", palette count, then each state as length + utf-8, box count, then per box: palette index,
x1 y1 z1 (zigzag), x2-x1 y2-y1 z2-z1.
"""
import argparse, gzip, json, sys
from collections import defaultdict
from pathlib import Path

NATURAL = ("grass_block", "short_grass", "tall_grass", "grass", "fern", "large_fern", "dirt", "coarse_dirt", "rooted_dirt",
           "podzol", "mycelium", "water", "vine", "lily_pad", "cactus", "bamboo", "air", "cave_air", "void_air")
DEPENDENT = ("torch", "lantern", "light[", "rail", "flower_pot", "potted", "sapling", "button", "lever", "carpet", "banner",
             "sign", "pane", "bars", "fence", "wall", "candle", "chain", "bell", "bush", "petals", "end_rod", "campfire",
             "door", "trapdoor", "ladder", "head", "skull", "snow[", "moss_carpet", "pointed_dripstone", "cocoa", "kelp")


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def zig(n):
    return varint((n << 1) ^ (n >> 63))


def merge(cells):
    """Greedy boxes of a set of (x, y, z)."""
    rows = defaultdict(list)
    for x, y, z in cells:
        rows[(y, z)].append(x)
    runs = defaultdict(list)
    for (y, z), xs in rows.items():
        xs.sort()
        s = p = xs[0]
        for x in xs[1:]:
            if x != p + 1:
                runs[(y, s, p)].append(z)
                s = x
            p = x
        runs[(y, s, p)].append(z)
    slabs = defaultdict(list)
    for (y, x1, x2), zs in runs.items():
        zs.sort()
        s = p = zs[0]
        for z in zs[1:]:
            if z != p + 1:
                slabs[(x1, x2, s, p)].append(y)
                s = z
            p = z
        slabs[(x1, x2, s, p)].append(y)
    out = []
    for (x1, x2, z1, z2), ys in slabs.items():
        ys.sort()
        s = p = ys[0]
        for y in ys[1:]:
            if y != p + 1:
                out.append((x1, s, z1, x2, p, z2))
                s = y
            p = y
        out.append((x1, s, z1, x2, p, z2))
    return out


def encode(model):
    states = []
    for blk, cells in model["blocks"].items():
        name = blk.split("[")[0].removeprefix("minecraft:")
        if name in NATURAL or not cells:
            continue
        states.append((any(k in blk for k in DEPENDENT), blk if blk.startswith("minecraft:") else "minecraft:" + blk, cells))
    states.sort(key=lambda s: (s[0], s[1]))
    pal = bytearray()
    body = bytearray()
    n = 0
    for i, (_, blk, cells) in enumerate(states):
        b = blk.encode()
        pal += varint(len(b)) + b
        for (x1, y1, z1, x2, y2, z2) in merge({tuple(c) for c in cells}):
            body += varint(i) + zig(x1) + zig(y1) + zig(z1) + varint(x2 - x1) + varint(y2 - y1) + varint(z2 - z1)
            n += 1
    return b"LBP1" + varint(len(states)) + bytes(pal) + varint(n) + bytes(body), len(states), n, sum(len(c) for _, _, c in states)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    data, ns, nb, cells = encode(json.load(gzip.open(a.model, "rt")))
    Path(a.out).write_bytes(data)
    print(f"{a.out}: {ns} block states, {nb} boxes, {cells} cells, {len(data)} bytes", file=sys.stderr)
