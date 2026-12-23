"""Run only task 52 with rustc and this checkout's cached debug libraries."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
BUILD = HERE.parents[3] / "target/debug/build"
DIRECT = {"glam", "serde", "serde_json", "anyhow", "wgpu", "naga", "bytemuck", "pollster", "image"}


def fingerprint(name, number):
    # Cargo stores the dependency hash as little-endian hex. Some transitive
    # crates in the cached image dependency tree have a renamed import.
    target = number.to_bytes(8, "little").hex()
    packages = [(name, name), (name.replace("_", "-"), name)]
    packages += {"rayon": [("maybe-rayon", "maybe_rayon")],
                 "fax34": [("fax", "fax")],
                 "debug_unreachable": [("new_debug_unreachable", name)]}.get(name, [])
    for package, lib in packages:
        for path in (BUILD / package).glob("*/fingerprint/lib-" + lib):
            if path.read_text().strip() == target:
                return path
    raise SystemExit(f"Missing cached dependency {name}. No build attempted.")


def dependencies():
    candidates = [p for p in BUILD.glob("cairn-render/*/fingerprint/lib-cairn_render.json")
                  if (p.parent.parent / "out/libcairn_render.rlib").is_file()]
    if not candidates:
        raise SystemExit("Need an existing cairn-render debug build in target/debug/build.")
    root = max(candidates, key=lambda p: p.stat().st_mtime_ns)
    flags = []
    visited = set()

    def visit(dep, direct):
        _, name, _, number = dep
        path = fingerprint(name, number)
        out = path.parent.parent / "out"
        if direct:
            lib = next(out.glob(f"lib{name}-*.rlib"), None)
            if not lib:
                raise SystemExit(f"No cached rlib for {name}")
            flags.append(f"--extern={name}={lib}")
        if out in visited:
            return
        visited.add(out)
        flags.append(f"-Ldependency={out}")
        for child in json.loads(path.with_suffix(".json").read_text())["deps"]:
            if child[1] != "build_script_build":
                visit(child, False)

    for dep in json.loads(root.read_text())["deps"]:
        if dep[1] in DIRECT:
            visit(dep, True)
    return flags


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpu", action="store_true", help="include the two offscreen tests")
    args = parser.parse_args()
    flags = dependencies()
    with tempfile.TemporaryDirectory(prefix=".verify52-", dir=HERE) as scratch:
        work = Path(scratch).resolve()
        assert work.parent == HERE
        rsp = work / "deps.rsp"
        rsp.write_text("\n".join(flags) + "\n", encoding="utf-8")
        exe = work / ("probes.exe" if os.name == "nt" else "probes")
        env = dict(os.environ, TEMP=scratch, TMP=scratch, TMPDIR=scratch)
        subprocess.run(["rustc", "--test", "--edition=2024", "-Cstrip=debuginfo",
                        "@" + str(rsp), "isolated.rs", "-o", str(exe)], cwd=HERE, env=env, check=True)
        command = [str(exe), "next_52_reflection_probes", "reflection52_mrt", "--test-threads=1"]
        if args.gpu:
            command.extend(["--include-ignored", "--nocapture"])
        subprocess.run(command, cwd=HERE, env=env, check=True)


if __name__ == "__main__":
    main()
