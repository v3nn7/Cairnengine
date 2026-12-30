"""Bake colour and normals for the leader and its lateral spurs in Blender 5.x.
Run in background with -- <materials directory> <output directory> [--boughs | --shoots].
The shrub scan provides alpha and albedo. Branches and leaf folds are geometry.
"""
from pathlib import Path
from math import sin, cos, pi
import random
import sys
import bpy
from mathutils import Vector

if not bpy.app.background:
    raise RuntimeError("Run as a background job")
args = sys.argv[sys.argv.index("--") + 1:]
src, out = [Path(p).resolve() for p in args[:2]]
boughs = args[2:] == ["--boughs"]
shoots = args[2:] == ["--shoots"]
out.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = 20
sc.cycles.transparent_max_bounces = 24
sc.cycles.max_bounces = 1
sc.cycles.use_denoising = False
sc.render.resolution_x = sc.render.resolution_y = 512
sc.render.resolution_percentage = 100
sc.render.film_transparent = True
sc.render.image_settings.file_format = "PNG"
sc.render.image_settings.color_mode = "RGBA"
sc.view_settings.view_transform = "Standard"
sc.world = bpy.data.worlds.new("Sky")
sc.world.color = (2.7, 2.7, 2.7)
bpy.ops.object.light_add(type="SUN", location=(0, 0, 4))
sun = bpy.context.object
sun.rotation_euler = (0.44, 0.26, 0)
sun.data.energy = 1.65
sun.data.angle = 0.43
bpy.ops.object.camera_add(location=(0, 0.5, 3))
sc.camera = bpy.context.object
sc.camera.data.type = "ORTHO"
sc.camera.data.ortho_scale = 1.0
colour = bpy.data.images.load(str(src / "shrub_01_diff_1k.jpg"))
alpha = bpy.data.images.load(str(src / "shrub_01_alpha_1k.png"))
alpha.colorspace_settings.name = "Non-Color"


if shoots:
    relief = bpy.data.images.load(str(src / "shrub_01_nor_gl_1k.jpg"))
    relief.colorspace_settings.name = "Non-Color"


def unlit_shoot(leaf, add, link):
    # Store view-space tilt (R/B), unlit pigmentation (G) and coverage (A).
    # No key light or static cast shadow should follow a moving twig.
    geometry = add("ShaderNodeNewGeometry")
    direction = geometry.outputs["Normal"]
    if leaf:
        micro = add("ShaderNodeTexImage")
        micro.image = relief
        normals = add("ShaderNodeNormalMap")
        normals.inputs["Strength"].default_value = 0.76
        link(micro.outputs[0], normals.inputs["Color"])
        direction = normals.outputs["Normal"]
    encode = add("ShaderNodeVectorMath")
    encode.operation = "MULTIPLY_ADD"
    encode.inputs[1].default_value = (0.48,) * 3
    encode.inputs[2].default_value = (0.5,) * 3
    link(direction, encode.inputs[0])
    axes = add("ShaderNodeSeparateXYZ")
    link(encode.outputs[0], axes.inputs[0])
    packed = add("ShaderNodeCombineXYZ")
    link(axes.outputs["X"], packed.inputs["X"])
    link(axes.outputs["Y"], packed.inputs["Z"])
    if leaf:
        photo = add("ShaderNodeTexImage")
        photo.image = colour
        rgb = add("ShaderNodeSeparateXYZ")
        link(photo.outputs[0], rgb.inputs[0])
        value = add("ShaderNodeMath")
        value.operation = "MULTIPLY_ADD"
        value.inputs[1].default_value = 0.86
        value.inputs[2].default_value = 0.064
        link(rgb.outputs["Y"], value.inputs[0])
        link(value.outputs[0], packed.inputs["Y"])
    else:
        packed.inputs["Y"].default_value = 0.012
    shader = add("ShaderNodeEmission")
    link(packed.outputs[0], shader.inputs[0])
    return shader


def material(leaf, normal):
    m = bpy.data.materials.new(name="Blade" if leaf else "Shoot")
    m.use_nodes = True
    graph = m.node_tree
    graph.nodes.clear()
    link, add = graph.links.new, graph.nodes.new
    if shoots:
        shader = unlit_shoot(leaf, add, link)
    elif normal:
        n = add("ShaderNodeNewGeometry")
        mapped = add("ShaderNodeVectorMath")
        mapped.operation = "MULTIPLY_ADD"
        mapped.inputs[1].default_value = (0.48,) * 3
        mapped.inputs[2].default_value = (0.5,) * 3
        link(n.outputs["Normal"], mapped.inputs[0])
        shader = add("ShaderNodeEmission")
        link(mapped.outputs[0], shader.inputs[0])
    else:
        shader = add("ShaderNodeBsdfDiffuse")
        if leaf:
            photo = add("ShaderNodeTexImage")
            photo.image = colour
            link(photo.outputs[0], shader.inputs[0])
        else:
            shader.inputs[0].default_value = (0.17, 0.09, 0.037, 1)
    if leaf:
        mask = add("ShaderNodeTexImage")
        mask.image = alpha
        blend = add("ShaderNodeMixShader")
        if boughs:
            link(mask.outputs[0], blend.inputs[0])
        else:
            # The scan has extrapolated grey streaks in the transparent
            # gutters. Reject them before multisampling the silhouettes.
            solid = add("ShaderNodeMath")
            solid.operation = "GREATER_THAN"
            solid.inputs[1].default_value = 0.88
            link(mask.outputs[0], solid.inputs[0])
            link(solid.outputs[0], blend.inputs[0])
        link(add("ShaderNodeBsdfTransparent").outputs[0], blend.inputs[1])
        link(shader.outputs[0], blend.inputs[2])
        shader = blend
    link(shader.outputs[0], add("ShaderNodeOutputMaterial").inputs[0])
    return m


materials = [[material(leaf, normal) for leaf in [False, True]] for normal in ([False] if shoots else [False, True])]
Z = Vector((0, 0, 1))


def quad(points, uv=None):
    k = len(vertices)
    vertices.extend(points)
    faces.append([k, k+1, k+2, k+3])
    coords.append(uv)


def twig(a, b, radius):
    axis = (b-a).normalized()
    x = axis.orthogonal().normalized()
    y = axis.cross(x)
    ring = [(x*cos(i*pi/3) + y*sin(i*pi/3))*radius for i in range(7)]
    for p, q in zip(ring, ring[1:]):
        quad([a+p, a+q, b+q*0.68, b+p*0.68])


def leaf(root, direction, length):
    axis = direction.normalized()
    lateral = axis.cross(Z).normalized()
    tilt = uniform(-0.88, 0.88)
    lateral = lateral*cos(tilt) + axis.cross(lateral)*sin(tilt)
    normal = lateral.cross(axis)
    width = uniform(0.30, 0.43)*length
    if shoots:
        width *= [1.01, 0.91, 1.09, 1.04, 0.86, 0.97][variant]
    twist = uniform(-0.43, 0.43)*width
    curl = uniform(-0.21, 0.18)*length
    if shoots:
        # Keep the petiole connected at low mips. The scanned stalk is
        # only a few texels wide before projection onto the shoot.
        twig(root, root + (axis*length + normal*curl*0.2)*0.20, length*0.021)
    u0, u1, w, top, base = rng.choice([
        (612, 577, 134, 11, 408), (377, 343, 141, 412, 822),
        (830, 840, 122, 401, 783)])
    for i in range(4):
        for j in [-1, 0]:
            points, uv = [], []
            for t, u in [(i/4, j), (i/4, j+1), ((i+1)/4, j+1), ((i+1)/4, j)]:
                fold = 0.18*width*abs(u) + twist*t*u + curl*t*t
                points.append(root + axis*length*t + lateral*width*u + normal*fold)
                # The bottom right of the third blade borders a different
                # island. Tighten the UV span only at the petiole.
                width_uv = 72 if not boughs and t == 0 else w
                uv.append(((u0+(u1-u0)*min(1, t*2.7)+width_uv*u)/1024, 1-(base+(top-base)*t)/1024))
            quad(points, uv)


def spray(variant):
    trunk = [Vector((0, 0.013, 0))]
    for i in range(1, 11):
        t = i/10
        # Leave the lower stem on the centreline through the 3D fork.
        b = Vector((0.053*sin(t*5+variant)*max(0, t-0.5), 0.013+0.775*t, 0.065*sin(t*5)))
        twig(trunk[-1], b, 0.0075-0.005*t)
        trunk.append(b)
        if i >= 7:
            leaf(b, Vector(((-1)**i * uniform(0.5, 1.2), 1, uniform(-0.55,0.55))), 0.174)
    leaf(trunk[-1], Vector((0.2, 1, 0.3)), 0.189)
    for i in (2, 4, 6, 8):
        sign = (-1)**(i//2+variant)
        a = trunk[i]
        reach = (1-0.062*i)*uniform(0.30, 0.43)
        lateral = Vector((sign*reach, uniform(0.083, 0.19), uniform(-0.12,0.12)))
        prev = a
        for j in range(1, 5):
            t = j/4
            b = a + lateral*t + Vector((0, 0.047*t*t, 0.041*sin(t*pi)))
            twig(prev, b, (0.0058-0.002*t) if shoots else 0.0045-0.0025*t)
            prev = b
            v = Vector((sign*uniform(0.4,1.3), (-1)**j*uniform(0.5,1.1)+0.23, uniform(-0.7,0.7)))
            leaf(b, v, uniform(0.128,0.197))
        leaf(prev, lateral, 0.13)


def spur():
    # This shoot leaves the camera plane in the renderer. Preserve a bare
    # petiole and a clear border so it can also be mirrored around its axis.
    a = Vector((0, 0.013, 0))
    count = [7, 8, 6][variant-3] if shoots else 7
    curve = [0.062, -0.084, 0.077][variant-3] if shoots else 0.041
    for i in range(1, count+1):
        t = i/count
        b = Vector((curve*sin(t*4)*t, 0.013+0.67*t, 0.043*sin(5*t)))
        twig(a, b, 0.012-0.007*t)
        side = 1 if i % 2 else -1
        if shoots and variant == 4:
            side *= -1
        leaf(b, Vector((side*uniform(0.69, 1.3), uniform(0.24, 0.9), uniform(-0.49, 0.49))),
             uniform(0.255, 0.347))
        a = b
    leaf(a, Vector((0.13, 1, -0.07)), 0.318)


def bough(variant):
    # A bent branch carrying alternate lateral stems and short leaf spurs.
    # Work in the projection plane, with depth for folds and occlusion.
    a = Vector((0, 0.02, 0))
    sign = 1 if variant % 2 else -1
    stems, spurs, size = (19, 9, 0.57) if variant >= 2 else (12, 5, 1.0)
    for i in range(1, stems+1):
        t = i/stems
        b = Vector((sign*(0.09*t + 0.048*sin(6*t)), 0.02+0.78*t, 0.072*sin(5*t)))
        twig(a, b, size*(0.007-0.005*t))
        a = b
        side = sign*(-1)**i
        length = (0.32 + 0.13*sin(t*pi) - 0.22*t*t)*uniform(0.73, 1.07)
        shoot = Vector((side*length, uniform(0.044, 0.24), uniform(-0.15, 0.15)))
        prev = a
        for j in range(1, spurs+1):
            f = j/spurs
            joint = a + shoot*f + Vector((0, 0.095*f*f, 0.04*sin(4*f)))
            twig(prev, joint, size*(0.0039-0.0025*f))
            prev = joint
            angle = ((j+i)*2.39996 + uniform(-0.33, 0.33))
            spur = Vector((side*uniform(0.026, 0.078), 0.055+0.125*sin(angle), 0.14*cos(angle)))
            spur *= uniform(0.58, 1.14)
            end = joint+spur
            twig(joint, end, size*0.0017)
            for k in range(6):
                u = k/6
                start = joint.lerp(end, u)
                rot = k*2.39996 + angle
                v = Vector((cos(rot), sin(rot), uniform(-0.68, 0.68))) + 4*spur
                leaf(start, v, size*uniform(0.054, 0.096))
            leaf(end, spur, size*0.069)
        leaf(prev, shoot, size*0.084)


for variant in range(6 if shoots else 4 if boughs else 3):
    vertices, faces, coords = [], [], []
    rng = random.Random(812+variant)
    uniform = rng.uniform
    if boughs:
        bough(variant)
    elif (variant >= 3 if shoots else variant == 2):
        spur()
    else:
        spray(variant)
    # Preserve the attachment point while fitting the entire shoot.
    w = max(abs(p.x) for p in vertices)
    h = max(p.y for p in vertices)
    lo = min(0, min(p.y for p in vertices)-0.011) if boughs else 0
    if shoots:
        # Keep the petiole and the join on the straight part of the leader
        # fixed while fitting the complete silhouette in the atlas slot.
        assert min(p.y for p in vertices) > 0
        vertices = [(p.x*0.486/w, 0.013+(p.y-0.013)*0.976/(h-0.013), p.z)
                    for p in vertices]
    else:
        vertices = [(p.x*0.486/w, (p.y-lo)*0.989/(h-lo), p.z) for p in vertices]
    mesh = bpy.data.meshes.new("Shoot")
    mesh.from_pydata(vertices, [], faces)
    obj = bpy.data.objects.new("Shoot", mesh)
    sc.collection.objects.link(obj)
    uv = mesh.uv_layers.new()
    for m in materials[0]:
        mesh.materials.append(m)
    for face, values in zip(mesh.polygons, coords):
        if values:
            face.material_index = 1
            face.use_smooth = True
            for loop, value in zip(face.loop_indices, values):
                uv.data[loop].uv = value
    for channel, suffix in enumerate([""] if shoots else ["", "_normal"]):
        for i, m in enumerate(materials[channel]):
            mesh.materials[i] = m
        name = "shoot" if shoots else "bough" if boughs else "spray"
        sc.render.filepath = str(out/f"{name}_{variant}{suffix}.png")
        bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(obj, do_unlink=True)
