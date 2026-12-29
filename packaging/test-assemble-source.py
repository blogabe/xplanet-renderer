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

    def test_wayland_launcher_export_uses_exact_pinned_files(self):
        required = (
            "presenters/linux/desktop_wayland.py",
            "presenters/linux/wayland_session.py",
            "presenters/linux/plasma_wallpaper.py",
            "presenters/linux/gnome_wallpaper.py",
            "presenters/linux/hyprland_wallpaper.py",
            "presenters/linux/layer_wallpaper.py",
            "presenters/linux/README.md",
        )
        with tempfile.TemporaryDirectory(prefix="xplanet-wayland-export-") as tmp:
            root = Path(tmp)
            repo = root / "repo"
            repo.mkdir()
            def git(*args):
                return subprocess.check_output(["git", "-C", str(repo), *args])
            git("init", "-q")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            for name in (*required, "LICENSE", "LICENSE-NOTICE.md", "LICENSES/MIT.txt",
                         "presenters/macos/build.sh", "scripts/xplanet.sh", "presenters/linux/old.py"):
                path = repo / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(name)
            git("add", ".")
            git("commit", "-qm", "wayland fixture")
            pin = git("rev-parse", "HEAD").decode().strip()
            (repo / required[0]).write_text("uncommitted edit")
            for enabled in (False, True):
                target = root / str(enabled)
                target.mkdir()
                tree = assembly.export_launcher(repo, pin, target, include_wayland=enabled)
                self.assertEqual(tree, git("rev-parse", "HEAD^{tree}").decode().strip())
                self.assertEqual(set(assembly.regular_files(target)), {
                    "LICENSE", "LICENSE-NOTICE.md", "LICENSES/MIT.txt", "presenters/macos/build.sh",
                    *(required if enabled else ()),
                })
                if enabled:
                    self.assertEqual((target / required[0]).read_text(), required[0])
            # An old/incomplete pin cannot silently produce a partial bundle.
            git("rm", "-f", required[0])
            git("commit", "-qm", "incomplete fixture")
            incomplete = git("rev-parse", "HEAD").decode().strip()
            (root / "incomplete").mkdir()
            with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                assembly.export_launcher(repo, incomplete, root / "incomplete", include_wayland=True)
            with self.assertRaisesRegex(ValueError, "exact, full commit IDs"):
                assembly.export_launcher(repo, "HEAD", root / "incomplete")

    def test_assembler_refuses_wrong_outer_stock_digest_before_extraction(self):
        script = Path(__file__).with_name("assemble-source.py").resolve()
        with tempfile.TemporaryDirectory(prefix="xplanet-stock-archive-tamper-") as tmp:
            root = Path(tmp)
            archive = root / "changed-stock.tar.gz"
            archive.write_bytes(b"tampered input")
            dest = root / "xplanet-2.2.4-source.tar.gz"
            result = subprocess.run(
                [sys.executable, "-B", script, "--renderer", root / "renderer",
                 "--renderer-commit", "0" * 40, "--launcher", root / "launcher",
                 "--launcher-commit", "1" * 40, "--include-wayland", "--stock", archive,
                 "--stock-sha256", "0" * 64, "--vendor", root / "vendor",
                 "--freetype-source", root / "font.tar.xz", "--version", "2.2.4",
                 "--output", dest],
                capture_output=True,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn(b"stock input checksum mismatch", result.stderr)
            self.assertFalse(dest.exists())

    def test_stock_checksum_and_manifest_are_independent_gates(self):
        with tempfile.TemporaryDirectory(prefix="xplanet-bad-stock-") as tmp:
            root = Path(tmp)
            files = {name: b"fixture" for name in (
                "default.scene.toml", "earth.scene.toml", "ASSET-CREDITS.md",
            )}
            for name, data in files.items():
                (root / name).write_bytes(data)
            manifest = "".join(
                f"{hashlib.sha256(data).hexdigest()}  {name}\n"
                for name, data in files.items()
            )
            (root / "STOCK-SHA256SUMS").write_text(manifest)
            assembly.validate_stock(root, "release")
            (root / "default.scene.toml").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "checksum"):
                assembly.validate_stock(root, "release")
            (root / "default.scene.toml").write_bytes(files["default.scene.toml"])
            (root / "unexpected.txt").write_bytes(b"extra")
            with self.assertRaisesRegex(ValueError, "checksum"):
                assembly.validate_stock(root, "release")

    def test_freetype_pin_refuses_wrong_source(self):
        with tempfile.TemporaryDirectory(prefix="xplanet-bad-freetype-") as tmp:
            root = Path(tmp)
            (root / "packaging").mkdir()
            (root / "packaging/freetype-source.sha256").write_text(
                f"{'0' * 64}  freetype-2.15.0.tar.xz\n"
            )
            source = root / "wrong.tar.xz"
            source.write_bytes(b"wrong input")
            with self.assertRaisesRegex(ValueError, "FreeType source checksum mismatch"):
                assembly.stage_freetype(source, root)
            self.assertFalse((root / "native-source").exists())

    def test_vendor_refuses_lock_checksum_file_checksum_and_extras(self):
        with tempfile.TemporaryDirectory(prefix="xplanet-vendor-tamper-") as tmp:
            directory = Path(tmp)
            vendor = directory / "source"
            crate = vendor / "jiff-tzdb"
            crate.mkdir(parents=True)
            file = crate / "tzname.rs"
            raw = b'pub(super) static VERSION: &str = "2026f";\n'
            package_hash = hashlib.sha256(b"package").hexdigest()
            lock = directory / "Cargo.lock"
            lock.write_text(
                '[[package]]\nname="jiff-tzdb"\nversion="1.0.0"\n'
                'source="registry+https://github.com/rust-lang/crates.io-index"\n'
                f'checksum="{package_hash}"\n'
            )
            manifest = {
                "package": package_hash,
                "files": {"tzname.rs": hashlib.sha256(raw).hexdigest(),
                          "Cargo.toml": hashlib.sha256(b'[package]\nname="jiff-tzdb"\nversion="1.0.0"\n').hexdigest()},
            }
            (crate / "Cargo.toml").write_text('[package]\nname="jiff-tzdb"\nversion="1.0.0"\n')
            metadata = crate / ".cargo-checksum.json"
            for variant, message in (
                ("package", "lockfile"),
                ("file", "file checksum mismatch"),
                ("extra", "file list"),
            ):
                with self.subTest(variant=variant):
                    root = directory / variant
                    root.mkdir()
                    (root / "LICENSE").write_text("fixture license")
                    file.write_bytes(raw + (b"tamper" if variant == "file" else b""))
                    metadata.write_text(json.dumps({**manifest, "package": "0"*64 if variant == "package" else package_hash}))
                    extra = crate / "unexpected.txt"
                    if variant == "extra":
                        extra.write_text("extra")
                    with self.assertRaisesRegex(ValueError, message):
                        assembly.vendor_package(vendor, root, lock)
                    extra.unlink(missing_ok=True)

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
