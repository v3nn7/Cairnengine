"""Check the real editor entry point on a disposable project, without opening a desktop window.

Run after: cargo build -p cairn-editor
    python crates/cairn-editor/checks/scene_workflow.py
An output folder may be supplied to keep the PNGs for review.
"""
from pathlib import Path
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile

root=Path(__file__).resolve().parents[3]
binary=root/"target"/"debug"/("cairn-editor.exe" if os.name=="nt" else "cairn-editor")
assert binary.is_file(),f"Build cairn-editor first: {binary}"
env=os.environ.copy()
if os.name=="nt":
    lib=subprocess.check_output(["rustc","--print","target-libdir"],text=True).strip()
    env["PATH"]=os.pathsep.join([str(binary.parent/"deps"),str(binary.parent),lib,env.get("PATH","")])
with tempfile.TemporaryDirectory(prefix="cairn-scene-workflow-") as tmp:
    project=Path(tmp)/"project"
    shutil.copytree(root/"examples"/"stone-arch",project)
    renderdir=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(tmp)
    renderdir.mkdir(parents=True,exist_ok=True)
    entry=(project/"arch.cairn").read_bytes()
    secondary=json.loads(entry)
    secondary["name"]="Secondary scene workflow"
    (project/"secondary.cairn").write_text(json.dumps(secondary),encoding="utf-8")
    (project/"broken.cairn").write_bytes(b"{ incomplete")
    before={f.name:f.read_bytes() for f in project.glob("*.cairn")}
    for label,scene in [("secondary","secondary.cairn"),("recovery","broken.cairn"),("lighting","secondary.cairn")]:
        png=renderdir/(label+".png")
        completed=subprocess.run([str(binary),"--project",str(project),"--scene",scene,*(["--lighting"] if label=="lighting" else []),"--screenshot",str(png)],cwd=project,env=env,capture_output=True,timeout=60)
        if completed.returncode or not png.is_file():
            raise SystemExit(completed.stderr[-3000:].decode(errors="replace") or f"Screenshot failed ({completed.returncode})")
        buf=png.read_bytes()
        assert buf[:8]==b"\x89PNG\r\n\x1a\n" and len(buf)>4096
        w,h=struct.unpack(">II",buf[16:24])
        assert w>=320 and h>=240
        print(f"{label}: native editor PNG {w}x{h}, {len(buf)} bytes")
    after={f.name:f.read_bytes() for f in project.glob("*.cairn")}
    assert before==after, "Opening a scene modified project files."
    assert (renderdir/"secondary.png").read_bytes()!=(renderdir/"recovery.png").read_bytes()
    print("Entry-point renders succeeded; entry, manifest, selected file and broken file stayed unchanged.")
