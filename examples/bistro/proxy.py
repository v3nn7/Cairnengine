"""Builds the simplified Bistro that only the bounce light sees (at most 110,000 triangles).

    blender --background --factory-startup --python proxy.py

It keeps the café with its rooms and surroundings, leaves out the café windows, and gives every material the average color of its texture.
"""
import os
import re
import bmesh
import bpy
import numpy as np

here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "local")
CENTER, RADIUS = np.array([-6.0, 2.0]), 46.0
LIMITS = {"exterior": 82_000, "interior": 24_000}
# Light passes through these, or they are too small to matter.
SKIP = re.compile(r"Bistro_Window|^(Beer|Water|Ice|Cookie|Cutlery|Plates|Toffee|Napkin|Lightbulb)|Wine|TransparentGlass|"
                  r"Bottle|Coasters|Cashregister|Paintings_Glass|Bulb|Ceiling_Lamp|Lantern|CeilingFan|BarStool|Beertap")
bpy.ops.wm.read_factory_settings(use_empty=True)
objects, source = [], {}
for name in LIMITS:
    bpy.ops.import_scene.gltf(filepath=os.path.join(here, f"{name}.glb"))
    for o in [o for o in bpy.data.objects if o.type == "MESH" and o not in source]:
        if o.active_material and SKIP.search(o.active_material.name):
            bpy.data.objects.remove(o)
        else:
            source[o] = name
            objects.append(o)
bpy.context.view_layer.update()
places = [(o, o.matrix_world.copy()) for o in objects]
for o, place in places:
    o.parent = None
    o.data.transform(place)
    o.matrix_world.identity()
kept = []
for o in objects:
    bm = bmesh.new()
    bm.from_mesh(o.data)
    far = [f for f in bm.faces if np.hypot(*(np.array(f.calc_center_median()[:2]) - CENTER)) > RADIUS]
    bmesh.ops.delete(bm, geom=far, context="FACES")
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.002)
    # Cups, screws and cables do not bounce a visible amount of light.
    seen, drop = set(), []
    for start in bm.faces:
        if start in seen:
            continue
        stack, part, area = [start], [], 0.0
        seen.add(start)
        while stack:
            f = stack.pop()
            part.append(f)
            area += f.calc_area()
            for e in f.edges:
                for g in e.link_faces:
                    if g not in seen:
                        seen.add(g)
                        stack.append(g)
        if area < 0.35:
            drop += part
    bmesh.ops.delete(bm, geom=drop, context="FACES")
    bm.to_mesh(o.data)
    bm.free()
    if len(o.data.polygons):
        kept.append(o)
    else:
        bpy.data.objects.remove(o)
total = {name: sum(len(o.data.polygons) for o in kept if source[o] == name) for name in LIMITS}
print("PROXY cropped to", total, flush=True)
for o in kept:
    m = o.active_material
    m.use_backface_culling = True  # The importer doubles two-sided faces.
    shader = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    link = shader.inputs["Base Color"].links
    if link and link[0].from_node.type == "TEX_IMAGE":
        image = link[0].from_node.image
        px = np.empty(len(image.pixels), np.float32)
        image.pixels.foreach_get(px)
        px = px.reshape(-1, 4)
        # Average light, not display values.
        rgb = np.where(px[:, :3] <= 0.04045, px[:, :3] / 12.92, ((px[:, :3] + 0.055) / 1.055) ** 2.4)
        solid = px[:, 3] > 0.5
        color = (rgb[solid] if solid.any() else rgb).mean(0)
        shader.inputs["Base Color"].default_value = (*map(float, color), 1)
    for name in ("Base Color", "Alpha", "Metallic", "Roughness", "Normal"):
        for l in list(shader.inputs[name].links):
            m.node_tree.links.remove(l)
    shader.inputs["Metallic"].default_value, shader.inputs["Alpha"].default_value = 0.0, 1.0
    while o.data.uv_layers:
        o.data.uv_layers.remove(o.data.uv_layers[0])
    d = o.modifiers.new("Decimate", "DECIMATE")
    d.ratio, d.use_collapse_triangulate = min(1.0, LIMITS[source[o]] / total[source[o]]), True
path = os.path.join(here, "gi_proxy.glb")
bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", export_apply=True, export_texcoords=False, export_animations=False)
dg = bpy.context.evaluated_depsgraph_get()
print("PROXY", sum(len(o.evaluated_get(dg).data.polygons) for o in kept), "triangles", os.path.getsize(path) >> 10, "KiB", flush=True)
