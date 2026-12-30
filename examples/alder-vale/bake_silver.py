"""Bake slender deciduous trees for CairnEngine in Blender 5.x (background).
Run with -- <materials directory> <output directory> [--aspen].
The default is the drooping silver tree. No add-ons required.
Inputs: leaves_0.png, leaves_1.png and bark_brown_02_diff_1k.jpg.
"""
import math
import random
import struct
import sys
from pathlib import Path
import bpy
from mathutils import Vector

if not bpy.app.background:
    raise RuntimeError("Run as a background job")
args = sys.argv[sys.argv.index('--') + 1:]
src, out = map(lambda s: Path(s).resolve(), args[:2])
if args[2:] not in ([], ['--aspen']):
    raise ValueError("Expected an output directory followed by optional --aspen")
aspen = args[2:] == ['--aspen']
family = 'aspen' if aspen else 'silver'
out.mkdir(parents=True, exist_ok=True)
rng = random.Random(3571 if aspen else 253)
uniform = rng.uniform
Y = Vector((0, 1, 0))


def lateral(angle):
    return Vector((math.cos(angle), 0, math.sin(angle)))


# Coordinates in tree heights, Y up. Parent indices precede their children.
nodes = []


def bud(pos, radius, parent=0, foliage=0):
    nodes.append((pos, radius, parent, foliage))
    return len(nodes)-1


if aspen:
    # Single leader, short rising branches with narrow side shoots. Keep the
    # ring/parent layout shared with the engine's slender-tree template.
    for i in range(13):
        h = i/12
        p = Vector((0.012*h*math.sin(5.5*h), h if i else -0.035,
                    0.013*h*math.cos(7.7*h)))
        bud(p, (0.0105 if i else 0.018)*(1-0.91*h), max(0, i-1),
            0.094 if i >= 9 else 0)
    for i in range(25):
        t = i/25
        angle = i*2.39996 + uniform(-0.31, 0.31)
        branch = lateral(angle)
        joint = 1 + int(t*10)
        base = nodes[joint][0]
        width = uniform(0.078, 0.153)*(0.72+0.38*math.sin(t*math.pi)-0.37*t*t)
        rise = uniform(0.09, 0.173)*(1-0.32*t*t)
        crook = base + branch*width*0.52 + Y*rise*0.28
        mid = bud(crook,0.0025*(1-0.63*t),joint)
        tip = crook+branch*width*0.48+Y*rise*0.72
        end = bud(tip,0.0014,mid,0.122)
        for j in range(4):
            side = lateral(angle + (-1 if j%2 else 1)*uniform(0.51, 1.65))
            anchor = mid if j<2 else end
            origin = nodes[anchor][0]
            size = uniform(0.071,0.113)*(1-0.26*t*t)
            p = origin + side*size*0.63 + Y*uniform(0.01,0.072)
            stem = bud(p,0.00087,anchor,size*1.14)
            for k in range(2):
                spray = branch*0.16 + side*0.33 + lateral(uniform(0,6.28))*0.37
                q = p+size*(spray + Y*(uniform(0.39,0.99) if k else uniform(-0.53,0.14)))
                bud(q,0.00042,stem,size*uniform(1.11,1.39))
else:
    for i in range(13):
        h = i/12
        x = h*(0.027*math.sin(5.1*h) + 0.016)
        z = h*(0.039*math.cos(3.43*h) + 0.021)
        p = Vector((x, h if i else -0.037, z))
        bud(p, (0.014 if i else 0.021)*(1-0.91*h), max(0, i-1), 0.13 if i>=9 else 0)

    for i in range(21):
        angle = i*2.39996 + uniform(-0.41, 0.41)
        branch = lateral(angle)
        t = i/21
        joint = 3 + int(t*8)
        base = nodes[joint][0]
        width = uniform(0.137, 0.216) * (1-0.77*t*t)
        length = uniform(0.13, 0.24)*(1-0.49*t*t)
        crook = base + branch*width*0.43 + Y*length*0.57
        mid = bud(crook, 0.0032*(1-0.62*t), joint)
        tip = crook+branch*width*0.56+Y*length*0.43
        end = bud(tip, 0.00165, mid, 0.171)
        for j in range(4):
            side = lateral(angle + (-1 if j%2 else 1)*uniform(0.43, 1.57))
            anchor = mid if j<2 else end
            origin = nodes[anchor][0]
            size = uniform(0.09,0.154)*(1-0.53*t*t)
            p = origin + side*size*0.70 + Y*uniform(-0.025,0.073)
            stem = bud(p,0.001,anchor, size*1.14)
            for k in range(2):
                spray = (branch*0.32 + side*0.43 + lateral(uniform(0,6.28))*0.37)
                d = size*uniform(0.71,1.17)
                q = p+spray*d+Y*d*(uniform(-0.96,-0.43) if k else uniform(-0.34,0.38))
                bud(q,0.00055,stem,size*uniform(1.11,1.49))
# Normalize the leader and all tips together to avoid a height jump at distance.
height = max(p.y+size*0.4 for p,r,parent,size in nodes)
nodes = [(p/height,r/height,parent,s/height) for p,r,parent,s in nodes]
with (out/f'{family}_tree.bin').open('wb') as stream:
    for p,r,parent,size in nodes:
        stream.write(struct.pack('<hhhHHH',*(round(x*30000) for x in p),round(r*1e6),parent,round(size*30000)))
print('Nodes',len(nodes),'leaf clusters',sum(1 for n in nodes if n[3]))

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
materials = []
for i, filename in enumerate(['bark_brown_02_diff_1k.jpg','leaves_0.png','leaves_1.png']):
    m = bpy.data.materials.new(name=filename)
    m.use_nodes = True
    materials.append(m)
    graph=m.node_tree
    graph.nodes.clear()
    link=graph.links.new
    add=graph.nodes.new
    img=add('ShaderNodeTexImage')
    img.image=bpy.data.images.load(str(src/filename))
    output=add('ShaderNodeOutputMaterial')
    surface=add('ShaderNodeBsdfDiffuse')
    link(img.outputs['Color'],surface.inputs['Color'])
    shader=surface.outputs[0]
    if i:
        mix=add('ShaderNodeMixShader')
        link(img.outputs['Alpha'],mix.inputs[0])
        link(add('ShaderNodeBsdfTransparent').outputs[0],mix.inputs[1])
        fill=add('ShaderNodeEmission')
        link(img.outputs['Color'],fill.inputs[0])
        fill.inputs[1].default_value=0.14
        lit=add('ShaderNodeAddShader')
        link(shader,lit.inputs[0])
        link(fill.outputs[0],lit.inputs[1])
        link(lit.outputs[0],mix.inputs[2])
        shader=mix.outputs[0]
    link(shader,output.inputs[0])

verts=[]
quads=[]
layers=[]
def quad(points, layer):
    index=len(verts)
    verts.extend((v.x,-v.z,v.y) for v in points)
    quads.append([index,index+1,index+2,index+3])
    layers.append(layer)


for i,(p,r,parent,size) in enumerate(nodes):
    base,r0,_,_=nodes[parent]
    if i:
        axis=(p-base).normalized()
        u=axis.orthogonal().normalized()
        v=axis.cross(u)
        r0=r0 if i<=12 else min(r*2,r0)
        ring=[u*math.cos(a*math.tau/6)+v*math.sin(a*math.tau/6) for a in range(7)]
        for a,b in zip(ring,ring[1:]):
            quad([base+a*r0,base+b*r0,p+b*r,p+a*r],0)
    if size:
        direction=(p-base).normalized()
        u=lateral(uniform(0, math.tau))*size
        v=(Y+direction*0.51+lateral(uniform(0,math.tau))*0.32).normalized()*size
        quad([p-u*0.5-v*0.5,p+u*0.5-v*0.5,p+u*0.5+v*0.5,p-u*0.5+v*0.5],1+i%2)
mesh=bpy.data.meshes.new('Silver')
mesh.from_pydata(verts,[],quads)
for m in materials: mesh.materials.append(m)
uv=mesh.uv_layers.new()
for face,index in zip(mesh.polygons,layers):
    face.material_index=index
    for loop,value in zip(face.loop_indices,[(0,0),(1,0),(1,1),(0,1)]):
        uv.data[loop].uv=value
obj=bpy.data.objects.new('Silver',mesh)
sc.collection.objects.link(obj)
sc.world=bpy.data.worlds.new('Overcast')
sc.world.color=(2.65,2.65,2.65)
bpy.ops.object.light_add(type='SUN')
sun=bpy.context.object
sun.rotation_euler=(0.44,0.25,0.62)
sun.data.energy=2.2
sun.data.angle=0.36
bpy.ops.object.camera_add()
cam=bpy.context.object
sc.camera=cam
cam.data.type='ORTHO'
cam.data.ortho_scale=1.09
sc.render.engine='CYCLES'
sc.cycles.device='CPU'
sc.cycles.samples=24
sc.cycles.max_bounces=1
sc.cycles.transparent_max_bounces=32
sc.cycles.use_denoising=False
sc.render.resolution_x=sc.render.resolution_y=512
sc.render.resolution_percentage=100
sc.render.film_transparent=True
sc.render.image_settings.file_format='PNG'
sc.render.image_settings.color_mode='RGBA'
sc.view_settings.view_transform='Standard'
sc.view_settings.exposure=1.95
for i,angle in enumerate([0,1.57]):
    focus=Vector((0,0,0.5))
    cam.location=focus+Vector((math.sin(angle),-math.cos(angle),0))*4
    cam.rotation_euler=(focus-cam.location).to_track_quat('-Z','Y').to_euler()
    sc.render.filepath=str(out/f'{family}_{i}.png')
    bpy.ops.render.render(write_still=True)
