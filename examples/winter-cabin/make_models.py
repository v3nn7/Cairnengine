"""Builds the models and the scene of the winter cabin. Needs nothing but Python.

    python make_models.py

The models carry no snow. The engine lays it on them while the scene runs.
"""
import json
import math
import os
import random
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))


# --- small vector and noise helpers -------------------------------------------------------------
def add(a, b): return (a[0] + b[0], a[1] + b[1], a[2] + b[2])
def sub(a, b): return (a[0] - b[0], a[1] - b[1], a[2] - b[2])
def mul(a, k): return (a[0] * k, a[1] * k, a[2] * k)
def dot(a, b): return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
def cross(a, b): return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])
def unit(a):
    d = math.sqrt(dot(a, a)) or 1.0
    return (a[0] / d, a[1] / d, a[2] / d)


def grain(*p):
    h = 2166136261
    for v in p:
        h = ((h ^ (int(v) & 0xFFFFFFFF)) * 16777619) & 0xFFFFFFFF
        h ^= h >> 13
    h = (h * 1274126177) & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFFFF) / 0xFFFFFF


def noise(x, y, z=0.0):
    i, j, k = math.floor(x), math.floor(y), math.floor(z)
    f = [v - w for v, w in ((x, i), (y, j), (z, k))]
    u = [t * t * (3 - 2 * t) for t in f]
    total = 0.0
    for a in (0, 1):
        for b in (0, 1):
            for c in (0, 1):
                w = (u[0] if a else 1 - u[0]) * (u[1] if b else 1 - u[1]) * (u[2] if c else 1 - u[2])
                total += w * grain(i + a, j + b, k + c)
    return total


def fbm(x, y, z=0.0, octaves=4):
    total, weight, size = 0.0, 0.5, 1.0
    for _ in range(octaves):
        total += weight * noise(x * size, y * size, z * size)
        weight, size = weight * 0.5, size * 2.03
    return total / (1 - 0.5 ** octaves)


# --- files --------------------------------------------------------------------------------------
def png(width, height, pixel, alpha=False):
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            rows += bytes(max(0, min(255, round(v * 255))) for v in pixel(x, y))
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    head = struct.pack(">IIBBBBB", width, height, 8, 6 if alpha else 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")


class Model:
    def __init__(self):
        self.groups = {}

    def face(self, material, points, uvs, normals=None):
        """A polygon that is flat unless normals are given, counter-clockwise from outside."""
        group = self.groups.setdefault(material, ([], [], [], []))
        flat = unit(cross(sub(points[1], points[0]), sub(points[2], points[0])))
        first = len(group[0])
        for i, p in enumerate(points):
            group[0].append(p)
            group[1].append(normals[i] if normals else flat)
            group[2].append(uvs[i])
        for i in range(1, len(points) - 1):
            group[3].extend((first, first + i, first + i + 1))

    def grid(self, material, rows, uv, closed=False, back=False):
        """Smooth surface through rows of points."""
        n, m = len(rows), len(rows[0])
        normal = [[(0.0, 0.0, 0.0)] * m for _ in range(n)]
        def pull(i, j, v): normal[i][j] = add(normal[i][j], v)
        quads = []
        for i in range(n - 1):
            for j in range(m if closed else m - 1):
                k = (j + 1) % m
                quads.append((i, j, k))
                v = cross(sub(rows[i + 1][k], rows[i][j]), sub(rows[i][k], rows[i + 1][j]))
                for a, b in ((i, j), (i, k), (i + 1, j), (i + 1, k)):
                    pull(a, b, v)
        for side in ((1, -1) if back else (1,)):
            group = self.groups.setdefault(material, ([], [], [], []))
            first = len(group[0])
            wide = m + 1 if closed else m
            for i in range(n):
                for j in range(wide):
                    group[0].append(rows[i][j % m])
                    group[1].append(mul(unit(normal[i][j % m]), side))
                    group[2].append(uv(i, j))
            for i, j, _ in quads:
                a, b = first + i * wide + j, first + i * wide + j + 1
                c, d = a + wide, b + wide
                group[3].extend((a, c, d, a, d, b) if side > 0 else (a, d, c, a, b, d))

    def box(self, material, center, size, axes=((1, 0, 0), (0, 1, 0), (0, 0, 1)), tile=1.0):
        x, y, z = (mul(a, s / 2) for a, s in zip(axes, size))
        for u, v, w, a, b in ((x, y, z, 0, 1), (mul(x, -1), y, mul(z, -1), 0, 1), (y, z, x, 1, 2),
                              (mul(y, -1), z, mul(x, -1), 1, 2), (z, x, y, 2, 0), (mul(z, -1), x, mul(y, -1), 2, 0)):
            corner = [add(add(center, w), add(mul(u, s), mul(v, t))) for s, t in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
            su, sv = size[a] / tile, size[b] / tile
            uvs = [(0, 0), (su, 0), (su, sv), (0, sv)]
            if sv > su:
                uvs = [(q, p) for p, q in uvs]
            self.face(material, corner, uvs)

    def log(self, material, a, b, radius, sides=14, seed=0, tile=1.1):
        axis = unit(sub(b, a))
        side = unit(cross(axis, (0, 1, 0) if abs(axis[1]) < 0.9 else (1, 0, 0)))
        up = cross(side, axis)
        length = math.sqrt(dot(sub(b, a), sub(b, a)))
        steps = max(2, int(length / 0.45) + 1)
        rows = []
        for i in range(steps):
            t = i / (steps - 1)
            row = []
            for k in range(sides):
                w = math.tau * k / sides
                r = radius * (0.93 + 0.14 * noise(t * length * 1.3 + seed * 7.1, math.cos(w) * 1.5 + 4, math.sin(w) * 1.5))
                row.append(add(add(a, mul(axis, t * length)), add(mul(side, math.cos(w) * r), mul(up, math.sin(w) * r))))
            rows.append(row)
        self.grid(material, rows, lambda i, j: (i / (steps - 1) * length / tile + seed * 0.37, j / sides * 0.8), closed=True)
        for end, row, flip in ((a, rows[0], False), (b, rows[-1], True)):
            for k in range(sides):
                p, q = row[k], row[(k + 1) % sides]
                tri = (end, q, p) if flip else (end, p, q)
                # The faces look outwards on both ends.
                n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]))
                if dot(n, axis) * (1 if flip else -1) < 0:
                    tri = (tri[0], tri[2], tri[1])
                uv = [(0.5, 0.5)] + [(0.5 + 0.4 * math.cos(math.tau * s / sides), 0.5 + 0.4 * math.sin(math.tau * s / sides)) for s in (k, k + 1)]
                self.face("cut" if "cut" in MATERIALS else material, tri, uv)

    def save(self, name):
        data, views, accessors, primitives, materials, images, textures = bytearray(), [], [], [], [], [], []
        def view(raw):
            while len(data) % 4:
                data.append(0)
            views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
            data.extend(raw)
            return len(views) - 1
        for material, (points, normals, uvs, indices) in self.groups.items():
            first = len(accessors)
            for values, kind in ((points, "VEC3"), (normals, "VEC3"), (uvs, "VEC2")):
                raw = b"".join(struct.pack("<%df" % len(v), *v) for v in values)
                a = {"bufferView": view(raw), "componentType": 5126, "count": len(values), "type": kind}
                if values is points:
                    a["min"] = [min(p[i] for p in points) for i in range(3)]
                    a["max"] = [max(p[i] for p in points) for i in range(3)]
                accessors.append(a)
            accessors.append({"bufferView": view(struct.pack("<%dI" % len(indices), *indices)),
                              "componentType": 5125, "count": len(indices), "type": "SCALAR"})
            m = dict(MATERIALS[material])
            picture = m.pop("picture", None)
            if picture:
                images.append({"bufferView": view(PICTURES[picture]()), "mimeType": "image/png"})
                textures.append({"source": len(images) - 1, "sampler": 0})
                m["pbrMetallicRoughness"] = {**m["pbrMetallicRoughness"], "baseColorTexture": {"index": len(textures) - 1}}
            materials.append({"name": material, **m})
            primitives.append({"attributes": {"POSITION": first, "NORMAL": first + 1, "TEXCOORD_0": first + 2},
                               "indices": first + 3, "material": len(materials) - 1})
        while len(data) % 4:
            data.append(0)
        doc = {"asset": {"version": "2.0", "generator": "Cairn winter cabin"}, "scene": 0, "scenes": [{"nodes": [0]}],
               "nodes": [{"mesh": 0, "name": name}], "meshes": [{"primitives": primitives}], "materials": materials,
               "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(data)}]}
        if images:
            doc.update(images=images, textures=textures, samplers=[{"magFilter": 9729, "minFilter": 9987}])
        text = json.dumps(doc, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        with open(os.path.join(HERE, "assets", name + ".glb"), "wb") as f:
            f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)))
            f.write(struct.pack("<I4s", len(text), b"JSON") + text)
            f.write(struct.pack("<I4s", len(data), b"BIN\0") + data)
        print(name, sum(len(g[3]) for g in self.groups.values()) // 3, "triangles")


# --- pictures -----------------------------------------------------------------------------------
def srgb(c): return [1.055 * max(v, 0) ** (1 / 2.4) - 0.055 if v > 0.0031308 else 12.92 * v for v in c]


def timber():
    def pixel(x, y):
        u, v = x / 256, y / 256
        # Repeats in both directions: the noise runs on a circle.
        a, b = math.tau * u, math.tau * v
        long = noise(8 + 1.2 * math.cos(a), 8 + 1.2 * math.sin(a), 30 * v)
        fine = noise(8 + 3.0 * math.cos(a), 8 + 3.0 * math.sin(a), 90 * v)
        crack = max(0.0, noise(5 + 1.6 * math.cos(a), 5 + 1.6 * math.sin(a), 16 * v + 9) - 0.70) * 3.2
        k = (0.45 + 0.55 * long + 0.30 * (fine - 0.5)) * (1 - min(crack, 0.8))
        tone = 0.5 + 0.5 * math.sin(b)
        return srgb([c * k for c in (0.115 + 0.02 * tone, 0.060 + 0.008 * tone, 0.030)])
    return png(256, 256, pixel)


def basalt():
    def pixel(x, y):
        a, b = math.tau * x / 256, math.tau * y / 256
        p = (4 + 1.1 * math.cos(a), 4 + 1.1 * math.sin(a) + 1.1 * math.cos(b), 4 + 1.1 * math.sin(b))
        k = fbm(p[0] * 2, p[1] * 2, p[2] * 2, 5)
        speck = grain(x // 2, y // 2, 5)
        v = 0.018 + 0.075 * max(0, k - 0.22) + (0.03 if speck > 0.985 else 0)
        return srgb((v * 1.02, v, v * 0.97))
    return png(256, 256, pixel)


def bough():
    """A spruce branch from above: a stem, side twigs and dense needles."""
    size = 320
    cover = [[0.0] * size for _ in range(size)]
    tone = [[0.0] * size for _ in range(size)]
    rng = random.Random(3)
    def stroke(x0, y0, x1, y1, wide, shade):
        steps = int(max(abs(x1 - x0), abs(y1 - y0)) * 1.5) + 2
        for i in range(steps):
            t = i / (steps - 1)
            x, y, r = x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, wide * (1 - 0.6 * t)
            for py in range(int(y - r), int(y + r) + 2):
                for px in range(int(x - r), int(x + r) + 2):
                    if 0 <= px < size and 0 <= py < size and (px - x) ** 2 + (py - y) ** 2 <= (r + 0.5) ** 2:
                        cover[py][px] = 1.0
                        tone[py][px] = shade
    def twig(x, y, angle, length, depth):
        ex, ey = x + math.cos(angle) * length, y + math.sin(angle) * length
        for i in range(int(length / 2.1)):
            t = i * 2.1 / length
            nx, ny = x + (ex - x) * t, y + (ey - y) * t
            for side in (-1, 1):
                a = angle + side * (0.85 + 0.3 * rng.random())
                reach = (10 + 5 * rng.random()) * (1 - 0.35 * t)
                stroke(nx, ny, nx + math.cos(a) * reach, ny + math.sin(a) * reach, 0.85, 0.55 + 0.45 * rng.random())
        if depth:
            for i in range(1, 15):
                t = i / 15
                for side in (-1, 1):
                    a = angle + side * (0.72 + 0.2 * rng.random())
                    twig(x + (ex - x) * t, y + (ey - y) * t, a, length * 0.43 * math.sin(math.pi * min(1, 0.22 + 0.80 * (1 - t))) * (0.8 + 0.35 * rng.random()), 0)
        stroke(x, y, ex, ey, 1.7 if depth else 1.0, 0.2)
    twig(8, size / 2, 0, size - 26, 1)
    def pixel(x, y):
        k = tone[y][x]
        c = [0.012 + 0.020 * k, 0.026 + 0.050 * k, 0.014 + 0.018 * k] if k > 0.25 or not cover[y][x] else [0.05, 0.032, 0.02]
        return srgb(c) + [cover[y][x]]
    return png(size, size, pixel, alpha=True)


def wooded():
    """Distant slopes: dusted forest with white clearings."""
    wide, high = 1024, 256
    def pixel(x, y):
        u, v = x / wide * 48, y / high * 9
        tree = grain(x, y, 3) * 0.6 + grain(x // 2, y // 2, 8) * 0.4
        open_ground = fbm(u * 0.55 + 3, v * 1.1, 2.0, 4)
        white = max(0.0, min(1.0, (open_ground - 0.60) * 22))
        height = 1 - y / high
        dust = 0.10 + 0.22 * tree * tree + 0.10 * height
        c = [0.045 + dust * 0.62, 0.060 + dust * 0.68, 0.072 + dust * 0.78]
        return srgb([a + (b - a) * white for a, b in zip(c, (0.66, 0.70, 0.76))])
    return png(wide, high, pixel)


PICTURES = {"timber": timber, "basalt": basalt, "bough": bough, "wooded": wooded}


def paint(color, rough, picture=None, **more):
    m = {"pbrMetallicRoughness": {"baseColorFactor": [*color, 1], "metallicFactor": 0, "roughnessFactor": rough}, **more}
    if picture:
        m["picture"] = picture
    return m


MATERIALS = {
    "timber": paint((1, 1, 1), 0.86, "timber"),
    "cut": paint((0.11, 0.065, 0.035), 0.9),
    "roof": paint((0.6, 0.6, 0.62), 0.9, "timber"),
    "frame": paint((0.05, 0.032, 0.02), 0.7),
    "pane": paint((0.9, 0.7, 0.4), 0.4, emissiveFactor=[1.0, 0.70, 0.30],
                  extensions={"KHR_materials_emissive_strength": {"emissiveStrength": 3.0}}),
    "iron": paint((0.025, 0.025, 0.027), 0.55),
    "mark": paint((0.42, 0.02, 0.012), 0.7),
    "basalt": paint((1, 1, 1), 0.92, "basalt"),
    "needles": paint((1, 1, 1), 0.85, "bough", alphaMode="MASK", alphaCutoff=0.5),
    "bark": paint((0.45, 0.42, 0.40), 0.95, "timber"),
    "stalk": paint((0.12, 0.075, 0.035), 0.9),
    "soil": paint((0.10, 0.085, 0.07), 0.97),
    "wooded": paint((1, 1, 1), 1.0, "wooded"),
}


# --- models -------------------------------------------------------------------------------------
def cabin():
    """Log walls with crossing corners, a gable of planks and a heavy roof. The front looks at +Z."""
    m = Model()
    w, d, r, rows = 6.2, 4.6, 0.145, 9
    def wall(k): return 0.10 + r + k * r * 1.78
    windows = {"front": (0.35, 0.95, 1.05), "side": (0.25, 0.95, 0.75)}
    for k in range(rows):
        for side in (-1, 1):
            y, seed = wall(k), k * 4 + side
            z = side * d / 2
            x = side * w / 2
            if side > 0 and 2 <= k <= 6:
                c, half, _ = windows["front"][0], windows["front"][2] / 2, 0
                m.log("timber", (-w / 2 - 0.32, y, z), (c - half, y, z), r, seed=seed)
                m.log("timber", (c + half, y, z), (w / 2 + 0.32, y, z), r, seed=seed + 50)
            else:
                m.log("timber", (-w / 2 - 0.32, y, z), (w / 2 + 0.32, y, z), r, seed=seed)
            lift = r * 0.89
            if side < 0 and 2 <= k <= 5:
                c, half = windows["side"][0], windows["side"][2] / 2
                m.log("timber", (x, y + lift, -d / 2 - 0.32), (x, y + lift, c - half), r, seed=seed + 9)
                m.log("timber", (x, y + lift, c + half), (x, y + lift, d / 2 + 0.32), r, seed=seed + 60)
            else:
                m.log("timber", (x, y + lift, -d / 2 - 0.32), (x, y + lift, d / 2 + 0.32), r, seed=seed + 9)
    top = wall(rows - 1) + r
    rise = 1.45
    # The ridge runs along X, so the gables stand on the short sides.
    for side in (-1, 1):
        x = side * (w / 2)
        n = 15
        for i in range(n):
            z = (i + 0.5) / n * d - d / 2
            high = rise * (1 - abs(z) / (d / 2 + 0.2)) + 0.10
            m.box("timber", (x, top + high / 2 - 0.1, z), (0.07, high + 0.1, d / n - 0.012), tile=1.0)
    slope = math.atan2(rise, d / 2)
    length = (d / 2 + 0.55) / math.cos(slope)
    for side in (-1, 1):
        down = (0, -math.sin(slope), side * math.cos(slope))
        out = unit(cross(down, (1, 0, 0)) if side > 0 else cross((1, 0, 0), down))
        if out[1] < 0:
            out = mul(out, -1)
        middle = add((0, top + rise + 0.10, 0), mul(down, length / 2))
        axes = ((1, 0, 0), out, unit(cross((1, 0, 0), out)))
        m.box("roof", add(middle, mul(out, 0.05)), (w + 1.2, 0.10, length), axes, tile=1.3)
        for i in range(5):
            x = (i / 4 - 0.5) * (w + 0.9)
            m.log("timber", add((x, top + rise + 0.02, 0), mul(out, -0.06)), add((x, top + rise + 0.02, 0), add(mul(down, length), mul(out, -0.06))), 0.07, 8, i)
    def window(center, across, normal, wide, high):
        m.box("pane", add(center, mul(normal, -0.03)), (wide, high, 0.02), (across, (0, 1, 0), normal))
        for s in (-1, 1):
            m.box("frame", add(center, mul(across, s * (wide / 2 + 0.035))), (0.09, high + 0.16, 0.16), (across, (0, 1, 0), normal))
            m.box("frame", add(center, (0, s * (high / 2 + 0.035), 0)), (wide + 0.16, 0.09, 0.16), (across, (0, 1, 0), normal))
        m.box("frame", center, (0.045, high, 0.06), (across, (0, 1, 0), normal))
        m.box("frame", center, (wide, 0.045, 0.06), (across, (0, 1, 0), normal))
    mid = wall(4) + 0.02
    window((windows["front"][0], mid, d / 2 + 0.05), (1, 0, 0), (0, 0, 1), 0.95, 1.02)
    window((-w / 2 - 0.05, wall(3) + 0.25, windows["side"][0]), (0, 0, 1), (-1, 0, 0), 0.66, 0.86)
    pipe = (w * 0.10, top + rise - 0.25, -0.5)
    m.log("iron", pipe, add(pipe, (0, 1.35, 0)), 0.095, 16)
    m.log("iron", add(pipe, (0, 1.42, 0)), add(pipe, (0, 1.47, 0)), 0.19, 16)
    for a in range(3):
        c = (math.cos(a * 2.1) * 0.085, 0, math.sin(a * 2.1) * 0.085)
        m.box("iron", add(add(pipe, (0, 1.38, 0)), c), (0.015, 0.1, 0.015))
    m.save("cabin")


def rock():
    m = Model()
    rows, n, k = [], 56, 84
    for i in range(n + 1):
        a = math.pi * i / n
        row = []
        for j in range(k):
            b = math.tau * j / k
            p = (math.sin(a) * math.cos(b), math.cos(a), math.sin(a) * math.sin(b))
            # Broken planes: the surface is cut by a few big facets.
            r = 1.18
            for s in range(13):
                f = unit((grain(s, 1) - 0.5, grain(s, 2) - 0.42, grain(s, 3) - 0.5))
                facing = dot(p, f)
                if facing > 0.2:
                    r = min(r, (0.80 + 0.22 * grain(s, 4)) / facing)
            r += 0.10 * (fbm(p[0] * 2.4 + 5, p[1] * 2.4 + 5, p[2] * 2.4 + 5) - 0.5)
            r += 0.045 * abs(fbm(p[0] * 7 + 2, p[1] * 7 + 2, p[2] * 7 + 2) - 0.5)
            row.append((p[0] * r * 1.55, 0.72 + p[1] * r * 1.05, p[2] * r * 1.25))
        rows.append(row)
    m.grid("basalt", rows[::-1], lambda i, j: (j / k * 5, i / n * 2.4), closed=True)
    m.save("rock")


def post():
    m = Model()
    rows = []
    for i in range(20):
        y = i / 19 * 2.75 - 0.35
        ring = []
        for s, t in ((-1, -1), (0, -1.03), (1, -1), (1.03, 0), (1, 1), (0, 1.03), (-1, 1), (-1.03, 0)):
            r = 0.072 * (0.94 + 0.12 * noise(y * 3, s + 3, t + 3))
            ring.append((s * r, y, t * r))
        rows.append(ring)
    m.grid("timber", rows, lambda i, j: (i / 19 * 2.6, j / 8 * 0.7), closed=True)
    m.face("cut", [rows[-1][j] for j in range(7, -1, -1)], [(0, 0)] * 8)
    m.box("mark", (0, 1.62, 0.0), (0.155, 0.34, 0.155))
    m.save("post")


def spruce(name, height, seed):
    m = Model()
    rng = random.Random(seed)
    wide = height * 0.21
    lean = (rng.uniform(-0.02, 0.02), rng.uniform(-0.02, 0.02))
    def stem(y): return (lean[0] * y, y, lean[1] * y)
    trunk = []
    for i in range(14):
        y = i / 13 * height
        r = 0.016 * height * (1 - y / height) ** 0.8 + 0.008
        trunk.append([add(stem(y - 0.2), (math.cos(math.tau * k / 9) * r, 0, math.sin(math.tau * k / 9) * r)) for k in range(9)])
    m.grid("bark", trunk, lambda i, j: (i / 13 * height, j / 9 * 0.6), closed=True)
    y, turn = height * 0.045, 0.0
    while y < height * 0.975:
        t = y / height
        reach = wide * (1 - t) ** 0.82 * min(1.0, 0.72 + t * 4) + 0.10
        count = 6 + round(4 * (1 - t))
        turn += 2.4
        for k in range(count):
            a = turn + math.tau * (k + rng.uniform(-0.28, 0.28)) / count
            length = reach * rng.uniform(0.74, 1.14)
            out = (math.cos(a), 0, math.sin(a))
            side = (-out[2], 0, out[0])
            # Low boughs hang under their load, young ones at the top reach up.
            rise = -0.30 + 0.95 * t ** 1.5 + rng.uniform(-0.10, 0.10)
            sag = 0.34 * (1 - t) + 0.05
            half = length * rng.uniform(0.34, 0.44)
            roll = rng.uniform(-0.28, 0.28)
            root = stem(y + rng.uniform(-0.08, 0.08))
            n = 6
            surface = []
            for i in range(n + 1):
                s = i / n
                spine = add(root, add(mul(out, length * s), (0, length * (rise * s - sag * s * s + 0.16 * s ** 4), 0)))
                row = []
                for j in range(5):
                    q = j / 2 - 1
                    curl = -0.34 * half * q * q - 0.10 * half * s + roll * half * q
                    row.append(add(spine, add(mul(side, half * q), (0, curl, 0))))
                surface.append(row)
            m.grid("needles", surface, lambda i, j: (i / n, j / 4), back=True)
        y += (0.20 + 0.16 * (1 - t)) * (height / 7) ** 0.35
    m.save(name)


def weed():
    m = Model()
    rng = random.Random(4)
    def stem(a, b, r):
        m.log("stalk", a, b, r, 5, rng.randrange(99))
    for k in range(3):
        x, z = rng.uniform(-0.12, 0.12), rng.uniform(-0.12, 0.12)
        p = (x, -0.1, z)
        direction = unit((rng.uniform(-0.18, 0.18), 1, rng.uniform(-0.18, 0.18)))
        for i in range(5):
            q = add(p, mul(direction, 0.15))
            stem(p, q, 0.0042 - 0.0006 * i)
            if i > 1:
                for _ in range(3):
                    a = rng.uniform(0, math.tau)
                    e = add(q, mul(unit((math.cos(a), 1.1, math.sin(a))), 0.09))
                    stem(q, e, 0.0017)
                    m.box("stalk", e, (0.012, 0.014, 0.012))
            p = q
            direction = unit(add(direction, (rng.uniform(-0.12, 0.12), 0, rng.uniform(-0.12, 0.12))))
    m.save("weed")


def height(x, z):
    """The hill. The viewer stands at the origin and looks along -Z."""
    crest = 2.5 * math.exp(-((z + 40) / 22) ** 2) * math.exp(-((x + 12) / 30) ** 2)
    dip = -1.3 * math.exp(-((z + 6) / 9) ** 2) * math.exp(-((x + 3) / 9) ** 2)
    right = -0.055 * max(0, x - 1) - 0.0011 * max(0, x - 6) ** 2
    beyond = -0.0042 * max(0, -z - 46) ** 1.9
    left = -0.0014 * max(0, -x - 18) ** 2
    small = 0.55 * (fbm(x * 0.07 + 20, z * 0.07 + 20, 1, 3) - 0.5) + 0.10 * (noise(x * 0.4, z * 0.4, 7) - 0.5)
    return crest + dip + right + beyond + left + small


def ground():
    m = Model()
    n, size = 150, 210.0
    rows = []
    for i in range(n + 1):
        z = (i / n - 0.5) * size - 50
        rows.append([((j / n - 0.5) * size, height((j / n - 0.5) * size, z), z) for j in range(n + 1)])
    m.grid("soil", rows, lambda i, j: (i, j))
    m.save("ground")


def hills():
    m = Model()
    n, k = 190, 16
    for layer, (near, far, low, tall, seed) in enumerate(((330, 620, -48, 104, 3), (700, 1150, -50, 215, 8))):
        rows = []
        for i in range(k + 1):
            s = i / k
            row = []
            for j in range(n + 1):
                a = math.radians(-172 + 164 * j / n)
                ridge = 0.34 + 0.66 * fbm(a * 3.4 + seed, seed * 1.7, 0, 5) + 0.25 * math.exp(-((math.degrees(a) + 100) / 9) ** 2)
                fold = 0.10 * (fbm(a * 22 + seed, s * 3.1, 2, 3) - 0.5)
                r = near + (far - near) * s * (1 + fold)
                y = low + tall * ridge * (1 - (1 - s) ** 1.7) * (1 + 0.5 * fold) + 5 * (fbm(a * 60, s * 9, 4, 2) - 0.5) * s
                row.append((math.cos(a) * r, y, math.sin(a) * r))
            rows.append(row)
        m.grid("wooded", rows[::-1], lambda i, j: (j / n * 3.0 + layer * 0.37, i / k))
    m.save("hills")


def scene():
    rng = random.Random(12)
    entities = []
    def put(name, model, x, z, turn=0.0, size=1.0, lift=0.0, **more):
        entities.append({"id": len(entities) + 1, "name": name, "position": [round(x, 3), round(height(x, z) + lift, 3), round(z, 3)],
                         "rotation_deg": [0, round(turn, 1), 0], "scale": [size] * 3, "color": [1, 1, 1], "mesh": "Cube",
                         "mesh_path": "assets/%s.glb" % model, "visible": True, "has_mesh_renderer": True, "is_static": True, "roughness": 1.0, **more})
    eye = height(0, 0) + 0.28 + 1.62
    entities.append({"id": 1, "name": "View", "position": [0, round(eye, 3), 0], "rotation_deg": [-5.2, -90, 0], "scale": [1, 1, 1],
                     "color": [1, 1, 1], "mesh": "Cube", "visible": True, "has_mesh_renderer": False,
                     "camera_component": {"is_main": True, "near": 0.1, "far": 2600, "fov_deg": 46}})
    put("Hill", "ground", 0, 0)
    entities[-1]["position"] = [0, 0, 0]
    put("Distant hills", "hills", 0, 0)
    entities[-1]["position"] = [0, 0, 0]
    put("Cabin", "cabin", 12.2, -27.0, -60, lift=-0.12)
    put("Boulder", "rock", -3.75, -8.0, 24, lift=-0.28)
    put("Small boulder", "rock", -8.1, -9.4, 140, 0.45, lift=-0.1)
    put("Marker post", "post", -1.72, -3.9, 20, lift=-0.1)
    entities[-1]["rotation_deg"] = [3.0, 20, 6.0]
    for x, z in ((-1.25, -4.9), (-0.95, -4.6), (1.55, -3.6), (3.6, -3.3), (-1.1, -5.3)):
        put("Dry stalks", "weed", x, z, rng.uniform(0, 360), rng.uniform(0.8, 1.2))
    near = [(3.0, -11.5, "spruce_young", 1.0), (8.6, -9.6, "spruce_old", 1.02), (7.6, -24.5, "spruce", 0.95), (6.1, -27.5, "spruce_young", 1.35)]
    for x, z, model, size in near:
        put("Spruce", model, x, z, rng.uniform(0, 360), size, lift=-0.1)
    placed = [(x, z) for x, z, *_ in near] + [(12.6, -27.5)]
    while len(placed) < 74:
        x, z = rng.uniform(-62, 46), rng.uniform(-88, -27)
        # A meadow stays open in front, and the view to the hills between the trees.
        if z > -33 - 0.10 * abs(x + 4) or (x > 3 and z > -40) or any((x - a) ** 2 + (z - b) ** 2 < 7.5 for a, b in placed):
            continue
        placed.append((x, z))
        put("Spruce", rng.choice(("spruce", "spruce", "spruce_young", "spruce_old")), x, z, rng.uniform(0, 360), rng.uniform(0.62, 1.05), lift=-0.1)
    for i, e in enumerate(entities):
        e["id"] = i + 1
    doc = {"name": "Winter cabin", "sun_direction": [-0.78, -0.34, 0.42], "sun_color": [5.9, 4.75, 3.5],
           "ambient_color": [0.05, 0.075, 0.13], "sky_color": [0.10, 0.18, 0.34],
           "snow": {"amount": 1.0, "depth": 0.28, "wind": 12.0}, "clear_air": 0.55,
           "next_id": len(entities) + 1, "entities": entities}
    with open(os.path.join(HERE, "winter.cairn"), "w", newline="\n") as f:
        json.dump(doc, f, indent=1)
        f.write("\n")


if __name__ == "__main__":
    os.makedirs(os.path.join(HERE, "assets"), exist_ok=True)
    cabin(), rock(), post(), weed(), ground(), hills()
    spruce("spruce", 7.2, 1), spruce("spruce_young", 3.9, 2), spruce("spruce_old", 11.5, 5)
    scene()
