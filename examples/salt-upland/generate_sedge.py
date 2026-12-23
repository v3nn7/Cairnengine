"""Reproducible wind-bent coastal sedge geometry; no third-party textures or meshes."""
import math,json,random,struct,runpy
from pathlib import Path
r=Path(__file__).resolve().parent; base=runpy.run_path(str(r/'generate.py'));ht=base['ht']
P=[];N=[];I=[]
for b in range(13):
 a=b*2.399963;dx,dz=math.cos(a),math.sin(a);ox,oz=.18*dx,.18*dz;h=.52+.33*(.5+.5*math.cos(b*4.51))
 for k in range(6):
  t=k/5;cx=ox+dx*(.22*t*t);cy=h*t;cz=oz+dz*(.22*t*t);w=.017*(1.-t*.99)+.011*math.sin(t*math.pi);j=b*12+k*2
  for edge in (-1,1):P.extend((cx-edge*dz*w,cy,cz+edge*dx*w));N.extend((dx*.9,.435,dz*.9))
  if k<5:I.extend((j,j+1,j+2,j+2,j+1,j+3))
B=[struct.pack('<'+str(len(x))+t,*x)for x,t in ((P,'f'),(N,'f'),(I,'H'))];off=0;views=[]
for v in B:views.append({'buffer':0,'byteOffset':off,'byteLength':len(v)});off+=len(v)
(r/'sedge.bin').write_bytes(b''.join(B))
g={'asset':{'version':'2.0','generator':'Cairn blade grass'},'scene':0,'scenes':[{'nodes':[0]}],'nodes':[{'mesh':0}],'buffers':[{'uri':'sedge.bin','byteLength':off}],'bufferViews':views,'accessors':[{'bufferView':0,'componentType':5126,'count':len(P)//3,'type':'VEC3','min':[min(P[k::3])for k in range(3)],'max':[max(P[k::3])for k in range(3)]},{'bufferView':1,'componentType':5126,'count':len(N)//3,'type':'VEC3'},{'bufferView':2,'componentType':5123,'count':len(I),'type':'SCALAR'}],'meshes':[{'primitives':[{'attributes':{'POSITION':0,'NORMAL':1},'indices':2,'material':0}]}],'materials':[{'doubleSided':True,'pbrMetallicRoughness':{'baseColorFactor':[.22,.31,.095,1],'roughnessFactor':.87,'metallicFactor':0}}]}
(r/'sedge.gltf').write_text(json.dumps(g,separators=(',',':')))
s=json.loads((r/'upland.cairn').read_text());s['name']='Salt upland | wind-bent sedge';rng=random.Random(1117)
for i in range(175):
 cl=i%5;cx,cz=[(-3,1),(-6,-8),(4,-1),(1,-9),(6,-12)][cl]
 x,z=cx+rng.gauss(0,1.8),cz+rng.gauss(0,1.6);scale=rng.uniform(.65,1.3)
 s['entities'].append({'id':i+2,'name':f'Sedge {i+1}','mesh':'Cube','mesh_path':'sedge.gltf','tag':'Foliage','position':[x,ht(x,z)-.04,z],'rotation_deg':[0,rng.randrange(360),0],'scale':[scale,scale,scale],'color':[rng.uniform(.7,1.),rng.uniform(.78,1.),rng.uniform(.56,.95)],'is_static':True,'visible':True})
s['next_id']=len(s['entities'])+1;(r/'upland-sedge.cairn').write_text(json.dumps(s,indent=2)+'\n')
pr={'name':'Salt Upland','version':'0.1.0','engine_version':'0.1.0','entry_scene':'upland-sedge.cairn','description':'Original terrain layers and saltmarsh sedge in native streamed geometry.'};(r/'project.cairn').write_text(json.dumps(pr,indent=2)+'\n')
p=r.parent/'tidal-court'/'tidal-court.cairn';s=json.loads(p.read_text());s['entities']=[e for e in s['entities'] if e.get('tag')!='IrradianceVolume']
i=max(e['id'] for e in s['entities'])+1
for tag,name,where in [('TextureStreaming','Budgeted material mips',[0,0,0]),('StreamedIrradiance','World-space diffuse pages',[0,0,0]),('SeaSpray','Near-water spray',[0,.23,1.8]),('SeaSpray','Reeds behind spray',[-.6,.23,1.8])]:
 s['entities'].append({'id':i,'mesh':'Cube','has_mesh_renderer':False,'name':name,'tag':tag,'position':where,'scale':[1,1,1],'rotation_deg':[0,0,0],'color':[.68,.84,.89],'visible':True});i+=1
s['name']='Tidal Court | paged diffuse, streaming mips, sea spray';s['next_id']=i;(p.parent/'tidal-streamed.cairn').write_text(json.dumps(s,indent=2)+'\n')

