"""Converts Amazon Lumberyard Bistro into GLB files for Cairn Engine.

    blender --background --factory-startup --python convert.py -- <Bistro_v5_2 folder> <out folder> [exterior|interior]

Download the scene from https://developer.nvidia.com/orca/amazon-lumberyard-bistro (CC-BY 4.0).
Meshes are joined by material, textures are scaled down and DirectX normal maps are flipped.
"""
import json, os, re, struct, sys, time
import bpy
import numpy as np
from mathutils import Matrix, Vector

args = sys.argv[sys.argv.index("--") + 1:]
src, out = map(os.path.abspath, args[:2])
part = args[2] if len(args) > 2 else "exterior"
started = time.time()
tex, png = os.path.join(src, "Textures"), os.path.join(out, "tex")
os.makedirs(png, exist_ok=True)
# Surfaces that fill most of the picture keep more detail.
LARGE = re.compile(r"Pavement|Brick|Concrete|Plaster|Cornice|Awning|Linde|Ivy_leaf|Roofing|Doors|Main_Door")


def say(*a):
    print("BISTRO", f"{time.time() - started:5.0f}s", *a, flush=True)


def load(name, kind):
    """Returns the scaled texture as a float array, or None."""
    path = os.path.join(tex, f"{name}_{kind}.dds")
    if not os.path.exists(path):
        return None
    image = bpy.data.images.load(path)
    w, h = image.size
    if not w:
        bpy.data.images.remove(image)
        return None
    data = np.empty(w * h * 4, np.float32)
    image.pixels.foreach_get(data)
    bpy.data.images.remove(image)
    data = data.reshape(h, w, 4)
    limit = 1024 if LARGE.search(name) else 512
    while max(data.shape[:2]) > limit and min(data.shape[:2]) > 1:
        h, w = data.shape[0] // 2, data.shape[1] // 2
        data = data[: h * 2, : w * 2].reshape(h, 2, w, 2, 4).mean((1, 3))
    return data


def save(name, kind, data, colors):
    image = bpy.data.images.new(f"{name}_{kind}", data.shape[1], data.shape[0], alpha=True)
    image.colorspace_settings.name = "sRGB" if colors else "Non-Color"
    image.alpha_mode = "CHANNEL_PACKED"
    image.pixels.foreach_set(data.astype(np.float32).ravel())
    image.filepath_raw = os.path.join(png, f"{name}_{kind}.png")
    image.file_format = "PNG"
    image.save()
    return image


bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.wm.fbx_import(filepath=os.path.join(src, "BistroExterior.fbx" if part == "exterior" else "BistroInterior_Wine.fbx"))
if part == "interior":
    # This file is smaller than the exterior and repeats its front. The doors, which are in both,
    # give the scale and the offset.
    for o in [o for o in bpy.data.objects if "Research_Exterior" in o.name]:
        bpy.data.objects.remove(o)
    fit = Matrix.Translation((-0.0711841, 0.0229976, 0.0361399)) @ Matrix.Scale(1.0951404, 4)
    # Joining trusts the parents, which use other units here, so the meshes take their place now.
    places = [(o, fit @ o.matrix_world) for o in bpy.data.objects]
    for o, place in places:
        o.parent = None
        if o.type == "MESH":
            o.data = o.data.copy()
            o.data.transform(place)
            if place.determinant() < 0:
                o.data.flip_normals()
            place = Matrix.Identity(4)
        o.matrix_world = place
    bpy.context.view_layer.update()
else:
    # The windows of the café show its rooms; all other rooms are empty.
    window = bpy.data.materials["MASTER_Glass_Exterior"].copy()
    window.name = "Bistro_Window_Glass"
    for o in bpy.data.objects:
        if "Paris_Building_01_paris_building_01_bottom" in o.name:
            for slot in o.material_slots:
                if slot.material and slot.material.name == "MASTER_Glass_Exterior":
                    slot.link, slot.material = "OBJECT", window
view = {}
for o in bpy.data.objects:
    if o.type in ("CAMERA", "LIGHT"):
        d = (o.matrix_world.to_3x3() @ Vector((0, 0, -1))).normalized()
        p = o.matrix_world.translation
        view[o.type] = {"position": [p.x, p.z, -p.y], "direction": [d.x, d.z, -d.y]}
        if o.type == "CAMERA":
            view[o.type]["fov_y"] = o.data.angle_y
modes = {}
# Color and opacity of see-through materials; the first name that fits counts.
CLEAR = [("Beertap", None), ("Bistro_Window", (0.9, 0.95, 0.93, 0.05)), ("Red_Wine", (0.12, 0.004, 0.01, 0.93)),
         ("White_Wine", (0.75, 0.6, 0.22, 0.4)), ("Beer", (0.7, 0.33, 0.04, 0.72)), ("Water", (0.85, 0.93, 0.95, 0.12)),
         ("Ice", (0.9, 0.95, 1.0, 0.3)), ("Glass_Wine", (0.03, 0.07, 0.02, 0.85)), ("GlassWine", (0.03, 0.07, 0.02, 0.85)),
         ("TransparentGlass", (0.9, 0.95, 0.94, 0.1)), ("Paintings_Glass", (1.0, 1.0, 1.0, 0.04)),
         ("Cashregister_Glass", (0.8, 0.9, 0.85, 0.15))]
for m in bpy.data.materials:
    tree = m.node_tree
    used = [n.image.name for n in tree.nodes if n.type == "TEX_IMAGE" and n.image]
    base_name = next((re.sub(r"_(BaseColor|Specular|Normal|Emissive)\.dds$", "", n) for n in used), m.name)
    tree.nodes.clear()
    shader = tree.nodes.new("ShaderNodeBsdfPrincipled")
    tree.links.new(shader.outputs[0], tree.nodes.new("ShaderNodeOutputMaterial").inputs[0])

    def node(image):
        n = tree.nodes.new("ShaderNodeTexImage")
        n.image = image
        return n

    base = load(base_name, "BaseColor")
    clear = next((c for n, c in CLEAR if n in m.name), None) if part == "interior" or "Bistro_Window" in m.name else None
    glass = clear or ("Glass" in m.name and "Frosted" not in m.name and "Frozen" not in m.name)
    if base is not None:
        alpha = base[..., 3]
        if not glass and (alpha < 0.5).mean() > 0.005:
            modes[m.name] = "MASK"
        else:
            base[..., 3] = 1
        tree.links.new(node(save(base_name, "BaseColor", base, True)).outputs[0], shader.inputs["Base Color"])
    spec = load(base_name, "Specular")
    if spec is not None:
        spec[..., 3] = 1
        split = tree.nodes.new("ShaderNodeSeparateColor")
        tree.links.new(node(save(base_name, "ORM", spec, False)).outputs[0], split.inputs[0])
        tree.links.new(split.outputs[1], shader.inputs["Roughness"])
        tree.links.new(split.outputs[2], shader.inputs["Metallic"])
    normal = load(base_name, "Normal")
    if normal is not None:
        xy = normal[..., :2] * 2 - 1
        xy[..., 1] *= -1
        normal[..., :2] = xy * 0.5 + 0.5
        normal[..., 2] = np.sqrt(np.clip(1 - (xy**2).sum(-1), 0, 1)) * 0.5 + 0.5
        normal[..., 3] = 1
        bump = tree.nodes.new("ShaderNodeNormalMap")
        tree.links.new(node(save(base_name, "Normal", normal, False)).outputs[0], bump.inputs["Color"])
        tree.links.new(bump.outputs[0], shader.inputs["Normal"])
    glow = load(base_name, "Emissive")
    if glow is not None and glow[..., :3].max() > 0.05:
        # The engine takes one emissive color for each material.
        lit = glow[..., :3].reshape(-1, 3)
        lit = lit[lit.max(1) > 0.05].mean(0)
        shader.inputs["Emission Color"].default_value = (*map(float, lit), 1)
        shader.inputs["Emission Strength"].default_value = 3.0 if glow[..., :3].mean() > 0.2 else 0.0
    if glass:
        modes[m.name] = ("BLEND", clear or (0.012, 0.014, 0.016, 0.98))
    m.use_backface_culling = not m.name.endswith("DoubleSided")
say(len(bpy.data.materials), "materials,", list(modes.values()).count("MASK"), "with cutouts")

for m in bpy.data.materials:
    group = [o for o in bpy.data.objects if o.type == "MESH" and any(s.material == m for s in o.material_slots)]
    if any(len(o.material_slots) > 1 for o in group):
        bpy.ops.object.select_all(action="DESELECT")
        for o in group:
            o.data = o.data.copy()
            o.select_set(True)
        bpy.context.view_layer.objects.active = group[0]
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.mesh.separate(type="MATERIAL")
        bpy.ops.object.mode_set(mode="OBJECT")
corners = [o.matrix_world @ Vector(c) for o in bpy.data.objects if o.type == "MESH" for c in o.bound_box]
say("bounds", [[round(f(c[i] for c in corners), 2) for i in range(3)] for f in (min, max)])
triangles = 0
for m in bpy.data.materials:
    group = [o for o in bpy.data.objects if o.type == "MESH" and o.active_material == m]
    if not group:
        continue
    bpy.ops.object.select_all(action="DESELECT")
    for o in group:
        if o.data.users > 1:
            o.data = o.data.copy()
        for layer in list(o.data.uv_layers)[1:]:
            o.data.uv_layers.remove(layer)
        if o.data.uv_layers:
            o.data.uv_layers[0].name = "UV"
        for color in list(o.data.color_attributes):
            o.data.color_attributes.remove(color)
        o.select_set(True)
    bpy.context.view_layer.objects.active = group[0]
    bpy.ops.object.join()
    bpy.context.object.name = m.name
    triangles += sum(len(p.vertices) - 2 for p in bpy.context.object.data.polygons)
say(triangles, "triangles joined by material")
target = os.path.join(out, f"{part}.glb")
bpy.ops.export_scene.gltf(filepath=target, export_format="GLB", export_image_format="AUTO", export_animations=False,
                          export_cameras=False, export_lights=False, export_vertex_color="NONE")
# The exporter has no direct switch for these two alpha modes.
blob = open(target, "rb").read()
size = struct.unpack("<I", blob[12:16])[0]
doc = json.loads(blob[20 : 20 + size])
for m in doc["materials"]:
    mode = modes.get(m["name"])
    if mode:
        m["alphaMode"] = mode if mode == "MASK" else "BLEND"
    if mode == "MASK":
        m["alphaCutoff"] = 0.5
    if mode and mode != "MASK":
        pbr = m.setdefault("pbrMetallicRoughness", {})
        # Empty rooms look dark through their windows by day.
        pbr["baseColorFactor"] = list(mode[1])
        if mode[1][3] < 0.95:
            for key in ("baseColorTexture", "metallicRoughnessTexture"):
                pbr.pop(key, None)
            pbr["metallicFactor"], pbr["roughnessFactor"] = 0.0, 0.03
text = json.dumps(doc, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
rest = blob[20 + size :]
with open(target, "wb") as f:
    f.write(b"glTF" + struct.pack("<II", 2, 20 + len(text) + len(rest)) + struct.pack("<I", len(text)) + b"JSON" + text + rest)
json.dump(view, open(os.path.join(out, f"view-{part}.json"), "w"), indent=1)
say("wrote", os.path.getsize(target) >> 20, "MiB", view)
