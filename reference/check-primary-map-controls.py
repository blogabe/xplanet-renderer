#!/usr/bin/env python3
"""Compare bounded primary-map controls with measured Xplanet 1.6.2 RGB pixels."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "receipts" / "primary-map-controls-1.6.2.json"
DIMENSIONS = (128, 96)
BOUNDS = "bounds_deg=[60,-90,-20,45]\nbounds_fallback_rgb=[20,40,60]\n"
LEGACY_BOUNDS = "mapbounds={60,-90,-20,45}\ncolor=0x14283c\n"
CASES = (
    ("map-control", "globe", "", ""),
    ("bounds-globe", "globe", BOUNDS, LEGACY_BOUNDS),
    ("rect-control", "rectangular", "", ""),
    ("bounds-rect", "rectangular", BOUNDS, LEGACY_BOUNDS),
    ("ordinary-cloud", "globe", "cloud='ssec.png'\n", "cloud_map=ssec.png\n"),
    ("ssec", "globe", "cloud='ssec.png'\ncloud_ssec=true\n",
     "cloud_map=ssec.png\ncloud_ssec=true\n"),
)
MIGRATED = {"bounds-globe", "bounds-rect", "ssec"}
CONTROLS = {"bounds-globe": "map-control", "bounds-rect": "rect-control",
            "ssec": "ordinary-cloud"}


def command(executable, args, root):
    result = subprocess.run([executable, *args], cwd=root,
                            capture_output=True, timeout=45)
    if result.returncode:
        raise ValueError(f"{args}: {result.stderr.decode(errors='replace').strip()}")
    return result.stdout


def digest(path):
    raw = path.read_bytes()
    if struct.unpack_from(">II", raw, 16) != DIMENSIONS:
        raise ValueError(f"{path.name}: unexpected dimensions")
    pixels = rgba_or_rgb_pixels(raw)
    if len(pixels) != DIMENSIONS[0] * DIMENSIONS[1] * 3:
        raise ValueError(f"{path.name}: expected RGB8")
    return sha256(pixels).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path, help="verify the pinned hashes live against 1.6.2")
    args = parser.parse_args()
    renderer = args.renderer.resolve(strict=True)
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    expected = json.loads(RECEIPT.read_text())["expected"]
    results = {}
    with TemporaryDirectory(prefix="xplanet-primary-maps-") as directory:
        root = Path(directory)
        write_rgb(root / "day.png", 64, 32, lambda x, y: (x * 3, y * 7, (y * 64 + x) % 255))
        write_rgb(root / "ssec.png", 640, 350,
                  lambda x, y: (255, 0, 255) if (x + y) % 17 == 0
                  or 80 <= x < 110 and 100 <= y < 130 else ((x * 3 + y * 5) % 256,) * 3)
        if oracle and b"Xplanet 1.6.2\n" not in command(oracle, ["-version"], root):
            raise ValueError("expected an Xplanet 1.6.2 oracle")
        for name, projection, extra, conf_extra in CASES:
            (root / "scene.toml").write_text(
                f"schema_version=1\n[camera]\nprojection='{projection}'\n"
                "latitude_deg=13\nlongitude_deg=25\n[clock]\nutc='2026-12-04T03:02:00Z'\n"
                "[maps]\nday='day.png'\n" + extra +
                "\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n"
            )
            (root / "scene.conf").write_text("[earth]\nmap=day.png\n" + conf_extra)
            semantic = ["-target", "earth", "-latitude", "13", "-longitude", "25",
                        "-date", "20261204.030200", "-starfreq", "0", "-geometry", "128x96"]
            if projection != "globe":
                semantic.extend(["-projection", projection])
            report = json.loads(command(renderer, ["--validate", "--scene", "scene.toml"], root))
            if not report.get("valid"):
                raise ValueError(f"{name}: validation refused fixture")
            output = root / f"{name}-candidate.png"
            command(renderer, ["--scene", "scene.toml", "--output", output], root)
            results[name] = digest(output)
            if oracle:
                path = root / f"{name}-oracle.png"
                command(oracle, ["-searchdir", root, "-config", "scene.conf",
                                 *semantic, "-num_times", "1", "-output", path], root)
                if digest(path) != expected[name]:
                    raise ValueError(f"{name}: live 1.6.2 oracle disagrees with pinned receipt")
            if name in MIGRATED:
                scene = root / f"{name}-imported.toml"
                command(renderer, ["--import-legacy", "scene.conf", "--write", scene.name,
                                   "--", *semantic], root)
                output = root / f"{name}-imported.png"
                command(renderer, ["--scene", scene, "--output", output], root)
                results[f"{name}-imported"] = digest(output)
    if results.keys() != expected.keys():
        raise ValueError("fixture names do not match receipt")
    for name in results:
        print(name, "exact" if results[name] == expected[name] else "DIFFERS")
    inert = [name for name, control in CONTROLS.items() if results[name] == results[control]]
    if inert:
        print("No visible effect:", ", ".join(inert))
    return int(results != expected or bool(inert))


if __name__ == "__main__":
    raise SystemExit(main())
