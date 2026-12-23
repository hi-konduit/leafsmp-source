"""Tiny orthographic textured-quad rasterizer (nearest-neighbour texel sampling, z-buffer).
Used only to build verification previews; nothing here ships in the packs."""
import math
import numpy as np
from PIL import Image


def rot_zyx(rx, ry, rz):
    cx, sx, cy, sy, cz, sz = math.cos(rx), math.sin(rx), math.cos(ry), math.sin(ry), math.cos(rz), math.sin(rz)
    Rx = np.array([[1, 0, 0], [0, cx, -sx], [0, sx, cx]])
    Ry = np.array([[cy, 0, sy], [0, 1, 0], [-sy, 0, cy]])
    Rz = np.array([[cz, -sz, 0], [sz, cz, 0], [0, 0, 1]])
    return Rz @ Ry @ Rx  # ModelPart: rotationZYX


class Scene:
    def __init__(self):
        self.quads = []  # (corners[4x3] for s,t = (0,0),(1,0),(1,1),(0,1), texture Image RGBA, uv rect (u0,v0,u1,v1) in texels)

    def add(self, corners, tex, uvrect, shade=1.0):
        self.quads.append((np.array(corners, float), tex, uvrect, shade))

    def render(self, view, size=(400, 400), scale=20.0, center=(0, 0, 0), bg=(0, 0, 0, 0)):
        """view: 3x3 matrix mapping world->camera (x right, y up, z toward camera)."""
        W, H = size
        img = np.zeros((H, W, 4), np.uint8)
        img[:, :] = bg
        zb = np.full((H, W), -1e9)
        c = np.array(center, float)
        for corners, tex, (u0, v0, u1, v1), shade in self.quads:
            pc = (corners - c) @ view.T
            tx = np.asarray(tex)
            th, tw = tx.shape[:2]
            # two triangles; barycentric over (s,t) bilinear parametrisation
            for tri, st in (((0, 1, 2), ((0, 0), (1, 0), (1, 1))), ((0, 2, 3), ((0, 0), (1, 1), (0, 1)))):
                P = pc[list(tri)]
                sx = W / 2 + P[:, 0] * scale
                sy = H / 2 - P[:, 1] * scale
                minx, maxx = int(max(0, math.floor(sx.min()))), int(min(W - 1, math.ceil(sx.max())))
                miny, maxy = int(max(0, math.floor(sy.min()))), int(min(H - 1, math.ceil(sy.max())))
                if minx > maxx or miny > maxy:
                    continue
                xs, ys = np.meshgrid(np.arange(minx, maxx + 1) + 0.5, np.arange(miny, maxy + 1) + 0.5)
                d = (sy[1] - sy[2]) * (sx[0] - sx[2]) + (sx[2] - sx[1]) * (sy[0] - sy[2])
                if abs(d) < 1e-9:
                    continue
                l0 = ((sy[1] - sy[2]) * (xs - sx[2]) + (sx[2] - sx[1]) * (ys - sy[2])) / d
                l1 = ((sy[2] - sy[0]) * (xs - sx[2]) + (sx[0] - sx[2]) * (ys - sy[2])) / d
                l2 = 1 - l0 - l1
                m = (l0 >= -1e-6) & (l1 >= -1e-6) & (l2 >= -1e-6)
                if not m.any():
                    continue
                z = l0 * P[0, 2] + l1 * P[1, 2] + l2 * P[2, 2]
                s = l0 * st[0][0] + l1 * st[1][0] + l2 * st[2][0]
                t = l0 * st[0][1] + l1 * st[1][1] + l2 * st[2][1]
                u = u0 + s * (u1 - u0)
                v = v0 + t * (v1 - v0)
                ui = np.clip(np.floor(u).astype(int), 0, tw - 1)
                vi = np.clip(np.floor(v).astype(int), 0, th - 1)
                # u1<u0 (flipped) floors still index the right texel because (u0..u1) is an open interval
                if u1 < u0:
                    ui = np.clip(np.ceil(u).astype(int) - 1, 0, tw - 1)
                if v1 < v0:
                    vi = np.clip(np.ceil(v).astype(int) - 1, 0, th - 1)
                col = tx[vi, ui]
                ok = m & (col[..., 3] > 0) & (z > zb[miny:maxy + 1, minx:maxx + 1])
                sub = img[miny:maxy + 1, minx:maxx + 1]
                lit = col[ok].astype(float)
                lit[:, :3] *= shade
                sub[ok] = lit.astype(np.uint8)
                zb[miny:maxy + 1, minx:maxx + 1][ok] = z[ok]
        return Image.fromarray(img, "RGBA")


def view_matrix(yaw_deg, pitch_deg):
    """World (x east, y up, z south) -> camera. yaw rotates around y, pitch tilts down."""
    y, p = math.radians(yaw_deg), math.radians(pitch_deg)
    Ry = np.array([[math.cos(y), 0, math.sin(y)], [0, 1, 0], [-math.sin(y), 0, math.cos(y)]])
    Rx = np.array([[1, 0, 0], [0, math.cos(p), -math.sin(p)], [0, math.sin(p), math.cos(p)]])
    return Rx @ Ry
