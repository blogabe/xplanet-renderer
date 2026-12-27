#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Reproduce the original and migrated satellite normalization witnesses."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = json.loads((HERE / "receipts/importer-satellite-normalization-1.6.2.json").read_text())
TLE = (
    "ISS (ZARYA)\n"
    "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n"
    "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n"
).encode("ascii")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def pixels(path):
    raw = path.read_bytes()
    w, h = struct.unpack_from(">II", raw, 16)
    assert (w, h) == (RECEIPT["width"], RECEIPT["height"])
    rgb = rgba_or_rgb_pixels(raw)
    if len(rgb) == w * h * 4:
        rgb = bytes(c for i, c in enumerate(rgb) if i % 4 != 3)
    assert len(rgb) == w * h * 3
    return rgb


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--font", type=Path, required=True)
    parser.add_argument("--oracle", type=Path, help="Original 1.6.2 with pinned FreeType 2.15")
    args = parser.parse_args()
    renderer = args.renderer.resolve(strict=True)
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    font = args.font.read_bytes()
    assert digest(font) == RECEIPT["font_sha256"]
    assert digest(TLE) == RECEIPT["tle_sha256"]
    with TemporaryDirectory(prefix="xp-import-satellite-original-") as directory:
        root = Path(directory)
        (root / "fonts").mkdir()
        (root / "fonts/FreeMonoBold.ttf").write_bytes(font)
        (root / "sat.tle").write_bytes(TLE)
        write_rgb(root / "day.png", 128, 64, lambda x, y: (80+x, 100+y, 130))
        env = {**os.environ, "HOME": str(root), "TZ": "UTC", "LC_ALL": "C"}

        def run(*command):
            p = subprocess.run(command, cwd=root, env=env, capture_output=True, timeout=45)
            if p.returncode:
                raise RuntimeError(f"{command}: {p.stderr.decode(errors='replace')}")

        flags = ["-date", RECEIPT["date"], "-geometry", "480x320",
                 "-starfreq", "0", "-projection", "rectangular"]
        hashes = {}
        for case, row in RECEIPT["records"].items():
            (root / "scene.conf").write_text("[earth]\nmap=day.png\n" +
                                             ("satellite_file=sat\n" if row else ""))
            source = (row + "\n") if row else ""
            (root / "sat").write_text(source)
            scene = case + ".scene.toml"
            out = root / (case + "-authored.png")
            run(renderer, "--import-legacy", "scene.conf", "--write", scene, "--", *flags)
            run(renderer, "--scene", scene, "--output", str(out))
            rgb = pixels(out)
            assert digest(rgb) == RECEIPT["expected"][case], case
            assert (root / "sat").read_text() == source
            if row:
                directory = root / (scene + ".assets")
                assert (directory / "satellite-0000.tle").read_bytes() == TLE
            if oracle:
                reference = root / (case + "-original.png")
                run(oracle, "-searchdir", str(root), "-config", "scene.conf",
                    "-num_times", "1", "-font", str(root / "fonts/FreeMonoBold.ttf"),
                    *flags, "-output", str(reference))
                assert pixels(reference) == rgb, case
            hashes[case] = digest(rgb)
            print(case, "exact")
        for a, b in RECEIPT["different_controls"]:
            assert hashes[a] != hashes[b], (a, b)


if __name__ == "__main__":
    main()
