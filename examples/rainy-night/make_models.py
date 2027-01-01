"""Builds the models of the rainy night scene in Blender.

    blender --background --factory-startup --python make_models.py

Everything is generated here. The off-roader is an original design without a real brand.
Forward is -Y in Blender, which becomes +Z in glTF.
"""
import math
import os
import bpy
from mathutils import Matrix, Vector

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "assets")
materials = {}


def material(name, color, rough, metal=0.0, glow=0.0, glow_color=None):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    p.inputs["Base Color"].default_value = (*color, 1)
    p.inputs["Roughness"].default_value = rough
    p.inputs["Metallic"].default_value = metal
    if glow:
        p.inputs["Emission Color"].default_value = (*(glow_color or color), 1)
        p.inputs["Emission Strength"].default_value = glow
    materials[name] = m


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    materials.clear()
    for args in [
        ("paint", (0.010, 0.010, 0.012), 0.24, 0.15),
        ("trim", (0.016, 0.016, 0.017), 0.52),
        ("rubber", (0.014, 0.014, 0.014), 0.82),
        ("glass", (0.008, 0.009, 0.010), 0.06),
        ("chrome", (0.62, 0.62, 0.63), 0.16, 1.0),
        ("rim", (0.075, 0.075, 0.08), 0.28, 1.0),
        ("amber", (0.55, 0.16, 0.01), 0.2, 0.0, 0.35, (1.0, 0.24, 0.01)),
        ("red", (0.30, 0.006, 0.004), 0.2, 0.0, 1.2, (1.0, 0.02, 0.01)),
        ("halo", (0.9, 0.9, 0.9), 0.3, 0.0, 9.0, (1.0, 0.93, 0.82)),
        ("lens", (0.05, 0.055, 0.06), 0.05, 0.6),
        ("steel", (0.10, 0.105, 0.11), 0.42, 0.9),
        ("lamp", (1, 1, 1), 0.4, 0.0, 42.0, (1.0, 0.86, 0.66)),
        ("asphalt", (0.030, 0.030, 0.032), 0.86),
        ("slab", (0.072, 0.068, 0.064), 0.74),
        ("curb", (0.10, 0.097, 0.092), 0.7),
    ]:
        material(*args)


def finish(obj, mat, bevel=0.0, segments=3, smooth=True):
    obj.data.materials.clear()
    obj.data.materials.append(materials[mat])
    bpy.context.view_layer.objects.active = obj
    if bevel:
        b = obj.modifiers.new("Bevel", "BEVEL")
        b.width, b.segments, b.limit_method, b.angle_limit = bevel, segments, "ANGLE", 0.5
        b.harden_normals = False
    if smooth:
        for p in obj.data.polygons:
            p.use_smooth = True
        w = obj.modifiers.new("Normals", "WEIGHTED_NORMAL")
        w.keep_sharp = True
    return obj


def mesh(name, verts, faces, mat, bevel=0.0, segments=3, smooth=True):
    data = bpy.data.meshes.new(name)
    data.from_pydata([Vector(v) for v in verts], [], faces)
    data.validate()
    obj = bpy.data.objects.new(name, data)
    bpy.context.collection.objects.link(obj)
    # Consistent outward faces for the bevel and the exporter.
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.mesh.normals_make_consistent(inside=False)
    bpy.ops.object.mode_set(mode="OBJECT")
    obj.select_set(False)
    return finish(obj, mat, bevel, segments, smooth)


def hexa(name, low, high, mat, bevel=0.02, segments=3):
    """Two quads (counter-clockwise from above) joined into a solid."""
    faces = [(3, 2, 1, 0), (4, 5, 6, 7)] + [(i, (i + 1) % 4, 4 + (i + 1) % 4, 4 + i) for i in range(4)]
    return mesh(name, list(low) + list(high), faces, mat, bevel, segments)


def box(name, center, size, mat, bevel=0.02, rot=(0, 0, 0), segments=3):
    x, y, z = (s / 2 for s in size)
    ring = [(-x, -y), (x, -y), (x, y), (-x, y)]
    obj = hexa(name, [(a, b, -z) for a, b in ring], [(a, b, z) for a, b in ring], mat, bevel, segments)
    obj.location, obj.rotation_euler = center, rot
    return obj


def cylinder(name, center, radius, depth, mat, axis="X", verts=48, bevel=0.0, top=None):
    bpy.ops.mesh.primitive_cone_add(
        vertices=verts, radius1=radius, radius2=radius if top is None else top, depth=depth
    )
    obj = bpy.context.object
    obj.name = name
    obj.location = center
    obj.rotation_euler = {"X": (0, math.pi / 2, 0), "Y": (math.pi / 2, 0, 0), "Z": (0, 0, 0)}[axis]
    return finish(obj, mat, bevel, 2)


def torus(name, center, major, minor, mat, axis="X", u=64, v=16):
    bpy.ops.mesh.primitive_torus_add(major_radius=major, minor_radius=minor, major_segments=u, minor_segments=v)
    obj = bpy.context.object
    obj.name = name
    obj.location = center
    obj.rotation_euler = {"X": (0, math.pi / 2, 0), "Y": (math.pi / 2, 0, 0), "Z": (0, 0, 0)}[axis]
    return finish(obj, mat)


def sphere(name, center, radius, scale, mat):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=32, ring_count=16, radius=radius)
    obj = bpy.context.object
    obj.name, obj.location, obj.scale = name, center, scale
    return finish(obj, mat)


def arch(name, side, y, mat):
    """Flared wheel arch: a band swept around the upper half of the wheel."""
    section = [(0.0, 0.415), (0.105, 0.425), (0.115, 0.455), (0.10, 0.50), (0.0, 0.525)]
    verts, faces, n, k = [], [], 28, len(section)
    for i in range(n + 1):
        a = math.radians(-12 + 204 * i / n)
        for dx, r in section:
            # Flatten the top slightly, as on a boxy body.
            z = 0.40 + r * math.sin(a) * 0.985
            verts.append((side * (0.855 + dx), y + r * 1.04 * math.cos(a), z))
    for i in range(n):
        for j in range(k):
            a, b = i * k + j, i * k + (j + 1) % k
            faces.append((a, b, b + k, a + k))
    faces += [tuple(range(k)), tuple(range(n * k, n * k + k))]
    return mesh(name, verts, faces, mat, 0.006, 2)


def wheel(x, y, side):
    c = Vector((x, y, 0.40))
    torus("tire", c, 0.315, 0.092, "rubber", u=72, v=20).scale = (1, 1, 1.35)
    for i in range(40):
        a = 2 * math.pi * i / 40
        for lane in (-0.062, 0.062):
            p = c + Vector((lane, 0.400 * math.cos(a + lane), 0.400 * math.sin(a + lane)))
            box("tread", p, (0.085, 0.036, 0.022), "rubber", 0.004, (a + lane - math.pi / 2, 0, 0), 1)
    cylinder("barrel", c, 0.262, 0.19, "trim", verts=56, bevel=0.01)
    torus("lip", c + Vector((side * 0.098, 0, 0)), 0.258, 0.013, "chrome", v=10)
    cylinder("disc", c + Vector((side * 0.07, 0, 0)), 0.185, 0.03, "steel", verts=48)
    for i in range(7):
        a = 2 * math.pi * i / 7
        for d in (-0.13, 0.13):
            m = c + Vector((side * 0.106, 0.145 * math.cos(a + d), 0.145 * math.sin(a + d)))
            box("spoke", m, (0.024, 0.225, 0.030), "rim", 0.007, (a + d * 1.9, 0, 0), 2)
    cylinder("hub", c + Vector((side * 0.112, 0, 0)), 0.052, 0.045, "rim", verts=32, bevel=0.008)
    for i in range(5):
        a = 2 * math.pi * i / 5
        cylinder("nut", c + Vector((side * 0.122, 0.034 * math.cos(a), 0.034 * math.sin(a))), 0.008, 0.02, "chrome", verts=6)


def car():
    reset()
    # Ladder and body tub.
    box("floor", (0, 0.05, 0.47), (1.52, 4.1, 0.20), "trim", 0.03)
    box("tub", (0, 0.45, 0.86), (1.72, 3.20, 0.58), "paint", 0.045, segments=4)
    box("nose", (0, -1.56, 0.86), (1.60, 0.92, 0.52), "paint", 0.05, segments=4)
    # Hood with a raised center and sharp shoulder lines.
    hexa("hood", [(-0.80, -2.00, 1.08), (0.80, -2.00, 1.08), (0.82, -0.62, 1.12), (-0.82, -0.62, 1.12)],
         [(-0.77, -1.97, 1.155), (0.77, -1.97, 1.155), (0.80, -0.62, 1.215), (-0.80, -0.62, 1.215)], "paint", 0.03, 4)
    hexa("bulge", [(-0.50, -1.92, 1.15), (0.50, -1.92, 1.15), (0.56, -0.66, 1.205), (-0.56, -0.66, 1.205)],
         [(-0.46, -1.86, 1.180), (0.46, -1.86, 1.180), (0.52, -0.66, 1.245), (-0.52, -0.66, 1.245)], "paint", 0.018, 4)
    for s in (-1, 1):
        box("vent", (s * 0.63, -0.86, 1.205), (0.13, 0.26, 0.012), "trim", 0.004)
        for i in range(5):
            box("louvre", (s * 0.63, -0.95 + 0.045 * i, 1.214), (0.11, 0.010, 0.012), "trim", 0.002, segments=1)
    # Flat fenders on both sides of the hood.
    for s in (-1, 1):
        hexa("fender", [(s * 0.70, -2.02, 0.72), (s * 0.90, -2.02, 0.72), (s * 0.90, -0.72, 0.72), (s * 0.70, -0.72, 0.72)],
             [(s * 0.72, -1.98, 1.085), (s * 0.885, -1.96, 1.065), (s * 0.895, -0.72, 1.105), (s * 0.72, -0.72, 1.115)], "paint", 0.03, 4)
        box("indicator", (s * 0.80, -1.80, 1.112), (0.085, 0.19, 0.045), "amber", 0.016)
        box("indicator base", (s * 0.80, -1.79, 1.090), (0.105, 0.23, 0.025), "trim", 0.008)
    # Upright cabin.
    low = [(-0.865, -0.66, 1.13), (0.865, -0.66, 1.13), (0.865, 2.05, 1.13), (-0.865, 2.05, 1.13)]
    high = [(-0.775, -0.40, 1.895), (0.775, -0.40, 1.895), (0.775, 2.01, 1.895), (-0.775, 2.01, 1.895)]
    hexa("cabin", low, high, "paint", 0.035, 4)
    box("roof", (0, 0.81, 1.915), (1.56, 2.46, 0.055), "paint", 0.026, segments=4)
    for s in (-1, 1):
        box("gutter", (s * 0.785, 0.80, 1.893), (0.03, 2.44, 0.022), "trim", 0.007)
    for x in (-0.48, -0.24, 0.0, 0.24, 0.48):
        box("roof rib", (x, 0.85, 1.944), (0.055, 2.10, 0.010), "paint", 0.005)

    def pane(name, corners, mat="glass", lift=0.006, thick=0.012, bevel=0.005):
        a, b, c, d = (Vector(v) for v in corners)
        n = (b - a).cross(d - a).normalized()
        lo = [v - n * (thick - lift) for v in (a, b, c, d)]
        hi = [v + n * lift for v in (a, b, c, d)]
        return hexa(name, lo, hi, mat, bevel, 2)

    def on_front(x, t):
        return (x * (0.865 + (0.775 - 0.865) * t), -0.66 + 0.26 * t, 1.13 + 0.765 * t)

    pane("windshield", [on_front(-0.90, 0.12), on_front(0.90, 0.12), on_front(0.90, 0.90), on_front(-0.90, 0.90)])
    pane("windshield seal", [on_front(-0.94, 0.075), on_front(0.94, 0.075), on_front(0.94, 0.945), on_front(-0.94, 0.945)], "trim", 0.002)
    for s in (-1, 1):
        def on_side(y, t):
            return (s * (0.865 - 0.09 * t), y, 1.13 + 0.765 * t)
        for y0, y1, lean in ((-0.44, 0.36, 0.20), (0.46, 1.10, 0.0), (1.20, 1.90, 0.0)):
            for grow, mat, lift in ((0.022, "trim", 0.002), (0.0, "glass", 0.006)):
                q = [on_side(y0 - grow, 0.10 - grow), on_side(y1 + grow, 0.10 - grow),
                     on_side(y1 + grow, 0.86 + grow), on_side(y0 + lean - grow, 0.86 + grow)]
                pane("side window", q if s > 0 else [q[1], q[0], q[3], q[2]], mat, lift)
        # Door gaps, handles, side strip and running board.
        for y in (-0.56, 0.41, 1.15):
            box("gap", (s * 0.861, y, 0.86), (0.006, 0.010, 0.50), "rubber", 0)
        for y in (0.26, 1.02):
            box("handle", (s * 0.888, y, 1.05), (0.030, 0.165, 0.026), "chrome", 0.010)
            cylinder("lock", (s * 0.868, y + 0.11, 1.05), 0.014, 0.02, "chrome", verts=20)
        box("strip", (s * 0.873, 0.42, 0.935), (0.022, 2.22, 0.050), "trim", 0.008)
        box("strip inlay", (s * 0.885, 0.42, 0.935), (0.006, 2.16, 0.016), "chrome", 0.002)
        box("front strip", (s * 0.905, -1.35, 0.935), (0.014, 1.05, 0.042), "trim", 0.005)
        cylinder("board", (s * 0.93, -0.02, 0.40), 0.050, 1.74, "chrome", "Y", 32, 0.01)
        box("board pad", (s * 0.93, -0.02, 0.446), (0.075, 1.5, 0.012), "rubber", 0.003)
        for y in (-0.6, 0.55):
            box("bracket", (s * 0.84, y, 0.41), (0.20, 0.05, 0.035), "trim", 0.006)
        # Mirrors.
        box("mirror arm", (s * 0.90, -0.52, 1.20), (0.14, 0.055, 0.040), "trim", 0.012)
        box("mirror", (s * 1.035, -0.53, 1.265), (0.215, 0.115, 0.175), "paint", 0.042, segments=5)
        box("mirror glass", (s * 1.035, -0.469, 1.265), (0.180, 0.006, 0.140), "chrome", 0.002)
        box("mirror signal", (s * 1.06, -0.589, 1.262), (0.15, 0.010, 0.016), "amber", 0.004)
        arch("front arch", s, -1.38, "trim")
        arch("rear arch", s, 1.47, "trim")
        wheel(s * 0.80, -1.38, s)
        wheel(s * 0.80, 1.47, s)
        cylinder("side pipe", (s * 0.86, 0.95, 0.335), 0.034, 0.20, "chrome", "X", 28, 0.004)
    # Grille: upright bars in a frame, with three stacked stones as the badge.
    box("grille void", (0, -2.015, 0.90), (1.10, 0.03, 0.30), "rubber", 0.01)
    for z, h in ((1.055, 0.022), (0.745, 0.022)):
        box("grille frame", (0, -2.045, z), (1.14, 0.035, h), "chrome", 0.007)
    for s in (-1, 1):
        box("grille side", (s * 0.56, -2.045, 0.90), (0.022, 0.035, 0.33), "chrome", 0.007)
    for i in range(15):
        x = -0.504 + 0.072 * i
        box("bar", (x, -2.048, 0.90), (0.021, 0.030, 0.292), "chrome", 0.007)
    cylinder("badge plate", (0, -2.068, 0.90), 0.112, 0.022, "trim", "Y", 56, 0.005)
    torus("badge ring", (0, -2.078, 0.90), 0.112, 0.0105, "chrome", "Y")
    for z, w, h, x in ((0.852, 0.066, 0.023, 0.0), (0.902, 0.048, 0.021, 0.005), (0.946, 0.030, 0.017, -0.003)):
        sphere("badge stone", (x, -2.082, z), 1.0, (w, 0.014, h), "chrome")
    # Round headlights with a light ring.
    for s in (-1, 1):
        box("headlight panel", (s * 0.745, -2.018, 0.90), (0.30, 0.05, 0.32), "paint", 0.03, segments=4)
        cylinder("headlight housing", (s * 0.745, -2.052, 0.905), 0.128, 0.05, "trim", "Y", 56, 0.006)
        torus("headlight bezel", (s * 0.745, -2.075, 0.905), 0.128, 0.011, "chrome", "Y")
        torus("headlight ring", (s * 0.745, -2.078, 0.905), 0.106, 0.0085, "halo", "Y")
        sphere("headlight lens", (s * 0.745, -2.058, 0.905), 0.090, (1, 0.36, 1), "lens")
        cylinder("projector", (s * 0.745, -2.086, 0.905), 0.036, 0.012, "chrome", "Y", 36, 0.003)
        box("fog amber", (s * 0.915, -1.985, 0.93), (0.012, 0.07, 0.10), "amber", 0.004)
    # Bumper: shaped ends, three openings with a mesh and a skid plate.
    box("bumper", (0, -2.10, 0.585), (1.24, 0.24, 0.205), "paint", 0.042, segments=5)
    for s in (-1, 1):
        o = box("bumper end", (s * 0.765, -2.055, 0.565), (0.37, 0.25, 0.270), "paint", 0.050, (0, 0, s * 0.20), 5)
        box("bumper lower", (s * 0.70, -2.085, 0.425), (0.44, 0.19, 0.055), "trim", 0.018)
        box("intake", (s * 0.745, -2.178, 0.565), (0.25, 0.024, 0.130), "rubber", 0.012, (0, 0, s * 0.20))
        for i in range(4):
            box("intake bar", (s * 0.745, -2.187, 0.525 + 0.027 * i), (0.235, 0.008, 0.006), "chrome" if i == 0 else "trim", 0.002, (0, 0, s * 0.20), 1)
        for dx in (0.44,):
            box("overrider", (s * dx, -2.205, 0.565), (0.070, 0.060, 0.265), "paint", 0.020, segments=4)
    box("bumper chrome", (0, -2.224, 0.668), (0.78, 0.010, 0.014), "chrome", 0.004)
    box("lower void", (0, -2.215, 0.555), (0.78, 0.014, 0.115), "rubber", 0.004)
    for i in range(27):
        for lean in (-1, 1):
            box("mesh", (-0.364 + 0.028 * i, -2.226, 0.555), (0.0055, 0.006, 0.135), "steel", 0, (0, lean * 0.62, 0))
    hexa("skid", [(-0.50, -2.14, 0.35), (0.50, -2.14, 0.35), (0.46, -1.80, 0.30), (-0.46, -1.80, 0.30)],
         [(-0.52, -2.20, 0.465), (0.52, -2.20, 0.465), (0.50, -1.80, 0.44), (-0.50, -1.80, 0.44)], "steel", 0.014)
    box("plate", (0, -2.232, 0.480), (0.44, 0.008, 0.095), "slab", 0.004)
    # Cowl, wipers, aerial, rear.
    box("cowl", (0, -0.665, 1.150), (1.50, 0.13, 0.050), "trim", 0.014)
    for x, lean in ((-0.36, 0.10), (0.34, 0.10)):
        a, b = Vector(on_front((x + 0.34) / 0.865, 0.10)), Vector(on_front((x - 0.28) / 0.865, 0.155))
        mid, d = (a + b) / 2 + Vector((0, -0.028, 0.010)), b - a
        w = box("wiper", mid, (d.length, 0.014, 0.020), "rubber", 0.005)
        w.rotation_euler = (0, -math.atan2(d.z, d.x), math.atan2(d.y, d.x))
        cylinder("wiper pivot", (x + 0.34, -0.700, 1.190), 0.020, 0.03, "trim", "Z", 20, 0.004)
    box("rear door", (0, 2.075, 1.02), (1.50, 0.05, 0.92), "paint", 0.02)
    pane("rear window", [(0.60, 2.045, 1.27), (-0.60, 2.045, 1.27), (-0.58, 2.02, 1.78), (0.58, 2.02, 1.78)])
    cylinder("spare cover", (0.05, 2.19, 1.02), 0.385, 0.21, "paint", "Y", 64, 0.03)
    torus("spare ring", (0.05, 2.205, 1.02), 0.372, 0.014, "chrome", "Y")
    box("rear bumper", (0, 2.12, 0.55), (1.76, 0.17, 0.17), "paint", 0.04, segments=4)
    for s in (-1, 1):
        box("tail light", (s * 0.72, 2.20, 0.66), (0.24, 0.04, 0.075), "red", 0.014)
    export("offroader")


def lamp():
    reset()
    cylinder("foot", (0, 0, 0.10), 0.17, 0.20, "steel", "Z", 40, 0.02, 0.15)
    cylinder("pole", (0, 0, 2.55), 0.075, 4.9, "steel", "Z", 40, 0.0, 0.048)
    for z in (0.24, 1.15, 4.95):
        torus("collar", (0, 0, z), 0.074 - 0.005 * z, 0.016, "steel", "Z", 40, 10)
    box("hatch", (0, -0.073, 0.70), (0.085, 0.012, 0.26), "steel", 0.004)
    # The arm rises and levels out toward -Y.
    points = [Vector((0, -1.55 * t, 4.95 + 0.42 * math.sin(t * math.pi / 2))) for t in (i / 14 for i in range(15))]
    for a, b in zip(points, points[1:]):
        d = b - a
        bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.032, depth=d.length * 1.06)
        o = bpy.context.object
        o.location, o.rotation_euler = (a + b) / 2, d.to_track_quat("Z", "Y").to_euler()
        finish(o, "steel")
    hexa("head", [(-0.14, -2.16, 5.325), (0.14, -2.16, 5.325), (0.11, -1.42, 5.335), (-0.11, -1.42, 5.335)],
         [(-0.10, -2.10, 5.400), (0.10, -2.10, 5.400), (0.07, -1.45, 5.425), (-0.07, -1.45, 5.425)], "steel", 0.018, 4)
    box("panel", (0, -1.84, 5.318), (0.20, 0.46, 0.016), "lamp", 0.004)
    export("street_lamp")


def light_ring():
    """A switched-on headlight to place in front of any model. Faces -Y."""
    reset()
    torus("ring", (0, 0, 0), 0.088, 0.0075, "halo", "Y")
    cylinder("projector", (0, 0.004, 0), 0.034, 0.008, "halo", "Y", 36, 0.003)
    export("light_ring")


def road():
    reset()
    import random
    rng = random.Random(7)
    box("asphalt", (1.6, 0, -0.30), (6.2, 13.0, 0.60), "asphalt", 0.03)
    box("sidewalk bed", (-3.35, 0, -0.26), (3.5, 13.0, 0.62), "asphalt", 0.02)
    y = -6.5
    while y < 6.4:
        d = 1.02
        box("curb", (-1.56, y + d / 2, -0.17), (0.17, d - 0.012, 0.52), "curb", 0.018)
        y += d
    for row in range(9):
        for col in range(3):
            w, l = 1.10, 1.44
            cx, cy = -2.22 - col * 1.115, -5.76 + row * 1.455 + (0.72 if col % 2 else 0) - 0.36
            tilt = (rng.uniform(-0.004, 0.004), rng.uniform(-0.004, 0.004), 0)
            box("slab", (cx, cy, 0.045 + rng.uniform(-0.004, 0.004)), (w, l, 0.08), "slab", 0.009, tilt, 2)
    export("wet_road")


def export(name):
    # Few draws: one mesh per material.
    bpy.context.view_layer.update()
    for mat in list(materials.values()):
        group = [o for o in bpy.data.objects if o.type == "MESH" and o.data.materials and o.data.materials[0] == mat]
        if not group:
            continue
        bpy.ops.object.select_all(action="DESELECT")
        for o in group:
            bpy.context.view_layer.objects.active = o
            o.select_set(True)
        bpy.ops.object.convert(target="MESH")
        bpy.ops.object.join()
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        bpy.context.object.name = f"{name} {mat.name}"
    path = os.path.join(OUT, name + ".glb")
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", export_apply=True, export_texcoords=False,
                              export_animations=False, export_skins=False, export_morph=False)
    tris = sum(len(p.vertices) - 2 for o in bpy.data.objects if o.type == "MESH" for p in o.data.polygons)
    print("MODEL", name, tris, "triangles", os.path.getsize(path) // 1024, "KiB")


os.makedirs(OUT, exist_ok=True)
car()
lamp()
light_ring()
road()
