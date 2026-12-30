"""Render original meadow geometry with Blender 5.x in background.
Pass -- <output directory>, optionally with --swath, --rushes, --panicles, --strips or --strata.
No external scene or textures required.
"""
from math import cos, sin, tau, pi
from pathlib import Path
from random import Random
import sys
import bpy
from mathutils import Vector

if not bpy.app.background:
    raise RuntimeError("Run as a background job")
out = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
out.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = 32
sc.cycles.use_denoising = False
sc.render.resolution_x = sc.render.resolution_y = 512
sc.render.resolution_percentage = 100
sc.render.film_transparent = True
sc.render.image_settings.file_format = "PNG"
sc.render.image_settings.color_mode = "RGBA"
sc.view_settings.view_transform = "Standard"
bpy.ops.object.camera_add(location=(0, 0, 3))
sc.camera = bpy.context.object
sc.camera.data.type = "ORTHO"
sc.camera.data.ortho_scale = 1.28

# Store pigment and self-occlusion only. The renderer applies sun and sky.
material = bpy.data.materials.new(name="Meadow")
material.use_nodes = True
graph = material.node_tree
graph.nodes.clear()
attr = graph.nodes.new("ShaderNodeVertexColor")
attr.layer_name = "Pigment"
light = graph.nodes.new("ShaderNodeEmission")
graph.links.new(attr.outputs["Color"], light.inputs[0])
graph.links.new(light.outputs[0], graph.nodes.new("ShaderNodeOutputMaterial").inputs[0])


def blade(point, width, length, reach, angle, pigment, twist, arch):
    axis = Vector((cos(angle), 0, sin(angle)))
    across = Vector((-sin(angle), 0, cos(angle)))
    up = Vector((0, 1, 0))
    for k in range(10):
        t = k/9
        w = width*(1-0.98*t**2)
        d = twist*t
        side = (across*cos(d)+axis*sin(d))*w
        center = point + axis*reach*t**1.8 + up*(t*length+arch*t*(1-t))
        # Fold the ribbon at its midrib and vary the two halves.
        v = len(points)
        points.extend((center-side, center+axis*w*0.32, center+side))
        shade = 0.39+0.74*t
        colours.extend([pigment*shade*f for f in (0.8, 1.17, 0.96)])
        if k:
            faces.extend(((v-3, v-2, v+1, v), (v-2, v-1, v+2, v+1)))
    return center


def stand(variant, base):
    rng = Random(1073+variant)
    r = rng.uniform
    green = Vector((0.075, 0.146, 0.019))
    lime = Vector((0.191, 0.254, 0.037))
    straw = Vector((0.34, 0.237, 0.066))
    # Leave gaps at the base even in the lower mips. Staggered families
    # of stems read as separate plants on a slope seen from above.
    roots = [(i-2)*0.19+r(-0.053, 0.053) for i in range(5)]
    for clump in range(11):
        x = (roots[clump%5]+r(-0.086, 0.086))*0.87
        z = clump//5*0.12 + r(-0.058, 0.058)
        root = Vector((x, base+r(-0.014, 0.025), z))
        height = r(0.20, 0.47)*(1-0.30*(abs(x)*2)**2)
        age = r(0, 0.7)
        for i in range(14):
            angle = i*2.39996+r(-0.33, 0.33)
            f = (i+r(0, 1))/14
            pigment = green.lerp(lime, r(0, 0.54)+0.4*age)
            if r(0, 1) < 0.09+0.14*(variant == 3):
                pigment = pigment.lerp(straw, r(0.4, 0.94))
            h = height*(1-0.92*f**1.5)*r(0.77, 1.03)
            start = root+Vector((r(-0.031, 0.031), r(0, 0.014), r(-0.02, 0.02)))
            blade(start, r(0.0044, 0.0084), h, (0.076+0.115*f)*r(0.66, 1.11),
                  angle, pigment*r(0.59, 1.09), r(-1.6, 1.6), 0.48*f)
        if r(0, 1) > [0.48, 0.06, 0.19, 0.58][variant]:
            continue
        angle = r(0, tau)
        panicle(root, angle, r(0.045, 0.109), r(0.34, 0.49), rng, clump%2==0)


def render_patch(filename):
    mesh = bpy.data.meshes.new("Grass")
    mesh.from_pydata(points, [], faces)
    obj = bpy.data.objects.new("Grass", mesh)
    sc.collection.objects.link(obj)
    mesh.materials.append(material)
    data = mesh.color_attributes.new(name="Pigment", type="FLOAT_COLOR", domain="POINT").data
    for v, c in zip(data, colours):
        v.color = (*c, 1)
    sc.render.filepath = str(out/filename)
    if "--strata" in sys.argv and filename == "tussocks_top.png":
        # Four horizontal cuts of exactly the same periodic meadow as
        # the overhead capture. Each cut stores coverage, tilt and light.
        # The material clips the original blades at the exact layer
        # boundaries, including faces that straddle two layers.
        split = graph.nodes.new("ShaderNodeSeparateXYZ")
        graph.links.new(norm.outputs["Position"], split.inputs[0])
        bounds = []
        for operation in ("LESS_THAN", "GREATER_THAN"):
            node = graph.nodes.new("ShaderNodeMath")
            node.operation = operation
            graph.links.new(split.outputs["Y"], node.inputs[0])
            bounds.append(node)
        outside = graph.nodes.new("ShaderNodeMath")
        outside.operation = "MAXIMUM"
        for idx, node in enumerate(bounds):
            graph.links.new(node.outputs[0], outside.inputs[idx])
        mix = graph.nodes.new("ShaderNodeMixShader")
        graph.links.new(outside.outputs[0], mix.inputs[0])
        graph.links.new(light.outputs[0], mix.inputs[1])
        graph.links.new(graph.nodes.new("ShaderNodeBsdfTransparent").outputs[0], mix.inputs[2])
        output = next(n for n in graph.nodes if n.type == "OUTPUT_MATERIAL")
        graph.links.new(mix.outputs[0], output.inputs[0])
        sc.cycles.transparent_max_bounces = 64
        sc.cycles.samples = 16
        limits = (0.045, 0.11, 0.175, 0.24, 0.5)
        for i in range(4):
            bounds[0].inputs[1].default_value = limits[i]
            bounds[1].inputs[1].default_value = limits[i+1]
            sc.render.filepath = str(out/f"meadow_layer_{i}.png")
            bpy.ops.render.render(write_still=True)
    else:
        bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(obj, do_unlink=True)


def panicle(point, angle, reach, height, rng, dense):
    """Produce a curved haulm with paired oat spikelets or a tight head."""
    r = rng.uniform
    axis = Vector((cos(angle), 0, sin(angle)))
    up = Vector((0, 1, 0))
    colour = Vector((0.245, 0.274, 0.058))
    pale = Vector((0.52, 0.385, 0.126))
    # The centreline is shared by the sheath, nodes and upper branches.
    def stem(t):
        return point + axis*reach*t**1.8 + up*t*height
    blade(point, 0.0019, height, reach, angle, colour, 0.32, 0.)
    for t in (0.25, 0.48, 0.63):
        blade(stem(t), 0.0039, 0.04, r(0.038, 0.081), angle+t*13,
              colour*0.86, 0.57, 0.106)
    for i in range(18 if dense else 10):
        t = 0.776 + (0.012 if dense else 0.022)*i
        a = i*2.39996+angle
        length = (1.0-t)*r(0.11, 0.26)
        pivot = stem(t)
        if not dense:
            pivot = blade(pivot, 0.00087, 0.019, length, a, colour, 0.3, 0.061)
        # Glumes and awns. The open panicles hang below their pedicels.
        for sign in (-1, 1):
            apex = blade(pivot, 0.0027, 0.012 if dense else -0.014,
                         0.009, a+0.33*sign, pale*r(0.75, 1.25), 0.47, 0.003)
            blade(apex, 0.00043, 0.013 if dense else -0.013,
                  0.009, a+0.33*sign, pale, 0.06, 0.)


if "--swath" in sys.argv:
    # Front view of two overlapping ranks. Record camera-space tilt
    # instead of baking a particular sun direction into the strips.
    normal = graph.nodes.new("ShaderNodeNewGeometry")
    tilt = graph.nodes.new("ShaderNodeVectorMath")
    tilt.operation = "MULTIPLY_ADD"
    tilt.inputs[1].default_value = (0.46, 0.46, 0)
    tilt.inputs[2].default_value = (0.5, 0.5, 0)
    graph.links.new(normal.outputs["Normal"], tilt.inputs[0])
    pack = graph.nodes.new("ShaderNodeCombineXYZ")
    for source, axes in ((tilt.outputs[0], [(0, 0), (1, 2)]),
                         (attr.outputs["Color"], [(1, 1)])):
        split = graph.nodes.new("ShaderNodeSeparateXYZ")
        graph.links.new(source, split.inputs[0])
        for a, b in axes:
            graph.links.new(split.outputs[a], pack.inputs[b])
    graph.links.new(pack.outputs[0], light.inputs[0])
    for pair in range(2):
        points, faces, colours = [], [], []
        for lane in range(2):
            rng = Random(541 + pair*2 + lane)
            r = rng.uniform
            base = 0.043 - lane*0.64
            for i in range(26):
                x = ((i%13 + r(0.06, 0.94))/13 - 0.5)*0.98
                root = Vector((x, base+r(-0.013, 0.017), i//13*0.14+r(-0.04, 0.04)))
                vigour = r(0.19, 0.48)*(1-0.21*(x*2)**2)
                for j in range(16):
                    f = (j+r(0, 1))/16
                    h = vigour*(1-0.87*f**1.5)*r(0.8, 1.03)
                    start = root+Vector((r(-0.02, 0.02), r(0, 0.013), r(-0.02, 0.02)))
                    reach = min(0.61-abs(start.x), (0.063+0.12*f)*r(0.64, 1.12))
                    blade(start, r(0.0031, 0.0061), h, reach, j*2.39996+r(-0.72, 0.72),
                          Vector((0, r(0.096, 0.26), 0)), r(-1.6, 1.6), 0.39*f)
                if abs(x) < 0.43 and r(0, 1) < 0.1+0.17*lane:
                    panicle(root, r(0, tau), r(0.03, 0.105), r(0.36, 0.52), rng, i%2==0)
        render_patch(f"swath_{pair}.png")
    sys.exit(0)


if "--rushes" in sys.argv:
    # Each tile is a single rooted clump. Keep the four views separate
    # even in the outer leaves, which droop back towards the mud.
    sc.camera.data.ortho_scale = 0.88
    sc.cycles.samples = 64
    points, faces, colours = [], [], []
    for slot in range(4):
        first = len(points)
        rng = Random(74914+slot)
        r = rng.uniform
        root = Vector((-0.22+0.44*(slot % 2), 0.037-0.44*(slot//2), 0))
        green = Vector((0.042, 0.101, 0.016))
        lime = Vector((0.151, 0.24, 0.031))
        straw = Vector((0.346, 0.203, 0.047))
        for bud in range([4, 3, 5, 3][slot]):
            x = r(-0.034, 0.034)
            start = root+Vector((x, r(-0.009, 0.005), r(-0.031, 0.031)))
            height = [0.298, 0.393, 0.237, 0.348][slot]*r(0.74, 1)
            for i in range(13):
                a = i*2.39996+r(-0.43, 0.43)+bud*1.6
                age = (i+r(0, 1))/13
                foot = start+Vector((cos(a), 0, sin(a)))*age*0.012
                wide = slot == 2 or (slot == 0 and i % 4 == 2)
                pigment = green.lerp(lime, r(0.16, 0.94))
                if age>0.63 and r(0, 1)<(0.52 if slot == 3 else 0.18):
                    pigment = pigment.lerp(straw, r(0.49, 0.97))
                width = r(0.0065, 0.011) if wide else r(0.0026, 0.0056)
                rise = height*(1-0.96*age**1.68)*r(0.81, 1.0)
                reach = (0.045+age*0.102)*r(0.57, 0.98)
                blade(foot, width, rise, reach, a, pigment*r(0.63, 1.17),
                      r(-1.82, 1.82), (0.55 if wide else 0.39)*age)
        if slot == 0:
            panicle(root, 0.35, 0.062, 0.328, rng, True)
        if any(abs(v.x-root.x)>0.21 or not -0.02<v.y-root.y<0.391 for v in points[first:]):
            raise ValueError("Rush outside atlas guard")
    render_patch("bank_rushes.png")
    sys.exit(0)


if "--panicles" in sys.argv:
    # Each half is 32 cm wide by 64 cm high in the source capture.
    sc.camera.data.ortho_scale = 0.64
    sc.cycles.samples = 64
    for pair in range(2):
        points, faces, colours = [], [], []
        for lane in range(2):
            variant = pair*2+lane
            rng = Random(19746+variant)
            r = rng.uniform
            root = Vector((-0.16+0.32*lane, -0.294, 0))
            for j in range(18):
                a = j*2.39996+r(-0.49, 0.49)
                spread = (j+r(0, 1))/18
                direction = Vector((cos(a), 0, sin(a)))
                foot = root + direction*(0.004+0.027*spread)
                tint = Vector((0.073, 0.147, 0.019)).lerp(
                    Vector((0.22, 0.307, 0.049)), r(0, 0.75))
                if j in (14, 17):
                    tint = Vector((0.305, 0.215, 0.075))
                blade(foot, r(0.0021, 0.0046),
                      r(0.186, 0.409)*(1-0.96*spread**1.4),
                      r(0.043, 0.069)+0.051*spread, a, tint,
                      r(-1.85, 1.85), (0.52+0.16*pair)*spread)
            for j in range([2, 0, 1, 3][variant]):
                angle = j*2.39996 + r(0, 1.2)
                panicle(root, angle, r(0.047, 0.082), r(0.386, 0.54),
                        rng, variant == 2 or j == 1)
        render_patch(f"panicles_{pair}.png")
    sys.exit(0)


for pair in range(0 if "--strata" in sys.argv else 2):
    points, faces, colours = [], [], []
    stand(2*pair, 0.036)
    stand(2*pair+1, -0.604)
    render_patch(f"tussocks_{pair}.png")

if "--strips" in sys.argv:
    sys.exit(0)


# Orthographic top view. R and B store the directions of the folded
# blades. G is the pigment and local occlusion from the front captures.
sc.camera.location = (0, 3, 0)
sc.camera.rotation_euler = (-pi/2, 0, 0)
tile = 3.2
sc.camera.data.ortho_scale = tile
norm = graph.nodes.new("ShaderNodeNewGeometry")
bias = graph.nodes.new("ShaderNodeVectorMath")
bias.operation = "MULTIPLY_ADD"
bias.inputs[1].default_value = (0.48, 0, 0.48)
bias.inputs[2].default_value = (0.5, 0, 0.5)
graph.links.new(norm.outputs["Normal"], bias.inputs[0])
pack = graph.nodes.new("ShaderNodeVectorMath")
pack.operation = "MULTIPLY_ADD"
pack.inputs[1].default_value = (0, 1, 0)
graph.links.new(attr.outputs["Color"], pack.inputs[0])
graph.links.new(bias.outputs[0], pack.inputs[2])
graph.links.new(pack.outputs[0], light.inputs[0])
rng = Random(231)
r = rng.uniform
points = [Vector((x, -0.02, z)) for x, z in [(-2,-2), (-2,2), (2,2), (2,-2)]]
faces = [(0,1,2,3)]
colours = [Vector((0,0.038,0))]*4
for i in range(32*32):
    x = (i%32+r(0.05,0.95))*0.1-tile/2
    z = (i//32+r(0.05,0.95))*0.1-tile/2
    # Reuse the same blade parameters on opposite edges.
    seed = rng.randrange(1 << 30)
    for dx in (0,-tile,tile):
        for dz in (0,-tile,tile):
            if max(abs(x+dx),abs(z+dz)) > tile/2+0.29:
                continue
            root = Vector((x+dx,0,z+dz))
            pr = Random(seed).uniform
            height = pr(0.23,0.47)
            for j in range(14):
                f = (j+pr(0,1))/14
                start = root+Vector((pr(-0.027,0.027), 0, pr(-0.027,0.027)))
                pigment = Vector((0, pr(0.08,0.28), 0))
                blade(start, pr(0.004,0.01), height*(1-0.64*f*f),
                      (0.052+0.18*f)*pr(0.69,1.08), j*2.39996+pr(-0.7,0.7),
                      pigment, pr(-1.6,1.6), 0.35*f)
render_patch("tussocks_top.png")
