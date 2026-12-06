#!/usr/bin/env python3
"""Check that vendoring layout and manifest whitespace do not alter packaging."""
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("assemble_source", Path(__file__).with_name("assemble-source.py"))
assembly = importlib.util.module_from_spec(spec)
spec.loader.exec_module(assembly)


class VendorReproduction(unittest.TestCase):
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
