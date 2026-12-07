#!/usr/bin/env python3
"""Check that vendoring layout and manifest whitespace do not alter packaging."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("assemble_source", Path(__file__).with_name("assemble-source.py"))
assembly = importlib.util.module_from_spec(spec)
spec.loader.exec_module(assembly)


class VendorReproduction(unittest.TestCase):
    def test_full_profile_keeps_codecs_and_dispatch_policy(self):
        script = Path(__file__).with_name("package-features.sh")
        expected = {
            "png-codec", "toml-runtime", "jpeg-turbo-codec", "freetype-text",
            "tiff-codec", "gif-codec", "pnm-codec", "cspice",
        }
        for arch in ("x86_64", "arm64", "aarch64"):
            with self.subTest(arch=arch):
                full = subprocess.check_output(["sh", script, arch], text=True)
                features = expected | ({"runtime-fma-resize"} if arch == "x86_64" else set())
                self.assertEqual(set(full.strip().split(",")), features)
                self.assertEqual(full, subprocess.check_output(["sh", script, "cspice", arch], text=True))
                fallback = subprocess.check_output(["sh", script, "standard", arch], text=True)
                self.assertEqual(set(fallback.strip().split(",")), features - {"cspice"})
        bad = subprocess.run(["sh", script, "sparc"], capture_output=True)
        self.assertNotEqual(bad.returncode, 0)
        self.assertEqual(bad.stdout, b"")

    def test_installer_refuses_a_non_cspice_build_before_writing(self):
        script = Path(__file__).with_name("build-package.sh").resolve()
        with tempfile.TemporaryDirectory(prefix="xplanet-package-profile-") as folder:
            dest = Path(folder) / "install"
            result = subprocess.run(["sh", script, dest, "--without-cspice"], capture_output=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn(b"installable package requires CSPICE", result.stderr)
            self.assertFalse(dest.exists())

    def test_cspice_recipe_rejects_wrong_download_before_unpack(self):
        script = Path(__file__).with_name("prepare-cspice.sh")
        with tempfile.TemporaryDirectory(prefix="xplanet-bad-spice-input-") as folder:
            root = Path(folder)
            fake = root / "spice"
            fake.write_bytes(b"not the pinned distribution")
            for platform in ("linux", "windows"):
                with self.subTest(platform=platform):
                    output = root / "output"
                    result = subprocess.run(["sh", script, fake, output, platform], capture_output=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b"checksum mismatch", result.stderr)
                    self.assertFalse(output.exists())

    def test_cspice_verifies_checksum_with_sha256sum_only(self):
        script = Path(__file__).with_name("prepare-cspice.sh").resolve()
        shell = shutil.which("sh")
        with tempfile.TemporaryDirectory(prefix="xplanet-msys-hash-") as folder:
            root = Path(folder)
            commands = root / "bin"
            commands.mkdir()
            for name in ("awk", "dirname"):
                (commands / name).symlink_to(shutil.which(name))
            sha256sum = commands / "sha256sum"
            # Use an actual SHA-256 implementation without requiring GNU
            # coreutils on macOS or Perl shasum on the emulated MSYS PATH.
            sha256sum.write_text(
                f'#!{shell}\nexec "{sys.executable}" -c '
                "'import hashlib, pathlib, sys; "
                "p = pathlib.Path(sys.argv[1]); "
                "print(hashlib.sha256(p.read_bytes()).hexdigest(), p)' \"$1\"\n"
            )
            sha256sum.chmod(0o755)
            archive = root / "not-cspice.zip"
            archive.write_bytes(b"wrong")
            target = root / "library"
            out = subprocess.run(
                [shell, script, archive, target, "windows"],
                env={**os.environ, "PATH": str(commands)},
                capture_output=True,
            )
            self.assertEqual(out.returncode, 1, out.stderr.decode())
            self.assertIn(b"CSPICE source archive checksum mismatch", out.stderr)
            self.assertFalse(target.exists())

    def test_release_status_keeps_stock_review_checks(self):
        with tempfile.TemporaryDirectory(prefix="xplanet-stock-status-") as tmp:
            root = Path(tmp)
            files = {
                "default.scene.toml": b'fixture',
                "earth.scene.toml": b'fixture',
                "ASSET-CREDITS.md": b'private staging: not clearance to distribute',
            }
            for name, data in files.items():
                (root / name).write_bytes(data)
            (root / "STOCK-SHA256SUMS").write_text("".join(
                f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in files.items()
            ))
            assembly.validate_stock(root, "local_verification")
            for status in ("release_candidate", "release"):
                with self.subTest(status=status), self.assertRaisesRegex(ValueError, "private staging marker"):
                    assembly.validate_stock(root, status)

    def test_public_vendor_layouts_give_identical_archive_bytes(self):
        packages = {
            ("jiff-tzdb", "1.0.0"): {"tzname.rs": b'pub(super) static VERSION: &str = "2026f";\n'},
            ("shared-dep", "1.0.0"): {"lib.rs": b"// first\n"},
            ("shared-dep", "2.0.0"): {"lib.rs": b"// second\n"},
        }
        digest = lambda data: hashlib.sha256(data).hexdigest()
        with tempfile.TemporaryDirectory(prefix="xplanet-vendor-repro-") as tmp:
            home = Path(tmp)
            lock = home / "Cargo.lock"
            lock.write_text("".join(
                f'[[package]]\nname = "{name}"\nversion = "{version}"\n'
                f'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
                f'checksum = "{digest(version.encode())}"\n'
                for name, version in packages
            ))
            receipts, outputs = [], []
            for suffix in ("default", "versioned"):
                directory = home / suffix
                vendor = directory / "source"
                root = directory / "xplanet"
                root.mkdir(parents=True)
                (root / "LICENSE").write_bytes(b"fixture license\n")
                for (name, version), files in packages.items():
                    leaf = name if suffix == "default" and (name, version) != ("shared-dep", "1.0.0") else f"{name}-{version}"
                    crate = vendor / leaf
                    crate.mkdir(parents=True)
                    files = files | {
                        "Cargo.toml": f'[package]\nname = "{name}"\nversion = "{version}"\n'.encode(),
                        "LICENSE": b"fixture crate copyright\n",
                    }
                    for filename, data in files.items():
                        (crate / filename).write_bytes(data)
                    manifest = {"package": digest(version.encode()), "files": {n: digest(d) for n, d in files.items()}}
                    (crate / ".cargo-checksum.json").write_text(
                        json.dumps(manifest, indent=2 if suffix == "default" else None, sort_keys=suffix == "default")
                    )
                receipts.append(assembly.vendor_package(vendor, root, lock))
                self.assertEqual(
                    sorted(p.name for p in (root / "vendor").iterdir()),
                    ["jiff-tzdb", "shared-dep-1.0.0", "shared-dep-2.0.0"],
                )
                output = directory / "archive.tar.gz"
                assembly.pack(root, output, 0)
                outputs.append(output.read_bytes())
            self.assertEqual(receipts[0], receipts[1])
            self.assertEqual(outputs[0], outputs[1])


if __name__ == "__main__":
    unittest.main()
