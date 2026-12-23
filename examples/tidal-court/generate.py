"""Original seeded geometry for Cairn's Tidal Court; Python + Pillow only."""
import math, random, json, struct, io
from pathlib import Path
from PIL import Image, ImageFilter
R=random.Random(741813)
root=Path(__file__).parent
M=[]; P=[]
# shades are sRGB texture bases; GLTF factors remain linear.
mats=[
("oyster limestone",(153,133,104),.83,0),
("warm limestone",(174,157,129),.88,0),
("basalt rubble",(91,105,107),.91,0),
("wet blue slate",(72,83,79),.35,0),
("dark silt",(79,75,60),.87,0),
("sea-washed sand",(156,139,112),.89,0),
("salt patina",(128,121,96),.67,0),
("oxidised bronze",(59,111,100),.48,.65),
("rusted iron",(80,57,38),.85,.3),
("sea grass",(104,128,56),.92,0),
("dry rush",(166,145,78),.94,0),
("deep algae",(57,77,53),.78,0),
("light shell",(202,181,139),.71,0),
]
for n,c,r,m in mats:P.append([])
def vec(a,b):return tuple(y-x for x,y in zip(a,b))
def cross(a,b):return (a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0])
def unit(a):
 l=math.sqrt(sum(x*x for x in a))
 return tuple(x/max(l,1e-8) for x in a)
def tri(a,b,c,mat,desired=None):
 n=unit(cross(vec(a,b),vec(a,c)))
 if desired and sum(x*y for x,y in zip(n,desired))<0:b,c=c,b;n=tuple(-x for x in n)
 if abs(n[1])>.62: uv=lambda p:(p[0]*.85,p[2]*.85)
 elif abs(n[0])>abs(n[2]):uv=lambda p:(p[2]*.85,p[1]*.85)
 else:uv=lambda p:(p[0]*.85,p[1]*.85)
 for v in (a,b,c):P[mat].append((v,n,uv(v)))
def quad(a,b,c,d,mat,dir=None):tri(a,b,c,mat,dir);tri(a,c,d,mat,dir)
def box(x,y,z,w,h,d,m,rot=0):
 # chamfered masonry with six stone faces and visible cut edges.
 a,b,c=w/2,h/2,d/2; e=min(.035,w*.08,h*.08,d*.08)
 co=math.cos(rot);si=math.sin(rot)
 def pt(v):
  i,j,k=v
  return (x+i*co+k*si,y+j,z-i*si+k*co)
 for axis,n,ds in [(0,1,(a,b,c)),(0,-1,(a,b,c)),(1,1,(a,b,c)),(1,-1,(a,b,c)),(2,1,(a,b,c)),(2,-1,(a,b,c))]:
  ii=[k for k in range(3) if k!=axis]
  normal=[0,0,0];normal[axis]=n; origin=pt(normal); normal=vec(pt((0,0,0)),origin)
  q=[];q2=[]
  for s,t in ((-1,-1),(1,-1),(1,1),(-1,1)):
   p=[0,0,0];p[axis]=n*ds[axis];p[ii[0]]=s*(ds[ii[0]]-e);p[ii[1]]=t*(ds[ii[1]]-e);q.append(pt(p))
   p[axis]=n*(ds[axis]-e);p[ii[0]]=s*ds[ii[0]];p[ii[1]]=t*ds[ii[1]];q2.append(pt(p))
  quad(*q,m,normal)
  for i in range(4):j=(i+1)%4;quad(q[i],q2[i],q2[j],q[j],m,normal)
def rock(x,y,z,rx,ry,rz,m,n=8):
 # layered angular, asymmetric rocks
 A=[]; phase=R.random()*6.28
 rad=[R.uniform(.72,1.15) for j in range(n)]
 for k,hh in enumerate((-.9,-.35,.49,.93)):
  ring=[]
  for j in range(n):
   a=phase+j*6.283/n
   f=rad[j]*(.68 if k==0 else .97 if k==1 else 1 if k==2 else .48)
   ring.append((x+math.cos(a)*rx*f,y+ry*(hh+R.uniform(-.13,.13)),z+math.sin(a)*rz*f))
  A.append(ring)
 for k in range(3):
  for j in range(n):
   j2=(j+1)%n; a,b,c,d=A[k][j],A[k+1][j],A[k+1][j2],A[k][j2]; dir=(a[0]-x,0,a[2]-z)
   quad(a,b,c,d,m if k>0 else 3,dir)
 for j in range(n):tri((x,y+ry*.95,z),A[3][j],A[3][(j+1)%n],m,(0,1,0))
def bed(x,z):
 centre=.65*math.sin(z*.55)-.75
 shore=abs(x-centre)
 # broad shallow shelves on both sides; foreground bed visible in refraction; deep channeled core
 h=-1.52+1.85*(1/(1+math.exp(-(shore-3.05)*2.0)))
 h+=.11*math.sin(x*1.72+z*.91)+.08*math.cos(z*2.7-x*.75)
 h+=max(0,(z-5.0))*.29+max(0,(-z-6.0))*.46
 h+=max(0,shore-5.0)*.10
 return h
# low and high tidal margins, finely faceted natural silt and sand bottom
step=.25
for i in range(96):
 for j in range(90):
  x=-12+i*step;z=-14+j*step
  q=[(a,bed(a,b),b) for a,b in ((x,z),(x+step,z),(x+step,z+step),(x,z+step))]
  h=sum(t[1] for t in q)/4
  m=4 if h<-.65 else 5 if h<-.18 else 3 if h<.16 else (11 if h>.40 else 6)
  quad(*q,m,(0,1,0))
# coastal rock strata on left and right, allow exposed stones and patches of pebbles.
for side in (-1,1):
 for j in range(77):
  z=R.uniform(-8.1,6.8);x=side*R.uniform(3.0,6.5)+.52*math.sin(z*.7)-.45
  h=bed(x,z);s=R.uniform(.18,.65); rock(x,h+.05,z,s,R.uniform(.12,.34),s*R.uniform(.65,1.8),R.choice([2,2,3,6]),7)
 for j in range(210):
  z=R.uniform(-5.1,7.0); x=side*R.uniform(2.4,4.0)-.5+.55*math.sin(z*.7); h=bed(x,z)
  s=R.uniform(.045,.15);rock(x,h+.02,z,s,s*.45,s*R.uniform(.6,1.45),R.choice([2,3,5,12]),5)
# ashlar platforms on rear shoreline; a three-part fragmented arcade is the focus.
for x0,z0,w,d in [(-2.2,-4.25,4.9,1.55),(3.25,-5.7,4.25,1.8)]:
 for k in range(3):
  h=.21; y=-.35+k*.24
  box(x0,y,z0,w-k*.17,h,d-k*.16,3 if k==0 else 0)
 for j in range(13):
  x=x0-w/2+.18+j*w/13
  box(x,.34,z0,w/13-.015,.17,d-.35,R.choice([0,1,6]),R.uniform(-.035,.035))
# masonry arch as independent tapered segments with little joints
def arch(cx,zc,base,rad,height,depth):
 for side in (-1,1):
  xx=cx+side*(rad+.28)
  box(xx,base+.14,zc,.93,.28,depth+.22,3)
  for k in range(7):
   box(xx,base+.3+(k+.5)*height/7,zc,.68+R.uniform(-.035,.035),height/7-.022,depth,R.choice([0,1,1,6]),R.uniform(-.035,.035))
  box(xx,base+.32+height,zc,.9,.16,depth+.17,1)
  box(xx,base+.1,zc,.86,.10,depth+.04,7)
 spring=base+height+.40
 for k in range(13):
  a=k*math.pi/13+.013;b=(k+1)*math.pi/13-.013;outer=rad+.62;inner=rad+.045
  q=[(cx+math.cos(t)*r,spring+math.sin(t)*r,z) for z in (zc-depth/2,zc+depth/2) for t,r in ((a,inner),(a,outer),(b,outer),(b,inner))]
  m=1 if k==6 else R.choice([0,1,6])
  quad(*q[:4],m,(0,0,-1));quad(*q[4:],m,(0,0,1))
  for j in range(4):l=(j+1)%4;quad(q[j],q[l],q[l+4],q[j+4],m)
 box(cx,spring+rad+.42,zc,.25,.25,depth+.14,7)
arch(-2.1,-4.32,.42,1.12,1.46,.75)
# damaged lateral columns, spalled walls and a sideways staircase.
for xx,zz,n in [(1.0,-5.1,10),(4.5,-5.0,6),(5.4,-7.2,12),(-5.3,-4.7,9)]:
 box(xx,.44,zz,.82,.22,.85,0)
 for j in range(n):
  box(xx,.6+j*.255,zz,.54+R.uniform(-.04,.04),.237,.53,R.choice([0,1,6]),R.uniform(-.05,.05))
 if n>8:box(xx,.56+n*.255,zz,.75,.19,.75,1)
for xx,zz in [(-5.4,-5.6),(5.6,-6.8)]:
 for row in range(5):
  for j in range(5-row//2):
   box(xx+(.50*j if xx<0 else -.50*j)+(row%2)*.24,.42+row*.315,zz,.47,.29,.63,R.choice([0,1,6]),R.uniform(-.055,.055))
# right hand stairs turn down from quay into clear water
for k in range(7):
 x=2.7+k*.27; y=-.78+k*.22
 for j in range(4):
  box(x,y,-1.7+j*.52,.31,.24,.50,3 if y<.15 else R.choice([0,6]))
for j in range(41):
 x=R.uniform(-5,5);z=R.uniform(-6.5,-3.3);h=bed(x,z)
 if abs(x+2.1)<1.9:continue
 rock(x,h+.17,z,R.uniform(.13,.5),R.uniform(.09,.25),R.uniform(.15,.55),R.choice([0,2,6]),6)
# Weathered vertical bollards, heavy bases emerging from water
for x,z in [(-3.2,1.2),(3.9,.2),(-4.4,-2.4)]:
 y=bed(x,z)
 box(x,y+.13,z,.44,.28,.44,3);box(x,y+.48,z,.25,.53,.26,8,.13)
 box(x,y+.77,z,.38,.12,.38,7,.13)
# reeds and sea grass; varying blade colors, narrow triangles, no alpha textures
for side in (-1,1):
 for j in range(64):
  z=R.uniform(-2.4,6.3); x=side*R.uniform(3.0,4.7)-.55+.58*math.sin(z*.7); y=bed(x,z)
  if y<-.22 or y>.65:continue
  for k in range(R.randint(8,15)):
   a=R.random()*6.28; lean=R.uniform(.06,.22);h=R.uniform(.17,.57);w=R.uniform(.018,.035)
   dx=math.cos(a);dz=math.sin(a);b=(x+R.uniform(-.10,.10),y-.01,z+R.uniform(-.10,.10))
   q=(b[0]+dx*lean*.28,b[1]+h*.55,b[2]+dz*lean*.28);t=(b[0]+dx*lean,b[1]+h,b[2]+dz*lean)
   l=(b[0]-dz*w,b[1],b[2]+dx*w);r=(b[0]+dz*w,b[1],b[2]-dx*w)
   ll=(q[0]-dz*w*.66,q[1],q[2]+dx*w*.66);rr=(q[0]+dz*w*.66,q[1],q[2]-dx*w*.66)
   m=R.choice([9,9,10,11]);quad(l,r,rr,ll,m);tri(ll,rr,t,m);quad(ll,rr,r,l,m);tri(t,rr,ll,m)
# distant crag ridge framing the opening without an enormous solid wall
for i in range(30):
 x=-13+i*.94;z=-11.2+R.uniform(-1.3,1.3)
 if -1.0<x<2.8:continue
 rock(x,.85,z,R.uniform(.9,1.55),R.uniform(.7,1.65),R.uniform(1,2.4),2,8)
# procedural material maps (seamless trig bands + fine noise)
B=bytearray();views=[];access=[];images=[];textures=[];materials=[]
def payload(data,target=None):
 while len(B)%4:B.append(0)
 v={"buffer":0,"byteOffset":len(B),"byteLength":len(data)}
 if target:v["target"]=target
 views.append(v);B.extend(data);return len(views)-1
def acc(v,count,ty,mins=None,maxs=None):
 a={"bufferView":v,"componentType":5126,"count":count,"type":ty}
 if mins is not None:a.update(min=mins,max=maxs)
 access.append(a);return len(access)-1
def packed(vals):return struct.pack("<%sf"%len(vals),*vals)
def tex(m):
 name,col,r,metal=m; size=256
 img=Image.new("RGB",(size,size)); normal=Image.new("RGB",(size,size));pix=img.load();np=normal.load()
 rng=random.Random(name)
 for y in range(size):
  for x in range(size):
   u=x*math.tau/size;v=y*math.tau/size
   def vn(s,seed):
    xx=x*s/size; yy=y*s/size; xi=int(xx); yi=int(yy); fx=xx-xi;fy=yy-yi
    fx=fx*fx*(3-2*fx);fy=fy*fy*(3-2*fy)
    def h(a,b):
     z=(a%s)*374761393+(b%s)*668265263+seed*142857
     z=(z^(z>>13))*1274126177
     return ((z^(z>>16))&65535)/32767.5-1
    return (h(xi,yi)*(1-fx)+h(xi+1,yi)*fx)*(1-fy)+(h(xi,yi+1)*(1-fx)+h(xi+1,yi+1)*fx)*fy
   a=vn(7,61);b=vn(19,113);c=vn(51,19);noise=rng.gauss(0,4)
   t=1+.13*a+.095*b+.045*c+noise/135
   if 'limestone' in name:t-=.09*max(0,1-abs(a+.28*b)*7)
   pix[x,y]=tuple(max(0,min(255,round(ch*t))) for ch in col)
   nx=.028*c+.013*rng.gauss(0,1);ny=.025*b+.013*rng.gauss(0,1)
   np[x,y]=(int(128+nx*127),int(128+ny*127),int(255-80*(nx*nx+ny*ny)))
 def add(im):
  f=io.BytesIO();im.save(f,format='PNG'); vi=payload(f.getvalue())
  images.append({"bufferView":vi,"mimeType":"image/png"});textures.append({"source":len(images)-1,"sampler":0});return len(textures)-1
 color=add(img); norm=add(normal)
 return {"name":name,"pbrMetallicRoughness":{"baseColorTexture":{"index":color},"metallicFactor":metal,"roughnessFactor":r},"normalTexture":{"index":norm,"scale":.8},"doubleSided":True}
prims=[]
for i,verts in enumerate(P):
 if not verts:continue
 pos=[p for v,n,uv in verts for p in v];no=[p for v,n,uv in verts for p in n];u=[p for v,n,uv in verts for p in uv]
 ap=acc(payload(packed(pos),34962),len(verts),"VEC3",[min(pos[j::3]) for j in range(3)],[max(pos[j::3]) for j in range(3)])
 an=acc(payload(packed(no),34962),len(verts),"VEC3");at=acc(payload(packed(u),34962),len(verts),"VEC2")
 prims.append({"attributes":{"POSITION":ap,"NORMAL":an,"TEXCOORD_0":at},"material":len(materials),"mode":4});materials.append(tex(mats[i]))
g={"asset":{"version":"2.0","generator":"Cairn Tidal Court original procedural study"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":prims}],"materials":materials,"images":images,"textures":textures,"samplers":[{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}],"accessors":access,"bufferViews":views,"buffers":[{"byteLength":len(B)}]}
j=json.dumps(g,separators=(',',':')).encode();j+=b' '*(-len(j)%4);B+=bytes(-len(B)%4)
glb=struct.pack('<4sII',b'glTF',2,12+8+len(j)+8+len(B))+struct.pack('<I4s',len(j),b'JSON')+j+struct.pack('<I4s',len(B),b'BIN\0')+B
(root/'assets/court.glb').write_bytes(glb)
print("Geometry:",sum(len(v) for v in P)//3,"triangles;",len(glb),"bytes")
scene={"name":"Tidal Court | salt and sun","sun_direction":[0.88,-0.48,-0.36],"sun_color":[2.05,1.48,.88],"ambient_color":[.14,.16,.19],"sky_color":[.095,.19,.28],"next_id":4,"entities":[{"id":1,"name":"Original tide-worn court","position":[0,0,0],"rotation_deg":[0,0,0],"scale":[1,1,1],"color":[1,1,1],"mesh":"Cube","mesh_path":"assets/court.glb","visible":True,"is_static":True},{"id":2,"name":"Tidal basin water volume","position":[0,0,-.8],"rotation_deg":[0,0,0],"scale":[16,1,19.5],"color":[1,1,1],"mesh":"Plane","visible":True,"has_mesh_renderer":False,"tag":"Water","is_static":True},{'id': 3, 'name': 'Tidal court local irradiance volume', 'position': [0, 2, 0], 'rotation_deg': [0, 0, 0], 'scale': [16, 8, 18], 'color': [1, 1, 1], 'mesh': 'Cube', 'visible': True, 'has_mesh_renderer': False, 'tag': 'IrradianceVolume', 'is_static': True}]}
scene['entities'].append({'id': 4, 'name': 'Layer of scattered cumulus', 'position': [0, 0, 0], 'rotation_deg': [0, 0, 0], 'scale': [1, 1, 1], 'visible': True, 'color':[1,1,1], 'mesh':'Cube', 'has_mesh_renderer': False, 'tag': 'CloudLayer', 'is_static': True})
scene['next_id']=5
project={"name":"Tidal Court","version":"0.1.0","engine_version":"0.1.0","entry_scene":"tidal-court.cairn","description":"An original salt-worn stone arcade, shelves and deep tidal channel."}
(root/'tidal-court.cairn').write_text(json.dumps(scene,indent=2))
(root/'project.cairn').write_text(json.dumps(project,indent=2))

