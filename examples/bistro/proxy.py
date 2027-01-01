"""Builds the simplified Bistro that only the bounce light sees (at most 110,000 triangles).

    blender --background --factory-startup --python proxy.py

It keeps the surroundings of the café and gives every material the average color of its texture.
"""
import os
import bmesh
import bpy
import numpy as np

here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "local")
CENTER, RADIUS, LIMIT = np.array([-6.0, 2.0]), 46.0, 105_000
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=os.path.join(here, "exterior.glb"))
objects = [o for o in bpy.data.objects if o.type == "MESH"]
for o in objects:
    bpy.context.view_layer.objects.active = o
    o.select_set(True)
bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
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
total = sum(len(o.data.polygons) for o in kept)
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
    d.ratio, d.use_collapse_triangulate = min(1.0, LIMIT / total), True
path = os.path.join(here, "gi_proxy.glb")
bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", export_apply=True, export_texcoords=False, export_animations=False)
dg = bpy.context.evaluated_depsgraph_get()
print("PROXY", sum(len(o.evaluated_get(dg).data.polygons) for o in kept), "triangles", os.path.getsize(path) >> 10, "KiB", flush=True)
