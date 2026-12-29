#!/usr/bin/env python3
"""Fault-inject one decoded pixel in a disposable renderer source snapshot.

Checks the real CLI refusal and lack of publication. No source or binary in
the checked-out renderer is modified. This is a targeted mutation test, not
evidence of an existing natural importer mismatch.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def run_import(executable, project):
    return subprocess.run(
        [executable, "--import-legacy", "earth.conf", "--write", "scene.toml",
         "--", "-target", "earth", "-date", "20261204.034200", "-geometry",
         "96x64", "-projection", "orthographic", "-starfreq", "0"],
        cwd=project, capture_output=True, timeout=30,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    args = parser.parse_args()
    baseline = args.renderer.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="xplanet-import-guard-") as folder:
        root = Path(folder)
        project = root / "fixture"
        project.mkdir()
        original = b"[earth]\nmap=none\ncolor=0x456789\n"
        (project / "earth.conf").write_bytes(original)
        good = run_import(baseline, project)
        if good.returncode or not (project / "scene.toml").is_file():
            raise ValueError(f"unmodified importer refused the valid scene: {good.stderr.decode(errors='replace')}")
        (project / "scene.toml").unlink()
        source = root / "source"
        source.mkdir()
        # Git's tracked source only: do not copy private inputs, build
        # products, or working-tree modifications.
        with tempfile.TemporaryFile() as archive:
            subprocess.run(["git", "archive", "HEAD"], cwd=ROOT, stdout=archive, check=True)
            archive.seek(0)
            with tarfile.open(fileobj=archive) as tar:
                tar.extractall(source, filter="data")
        importer = source / "src/scene/runtime/importer.rs"
        text = importer.read_text()
        anchor = "    let b = display_frame(candidate.request()?.render()?)?;\n"
        if text.count(anchor) != 1:
            raise ValueError("import comparator injection point changed; update the test")
        injection = """    let b = {
        let (width, height) = b.dimensions();
        let mut pixels = b.rgb_bytes().to_vec();
        pixels[0] ^= 1;
        RgbImage::from_rgb_bytes(width, height, pixels).expect("fault fixture")
    };
"""
        importer.write_text(text.replace(anchor, anchor + injection, 1))
        target = root / "target"
        subprocess.run(["cargo", "build", "--locked", "--offline", "--release",
                        "--features", "toml-runtime", "--manifest-path", str(source / "Cargo.toml")],
                       cwd=source, env={**os.environ, "CARGO_TARGET_DIR": str(target)}, check=True)
        changed = run_import(target / "release" / ("xplanet.exe" if os.name == "nt" else "xplanet"), project)
        if (changed.returncode != 1 or changed.stdout
                or b"import changed decoded pixels" not in changed.stderr
                or (project / "scene.toml").exists()
                or (project / "earth.conf").read_bytes() != original):
            raise ValueError(f"importer published or did not refuse the one-pixel mismatch: {changed}")
        print("Pixel mismatch guard rejects changed decoded output before creating a scene")


if __name__ == "__main__":
    main()
