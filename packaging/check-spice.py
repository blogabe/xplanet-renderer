#!/usr/bin/env python3
"""Exercise a real local SPK and an ordinary render in a packaged executable."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile

DE440S_SHA256 = "c1c7feeab882263fc493a9d5a5b2ddd71b54826cdf65d8d17a76126b260a49f2"
SCENE = """schema_version = 1
[target]
body = "earth"
[clock]
utc = "2024-04-08T18:40:00Z"
[camera]
projection = "rectangular"
[maps]
solid_rgb = [200, 200, 200]
[output]
width = 1440
height = 720
[layers]
star_frequency = 0.0
"""
SPICE = """\n[spice]
kernels = ["de440s.bsp"]
bodies = ["earth", "moon"]
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("kernel", type=Path)
    parser.add_argument("--require-current-features", action="store_true")
    args = parser.parse_args()
    renderer, kernel = args.renderer.resolve(), args.kernel.resolve()
    with kernel.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != DE440S_SHA256:
            raise SystemExit("DE440s checksum mismatch")
    version = subprocess.check_output([renderer, "-version"], text=True, timeout=15)
    if not re.search(r"(?m)^\s*CSPICE_N0067\s*$", version):
        raise SystemExit("expected a renderer linked with CSPICE N0067")
    with tempfile.TemporaryDirectory(prefix="xplanet-full-spice-") as temp:
        root = Path(temp)
        scene = root / "eclipse.toml"
        cmd = [renderer, "--scene", scene, "--project-root", root, "--output", "-"]
        scene.write_text(SCENE, encoding="utf-8")
        analytic = subprocess.check_output(cmd, cwd=root, timeout=45)
        scene.write_text(SCENE + SPICE, encoding="utf-8")
        missing = subprocess.run(cmd, cwd=root, capture_output=True, timeout=45)
        if missing.returncode != 1 or missing.stdout or not missing.stderr.startswith(b"xplanet: "):
            raise SystemExit(f"missing kernel did not produce a clean refusal (exit {missing.returncode})")
        shutil.copyfile(kernel, root / "de440s.bsp")
        spice = subprocess.check_output(cmd, cwd=root, timeout=45)
        if not all(data.startswith(b"\x89PNG\r\n\x1a\n") for data in (analytic, spice)):
            raise SystemExit("ordinary or SPICE scene did not produce a PNG")
        if analytic == spice:
            raise SystemExit("the fixed-time SPICE scene did not change the rendered frame")
    print("CSPICE N0067: ordinary render, missing-kernel refusal and DE440s render passed")
    # The shipping CI already provides this checksum-pinned DE440s input.
    # Apple-silicon original receipts are separate from cross-target package
    # behavior; other hosts retain the existing CSPICE smoke.
    if args.require_current_features or (sys.platform == "darwin" and platform.machine() == "arm64"):
        features = set(json.loads(subprocess.check_output(
            [renderer, "--capabilities"], timeout=15
        )).get("scene_features", []))
        missing = {"camera.numeric_projection.v1", "camera.numeric_path.v1",
                   "records.markers.body_position.light_time_extended.v1"} - features
        if args.require_current_features and missing:
            raise SystemExit(f"current CSPICE renderer lacks {sorted(missing)}")
    if sys.platform == "darwin" and platform.machine() == "arm64":
        reference = Path(__file__).resolve().parents[1] / "reference"
        for feature, name in (
            ("camera.numeric_projection.v1", "check-camera-numeric.py"),
            ("camera.numeric_path.v1", "check-camera-numeric-path.py"),
            ("records.markers.body_position.light_time_extended.v1", "check-camera-named-markers.py"),
        ):
            if feature in features:
                subprocess.run(
                    [sys.executable, "-B", str(reference / name), str(renderer), "--spk", str(kernel)],
                    check=True, timeout=300,
                )


if __name__ == "__main__":
    main()
