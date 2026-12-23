"""Original strata, weathered salt, and upland ground demonstration. No external assets."""
import json, math, struct, random
from pathlib import Path
from PIL import Image
r=Path(__file__).resolve().parent
tiles=r/'materials'/'terrain'; tiles.mkdir(parents=True,exist_ok=True)
cfg={'elevations':[-0.35,0.7,3.65,5.3],'rock_slope_degrees':[29,48],'repeats_per_metre':[1.1,0.55,0.75,0.5],'roughness':[.91,.79,.87,.73],'height_contrast':2.2}
(tiles/'layers.json').write_text(json.dumps(cfg,indent=2)+'\n')
def noise(seed,x,y):return random.Random((seed*3181+(x%128)*412903+(y%128)*99781)%2147483647).random()
for k,(name,base) in enumerate([('grass',(92,100,50)),('rock',(100,93,84)),('sand',(173,149,105)),('snow',(210,222,224))]):
 im=Image.new('RGBA',(128,128));px=im.load()
 for y in range(128):
  for x in range(128):
   a=2*math.pi/128;gr=noise(k+1,x,y);vein=math.sin(a*(6*x+3*y)+2*math.sin(a*(x+2*y)));broad=math.cos(a*(x+2*y))*.48+math.cos(a*(4*x-y))*.18
   if k==0:v=gr*.41+broad*.23+.17*math.sin(a*(51*x+7*y))+.10*math.cos(a*9*y)
   elif k==1:v=gr*.19+broad*.13+(.34 if vein>.92 else .04*vein)
   elif k==2:v=gr*.26+.13*math.cos(a*8*y+math.sin(a*x))+.10*broad
   else:v=gr*.10+.08*math.cos(a*(3*x+4*y)+math.sin(a*y))+.06*broad
   px[x,y]=tuple(min(255,max(0,round(c*(.84+.8*v)))) for c in base)+(min(255,max(1,round(135+150*(v-.2)))),)
 im.save(tiles/(name+'.png'))
def ht(x,z):
 def mound(a,b,s,t,h):return h*math.exp(-((x-a)/s)**2-((z-b)/t)**2)
 return -.55+.15*math.sin(x*.92+z*.71)+.13*math.cos(z*.65-x*.27)+mound(-7,-11,5,5,5.9)+mound(5,-16,7,6,4.9)+mound(11,-6,4.,3.,3.4)+mound(-1,-24,8,4,5.0)+.09*math.sin(1.4*x)*math.sin(1.55*z)
vs=[];ns=[];ii=[];nx=101;nz=97
for j in range(nz):
 z=-32+j*.42
 for i in range(nx):
  x=-21+i*.42;y=ht(x,z);vs.extend((x,y,z))
  n=[-(ht(x+.025,z)-ht(x-.025,z))/.05,1,-(ht(x,z+.025)-ht(x,z-.025))/.05];ln=math.sqrt(sum(q*q for q in n));ns.extend(q/ln for q in n)
  if j+1<nz and i+1<nx:
   v=j*nx+i;ii.extend((v,v+nx,v+1,v+1,v+nx,v+nx+1))
objects=[struct.pack('<'+str(len(a))+t,*a) for a,t in [(vs,'f'),(ns,'f'),(ii,'I')]]
offset=0;views=[]
for o in objects:views.append({'buffer':0,'byteOffset':offset,'byteLength':len(o)});offset+=len(o)
(r/'upland.bin').write_bytes(b''.join(objects))
acc=[{'bufferView':0,'componentType':5126,'count':nx*nz,'type':'VEC3','min':[min(vs[i::3])for i in range(3)],'max':[max(vs[i::3])for i in range(3)]},{'bufferView':1,'componentType':5126,'count':nx*nz,'type':'VEC3'},{'bufferView':2,'componentType':5125,'count':len(ii),'type':'SCALAR'}]
g={'asset':{'version':'2.0','generator':'Cairn original salt upland'},'scene':0,'scenes':[{'nodes':[0]}],'nodes':[{'mesh':0}],'buffers':[{'uri':'upland.bin','byteLength':offset}],'bufferViews':views,'accessors':acc,'meshes':[{'primitives':[{'attributes':{'POSITION':0,'NORMAL':1},'indices':2,'material':0}]}],'materials':[{'pbrMetallicRoughness':{'baseColorFactor':[.3,.29,.25,1.],'roughnessFactor':.85,'metallicFactor':0.}}]}
(r/'upland.gltf').write_text(json.dumps(g,separators=(',',':')))
e={'id':1,'name':'Maritime fell','position':[0,0,0],'rotation_deg':[0,0,0],'scale':[1,1,1],'color':[1,1,1],'mesh':'Cube','mesh_path':'upland.gltf','tag':'TerrainLayers','has_mesh_renderer':True,'is_static':True,'visible':True}
s={'name':'Salt upland | four terrain materials','sun_direction':[.81,-.54,-.32],'sun_color':[1.75,1.48,1.22],'ambient_color':[.14,.17,.21],'sky_color':[.13,.24,.40],'next_id':2,'entities':[e]}
(r/'upland.cairn').write_text(json.dumps(s,indent=2)+'\n')
s['name']='Salt upland | original base material';s['entities'][0]['tag']='';(r/'upland-plain.cairn').write_text(json.dumps(s,indent=2)+'\n')

