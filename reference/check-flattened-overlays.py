#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Qualify planetographic ground overlays on flattened bodies against 1.6.2."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "receipts" / "flattened-overlays-1.6.2.json"
DATE = "20261204.030200"
UTC = "2026-12-04T03:02:00Z"
WIDTH, HEIGHT = 320, 256
BODIES = ("jupiter", "saturn", "earth", "mars")
CORRECTED_CASES = {
    f"{body}-{variant}" for body in ("jupiter", "saturn")
    for variant in ("markers", "arc-default", "arc-mixed")
}
SOURCE_ARCHIVE_SHA256 = "104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21"


def command(executable, args, folder):
    run = subprocess.run([executable, *args], cwd=folder, capture_output=True, timeout=45)
    if run.returncode:
        raise ValueError(f"{args}: {run.stderr.decode(errors='replace')}")
    return run.stdout


def render(kind, executable, folder):
    if kind == "authored":
        return rgba_or_rgb_pixels(command(executable, ["--scene", "scene.toml", "--output", "-"], folder))
    output = "reference.png"
    command(executable, [
        "-searchdir", str(folder), "-config", "scene.conf",
        "-body", folder.name.split("-")[0], "-date", DATE,
        "-geometry", f"{WIDTH}x{HEIGHT}", "-latitude", "18",
        "-longitude", "35", "-starfreq", "0", "-starmap", "empty-stars",
        "-num_times", "1", "-output", output,
    ], folder)
    return rgba_or_rgb_pixels((folder / output).read_bytes())


def fixture(folder, body, variant):
    folder.mkdir()
    write_rgb(folder / "day.png", 128, 64, lambda x, y: (2*x+y & 255, x+3*y & 255, 3*x+2*y & 255))
    write_rgb(folder / "pin.png", 5, 5, lambda x, y: (255, x*19, y*23))
    (folder / "empty-stars").write_text("# intentionally empty\n", encoding="ascii")
    (folder / "pins").write_text("55 35 image=pin.png\n-25 45 image=pin.png\n20 90 image=pin.png\n", encoding="ascii")
    arcs = "18 20 61 46 color={55,83,254} thickness=4 spacing=2\n"
    if variant == "arc-explicit":
        arcs = arcs.rstrip() + " radius=1.1 radius=1.2\n"
    elif variant == "arc-mixed":
        arcs = arcs.rstrip() + " radius=1.1\n"
    (folder / "arcs").write_text(arcs, encoding="ascii")
    marker = variant == "markers"
    arc = variant.startswith("arc-")
    native = (
        f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\n'
        f'latitude_deg=18\nlongitude_deg=35\n[clock]\nutc="{UTC}"\n[maps]\nday="day.png"\n'
        '[layers]\nstar_frequency=0\n'
        + ('markers=["pins"]\n' if marker else '')
        + ('arcs=["arcs"]\n' if arc else '')
        + f"[output]\nwidth={WIDTH}\nheight={HEIGHT}\n"
    )
    legacy = f"[{body}]\nmap=day.png\n" + ("marker_file=pins\n" if marker else "") + ("arc_file=arcs\n" if arc else "")
    (folder / "scene.toml").write_text(native, encoding="ascii")
    (folder / "scene.conf").write_text(legacy, encoding="ascii")


def companion_cases(renderer, oracle):
    """The legacy frontend can configure companion overlays; authored scenes cannot yet."""
    pinned = json.loads(RECEIPT.read_text())["companion_cases"]
    failed = False
    seen = set()
    with TemporaryDirectory(prefix="xplanet-companion-overlays-") as directory:
        root = Path(directory)
        write_rgb(root / "day.png", 128, 64,
                  lambda x, y: (2*x+y & 255, x+3*y & 255, 3*x+2*y & 255))
        write_rgb(root / "pin.png", 5, 5, lambda x, y: (255, x*19, y*23))
        (root / "empty-stars").write_text("# intentionally empty\n", encoding="ascii")
        (root / "pins").write_text("".join(
            f"{lat} {lon} image=pin.png\n"
            for lat in (-55, -25, 25, 55) for lon in range(0, 360, 45)
        ), encoding="ascii")
        (root / "arcs").write_text("".join(
            f"18 {lon} 61 {lon+30} color={{55,83,254}} thickness=4 spacing=2\n"
            for lon in range(0, 360, 45)
        ), encoding="ascii")
        for body, companion, fov in (("io", "jupiter", ".1"), ("titan", "saturn", ".3")):
            control = None
            for variant in ("control", "markers", "arc"):
                name = f"{body}-{companion}-{variant}"
                seen.add(name)
                (root / "scene.conf").write_text(
                    f"[default]\nmax_radius_for_label=0\nmin_radius_for_markers=0\n"
                    f"[{body}]\nmap=day.png\n[{companion}]\nmap=day.png\n"
                    + ("marker_file=pins\n" if variant == "markers" else
                       "arc_file=arcs\n" if variant == "arc" else ""),
                    encoding="ascii",
                )

                def frame(executable):
                    command(executable, [
                        "-searchdir", str(root), "-config", "scene.conf",
                        "-body", body, "-origin", "earth", "-date", DATE,
                        "-geometry", "480x360", "-starfreq", "0", "-starmap", "empty-stars",
                        "-num_times", "1", "-fov", fov, "-output", "frame.png",
                    ], root)
                    return rgba_or_rgb_pixels((root / "frame.png").read_bytes())

                actual = sha256(frame(renderer)).hexdigest()
                expected = sha256(frame(oracle)).hexdigest() if oracle else pinned[name]
                if actual != expected or actual != pinned[name]:
                    print(f"{name}: DIFFERS candidate={actual} oracle={expected} pinned={pinned[name]}")
                    failed = True
                elif actual == control:
                    print(f"{name}: inert overlay")
                    failed = True
                else:
                    print(f"{name}: exact {actual}")
                if variant == "control":
                    control = actual
    if seen != set(pinned):
        raise ValueError("companion fixture names do not match the pinned receipt")
    return int(failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path)
    parser.add_argument("--pre-fix", type=Path)
    parser.add_argument("--write-receipt", action="store_true")
    parser.add_argument("--companion", action="store_true",
                        help="run the compatibility-only companion cases against a development renderer")
    args = parser.parse_args()
    if args.write_receipt and not (args.oracle and args.pre_fix):
        parser.error("--write-receipt needs both independent oracle and pinned pre-fix build")
    renderer = args.renderer.resolve(strict=True)
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    pre = args.pre_fix.resolve(strict=True) if args.pre_fix else None
    pinned = json.loads(RECEIPT.read_text())["cases"] if not oracle else {}
    if args.companion:
        if pre or args.write_receipt:
            parser.error("--companion uses the separately pinned legacy companion cases")
        if oracle and b"Xplanet 1.6.2\n" not in command(oracle, ["-version"], HERE):
            raise ValueError("expected an Xplanet 1.6.2 oracle executable")
        return companion_cases(renderer, oracle)
    if oracle and b"Xplanet 1.6.2\n" not in command(oracle, ["-version"], HERE):
        raise ValueError("expected an Xplanet 1.6.2 oracle executable")
    qualified = {}
    failed = False
    with TemporaryDirectory(prefix="xplanet-flattened-overlays-") as directory:
        root = Path(directory)
        for body in BODIES:
            base = None
            for variant in ("control", "markers", "arc-default", "arc-mixed", "arc-explicit"):
                name = f"{body}-{variant}"
                folder = root / name
                fixture(folder, body, variant)
                actual = render("authored", renderer, folder)
                a = sha256(actual).hexdigest()
                expected = render("legacy", oracle, folder) if oracle else None
                e = sha256(expected).hexdigest() if oracle else pinned[name]["oracle_rgb_sha256"]
                before = render("authored", pre, folder) if pre else None
                b = sha256(before).hexdigest() if pre else None
                if variant == "control":
                    base = a
                elif a == base:
                    print(f"{name}: inert overlay")
                    failed = True
                if a != e:
                    n = sum(x != y for x, y in zip(actual, expected)) if oracle else None
                    print(f"{name}: DIFFERS ({n} components) candidate={a}, oracle={e}")
                    failed = True
                else:
                    print(f"{name}: exact {a}" + (f" (before {b})" if b else ""))
                qualified[name] = {"oracle_rgb_sha256": e, "pre_fix_rgb_sha256": b}
    if pinned and qualified.keys() != pinned.keys():
        raise ValueError("fixture names do not match the pinned receipt")
    if pre:
        observed = {name for name, result in qualified.items()
                    if result["oracle_rgb_sha256"] != result["pre_fix_rgb_sha256"]}
        if observed != CORRECTED_CASES:
            raise ValueError(f"unexpected pre-fix correction set: {observed}")
    if args.write_receipt and not failed:
        RECEIPT.write_text(json.dumps({
            "reference": "Xplanet 1.6.2 shipping source, Apple silicon contraction-default build",
            "source_archive_sha256": SOURCE_ARCHIVE_SHA256,
            "oracle_binary_sha256": sha256(oracle.read_bytes()).hexdigest(),
            "oracle_toolchain": "macOS 27.3.1 (26C91), arm64, Apple Clang 21.0.0 (clang-2100.5.3.3), SDK 27.3, CFLAGS/CXXFLAGS -O2 -g",
            "pre_fix_commit": "d031a7e",
            "pre_fix_binary_sha256": sha256(pre.read_bytes()).hexdigest(),
            "corrected_cases": sorted(CORRECTED_CASES),
            "cases": qualified,
            "companion_cases": json.loads(RECEIPT.read_text())["companion_cases"],
        }, indent=2) + "\n")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
