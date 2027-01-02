"""Path-traced reference of bistro.cairn in Blender Cycles, with the engine's own tone curve.

    blender --background --factory-startup --python reference.py -- <out.png> WxH samples ex,ey,ez lx,ly,lz fov
"""
import json, math, os, sys, time
import bpy
import numpy as np
from mathutils import Vector

here = os.path.dirname(os.path.abspath(__file__))
out, size, samples, eye, look, fov = sys.argv[sys.argv.index("--") + 1:][:6]
out = os.path.abspath(out)
w, h = map(int, size.split("x"))
scene_file = json.load(open(os.path.join(here, "bistro.cairn")))
look_settings = next(e["post_process_volume"]["settings"] for e in scene_file["entities"] if "post_process_volume" in e)
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=os.path.join(here, "local", "exterior.glb"))
blender = lambda v: Vector((v[0], -v[2], v[1]))
scene = bpy.context.scene
camera = bpy.data.objects.new("Camera", bpy.data.cameras.new("Camera"))
scene.collection.objects.link(camera)
scene.camera = camera
eye, look = (blender([float(x) for x in v.split(",")]) for v in (eye, look))
camera.location = eye
camera.rotation_euler = (look - eye).to_track_quat("-Z", "Y").to_euler()
camera.data.sensor_fit, camera.data.angle = "VERTICAL", math.radians(float(fov))
sun = bpy.data.objects.new("Sun", bpy.data.lights.new("Sun", "SUN"))
scene.collection.objects.link(sun)
sun.rotation_euler = blender(scene_file["sun_direction"]).to_track_quat("-Z", "Y").to_euler()
sun.data.energy, sun.data.color, sun.data.angle = 1.0, (1, 1, 1), math.radians(0.53)
sun.data.use_nodes = True
emission = next(n for n in sun.data.node_tree.nodes if n.type == "EMISSION")
emission.inputs[0].default_value = (*[c / max(scene_file["sun_color"]) for c in scene_file["sun_color"]], 1)
emission.inputs[1].default_value = max(scene_file["sun_color"])
world = bpy.data.worlds.new("Sky")
scene.world, world.use_nodes = world, True
# The radiance of the engine's clear sky: 0.8 * sky + 0.75 * ambient, plus scattered sunlight.
air = [0.8 * s + 0.75 * a + 0.045 * c * b for s, a, c, b in
       zip(scene_file["sky_color"], scene_file["ambient_color"], scene_file["sun_color"], (0.5, 0.9, 1.7))]
background = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
background.inputs[0].default_value = (*air, 1)
scene.render.engine = "CYCLES"
scene.cycles.samples, scene.cycles.use_denoising, scene.cycles.max_bounces = int(samples), True, 8
prefs = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA"):
    try:
        prefs.compute_device_type = kind
        prefs.get_devices()
        for d in prefs.devices:
            d.use = d.type == kind
        scene.cycles.device = "GPU"
        break
    except TypeError:
        continue
scene.render.resolution_x, scene.render.resolution_y, scene.render.resolution_percentage = w, h, 100
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.filepath = os.path.splitext(out)[0] + ".exr"
start = time.time()
bpy.app.handlers.render_stats.append(lambda *a: print("STATS", *a[1:], flush=True) if len(a) > 1 else None)
bpy.ops.render.render(write_still=True)
seconds = time.time() - start
image = bpy.data.images.load(os.path.abspath(scene.render.filepath))
px = np.empty(w * h * 4, np.float32)
image.pixels.foreach_get(px)
# grade_scene and display_rgb of experimental_postfx/resolve.wgsl.
c = np.maximum(px.reshape(h, w, 4)[..., :3], 0) * 2.0 ** look_settings["exposure"]
c = 0.18 * (c / 0.18) ** look_settings["contrast"]
luma = np.array([0.2126, 0.7152, 0.0722])
y = (c @ luma)[..., None]
scale = (y + 0.04) / (y * (y + 0.25) + 0.071)
gray, chroma = y * scale, (c - y) * scale
peak, room = chroma.max(-1, keepdims=True), np.maximum(1 - gray, 0)
excess = np.maximum(peak - 0.7 * room, 0)
removed = excess**2 / np.maximum(excess + 0.3 * room, 1e-6)
c = np.clip(gray + chroma * (1 - removed / np.maximum(peak, 1e-6)), 0, 1)
c = np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)
result = bpy.data.images.new("Result", w, h)
result.colorspace_settings.name = "Non-Color"
result.pixels.foreach_set(np.dstack([c, np.ones((h, w))]).astype(np.float32).ravel())
result.filepath_raw, result.file_format = os.path.abspath(out), "PNG"
result.save()
print("REFERENCE", scene.cycles.device, prefs.compute_device_type, f"{seconds:.0f} s", out)
