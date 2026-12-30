"""Bake the close broadleaf trunk from Poly Haven Tree Small 02 (CC0).

blender -b --factory-startup --disable-autoexec -P bake_bole.py -- tree_small_02.gltf bole_close.bin
"""
import json
import math
from pathlib import Path
import struct
import sys

import bmesh
import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree


def read_wood(path):
    # Read just the trunk buffers. No material imports or foliage meshes.
    gltf = json.loads(path.read_text(encoding="utf-8"))
    part, = (p for p in gltf["meshes"][0]["primitives"]
             if gltf["materials"][p["material"]]["name"] == "tree_small_02_trunk")
    with path.with_name("tree_small_02.bin").open("rb") as stream:
        def data(index, fmt, typ):
            attr = gltf["accessors"][index]
            view = gltf["bufferViews"][attr["bufferView"]]
            assert attr["componentType"] == typ and view["buffer"] == 0
            assert view.get("byteStride", struct.calcsize(fmt)) == struct.calcsize(fmt)
            stream.seek(view["byteOffset"] + attr.get("byteOffset", 0))
            return list(struct.iter_unpack(fmt, stream.read(attr["count"] * struct.calcsize(fmt))))
        coords = data(part["attributes"]["POSITION"], "<3f", 5126)
        uv = data(part["attributes"]["TEXCOORD_0"], "<2f", 5126)
        indices = [i for i, in data(part["indices"], "<H", 5123)]
    mesh = bpy.data.meshes.new("Bole")
    mesh.from_pydata(coords, [], list(zip(*[iter(indices)] * 3)))
    mesh.uv_layers.new().data.foreach_set("uv", [c for i in indices for c in uv[i]])
    mesh.update()
    tree = bpy.data.objects.new("Bole", mesh)
    bpy.context.scene.collection.objects.link(tree)
    bpy.context.view_layer.objects.active = tree
    weld = tree.modifiers.new("Join seams", "WELD")
    weld.merge_threshold = 0.0002
    bpy.ops.object.modifier_apply(modifier=weld.name)
    original = BVHTree.FromObject(tree, bpy.context.evaluated_depsgraph_get())
    simplify = tree.modifiers.new("Simplify", "DECIMATE")
    simplify.ratio = 4092 / len(tree.data.polygons)
    simplify.use_collapse_triangulate = True
    bpy.ops.object.modifier_apply(modifier=simplify.name)
    # Cap the triangular holes at two branch tips. The open ring at the
    # foot stays below ground. Copy the nearest rim UV at each corner.
    bm = bmesh.new()
    bm.from_mesh(tree.data)
    layer = bm.loops.layers.uv.active
    rim = [e for e in bm.edges if e.is_boundary and min(v.co.y for v in e.verts) > 0]
    for face in bmesh.ops.holes_fill(bm, edges=rim, sides=3)["faces"]:
        for loop in face.loops:
            opposite = loop.link_loop_radial_next
            src = next(c for c in opposite.face.loops if c.vert == loop.vert)
            loop[layer].uv = src[layer].uv
    assert all(min(v.co.y for v in e.verts) < 0 for e in bm.edges if e.is_boundary)
    bm.to_mesh(tree.data)
    bm.free()
    tree.data.update()
    return tree.data, original


def exposure(surface, p, n):
    # Cosine-weighted hemisphere, ignoring distant branches. Sample the
    # source surface to avoid shadows from inside a decimated chord.
    hit, normal, _, _ = surface.find_nearest(p)
    if normal.dot(n) < 0:
        return 255
    origin = hit + normal * 0.0004
    x = normal.orthogonal().normalized()
    y = normal.cross(x)
    obscured = 0.
    for i in range(64):
        r = (i + 0.5) / 64
        a = i * 2.39996323
        d = (x * math.cos(a) + y * math.sin(a)) * math.sqrt(r) + normal * math.sqrt(1 - r)
        distance = surface.ray_cast(origin, d, 0.16)[3]
        if distance is not None:
            obscured += (1 - distance / 0.16) ** 2
    return round(255 * (1 - obscured / 64))


def bake(path, dest):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mesh, surface = read_wood(path)
    uv = mesh.uv_layers.active.data
    light = [exposure(surface, v.co, v.normal) for v in mesh.vertices]
    packed = {}
    indices = []
    for face in mesh.polygons:
        assert len(face.vertices) == 3
        for loop in face.loop_indices:
            i = mesh.loops[loop].vertex_index
            v = mesh.vertices[i]
            x, y, z = v.co
            u, t = uv[loop].uv
            record = struct.pack("<6h2HB", round(x * 10000), round(y * 5000),
                                 round(z * 10000), *(round(c * 30000) for c in v.normal),
                                 round(u * 65535), round(t * 65535), light[i])
            indices.append(packed.setdefault(record, len(packed)))
    with dest.open("wb") as out:
        out.write(struct.pack("<H", len(packed)))
        out.writelines(packed)
        out.write(struct.pack(f"<{len(indices)}H", *indices))
    print("Bole:", len(packed), "vertices,", len(indices)//3, "triangles, AO", min(light), max(light))


if __name__ == "__main__":
    src, dst = sys.argv[sys.argv.index("--") + 1:]
    bake(Path(src), Path(dst))
