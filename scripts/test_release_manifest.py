"""No network, Rust builds, real release files, or credentials required."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import unittest
import uuid
import zipfile

import release_manifest as release


BASE = "https://cdn.example.invalid/engine"
NUMBER = "9.8.7"
TAG = "v" + NUMBER
REF = "refs/tags/" + TAG


class ReleaseContract(unittest.TestCase):
    def setUp(self):
        repo = Path(__file__).resolve().parents[1]
        target = repo / "target"
        target.mkdir(exist_ok=True)
        self.assertEqual(target.resolve(strict=True), target)
        self.root = target / ("release-manifest-test-" + uuid.uuid4().hex)
        self.root.mkdir()
        self.assertEqual(self.root.resolve(strict=True).parent, target)
        self.addCleanup(self.cleanup_fixture, target)
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion="{NUMBER}"\n')
        self.folder = self.root / "verified"
        self.folder.mkdir()
        self.hashes = {}
        for key, name in release.filenames(NUMBER).items():
            self.fixture(key, name)

    def fixture(self, key, name, omit=None):
        path = self.folder / name
        if name.endswith(".zip"):
            with zipfile.ZipFile(path, "w") as archive:
                for item in release.BINARIES + release.BRIDGE:
                    if item != omit:
                        archive.writestr(item + (".exe" if item in release.BINARIES else ""), b"x")
        elif name.endswith(".tar.gz"):
            with tarfile.open(path, "w:gz") as archive:
                for item in release.BINARIES + release.BRIDGE:
                    if item != omit:
                        info = tarfile.TarInfo("cairn-linux-x86_64/" + item)
                        info.size = 1
                        archive.addfile(info, io.BytesIO(b"x"))
        else:
            path.write_bytes(b"fixture only")
        self.hashes[key] = hashlib.sha256(path.read_bytes()).hexdigest()

    def cleanup_fixture(self, target):
        self.assertEqual(self.root.resolve(strict=True).parent, target)
        self.assertRegex(self.root.name, r"^release-manifest-test-[a-f0-9]{32}$")
        for path in sorted(self.root.rglob("*"), reverse=True):
            self.assertTrue(path.resolve(strict=True).is_relative_to(self.root))
            if path.is_dir():
                path.rmdir()
            else:
                path.unlink()
        self.root.rmdir()

    def invoke(self, command, tag=TAG, success=True):
        env = dict(os.environ, GITHUB_REF=REF, REQUESTED_TAG=tag, RELEASE_TAG=tag,
                   R2_PUBLIC_BASE_URL=BASE + "/", LINUX_SHA256=self.hashes["linux_x86_64"],
                   ZIP_SHA256=self.hashes["windows_x86_64"].upper(),
                   SETUP_SHA256=self.hashes["windows_installer"].upper())
        proc = subprocess.run([sys.executable, "-B", release.__file__, command],
                              cwd=self.root, env=env, capture_output=True, text=True)
        self.assertEqual(proc.returncode == 0, success, proc.stderr)
        return proc.stdout.strip()

    def test_exact_verified_bytes_and_pages_round_trip(self):
        self.assertEqual(self.invoke("plan"), f"tag={TAG}")
        self.invoke("verify")
        self.invoke("generate")
        raw = (self.root / "latest.json").read_bytes()
        data = json.loads(raw)
        self.assertEqual(data["latest_version"], NUMBER)
        self.assertEqual(data["windows_x86_64_url"], BASE + "/releases/v9.8.7/cairn-windows-x86_64.zip")
        self.assertEqual(data["linux_x86_64_url"], BASE + "/releases/v9.8.7/cairn-linux-x86_64.tar.gz")
        self.assertEqual(data["windows_installer_url"], BASE + "/releases/v9.8.7/CairnEngine-Setup-9.8.7.exe")
        sums = (self.folder / "SHA256SUMS").read_text().splitlines()
        for key, name in release.filenames(NUMBER).items():
            self.assertEqual(data[key + "_sha256"], self.hashes[key])
            self.assertIn(self.hashes[key] + "  " + name, sums)
        mirror = self.root / "docs" / "latest.json"
        mirror.parent.mkdir()
        mirror.write_bytes(raw)
        self.invoke("mirror")
        self.assertEqual(mirror.read_bytes(), raw)

    def test_missing_extra_or_substituted_artifact_blocks_upload(self):
        extra = self.folder / "extra"
        extra.write_bytes(b"unexpected")
        self.invoke("verify", success=False)
        extra.unlink()
        archive = self.folder / "cairn-windows-x86_64.zip"
        archive.write_bytes(b"repacked")
        self.invoke("verify", success=False)
        archive.unlink()
        self.invoke("verify", success=False)
        self.assertFalse((self.folder / "SHA256SUMS").exists())

    def test_incomplete_archives_fail_even_with_matching_hashes(self):
        for key in ["windows_x86_64", "linux_x86_64"]:
            name = release.filenames(NUMBER)[key]
            for missing in ("cairn", "cairn-mcp", "cairn-server", *release.BRIDGE):
                with self.subTest(key=key, missing=missing):
                    self.fixture(key, name, omit=missing)
                    with self.assertRaisesRegex(ValueError, "missing required files"):
                        release.verify(self.folder, NUMBER, self.hashes)
            self.fixture(key, name)

    def test_nightly_never_generates_stable_metadata(self):
        self.assertEqual(self.invoke("plan", "nightly"), "tag=nightly")
        self.invoke("verify", "nightly")
        self.invoke("generate", "nightly", success=False)
        self.assertFalse((self.root / "latest.json").exists())
        recovered = release.manifest(NUMBER, BASE, self.hashes, {"latest_version": "nightly"})
        self.assertEqual(recovered["latest_version"], NUMBER)

    def test_wrong_ref_tag_and_downgrade(self):
        for tag, ref in [(TAG, "refs/heads/main"), ("v9.8.8", REF), ("v9.8.7-rc.1", REF)]:
            with self.assertRaises(ValueError):
                release.plan(tag, ref, NUMBER)
        for previous in [NUMBER, "10.0.0"]:
            with self.assertRaises(ValueError):
                release.manifest(NUMBER, BASE, self.hashes, {"latest_version": previous})

    def test_invalid_public_url_or_platform_substitution(self):
        for url in ["", "http://cdn.example", "https://u:p@cdn.example", "https://cdn.example?x=1"]:
            with self.assertRaises(ValueError):
                release.public_base(url)
        data = release.manifest(NUMBER, BASE, self.hashes)
        for key, value in [("windows_x86_64_url", data["linux_x86_64_url"]),
                           ("latest_version", "9.8.6"), ("linux_x86_64_sha256", "bad")]:
            with self.assertRaises(ValueError):
                release.check_manifest({**data, key: value}, BASE)


if __name__ == "__main__":
    unittest.main()
