#!/usr/bin/env python3
"""Check legacy default inheritance and typography against fixed 1.6.2 witnesses.

Without --font, run the five no-text cases. To check all thirteen, build the
candidate with FreeType 2.13.2 and supply the pinned stock FreeMonoBold font.
Optional --oracle independently replays the original; no receipts are rewritten.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT = Path(__file__).parent / "receipts/legacy-defaults-1.6.2.json"
WIDTH, HEIGHT = 480, 320

def make_inputs(root, font):
    write_rgb(root / "day.png", 128, 64, lambda x, y: (80+x, 100+y, 130))
    write_rgb(root / "night.png", 128, 64, lambda x, y: (16, 30+(y % 20), 30))
    (root / "pin").write_text('0 0 "Marker" color=0xff0000 symbolsize=3\n', encoding="ascii")
    (root / "sat").write_text('25544 "ISS" symbolsize=4\n', encoding="ascii")
    (root / "sat.tle").write_text(
        "ISS (ZARYA)\n"
        "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n"
        "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        encoding="ascii",
    )
    if font:
        shutil.copyfile(font, root / "FreeMonoBold.ttf")

def cases():
    base = "[earth]\nmap=day.png\nnight_map=night.png\n"
    ordered = "[earth]\nmap=day.png\n"
    green = "[default]\nmarker_color={0,255,0}\n"
    other = "[earth]\nmap=day.png\n[moon]\nmap=day.png\n"
    observer = ["-origin", "moon", "-label_body", "moon", "-label", "-labelpos", "+5+5", "-fontsize", "12"]
    # Third field enables the text fixture; fourth chooses the projection.
    return {
        "control": (base, [], False, "rectangular"),
        "marker-global12": (base+"marker_file=pin\n", ["-fontsize", "12"], True, "rectangular"),
        "marker-global24": (base+"marker_file=pin\n", ["-fontsize", "24"], True, "rectangular"),
        "marker-config18": (base+"marker_file=pin\nmarker_fontsize=18\n", ["-fontsize", "24"], True, "rectangular"),
        "sat-red12": (base+"satellite_file=sat\n", ["-fontsize", "12"], True, "rectangular"),
        "sat-green12": (green+base+"satellite_file=sat\n", ["-fontsize", "12"], True, "rectangular"),
        "sat-green24": (green+base+"satellite_file=sat\n", ["-fontsize", "24"], True, "rectangular"),
        "ordered-control": ("[default]\nshade=80\n"+ordered, [], False, "rectangular"),
        "ordered-eof": (ordered+"shade=5\n[default]\nshade=80\n", [], False, "rectangular"),
        "ordered-transition": (ordered+"shade=5\n[default]\nshade=80\n[moon]\n", [], False, "rectangular"),
        "ordered-override": ("[default]\nshade=80\n"+ordered+"shade=5\n", [], False, "rectangular"),
        "observer-label": (other, observer, True, "rectangular"),
        "observer-globe": (other, observer, True, None),
    }

def render(bin_path, root, name, conf, args, projection, text):
    config = root / "scene.conf"
    config.write_text(conf, encoding="ascii")
    out = root / "frame.png"
    out.unlink(missing_ok=True)
    command = [str(bin_path), "-searchdir", str(root), "-config", str(config),
               "-date", "20040105.122810", "-num_times", "1",
               "-geometry", f"{WIDTH}x{HEIGHT}", "-starfreq", "0"]
    if projection:
        command += ["-projection", projection]
    if text:
        command += ["-font", str(root / "FreeMonoBold.ttf")]
    command += ["-output", str(out), *args]
    run = subprocess.run(command, cwd=root, env={**os.environ, "TZ": "UTC"},
                         capture_output=True, timeout=45)
    if run.returncode:
        raise ValueError(f"{name}: {run.stderr.decode(errors='replace')}")
    png = out.read_bytes()
    if struct.unpack_from(">II", png, 16) != (WIDTH, HEIGHT):
        raise ValueError(f"{name}: unexpected frame size")
    pixels = rgba_or_rgb_pixels(png)
    if len(pixels) == WIDTH*HEIGHT*4:
        pixels = bytes(c for i, c in enumerate(pixels) if i % 4 != 3)
    if len(pixels) != WIDTH*HEIGHT*3:
        raise ValueError(f"{name}: unexpected RGB length")
    return hashlib.sha256(pixels).hexdigest()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path)
    parser.add_argument("--font", type=Path)
    args = parser.parse_args()
    receipt = json.loads(RECEIPT.read_text())
    font = args.font.resolve() if args.font else None
    if font and hashlib.sha256(font.read_bytes()).hexdigest() != receipt["font_sha256"]:
        raise ValueError("the supplied font does not match the pinned FreeMonoBold.ttf")
    expected = receipt["expected"]
    definitions = cases()
    if set(expected) != set(definitions):
        raise ValueError("receipt and fixture inventory do not agree")
    actual = {}
    renderer = args.renderer.resolve()
    oracle = args.oracle.resolve() if args.oracle else None
    with tempfile.TemporaryDirectory(prefix="xp-legacy-defaults-") as directory:
        root = Path(directory)
        make_inputs(root, font)
        for name, (conf, flags, text, projection) in definitions.items():
            if text and not font:
                continue
            if oracle and render(oracle, root, name, conf, flags, projection, text) != expected[name]:
                raise ValueError(f"{name}: original oracle disagrees with pinned receipt")
            actual[name] = render(renderer, root, name, conf, flags, projection, text)
            if actual[name] != expected[name]:
                raise ValueError(f"{name}: expected {expected[name]}, got {actual[name]}")
            print(name, "exact")
    for a, b in receipt["equal_controls"]:
        if a in actual and b in actual and actual[a] != actual[b]:
            raise ValueError(f"equivalent controls differ: {a}, {b}")
    for a, b in receipt["different_controls"]:
        if a in actual and b in actual and actual[a] == actual[b]:
            raise ValueError(f"positive controls are indistinguishable: {a}, {b}")
    if not font:
        print("Text witnesses not run: supply --font with the pinned stock file and a FreeType build.")
    print(f"{len(actual)} exact of {len(definitions)} total witnesses")

if __name__ == "__main__":
    main()
