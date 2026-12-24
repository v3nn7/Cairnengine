"""Offline release checks shared by R2 publishing and the Pages mirror (Python 3.11+)."""
import hashlib
import json
import os
from datetime import datetime, timezone
from pathlib import Path
import re
import sys
import tarfile
import tomllib
from urllib.parse import urlsplit
import zipfile


BINARIES = ("cairn", "cairn-app", "cairn-editor", "cairn-hub", "cairn-mcp",
            "cairn-assets", "cairn-server")
BRIDGE = tuple("managed/Cairn.Managed.Host." + ext
               for ext in ("dll", "deps.json", "runtimeconfig.json"))


def version(value):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", value):
        raise ValueError(f"Expected stable X.Y.Z, got {value!r}")
    return tuple(map(int, value.split(".")))


def plan(requested, ref, workspace):
    version(workspace)
    if requested == "nightly":
        return requested
    if requested != f"v{workspace}" or ref != f"refs/tags/{requested}":
        raise ValueError("Stable releases require a matching Git tag and workspace version")
    return requested


def public_base(url):
    url = url.rstrip("/")
    parts = urlsplit(url)
    if (parts.scheme != "https" or not parts.hostname or parts.username is not None
            or parts.query or parts.fragment or any(c.isspace() for c in url)):
        raise ValueError("Set R2_PUBLIC_BASE_URL to the public HTTPS bucket URL")
    return url


def filenames(number):
    version(number)
    return {
        "linux_x86_64": "cairn-linux-x86_64.tar.gz",
        "windows_x86_64": "cairn-windows-x86_64.zip",
        "windows_installer": f"CairnEngine-Setup-{number}.exe",
    }


def check_payload(path, platform):
    if platform == "windows_x86_64":
        required = {name + ".exe" for name in BINARIES} | set(BRIDGE)
        with zipfile.ZipFile(path) as archive:
            found = {f.filename.replace("\\", "/") for f in archive.infolist()
                     if f.file_size and not f.is_dir()}
    elif platform == "linux_x86_64":
        required = {"cairn-linux-x86_64/" + name for name in BINARIES + BRIDGE}
        with tarfile.open(path, "r:gz") as archive:
            found = {f.name for f in archive if f.isfile() and f.size}
    else:
        return  # The Windows job verifies the installer against the expanded ZIP.
    missing = required - found
    if missing:
        raise ValueError(f"{path.name} missing required files: {sorted(missing)}")


def verify(folder, number, expected):
    names = filenames(number)
    if {p.name for p in folder.iterdir()} != set(names.values()):
        raise ValueError("Unexpected or missing release files")
    hashes = {}
    for key, name in names.items():
        path = folder / name
        if not path.is_file() or path.is_symlink() or not path.stat().st_size:
            raise ValueError(f"Invalid artifact: {name}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        if digest != expected[key].lower():
            raise ValueError(f"Verification job SHA-256 mismatch: {name}")
        check_payload(path, key)
        hashes[key] = digest
    return hashes


def check_manifest(data, base):
    number = data["latest_version"]
    prefix = f"{public_base(base)}/releases/v{number}/"
    for key, name in filenames(number).items():
        if data[f"{key}_url"] != prefix + name:
            raise ValueError(f"Incorrect version or platform URL for {key}")
        if not re.fullmatch("[0-9a-f]{64}", data[f"{key}_sha256"]):
            raise ValueError(f"Invalid SHA-256 for {key}")
    if data["windows_portable_zip_url"] != data["windows_x86_64_url"]:
        raise ValueError("Conflicting Windows ZIP URLs")
    if not data["release_notes"] or not data["published_at"]:
        raise ValueError("Incomplete Hub update information")


def manifest(number, base, hashes, previous=None):
    # Older workflows also wrote manual nightly builds to the stable key.
    if (previous is not None and previous["latest_version"] != "nightly"
            and version(number) <= version(previous["latest_version"])):
        raise ValueError("Stable manifest already has this version or a newer release")
    data = {
        "latest_version": number,
        "release_notes": f"Cairn Engine v{number} release.",
        "published_at": datetime.now(timezone.utc).date().isoformat(),
    }
    for key, name in filenames(number).items():
        data[f"{key}_url"] = f"{public_base(base)}/releases/v{number}/{name}"
        data[f"{key}_sha256"] = hashes[key]
    data["windows_portable_zip_url"] = data["windows_x86_64_url"]
    check_manifest(data, base)
    return data


def main(command):
    env = os.environ
    if command == "mirror":
        check_manifest(json.loads(Path("docs/latest.json").read_bytes()), env["R2_PUBLIC_BASE_URL"])
        return
    with Path("Cargo.toml").open("rb") as cargo:
        number = tomllib.load(cargo)["workspace"]["package"]["version"]
    if command == "plan":
        print("tag=" + plan(env["REQUESTED_TAG"], env["GITHUB_REF"], number))
        return
    plan(env["RELEASE_TAG"], env["GITHUB_REF"], number)
    base = public_base(env["R2_PUBLIC_BASE_URL"])
    folder = Path("verified")
    names = filenames(number)
    if command == "verify":
        hashes = verify(folder, number, {
            "linux_x86_64": env["LINUX_SHA256"],
            "windows_x86_64": env["ZIP_SHA256"],
            "windows_installer": env["SETUP_SHA256"],
        })
        (folder / "SHA256SUMS").write_text(
            "".join(f"{hashes[k]}  {name}\n" for k, name in names.items()), encoding="ascii")
    elif command == "generate" and env["RELEASE_TAG"] != "nightly":
        previous = Path("previous.json")
        sums = (folder / "SHA256SUMS").read_text(encoding="ascii").splitlines()
        by_name = {}
        for line in sums:
            digest, name = line.split("  ", 1)
            by_name[name] = digest
        data = manifest(number, base, {k: by_name[name] for k, name in names.items()},
                        json.loads(previous.read_bytes()) if previous.exists() else None)
        Path("latest.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    else:
        raise ValueError(f"Invalid operation {command!r}")


if __name__ == "__main__":
    main(sys.argv[1])
