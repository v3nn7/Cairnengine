"""Run only these tests via rustc and an existing Cairn debug cache. No Cargo."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

BUILD = Path("../../../../target/debug/build")
EXTERNS = "glam serde serde_json bytemuck anyhow naga wgpu pollster image".split()


def dependencies(path):
    return {name: key for _, name, _, key in json.loads(path.read_bytes())["deps"]}


def rustc_flags():
    # Match exact Cargo fingerprint values, including features and transitive
    # dependencies. Picking the first rlib by filename can mix incompatible builds.
    index = {}
    for mark in BUILD.glob("*/*/fingerprint/lib-*"):
        if mark.suffix or mark.stat().st_size != 16:
            continue
        index[int.from_bytes(bytes.fromhex(mark.read_text()), "little")] = mark

    builds = BUILD.glob("cairn-render/*/fingerprint/lib-cairn_render.json")
    for manifest in sorted(builds, key=lambda p: p.stat().st_mtime, reverse=True):
        deps = dependencies(manifest)
        flags = []
        pending = []
        for name in EXTERNS:
            mark = index.get(deps.get(name))
            if not mark:
                break
            out = mark.parent.parent / "out"
            rlib = next(out.glob(f"lib{name}-*.rlib"), None)
            if not rlib:
                break
            flags.extend(["--extern", f"{name}={rlib}"])
            pending.append(mark)
        else:
            seen = set()
            while pending:
                mark = pending.pop()
                if mark in seen:
                    continue
                seen.add(mark)
                flags.append(f"-Ldependency={mark.parent.parent / 'out'}")
                for key in dependencies(mark.with_suffix(".json")).values():
                    if key in index:
                        pending.append(index[key])
            print(f"Using {manifest}", flush=True)
            return flags
    raise SystemExit("No matching prebuilt cairn-render dependency set under target/debug/build")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpu", action="store_true", help="include Vulkan/DX12 adapter tests")
    parser.add_argument("--preview", type=int, help="also save a PNG with this unused numeric suffix")
    options = parser.parse_args()
    os.chdir(Path(__file__).resolve().parent)
    flags = rustc_flags()
    with tempfile.TemporaryDirectory(prefix="isolated_54_", dir=Path.cwd()) as scratch:
        env = dict(os.environ, TEMP=scratch, TMP=scratch, TMPDIR=scratch)
        env.pop("CAIRN_DECAL_PREVIEW", None)
        if options.preview is not None:
            if not 0 <= options.preview < 2**32:
                parser.error("preview suffix must fit u32")
            env["CAIRN_DECAL_PREVIEW"] = str(options.preview)
        exe = Path(scratch) / ("decals.exe" if os.name == "nt" else "decals")
        args = Path(scratch) / "libs.rsp"
        args.write_text("\n".join(flags), encoding="utf-8")
        subprocess.run(["rustc", "--edition=2024", "--test", "isolated.rs",
                        "-Cdebuginfo=0", "-o", exe, f"@{args}"], check=True, env=env)
        tests = [exe, "next_54_pbr_decals::", "--test-threads=1", "--nocapture"]
        if options.gpu or options.preview is not None:
            tests.append("--include-ignored")
        raise SystemExit(subprocess.run(tests, env=env).returncode)


if __name__ == "__main__":
    main()
