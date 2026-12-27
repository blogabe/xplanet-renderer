#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Reproduce explicit SPICE importer normalization with supplied local kernels."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = json.loads((HERE / "receipts/importer-spice-normalization-1.6.2.json").read_text())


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
    parser.add_argument("--de440s", type=Path, required=True)
    parser.add_argument("--voyager", type=Path, required=True)
    parser.add_argument("--oracle", type=Path, help="Original 1.6.2 with pinned FreeType 2.15 and CSPICE")
    args = parser.parse_args()
    renderer = args.renderer.resolve(strict=True)
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    font = args.font.read_bytes()
    assert digest(font) == RECEIPT["font_sha256"]
    kernels = {"de440s.bsp": args.de440s, "Voyager_2.m05016u.merged.bsp": args.voyager}
    with TemporaryDirectory(prefix="xp-import-spice-original-") as directory:
        root = Path(directory)
        (root / "fonts").mkdir()
        (root / "fonts/FreeMonoBold.ttf").write_bytes(font)
        for name, path in kernels.items():
            assert digest(path.read_bytes()) == RECEIPT["kernel_sha256"][name]
            shutil.copyfile(path, root / name)
        write_rgb(root / "day.png", 128, 64, lambda x, y: (80+x, 100+y, 130))
        env = {**os.environ, "HOME": str(root), "TZ": "UTC", "LC_ALL": "C"}

        def run(*command):
            p = subprocess.run(command, cwd=root, env=env, capture_output=True, timeout=45)
            if p.returncode:
                raise RuntimeError(f"{command}: {p.stderr.decode(errors='replace')}")

        flags = ["-date", RECEIPT["date"], "-geometry", "720x360",
                 "-starfreq", "0", "-projection", "rectangular"]
        hashes = {}
        for case, row in RECEIPT["records"].items():
            (root / "scene.conf").write_text("[earth]\nmap=day.png\n")
            source = (row + "\n") if row else ""
            (root / "voyager").write_text(source)
            if oracle:
                # The original oracle alone needs its old companion list.
                (root / "voyager.krn").write_text("".join(str(root / p) + "\n" for p in kernels))
                reference = root / (case + "-original.png")
                run(oracle, "-searchdir", str(root), "-config", "scene.conf",
                    "-num_times", "1", "-font", str(root / "fonts/FreeMonoBold.ttf"),
                    *flags, *(["-spice_file", "voyager"] if row else []), "-output", str(reference))
            (root / "voyager.krn").write_text("must-not-be-discovered.bsp\n")
            selected = []
            if row:
                for kernel in kernels:
                    selected += ["--spice-kernel", kernel]
                selected += ["--spice-annotation", "voyager"]
            scene = case + ".scene.toml"
            out = root / (case + "-authored.png")
            run(renderer, "--import-legacy", "scene.conf", "--write", scene, "--", *flags, *selected)
            run(renderer, "--scene", scene, "--output", str(out))
            rgb = pixels(out)
            assert digest(rgb) == RECEIPT["expected"][case], case
            assert (root / "voyager").read_text() == source
            assert (root / "voyager.krn").read_text() == "must-not-be-discovered.bsp\n"
            if row:
                assert (root / (scene + ".assets") / "spice-0000").is_file()
            if oracle:
                assert pixels(reference) == rgb, case
            hashes[case] = digest(rgb)
            print(case, "exact")
        for a, b in RECEIPT["different_controls"]:
            assert hashes[a] != hashes[b], (a, b)
        for name in kernels:
            assert digest((root / name).read_bytes()) == RECEIPT["kernel_sha256"][name], name


if __name__ == "__main__":
    main()
