#!/usr/bin/env python3
"""Check real codec and text behavior with a digest-pinned stock input."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "reference"))
from fixture_png import rgba_or_rgb_pixels


SCENE = """schema_version = 1
[clock]
utc = "2026-12-04T12:00:00Z"
[camera]
projection = "rectangular"
[maps]
solid_rgb = [12, 24, 36]
[output]
width = 320
height = 160
[layers]
star_frequency = 0.0
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("stock", type=Path)
    parser.add_argument("profile", choices=("standard", "cspice"))
    parser.add_argument("--require-current-features", action="store_true")
    args = parser.parse_args()
    renderer = args.renderer.resolve()

    version = subprocess.check_output([renderer, "-version"], text=True, timeout=15)
    caps = {line.strip() for line in version.splitlines()}
    for cap in ("PNG", "GIF", "PBM", "JPEG", "TIFF", "FreeType"):
        if cap not in caps:
            raise SystemExit(f"shipping profile does not report {cap}")
    if any(line.startswith("CSPICE_N") for line in caps) != (args.profile == "cspice"):
        raise SystemExit("unexpected CSPICE linkage")

    def draw(scene, project=None):
        cmd = [renderer, "--scene", scene]
        if project is not None:
            cmd.extend(("--project-root", project))
        raw = subprocess.check_output(cmd + ["--output", "-"], cwd=project or scene.parent, timeout=60)
        width, height = struct.unpack_from(">II", raw, 16)
        return width, height, rgba_or_rgb_pixels(raw)

    with tempfile.TemporaryDirectory(prefix="xplanet-shipping-text-") as temp:
        root = Path(temp)
        (root / "fonts").mkdir()
        shutil.copyfile(args.stock / "fonts/FreeMonoBold.ttf", root / "fonts/FreeMonoBold.ttf")
        scene = root / "glyph-layout.toml"
        scene.write_text(SCENE)
        width, height, base = draw(scene)
        scene.write_text(SCENE + 'markers = ["markers.txt"]\n')
        channels = len(base) // (width * height)
        anchor = width // 2
        for side in ("left", "right", "auto"):
            align = "" if side == "auto" else f" align={side}"
            (root / "markers.txt").write_text(
                f'{height // 2} {anchor} "Apollo 11" position=absolute image=none{align}'
                ' font=fonts/FreeMonoBold.ttf fontsize=16 color=0xffffff outlined=false\n'
            )
            _, _, rendered = draw(scene)
            changed = {
                (i // channels) % width for i, (before, after) in enumerate(zip(base, rendered, strict=True))
                if before != after
            }
            if not changed or (max(changed) >= anchor if side == "left" else min(changed) <= anchor):
                raise SystemExit(f"{side} text: missing glyphs or unexpected side of marker: {sorted(changed)}")
            print(f"{side} glyph bounds {min(changed)}..{max(changed)} (anchor x={anchor})")

        # A different local filename proves inheritance picks the scene's
        # configured font instead of looking up the stock marker fallback.
        (root / "fonts/FreeMonoBold.ttf").rename(root / "fonts/scene-label.ttf")
        scene.write_text(
            SCENE + 'markers = ["markers.txt"]\n'
            '[label]\nfont = "fonts/scene-label.ttf"\nsize = 24\n'
            'offset = "+5-2000"\ncolor_rgb = [255, 255, 255]\n'
        )
        row = '80 160 "Shared style" position=absolute image=none align=right color=0xffffff'
        marker = root / "markers.txt"
        marker.write_text(row + "\n")
        _, _, inherited = draw(scene)
        marker.write_text(row + " font=fonts/scene-label.ttf fontsize=24\n")
        _, _, explicit = draw(scene)
        marker.write_text(row + " fontsize=16\n")
        _, _, override = draw(scene)
        if inherited == base or inherited != explicit or override == inherited or override == base:
            raise SystemExit("authored marker font/size inheritance or row override did not take effect")
        print("authored marker typography: inherited font and size match explicit row; size override wins")

    # Report the crowded scene's decoded hash without requiring platform math identity.
    width, height, pixels = draw(args.stock.resolve() / "config/moon-markers.toml", args.stock.resolve())
    print(f"stock moon-markers {width}x{height} decoded_sha256={hashlib.sha256(pixels).hexdigest()}")

    # FreeType used to move this auto-aligned label relative to its marker
    # when its version changed. Recolor just Apollo 11 without changing
    # the real layout, so the check targets it, not unrelated glyphs.
    with tempfile.TemporaryDirectory(prefix="xplanet-apollo-layout-") as temp:
        project = Path(temp)
        for name in (
            "config/moon-markers.toml", "markers/moon", "rgb.txt",
            "fonts/FreeMonoBold.ttf", "maps/solarsystem/stock/moon-lroc-2k.jpg",
        ):
            path = project / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(args.stock / name, path)
        marker_path = project / "markers/moon"
        original = marker_path.read_text()
        apollo = next(row for row in original.splitlines() if '"Apollo 11"' in row)
        scene = project / "config/moon-markers.toml"

        def isolate(row):
            marker_path.write_text(original.replace(apollo, row + " color=0xff00ff"))
            width, height, rgb = draw(scene, project)
            channels = len(rgb) // (width * height)
            return {
                offset // channels for offset in range(0, len(rgb), channels)
                if rgb[offset] > rgb[offset + 1] + 70 and rgb[offset + 2] > rgb[offset + 1] + 70
            }

        tagged = isolate(apollo)
        dot = isolate(apollo.replace('"Apollo 11"', '""'))
        text = tagged - dot
        if (not dot or not text or min(i % width for i in text) >= min(i % width for i in dot)
                or max(i % width for i in text) <= max(i % width for i in dot)):
            raise SystemExit("stock Apollo 11 glyphs are not horizontally centered on their marker")
        print("stock Apollo 11: automatic layout centers the label horizontally on its marker")

    # The trusted stock font already supplied to the shipping check is the
    # independent appearance/status witness font. Keep original pixel hashes
    # platform-scoped, not a blanket claim about every native architecture.
    if args.require_current_features or (sys.platform == "darwin" and platform.machine() == "arm64"):
        features = set(json.loads(subprocess.check_output(
            [renderer, "--capabilities"], timeout=15
        )).get("scene_features", []))
        missing = {"label.title", "layers.sky_markers"} - features
        if args.require_current_features and missing:
            raise SystemExit(f"current shipping renderer lacks {sorted(missing)}")
    if sys.platform == "darwin" and platform.machine() == "arm64":
        if "label.title" in features:
            reference = Path(__file__).resolve().parents[1] / "reference"
            subprocess.run(
                [sys.executable, "-B", str(reference / "check-authored-appearance-status.py"),
                 str(renderer), "--font", str(args.stock / "fonts/FreeMonoBold.ttf")],
                check=True, timeout=300,
            )
        if {"label.title", "layers.sky_markers"} <= features:
            reference = Path(__file__).resolve().parents[1] / "reference"
            subprocess.run(
                [sys.executable, "-B", str(reference / "check-sky-status-font.py"),
                 str(renderer), "--font", str(args.stock / "fonts/FreeMonoBold.ttf")],
                check=True, timeout=300,
            )


if __name__ == "__main__":
    main()
