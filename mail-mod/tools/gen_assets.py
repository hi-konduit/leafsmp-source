#!/usr/bin/env python3
"""Generate the LS-25 leafmail pixel art, both resource packs and the verification previews.
Run: /path/to/python tools/gen_assets.py   (needs Pillow + numpy). Every texel is hand-placed
from the ASCII maps below: no gradients, no noise, nearest-neighbour everywhere."""
import json, os, sys, zipfile, hashlib, math
import numpy as np
from PIL import Image, ImageDraw, ImageFont
sys.path.insert(0, os.path.dirname(__file__))
from render3d import Scene, rot_zyx, view_matrix

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "pack-src")
DIST = os.path.join(ROOT, "dist")
PREV = os.path.join(ROOT, "previews")
VANILLA = "vanilla/parrot_grey.png"  # supply from your own Minecraft assets
for d in (SRC, DIST, PREV):
    os.makedirs(d, exist_ok=True)

def hexc(h):
    h = h.lstrip("#")
    return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 255)

# ------------------------------------------------------------------ pigeon (32x32 parrot UV sheet)
PAL = {
    "0": hexc("8c929a"),  # body grey
    "1": hexc("727982"),  # shade
    "2": hexc("a9aeb5"),  # highlight
    "b": hexc("c7cbd0"),  # pale belly
    "k": hexc("2f343b"),  # charcoal wing / tail bars
    "e": hexc("4f8f6a"),  # emerald sheen
    "E": hexc("6fb08a"),  # emerald light
    "p": hexc("7c5c8a"),  # muted purple sheen
    "P": hexc("9a7aa8"),  # purple light
    "o": hexc("d97a2b"),  # orange-amber
    "O": hexc("eda24c"),  # orange light
    "d": hexc("a8581b"),  # orange dark
    "D": hexc("3a3f47"),  # dark beak base
    "c": hexc("d4d8dd"),  # cere (waxy beak base)
    "x": hexc("15171b"),  # eye
}

# vanilla ParrotModel cubes: name -> (texOffs u,v ; size w,h,d ; addBox min x,y,z)
CUBES = {
    "head":    ((2, 2),  (2, 3, 2), (-1, -1.5, -1)),
    "head2":   ((10, 0), (2, 1, 4), (-1, -0.5, -2)),
    "beak1":   ((11, 7), (1, 2, 1), (-0.5, -1, -0.5)),
    "beak2":   ((16, 7), (1, 2, 1), (-0.5, 0, -0.5)),
    "feather": ((2, 18), (0, 5, 4), (0, -4, -2)),
    "body":    ((2, 8),  (3, 6, 3), (-1.5, 0, -1.5)),
    "tail":    ((22, 1), (3, 4, 1), (-1.5, -1, -1)),
    "wing":    ((19, 8), (1, 5, 3), (-0.5, 0, -1.5)),   # left_wing and right_wing share texOffs
    "leg":     ((14, 18), (1, 2, 1), (-0.5, 0, -0.5)),  # left_leg and right_leg share texOffs
}

def face_rects(u, v, w, h, d):
    return {
        "top": (u + d, v, w, d), "bottom": (u + d + w, v, w, d),
        "right": (u, v + d, d, h), "front": (u + d, v + d, w, h),
        "left": (u + d + w, v + d, d, h), "back": (u + 2 * d + w, v + d, w, h),
    }

# ASCII face maps (rows top->bottom, columns follow increasing u). '.' = transparent.
FACES = {
    "head": {
        "top":    ["12", "02"],
        "bottom": ["bb", "bb"],
        "right":  ["02", "1x", "pE"],    # u2 = back .. u3 = front; eye next to the face
        "front":  ["02", "22", "Ee"],
        "left":   ["20", "x1", "eP"],    # u6 = front .. u7 = back
        "back":   ["11", "11", "pP"],
    },
    "head2": {
        "top":    ["11", "00", "22", "00"],   # rows run back -> front
        "bottom": ["bb"] * 4,
        "right":  ["0020"],
        "front":  ["00"],
        "left":   ["0200"],
        "back":   ["11"],
    },
    "beak1": {   # dark base with waxy cere
        "top": ["c"], "bottom": ["D"],
        "right": ["c", "D"], "front": ["c", "D"], "left": ["c", "D"], "back": ["1", "D"],
    },
    "beak2": {   # bright amber tip
        "top": ["O"], "bottom": ["d"],
        "right": ["o", "d"], "front": ["O", "o"], "left": ["o", "d"], "back": ["d", "d"],
    },
    "feather": {  # tiny swept-back crown tuft (right face u2..5 back->front; left face u6..9 front->back)
        "right": ["....", "....", "01..", "11..", "1..."],
        "left":  ["....", "....", "..10", "..11", "...1"],
    },
    "body": {
        "top":    ["101", "020", "ePE"],
        "bottom": ["bbb", "bbb", "2b2"],
        "right":  ["1pE", "1eP", "100", "102", "1b2", "11b"],
        "front":  ["ePE", "pEe", "2b2", "bbb", "bbb", "2b2"],
        "left":   ["Ep1", "Pe1", "001", "201", "2b1", "b11"],
        "back":   ["PEp", "1e1", "101", "010", "101", "111"],
    },
    "tail": {
        "top": ["111"], "bottom": ["kkk"],
        "right": ["1", "1", "1", "k"], "front": ["010", "010", "101", "kkk"],
        "left": ["1", "1", "1", "k"], "back": ["010", "101", "101", "kkk"],
    },
    "wing": {    # two crisp charcoal bars (rows 1 and 3); same on both outer faces
        "top": ["2", "0", "1"], "bottom": ["1", "1", "1"],
        "right": ["202", "kkk", "020", "kkk", "111"], "front": ["2", "k", "0", "k", "1"],
        "left": ["202", "kkk", "020", "kkk", "111"], "back": ["2", "k", "0", "k", "1"],
    },
    "leg": {     # orange-amber feet
        "top": ["O"], "bottom": ["d"],
        "right": ["o", "d"], "front": ["O", "o"], "left": ["o", "d"], "back": ["o", "d"],
    },
}

def paint_pigeon():
    img = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
    used = set()
    for name, ((u, v), (w, h, d), _) in CUBES.items():
        rects = face_rects(u, v, w, h, d)
        for face, rows in FACES[name].items():
            x0, y0, rw, rh = rects[face]
            assert rw > 0 and rh > 0, (name, face)
            assert len(rows) == rh and all(len(r) == rw for r in rows), (name, face, rw, rh, rows)
            for j, row in enumerate(rows):
                for i, ch in enumerate(row):
                    if ch == ".":
                        continue
                    xy = (x0 + i, y0 + j)
                    assert xy not in used, ("overlap", name, face, xy)
                    used.add(xy)
                    img.putpixel(xy, PAL[ch])
    return img, used

def uv_cover():
    """Every texel inside any UV rectangle of the vanilla parrot geometry."""
    cov = set()
    for name, ((u, v), (w, h, d), _) in CUBES.items():
        for face, (x0, y0, rw, rh) in face_rects(u, v, w, h, d).items():
            for j in range(rh):
                for i in range(rw):
                    cov.add((x0 + i, y0 + j))
    return cov

# vanilla ParrotModel.createBodyLayer poses: part -> (parent, offset(x,y,z), rot(x,y,z), cube)
POSES = {
    "body":        (None, (0, 16.5, -3), (0.4937, 0, 0), "body"),
    "tail":        (None, (0, 21.07, 1.16), (1.015, 0, 0), "tail"),
    "left_wing":   (None, (1.5, 16.94, -2.76), (-0.6981, -3.1416, 0), "wing"),
    "right_wing":  (None, (-1.5, 16.94, -2.76), (-0.6981, -3.1416, 0), "wing"),
    "head":        (None, (0, 15.69, -2.76), (0, 0, 0), "head"),
    "head2":       ("head", (0, -2, -1), (0, 0, 0), "head2"),
    "beak1":       ("head", (0, -0.5, -1.5), (0, 0, 0), "beak1"),
    "beak2":       ("head", (0, -1.75, -2.45), (0, 0, 0), "beak2"),
    "feather":     ("head", (0, -2.15, 0.15), (-0.2214, 0, 0), "feather"),
    "left_leg":    (None, (1, 22, -1.05), (-0.0299, 0, 0), "leg"),
    "right_leg":   (None, (-1, 22, -1.05), (-0.0299, 0, 0), "leg"),
}

def part_transform(name):
    parent, off, rot, _ = POSES[name]
    R = rot_zyx(*rot)
    t = np.array(off, float)
    if parent is None:
        return R, t
    PR, pt = part_transform(parent)
    return PR @ R, PR @ t + pt

def parrot_scene(tex):
    sc = Scene()
    for name, (_, _, _, cube) in POSES.items():
        (u, v), (w, h, d), (mx, my, mz) = CUBES[cube]
        R, t = part_transform(name)
        x0, y0, z0, x1, y1, z1 = mx, my, mz, mx + w, my + h, mz + d
        rects = face_rects(u, v, w, h, d)
        P = {
            "front":  lambda s, q: (x0 + s * w, y0 + q * h, z0),
            "back":   lambda s, q: (x1 - s * w, y0 + q * h, z1),
            "right":  lambda s, q: (x0, y0 + q * h, z1 - s * d),
            "left":   lambda s, q: (x1, y0 + q * h, z0 + s * d),
            "top":    lambda s, q: (x0 + s * w, y0, z1 - q * d),
            "bottom": lambda s, q: (x0 + s * w, y1, z0 + q * d),
        }
        for face, (rx, ry, rw, rh) in rects.items():
            if rw == 0 or rh == 0:
                continue
            corners = []
            for s, q in ((0, 0), (1, 0), (1, 1), (0, 1)):
                p = R @ np.array(P[face](s, q), float) + t
                corners.append((-p[0], 24 - p[1], p[2]))  # entity space: scale(-1,-1,1), feet on y=0
            sc.add(corners, tex, (rx, ry, rx + rw, ry + rh), {"top": 1.0, "bottom": 0.5, "front": 0.8, "back": 0.8, "left": 0.6, "right": 0.6}[face])
    return sc

# ------------------------------------------------------------------ mailbox textures (16x16)
MPAL = {
    ".": (0, 0, 0, 0),
    "w": hexc("b8945f"), "W": hexc("a37f4d"), "h": hexc("c9a86e"), "s": hexc("8c6a3c"),  # warm oak
    "b": hexc("5c7391"), "l": hexc("7389a8"), "d": hexc("44546d"), "o": hexc("2f3a4d"),  # slate-blue
    "S": hexc("12161d"),                                                                # recessed slot
    "g": hexc("c99a2e"), "G": hexc("f0cf6a"), "n": hexc("8a6a1a"),                      # brass
    "r": hexc("d62f2f"), "R": hexc("f0584b"), "m": hexc("8e1d1d"), "y": hexc("fbd9d3"),  # red flag
    "a": hexc("8b93a0"), "A": hexc("5d6573"),                                           # steel pole
}

def canvas():
    return [["."] * 16 for _ in range(16)]

def rect(c, x0, y0, x1, y1, ch):
    for y in range(y0, y1 + 1):
        for x in range(x0, x1 + 1):
            c[y][x] = ch

def finish(c):
    return ["".join(r) for r in c]

def tex_wood():
    # warm oak planks: 4 px per plank, dark seam row between planks, hand-placed grain
    grain = [
        "wwhwwwWwwwhwwwWw", "WwwwhwwwwWwwwhwW", "wwWwwwhwwwwWwwwW",
        "hwwwWwwwhwwwWwww", "wwhwwwwWwwwhwwwW", "wWwwwhwwwWwwwwhw",
        "wwwhwwWwwwwhwwWw", "WwwwwhwwwWwwwwwW", "wwWwwwwhwwwWwhww",
        "whwwwWwwwhwwwWww", "wwwWwwhwwwwwhwwW", "wWwwwwwWwhwwwwWw",
    ]
    rows, k = [], 0
    for y in range(16):
        if y % 4 == 0:
            rows.append("s" * 16)
        else:
            rows.append(grain[k]); k += 1
    return rows

def tex_body():
    c = canvas()
    rect(c, 0, 0, 15, 15, "b")
    rect(c, 0, 0, 15, 0, "o"); rect(c, 0, 15, 15, 15, "o")
    rect(c, 0, 0, 0, 15, "o"); rect(c, 15, 0, 15, 15, "o")
    rect(c, 1, 1, 14, 1, "l"); rect(c, 1, 1, 1, 14, "l")                 # lit top/left edge
    rect(c, 2, 14, 14, 14, "d"); rect(c, 14, 2, 14, 14, "d")            # shaded bottom/right edge
    for (x, y) in ((3, 3), (12, 3), (3, 12), (12, 12)):                  # four rivets
        c[y][x] = "l"; c[y + 1][x + 1] = "d" if x + 1 <= 14 and y + 1 <= 14 else c[y + 1][x + 1]
    rect(c, 5, 7, 10, 7, "d")                                            # panel seam
    return finish(c)

def tex_front():
    # Elevation aligned with the model: column = x, row = 16 - y. Lid (y13..14) = row 2; door (y8..13) = rows 3..7.
    c = canvas()
    rect(c, 4, 2, 11, 2, "l")                                            # lid front
    rect(c, 3, 3, 12, 7, "o")                                            # door rim
    rect(c, 4, 4, 11, 6, "b")                                            # door panel
    rect(c, 4, 4, 9, 4, "d")                                             # slot: inner shadow
    rect(c, 4, 5, 9, 5, "S")                                             # slot: dark recessed mail slot
    rect(c, 4, 6, 9, 6, "l")                                             # slot: lit lower lip
    c[5][10], c[5][11], c[6][10], c[6][11] = "G", "g", "g", "n"          # brass latch (cube uses these four texels)
    return finish(c)

def tex_flag():
    # quadrant (0..7, 0..7): red flag plate; col 8 rows 0..7: its dark edge; cols 12..13 rows 8..15: steel pole
    c = canvas()
    rect(c, 0, 0, 7, 7, "r")
    rect(c, 0, 0, 7, 0, "R"); rect(c, 0, 0, 0, 7, "R")                   # light edge
    rect(c, 7, 0, 7, 7, "m"); rect(c, 0, 7, 7, 7, "m")                   # dark edge
    c[3][3] = c[3][4] = c[4][3] = c[4][4] = "y"                          # little mail glint
    rect(c, 8, 0, 8, 7, "m")
    rect(c, 12, 8, 12, 15, "a"); rect(c, 13, 8, 13, 15, "A")
    return finish(c)

MAILBOX_TEX = {"mailbox_wood": tex_wood(), "mailbox_body": tex_body(), "mailbox_front": tex_front(), "mailbox_flag": tex_flag()}

def tex_from_ascii(rows):
    assert len(rows) == 16 and all(len(r) == 16 for r in rows), [len(r) for r in rows]
    im = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y, r in enumerate(rows):
        for x, ch in enumerate(r):
            im.putpixel((x, y), MPAL[ch])
    return im

def icon_rows():
    c = canvas()
    rect(c, 1, 3, 11, 10, "o"); rect(c, 2, 4, 10, 9, "b")                # box
    rect(c, 2, 4, 10, 4, "l"); rect(c, 2, 9, 10, 9, "d")
    rect(c, 3, 5, 7, 5, "d"); rect(c, 3, 6, 7, 6, "S"); rect(c, 3, 7, 7, 7, "l")  # slot
    c[6][8], c[6][9], c[7][8], c[7][9] = "G", "g", "g", "n"               # latch
    rect(c, 12, 1, 15, 5, "m"); rect(c, 13, 2, 15, 4, "r")               # flag plate
    c[2][13] = c[2][14] = "R"; c[3][14] = "y"
    rect(c, 12, 6, 12, 10, "a")                                          # pole
    rect(c, 5, 11, 7, 15, "w"); rect(c, 5, 11, 5, 15, "h"); rect(c, 7, 11, 7, 15, "W"); rect(c, 5, 15, 7, 15, "s")
    rect(c, 3, 11, 9, 11, "W")                                           # arm under the box
    return finish(c)

# ------------------------------------------------------------------ Java model
def elem(frm, to, faces, **kw):
    e = {"from": frm, "to": to, "faces": faces}
    e.update(kw)
    return e

def face(tex, uv=None):
    f = {"texture": "#" + tex}
    if uv:
        f["uv"] = uv
    return f

MODEL = {
    "textures": {
        "wood": "leafmail:item/mailbox_wood", "body": "leafmail:item/mailbox_body",
        "front": "leafmail:item/mailbox_front", "flag": "leafmail:item/mailbox_flag",
        "particle": "leafmail:item/mailbox_wood",
    },
    "gui_light": "side",
    "elements": [
        # post and the arm that carries the box
        elem([7, 0, 7], [9, 8, 9], {k: face("wood") for k in ("north", "south", "east", "west", "up", "down")}),
        elem([5, 7, 6], [11, 8, 10], {k: face("wood") for k in ("north", "south", "east", "west", "up", "down")}),
        # slate-blue box body. Door (slot) on south AND north: in-client facing is unverified.
        elem([3, 8, 4], [13, 13, 12], {
            "north": face("front", [3, 3, 13, 8]), "south": face("front", [3, 3, 13, 8]),
            "east": face("body"), "west": face("body"), "up": face("body"), "down": face("body"),
        }),
        # lid: one pixel step narrower, front strip from the same elevation
        elem([4, 13, 4], [12, 14, 12], {
            "north": face("front", [4, 2, 12, 3]), "south": face("front", [4, 2, 12, 3]),
            "east": face("body", [4, 2, 12, 3]), "west": face("body", [4, 2, 12, 3]),
            "up": face("body", [4, 4, 12, 12]), "down": face("body"),
        }),
        # brass latch on the door (south and north)
        elem([10, 9, 12], [12, 11, 12.5], {
            "south": face("front", [10, 5, 12, 7]), "east": face("front", [11, 6, 12, 7]),
            "west": face("front", [10, 5, 11, 6]), "up": face("front", [10, 5, 12, 6]), "down": face("front", [10, 6, 12, 7]),
        }),
        elem([10, 9, 3.5], [12, 11, 4], {
            "north": face("front", [10, 5, 12, 7]), "east": face("front", [11, 6, 12, 7]),
            "west": face("front", [10, 5, 11, 6]), "up": face("front", [10, 5, 12, 6]), "down": face("front", [10, 6, 12, 7]),
        }),
        # flag pole and the red flag plate on the east side
        elem([13, 9, 6.5], [14, 15, 7.5], {k: face("flag", [12, 8, 13, 16]) for k in ("north", "south", "east", "west")} | {"up": face("flag", [12, 8, 13, 9]), "down": face("flag", [12, 8, 13, 9])}),
        elem([13, 11, 7.5], [14, 15, 11], {
            "east": face("flag", [0, 0, 8, 8]), "west": face("flag", [0, 0, 8, 8]),
            "north": face("flag", [8, 0, 9, 8]), "south": face("flag", [8, 0, 9, 8]),
            "up": face("flag", [8, 0, 9, 8]), "down": face("flag", [8, 0, 9, 8]),
        }),
    ],
    "display": {
        "gui": {"rotation": [30, 225, 0], "translation": [0, -1.5, 0], "scale": [0.62, 0.62, 0.62]},
        "ground": {"rotation": [0, 0, 0], "translation": [0, 3, 0], "scale": [0.4, 0.4, 0.4]},
        "fixed": {"rotation": [0, 180, 0], "translation": [0, -1, 0], "scale": [0.55, 0.55, 0.55]},
        "head": {"rotation": [0, 180, 0], "translation": [0, -3.5, 0], "scale": [1.1, 1.1, 1.1]},
        "firstperson_righthand": {"rotation": [0, 45, 0], "translation": [0, 2, 0], "scale": [0.4, 0.4, 0.4]},
        "thirdperson_righthand": {"rotation": [75, 45, 0], "translation": [0, 2.5, 0], "scale": [0.38, 0.38, 0.38]},
    },
}
ITEM_DEF = {"model": {"type": "minecraft:model", "model": "leafmail:item/mailbox"}}

def default_uv(f, a, b):
    x1, y1, z1 = a; x2, y2, z2 = b
    return {
        "down": [x1, 16 - z2, x2, 16 - z1], "up": [x1, z1, x2, z2],
        "north": [16 - x2, 16 - y2, 16 - x1, 16 - y1], "south": [x1, 16 - y2, x2, 16 - y1],
        "west": [z1, 16 - y2, z2, 16 - y1], "east": [16 - z2, 16 - y2, 16 - z1, 16 - y1],
    }[f]

def model_scene(model, textures):
    """World (x east, y up, z south), 1 unit = 1/16 block; centered on (8,8,8)."""
    sc = Scene()
    for e in model["elements"]:
        assert "rotation" not in e
        (x1, y1, z1), (x2, y2, z2) = e["from"], e["to"]
        C = {  # corners for s,t = (0,0),(1,0),(1,1),(0,1): u runs along the face's left->right, v top->bottom as seen from outside
            "north": [(x2, y2, z1), (x1, y2, z1), (x1, y1, z1), (x2, y1, z1)],
            "south": [(x1, y2, z2), (x2, y2, z2), (x2, y1, z2), (x1, y1, z2)],
            "east":  [(x2, y2, z2), (x2, y2, z1), (x2, y1, z1), (x2, y1, z2)],
            "west":  [(x1, y2, z1), (x1, y2, z2), (x1, y1, z2), (x1, y1, z1)],
            "up":    [(x1, y2, z1), (x2, y2, z1), (x2, y2, z2), (x1, y2, z2)],
            "down":  [(x1, y1, z2), (x2, y1, z2), (x2, y1, z1), (x1, y1, z1)],
        }
        for fname, f in e["faces"].items():
            uv = f.get("uv") or default_uv(fname, e["from"], e["to"])
            name = model["textures"][f["texture"][1:]].split("/")[-1]
            sc.add(C[fname], textures[name], tuple(uv), {"up": 1.0, "down": 0.5, "north": 0.8, "south": 0.8, "east": 0.6, "west": 0.6}[fname])
    return sc

# ------------------------------------------------------------------ writing + previews
def font(size):
    for p in ("/usr/share/fonts/TTF/DejaVuSansMono.ttf", "/usr/share/fonts/dejavu/DejaVuSansMono.ttf", "/usr/share/fonts/noto/NotoSansMono-Regular.ttf"):
        if os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default(size)

def up(im, k):
    return im.resize((im.width * k, im.height * k), Image.NEAREST)

def checker(w, h, c=16):
    im = Image.new("RGBA", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            px[x, y] = (46, 49, 56, 255) if ((x // c) + (y // c)) % 2 == 0 else (58, 62, 70, 255)
    return im

def on_checker(im):
    bg = checker(*im.size)
    bg.alpha_composite(im)
    return bg

def w(path, data, mode="wb"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, mode) as f:
        f.write(data)

def main():
    pig, used = paint_pigeon()
    cov = uv_cover()
    opaque = {(x, y) for y in range(32) for x in range(32) if pig.getpixel((x, y))[3] > 0}
    assert opaque <= cov, "pixels painted outside vanilla UV rectangles"
    feather_holes = {(x, y) for y in range(22, 27) for x in range(2, 10) if (x, y) not in opaque}
    missing = cov - opaque
    assert missing <= feather_holes, ("unpainted UV texels", sorted(missing - feather_holes))
    print("pigeon: %d opaque texels, covers all %d vanilla parrot UV texels except %d intentional feather holes" % (len(opaque), len(cov), len(missing)))

    textures = {k: tex_from_ascii(v) for k, v in MAILBOX_TEX.items()}
    icon = tex_from_ascii(icon_rows())

    # ---- Java pack
    J = os.path.join(SRC, "java")
    os.makedirs(os.path.join(J, "assets/minecraft/textures/entity/parrot"), exist_ok=True)
    pig.save(os.path.join(J, "assets/minecraft/textures/entity/parrot/parrot_grey.png"))
    os.makedirs(os.path.join(J, "assets/leafmail/textures/item"), exist_ok=True)
    for k, im in textures.items():
        im.save(os.path.join(J, "assets/leafmail/textures/item/%s.png" % k))
    w(os.path.join(J, "assets/leafmail/models/item/mailbox.json"), json.dumps(MODEL, indent=2) + "\n", "w")
    w(os.path.join(J, "assets/leafmail/items/mailbox.json"), json.dumps(ITEM_DEF, indent=2) + "\n", "w")
    w(os.path.join(J, "pack.mcmeta"), json.dumps({"pack": {"description": "Leaf SMP Mail Pack: Mailbox block and grey-parrot Pigeon", "min_format": 75, "max_format": [999, 0]}}, indent=2) + "\n", "w")
    # pack.png: 64x64 mailbox icon
    up(icon, 4).save(os.path.join(J, "pack.png"))

    # ---- Bedrock pack
    B = os.path.join(SRC, "bedrock")
    os.makedirs(os.path.join(B, "textures/entity/parrot"), exist_ok=True)
    os.makedirs(os.path.join(B, "textures/items"), exist_ok=True)
    pig.save(os.path.join(B, "textures/entity/parrot/parrot_grey.png"))
    icon.save(os.path.join(B, "textures/items/leafmail_mailbox.png"))
    up(icon, 4).save(os.path.join(B, "pack_icon.png"))
    w(os.path.join(B, "textures/item_texture.json"), json.dumps({
        "resource_pack_name": "leafmail", "texture_name": "atlas.items",
        "texture_data": {"leafmail_mailbox": {"textures": "textures/items/leafmail_mailbox"}},
    }, indent=2) + "\n", "w")
    w(os.path.join(B, "manifest.json"), json.dumps({
        "format_version": 2,
        "header": {"name": "Leaf SMP Mail Pack", "description": "Mailbox icon and grey Pigeon parrot", "uuid": "6b0f3d2e-9a41-4c57-8e1d-2f7a5c9b04e1", "version": [1, 0, 0], "min_engine_version": [1, 21, 0]},
        "modules": [{"type": "resources", "description": "Leaf SMP mail textures", "uuid": "c3e18a57-4d92-4f06-b7a3-91d5e60f2b78", "version": [1, 0, 0]}],
    }, indent=2) + "\n", "w")

    # ---- Geyser mapping
    GM = os.path.join(SRC, "geyser/leafmail.json")
    w(GM, json.dumps({"format_version": 2, "items": {"minecraft:barrel": [{
        "type": "definition", "model": "leafmail:mailbox", "bedrock_identifier": "leafmail:mailbox",
        "display_name": "Mailbox",
        "bedrock_options": {"icon": "leafmail_mailbox", "allow_offhand": True, "display_handheld": False},
        "predicate": {"type": "range_dispatch", "property": "custom_model_data", "index": 0, "threshold": 7401},
    }]}}, indent=2) + "\n", "w")

    # ---- datapack (copied into the repo so it is versioned and tested)
    D = os.path.join(ROOT, "datapack/leafmail")
    w(os.path.join(D, "pack.mcmeta"), json.dumps({"pack": {"pack_format": 99, "min_format": [1, 0], "max_format": [999, 0], "description": "LeafMail craftable Mailbox"}}) + "\n", "w")
    for key, base in (("mailbox_barrel", "minecraft:barrel"), ("mailbox_chest", "minecraft:chest")):
        recipe = {
            "type": "minecraft:crafting_shaped", "category": "misc",
            "pattern": ["PAP", "PBP", " P "],
            "key": {"P": "#minecraft:planks", "A": "minecraft:paper", "B": base},
            "result": {"id": "minecraft:barrel", "count": 1, "components": {
                "minecraft:custom_name": {"text": "Mailbox", "color": "gold", "italic": False},
                "minecraft:lore": ["Place to auto-register your mailbox!", "Right-click for Mail Menu | /send <player>"],
                "minecraft:custom_data": {"leafmail_mailbox": True},
                "minecraft:item_model": "leafmail:mailbox",
                "minecraft:custom_model_data": {"floats": [7401]},
            }},
        }
        w(os.path.join(D, "data/leafmail/recipe/%s.json" % key), json.dumps(recipe, indent=2) + "\n", "w")

    # ---- zips (deterministic: fixed timestamps, sorted)
    def zipdir(src, dst, mime_first=None):
        files = []
        for dp, _, fn in os.walk(src):
            for f in fn:
                full = os.path.join(dp, f)
                files.append((os.path.relpath(full, src).replace(os.sep, "/"), full))
        files.sort()
        with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as z:
            for rel, full in files:
                zi = zipfile.ZipInfo(rel, (2026, 12, 17, 0, 0, 0))
                zi.compress_type = zipfile.ZIP_DEFLATED
                zi.external_attr = 0o644 << 16
                z.writestr(zi, open(full, "rb").read())
    zipdir(J, os.path.join(DIST, "leafmail-java-pack.zip"))
    zipdir(B, os.path.join(DIST, "leafmail-bedrock.mcpack"))

    # ---- previews
    make_pigeon_preview(pig)
    make_mailbox_preview(textures, icon)
    print("assets done")

PARTS_LABEL = [
    ("head", (2, 2, 8, 4), "head"), ("head2", (10, 0, 12, 5), "crest plate"), ("beak1", (11, 7, 4, 3), "beak base"),
    ("beak2", (16, 7, 4, 3), "beak tip"), ("body", (2, 8, 12, 9), "body/neck/belly"), ("wing", (19, 8, 8, 8), "wings (bars)"),
    ("tail", (22, 1, 8, 5), "tail"), ("feather", (2, 18, 8, 9), "crown tuft"), ("leg", (14, 18, 5, 3), "feet"),
]

def make_pigeon_preview(pig):
    S = 16
    sheet = on_checker(up(pig, S))
    d = ImageDraw.Draw(sheet)
    f = font(13)
    cols = {"head": "#ff6b6b", "head2": "#ffd93d", "beak1": "#6bcB77", "beak2": "#4d96ff", "body": "#c77dff", "wing": "#ff9f1c", "tail": "#2ec4b6", "feather": "#e5989b", "leg": "#ffffff"}
    for key, (x, y, ww, hh), label in PARTS_LABEL:
        # outline the real face rectangles of this cube
        (u, v), (cw, ch, cd), _ = CUBES[key]
        for fname, (rx, ry, rw, rh) in face_rects(u, v, cw, ch, cd).items():
            if rw and rh:
                d.rectangle([rx * S, ry * S, (rx + rw) * S - 1, (ry + rh) * S - 1], outline=cols[key], width=2)
        d.text((x * S + 3, y * S - 17 if y > 0 else y * S + 2), label, fill=cols[key], font=f)
    van = Image.open(VANILLA).convert("RGBA")
    # 3D renders: ours and the vanilla texture on the same geometry (reference for UV alignment)
    views = [("side", 270, 6), ("front", 180, 6), ("3/4", 215, 16)]
    def row(tex, title):
        sc = parrot_scene(tex)
        tiles = []
        for name, yaw, pitch in views:
            im = sc.render(view_matrix(yaw, pitch), (330, 380), 15.0, center=(0, 11, 0), bg=(0, 0, 0, 0))
            tile = on_checker(im)
            ImageDraw.Draw(tile).text((8, 6), "%s: %s" % (title, name), fill="#ffffff", font=font(14))
            tiles.append(tile)
        out = Image.new("RGBA", (330 * 3, 380))
        for i, t in enumerate(tiles):
            out.paste(t, (330 * i, 0))
        return out
    r1, r2 = row(pig, "Pigeon"), row(van, "vanilla grey (UV reference)")
    W = sheet.width + 990 + 30
    H = max(sheet.height, 390 * 2) + 70
    canvas_ = Image.new("RGBA", (W, H), (24, 26, 31, 255))
    canvas_.paste(sheet, (10, 56))
    canvas_.paste(r1, (sheet.width + 20, 56))
    canvas_.paste(r2, (sheet.width + 20, 56 + 390))
    dd = ImageDraw.Draw(canvas_)
    dd.text((12, 8), "LS-25 Pigeon: parrot_grey.png (32x32, shown 16x nearest-neighbour). Outlines = vanilla ParrotModel UV rectangles.", fill="#ffffff", font=font(16))
    dd.text((12, 30), "Right: orthographic render on vanilla parrot geometry. Bottom row: the original grey parrot texture on the same geometry, to prove the UV map lines up.", fill="#aab0bb", font=font(13))
    canvas_.convert("RGB").save(os.path.join(PREV, "pigeon-preview.png"))
    up(pig, 16).save(os.path.join(PREV, "pigeon-uv-16x.png"))

def make_mailbox_preview(textures, icon):
    S = 16
    names = ["mailbox_wood", "mailbox_body", "mailbox_front", "mailbox_flag"]
    top = Image.new("RGBA", (S * 16 * 4 + 5 * 12 + 16 * S + 12, S * 16 + 60), (24, 26, 31, 255))
    f = font(14)
    d = ImageDraw.Draw(top)
    x = 12
    for n in names:
        top.alpha_composite(on_checker(up(textures[n], S)), (x, 40))
        d.text((x, 16), n + ".png 16x16", fill="#ffffff", font=f)
        x += S * 16 + 12
    top.alpha_composite(on_checker(up(icon, S)), (x, 40))
    d.text((x, 16), "leafmail_mailbox.png (Bedrock icon)", fill="#ffffff", font=f)
    sc = model_scene(MODEL, textures)
    angles = [("iso from SE (like the GUI)", 315, 30), ("iso from NW", 135, 30), ("south face", 0, 8), ("east face", 270, 8)]
    tiles = []
    for name, yaw, pitch in angles:
        im = sc.render(view_matrix(yaw, pitch), (400, 420), 22.0, center=(8, 8, 8), bg=(0, 0, 0, 0))
        t = on_checker(im)
        ImageDraw.Draw(t).text((8, 6), "mailbox.json cubes: " + name, fill="#ffffff", font=font(14))
        tiles.append(t)
    bottom = Image.new("RGBA", (400 * 4 + 30, 430), (24, 26, 31, 255))
    for i, t in enumerate(tiles):
        bottom.paste(t, (400 * i + 6 * i, 4))
    W = max(top.width, bottom.width)
    out = Image.new("RGB", (W, top.height + bottom.height), (24, 26, 31))
    out.paste(top.convert("RGB"), (0, 0))
    out.paste(bottom.convert("RGB"), (0, top.height))
    out.save(os.path.join(PREV, "mailbox-preview.png"))

if __name__ == "__main__":
    main()
