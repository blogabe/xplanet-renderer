#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Replay pinned perspective SPICE dot-suppression and trajectory witnesses."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels

RECEIPT = Path(__file__).parent / "receipts/spice-planet-dot-1.6.2.json"


def verify(path, expected):
    with path.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != expected:
            raise ValueError(f"wrong pinned input: {path.name}")


def pixels(path, width, height):
    raw = path.read_bytes()
    if struct.unpack_from(">II", raw, 16) != (width, height):
        raise ValueError(f"incorrect raster dimensions: {path.name}")
    rgb = rgba_or_rgb_pixels(raw)
    if len(rgb) == width * height * 4:
        rgb = bytes(channel for index, channel in enumerate(rgb) if index % 4 != 3)
    if len(rgb) != width * height * 3:
        raise ValueError(f"incorrect decoded RGB size: {path.name}")
    return rgb


def changed(before, after):
    return sum(
        before[i:i + 3] != after[i:i + 3] for i in range(0, len(before), 3)
    )


def render(root, args, receipt, row):
    case = receipt["cases"][row["case"]]
    observer, target = case["observer"], case["target"]
    aim = case.get("aim_naif_id")
    fov = case["fov_deg"]
    selected = case.get("selected_spice_body")
    light = row["light_time"]
    layer = row["layer"]
    if layer == "base":
        record = ""
    else:
        record = (
            f'{case["naif_id"]} {{}} relative_to={case["relative_to"]} '
            "color=0xff0000 symbolsize=12"
        )
        if layer == "trail":
            trail = ",".join(str(x) for x in case["trail_days"])
            record += f" trail={{{trail}}}"
        elif layer != "marker":
            raise ValueError(f"unknown witness layer: {layer}")
        record += "\n"
    (root / "annotation").write_text(record, encoding="ascii")
    camera = [
        'projection="globe"',
        f'observer_body="{observer}"',
        f"field_of_view_deg={fov}",
        f"light_time={str(light).lower()}",
    ]
    if aim is not None:
        camera.append(f"aim_naif_id={aim}")
    if selected is not None and selected != 399:
        raise ValueError(f"unqualified selected SPICE body: {selected}")
    bodies = json.dumps(["earth"] if selected == 399 else [])
    width, height = receipt["width"], receipt["height"]
    scene = f'''schema_version=1
[target]
body="{target}"
[camera]
''' + "\n".join(camera) + f'''
[clock]
utc="{receipt["utc"]}"
seed=1
[maps]
solid_rgb=[0,0,255]
[output]
width={width}
height={height}
[layers]
star_frequency=0
spice_annotations=["annotation"]
[spice]
kernels={json.dumps(list(receipt["kernels"]))}
bodies={bodies}
'''
    (root / "scene.toml").write_text(scene, encoding="ascii")

    original = [
        str(args.oracle), "-searchdir", str(root), "-config", str(root / "scene.conf"),
        "-date", receipt["utc"].replace("-", "").replace(":", "").replace("T", ".").rstrip("Z"),
        "-num_times", "1", "-geometry", f"{width}x{height}", "-starfreq", "0",
        "-origin", observer, "-target", f"naif{aim}" if aim is not None else target,
        "-fov", str(fov), "-font", str(root.parent / "FreeMonoBold.ttf"), "-fontsize", "12",
        "-output", "cpp.png", "-spice_file", str(root / "annotation"),
    ]
    if light:
        original.append("-light_time")
    if selected is not None:
        original.extend(["-spice_ephemeris", str(selected)])
    actual = [str(args.renderer), "--scene", "scene.toml", "--output", "rust.png"]
    result = []
    for command, output in [(original, "cpp.png"), (actual, "rust.png")]:
        path = root / output
        # A failed renderer must not accidentally validate a previous output.
        path.unlink(missing_ok=True)
        run = subprocess.run(
            command, cwd=root, env={**os.environ, "TZ": "UTC"},
            capture_output=True, timeout=60, check=False,
        )
        if run.returncode:
            raise RuntimeError(f"{output}: exit {run.returncode}: {run.stderr.decode(errors='replace')}")
        result.append(pixels(path, width, height))
    label = f'{row["case"]} light_time={light} {layer}'
    original_rgb, actual_rgb = result
    expected = row["rgb_sha256"]
    if original_rgb != actual_rgb or changed(original_rgb, actual_rgb) != row["differing_pixels"]:
        raise ValueError(f"{label}: original differs from candidate at {changed(original_rgb,actual_rgb)} pixels; original={hashlib.sha256(original_rgb).hexdigest()} candidate={hashlib.sha256(actual_rgb).hexdigest()}")
    for output, rgb in zip(("cpp.png", "rust.png"), result):
        if hashlib.sha256(rgb).hexdigest() != expected:
            raise ValueError(f"{label} {output}: pinned decoded RGB digest differs")
    print(label, "exact", expected)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("renderer", "oracle", "spice-dir", "font"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    args.renderer = args.renderer.resolve(strict=True)
    args.oracle = args.oracle.resolve(strict=True)
    receipt = json.loads(RECEIPT.read_text())
    if len(receipt["rows"]) != 22 or len(receipt["positive_controls"]) != 12:
        raise ValueError("incomplete pinned witness set")
    verify(args.oracle, receipt["oracle_executable_sha256"])
    with TemporaryDirectory(prefix="xp-spice-planet-dot-") as name:
        temporary = Path(name).resolve()
        root = temporary / "project"
        root.mkdir()
        for kernel, expected in receipt["kernels"].items():
            shutil.copyfile(args.spice_dir / kernel, root / kernel)
            verify(root / kernel, expected)
        # The authored witness intentionally has no project-local font.
        # Keep the original-only font outside that scene search root.
        font = temporary / "FreeMonoBold.ttf"
        shutil.copyfile(args.font, font)
        verify(font, receipt["font_sha256"])
        (root / "scene.conf").write_text(
            "[default]\nmin_radius_for_label=1000000000\n"
            "[earth]\nmap=none\ncolor={0,0,255}\n"
            "[saturn]\nmap=none\ncolor={0,0,255}\n",
            encoding="ascii",
        )
        (root / "annotation.krn").write_text(
            "\n".join(str(root / k) for k in receipt["kernels"]) + "\n"
        )
        frames = {}
        for row in receipt["rows"]:
            key = row["case"], row["light_time"], row["layer"]
            if key in frames:
                raise ValueError(f"duplicate receipt witness: {key}")
            frames[key] = render(root, args, receipt, row)
        for control in receipt["positive_controls"]:
            case, light, layer = control["case"], control["light_time"], control["layer"]
            changes = [
                changed(before, after) for before, after in zip(
                    frames[case, light, "base"], frames[case, light, layer]
                )
            ]
            if changes != control["changed_pixels"]:
                raise ValueError(f"{case} light_time={light} {layer}: expected visible effect differs")
            print(case, f"light_time={light}", layer, "changed pixels", changes)
        print(f'{len(frames)}/22 original SPICE planet-dot witnesses exact; '
              f'{len(receipt["positive_controls"])}/12 marker/trail effects verified')


if __name__ == "__main__":
    main()
