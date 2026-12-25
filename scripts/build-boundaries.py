#!/usr/bin/env python3
"""Read-only local Cargo package invalidation audit (Python 3.11+, no Cargo)."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys
import tomllib

def read(path: Path):
    with path.open("rb") as f:
        return tomllib.load(f)

def graph(root: Path, dev: bool = False):
    workspace = read(root / "Cargo.toml")["workspace"]
    packages = {}
    paths = {}
    for member in workspace["members"]:
        for folder in root.glob(member):
            manifest = folder / "Cargo.toml"
            if not manifest.is_file():
                continue
            data = read(manifest)
            name = data["package"]["name"]
            packages[name] = (folder.resolve(), data)
            paths[folder.resolve()] = name
    graph = {name: set() for name in packages}
    sections = ["dependencies", "build-dependencies"]
    if dev:
        sections.append("dev-dependencies")
    for package, (folder, data) in packages.items():
        tables = [data, *data.get("target", {}).values()]
        for table in tables:
            for section in sections:
                for depname, raw in table.get(section, {}).items():
                    if not isinstance(raw, dict):
                        continue
                    dep = raw
                    relative_to = folder
                    if raw.get("workspace"):
                        dep = workspace.get("dependencies", {}).get(depname, {})
                        relative_to = root
                    if isinstance(dep, dict) and "path" in dep:
                        path = (relative_to / dep["path"]).resolve()
                        if path in paths:
                            graph[package].add(paths[path])
    return graph

def affected(g, packages):
    found = set(packages)
    if found - g.keys():
        raise ValueError(f"unknown packages: {sorted(found - g.keys())}")
    while True:
        consumers = {p for p, needs in g.items() if needs & found}
        if consumers <= found:
            return found
        found |= consumers

def cargo_freshness(path: Path, root: Path, name: str):
    manifest = (root / "crates" / name / "Cargo.toml").resolve()
    seen = []
    with path.open("r", encoding="utf-8-sig") as file:
        for line in file:
            try:
                item = json.loads(line)
            except json.JSONDecodeError:
                continue
            if item.get("reason") != "compiler-artifact":
                continue
            raw_path = item.get("manifest_path")
            if raw_path and Path(raw_path).resolve() == manifest:
                seen.append(item.get("fresh") is True)
    if not seen:
        raise ValueError(f"no artifact event for {name}; cannot prove Cargo freshness")
    return all(seen), len(seen)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--changed", nargs="+", required=True)
    parser.add_argument("--must-not-affect", action="append", default=[])
    parser.add_argument("--dev", action="store_true", help="include dev-dependency edges")
    parser.add_argument("--cargo-json", type=Path, help="optionally verify a captured Cargo JSON log")
    args = parser.parse_args()
    root = args.root.resolve()
    try:
        g = graph(root, args.dev)
        changed = affected(g, args.changed)
        print("Changed:", ", ".join(sorted(args.changed)))
        print("Potential local rebuild:", ", ".join(sorted(changed)))
        for package in args.must_not_affect:
            if package not in g:
                raise ValueError(f"unknown package: {package}")
            if package in changed:
                raise ValueError(f"{package} is in invalidation closure")
            print(f"Graph boundary PASS: {package} is outside invalidation closure")
            if args.cargo_json:
                fresh, count = cargo_freshness(args.cargo_json, root, package)
                if not fresh:
                    raise ValueError(f"{package} has a non-fresh compiler artifact")
                print(f"Actual Cargo freshness PASS: {count} {package} artifact event(s) fresh")
    except (OSError, KeyError, ValueError, tomllib.TOMLDecodeError) as err:
        print(f"FAIL: {err}", file=sys.stderr)
        return 1
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
