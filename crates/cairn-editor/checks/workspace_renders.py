"""Capture actual editor workspaces against a disposable copy of a real example.
The asset library uses actual meshes and an image from the checked-in projects.
No input injection, user settings edits, or visible desktop windows are needed.
"""
from pathlib import Path
import hashlib, json, os, shutil, struct, subprocess, sys, tempfile
root=Path(__file__).resolve().parents[3]
binary=root/"target"/"debug"/("cairn-editor.exe" if os.name=="nt" else "cairn-editor")
out=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else root/"target"/"editor-integration-r3"
out.mkdir(exist_ok=True,parents=True)
env=os.environ.copy()
if os.name=="nt":
    lib=subprocess.check_output(["rustc","--print","target-libdir"],text=True).strip()
    env["PATH"]=os.pathsep.join([str(binary.parent/"deps"),str(binary.parent),lib,env.get("PATH","")])
with tempfile.TemporaryDirectory(prefix="cairn-workspace-smoke-") as tmp:
    project=Path(tmp)/"studio"
    shutil.copytree(root/"examples"/"stone-arch",project)
    # Add explicit physics and transform tracks only to this disposable fixture.
    arch=project/"arch.cairn"
    scene=json.loads(arch.read_text(encoding="utf-8"))
    scene["entities"][1]["box_collider"]={"center":[0.0,2.0,0.0],"size":[3.5,4.0,1.6],"is_trigger":False}
    scene["play_timeline"]={"duration":3.0,"current_time":0.0,"playing":False,"looping":True,"rotation_tracks":[],"scale_tracks":[],"position_tracks":[{"entity_id":2,"interpolation":"SmoothStep","keyframes":[{"time":0.0,"value":[0,0,0]},{"time":1.5,"value":[0,0.8,0]},{"time":3.0,"value":[0,0,0]}]}]}
    arch.write_text(json.dumps(scene),encoding="utf-8")
    for src,dst in [("tidal-court/assets/court.glb","court.glb"),("coastal-windsock/windsock.glb","windsock.glb"),("tidal-court/preview.png","court-preview.png")]:
        p=root/"examples"/src
        if p.is_file():shutil.copy2(p,project/"assets"/dst)
    def digest():
        return {p.relative_to(project).as_posix(): hashlib.sha256(p.read_bytes()).digest() for p in project.rglob("*") if p.is_file()}
    # Use the real material calibration scene, so the graph edits an actual built-in
    # renderer rather than an imported GLB (whose source materials are immutable).
    shutil.copy2(root/"examples"/"natural-materials"/"rock.cairn",project/"rock.cairn")
    before=digest()
    files={}
    for tab in ["assets","materials","visual","prefabs","timeline","code","colliders"]:
        png=out/(tab+".png")
        r=subprocess.run([str(binary),"--project",str(project),*(["--scene","rock.cairn"] if tab=="materials" else []),"--workspace",tab,"--screenshot",str(png)],cwd=project,env=env,capture_output=True,timeout=100)
        if r.returncode or not png.is_file():
            raise SystemExit(f"{tab} process {r.returncode}: {r.stderr[-4500:].decode(errors='replace')}")
        raw=png.read_bytes()
        assert raw[:8]==b"\x89PNG\r\n\x1a\n" and len(raw)>10000
        w,h=struct.unpack(">II",raw[16:24])
        assert w>=800 and h>=600
        files[tab]=hashlib.sha256(raw).digest()
        print(f"{tab}: native PNG {w}x{h}, {len(raw)} bytes",flush=True)
    assert before==digest(), "Read-only preview unexpectedly changed project data."
    assert files["colliders"]!=files["assets"],"Enabled real fixture collider but viewport was unchanged."
    assert len(set(files.values()))>=6, "Several workspace views look identical."
    print("Scene and source assets are unchanged.")
