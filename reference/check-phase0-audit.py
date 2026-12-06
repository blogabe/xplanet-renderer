#!/usr/bin/env python3
"""Check legacy renderer compatibility on generated assets; no installation needed."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import random
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb
from xp2_pixel_corrections import candidate_expectations

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "receipts" / "phase0-audit-1.6.2.json"

PROJECTIONS = (
    "orthographic", "mollweide", "azimuthal", "hemisphere", "polyconic",
    "ancient", "bonne", "equal_area", "gnomonic", "icosagnomonic", "tsc",
    "rectangular", "mercator", "lambert", "peters",
)


def render_cases(exe, root):
    root.mkdir()
    write_rgb(root / "day.png", 128, 64,
              lambda x, y: ((2*x+y) % 256, (x+3*y) % 256, (3*x+2*y) % 256))
    write_rgb(root / "back.png", 96, 72,
              lambda x, y: (2*x, y, (x+2*y) % 256))
    (root / "rgb.txt").write_text("0 0 128 auditnavy\n", encoding="ascii")
    (root / "empty-stars").write_text("# empty star catalog\n", encoding="ascii")
    (root / "scene.conf").write_text("[earth]\nmap=day.png\n", encoding="ascii")
    (root / "origin").mkdir()
    (root / "origin" / "step").write_text(
        "20040630.210000 6.010 -11.477 261.561 9.715\n", encoding="ascii",
    )
    args = (
        "-searchdir", str(root), "-config", "scene.conf", "-starfreq", "0",
        "-starmap", "empty-stars", "-geometry", "96x72", "-num_times", "1",
    )
    cases = {
        "opaque-color": ("-background", "auditnavy"),
        "opaque-image": ("-background", "back.png"),
        **{f"center-{key}": ("-projection", key, "-center", "+71+39")
           for key in PROJECTIONS},
        **{f"untextured-{body}": ("-body", body, "-projection", "rectangular")
           for body in ("jupiter", "mars", "neptune", "mercury", "titan", "saturn")},
        "fallback-range": ("-range", "1"),
        "fallback-fov": ("-fov", "0"),
        "fallback-north": ("-north", "nope"),
        "fallback-target": ("-body", "unknownbody"),
        "fallback-arc-spacing": ("-arc_spacing", "-1"),
        "fallback-latitude": ("-latitude", "91"),
        "fallback-fontsize": ("-fontsize", "0"),
        "stepped-origin-far": ("-body", "saturn", "-origin", "saturn", "-origin_file", "step"),
        "stepped-origin-near": ("-body", "saturn", "-origin", "saturn", "-origin_file", "step",
                                "-date", "20040630.210001"),
        "stepped-origin-row": ("-body", "saturn", "-origin", "saturn", "-origin_file", "step",
                               "-date", "20040630.210000"),
    }
    got = {}
    for name, flags in cases.items():
        path = root / f"{name}.png"
        subprocess.run([exe, *args, "-date", "20261204.030200", *flags,
                        "-output", path], cwd=root, check=True, timeout=45,
                       capture_output=True)
        got[name] = sha256(rgba_or_rgb_pixels(path.read_bytes())).hexdigest()
    for name, flags in {
        "validate-color": ("-background", "auditnavy"),
        "validate-radius": ("-radius", "0"),
        "validate-center": ("-center", "garbage"),
        "validate-fontsize": ("-fontsize", "0"),
        "validate-glare": ("-glare", "-5"),
    }.items():
        run = subprocess.run([exe, "-validate", "-searchdir", root, "-config", "scene.conf", *flags],
                             cwd=root, capture_output=True, timeout=45, check=False)
        got[name] = {"exit": run.returncode, "report": json.loads(run.stdout)}
    return got


def render_stock_labels(exe, root, assets):
    root.mkdir()
    cases = {
        "saturn-explicit-fov-label": ("-date", "20261028.105940", "-body", "saturn",
                                     "-origin", "hyperion", "-fov", "20.3531", "-gmtlabel"),
        "moon-body-label": ("-date", "20261204.030200", "-body", "moon",
                            "-origin", "sun", "-fov", "2"),
    }
    hashes = {}
    for name, flags in cases.items():
        path = root / f"{name}.png"
        subprocess.run([exe, "-searchdir", assets, "-geometry", "400x300", "-num_times", "1",
                        "-starfreq", "0", *flags, "-output", path], cwd=root, check=True,
                       timeout=45, capture_output=True)
        hashes[name] = sha256(rgba_or_rgb_pixels(path.read_bytes())).hexdigest()
    return hashes


def seeded_layer_cases(exe, root):
    root.mkdir()
    write_rgb(root / "day.png", 128, 64,
              lambda x, y: ((2*x+y) % 256, (x+3*y) % 256, (3*x+2*y) % 256))
    write_rgb(root / "cloud.png", 128, 64, lambda x, y: ((x*11+y*17) % 256,) * 3)
    write_rgb(root / "specular.png", 128, 64, lambda x, y: ((x*3+y*5) % 256,) * 3)
    (root / "empty-stars").write_text("# empty star catalog\n", encoding="ascii")
    conf = root / "scene.conf"
    rng = random.Random(20261204)
    hashes = {}
    for n in range(72):
        layers = ("cloud_map=cloud.png\n", "specular_map=specular.png\n",
                  "cloud_map=cloud.png\nspecular_map=specular.png\n")[n % 3]
        shade, twilight = rng.randrange(1, 99), rng.randrange(0, 12)
        gamma = rng.choice((.65, .75, 1.25, 1.75, 2.25))
        threshold = rng.randrange(0, 101)
        conf.write_text(f"[earth]\nmap=day.png\n{layers}shade={shade}\ntwilight={twilight}\n"
                        f"cloud_gamma={gamma}\ncloud_threshold={threshold}\n", encoding="ascii")
        lat, lon = rng.randrange(-75, 76), rng.randrange(-175, 176)
        projection = ("-projection", rng.choice(("rectangular", "orthographic", "lambert"))) if n % 4 else ()
        path = root / f"seeded-{n:02}.png"
        subprocess.run([exe, "-searchdir", root, "-config", conf, "-date", "20261204.030200",
                        "-latitude", str(lat), "-longitude", str(lon), "-starmap", "empty-stars",
                        "-starfreq", "0", "-geometry", "160x100", "-num_times", "1",
                        *projection, "-output", path], cwd=root, check=True, timeout=45,
                       capture_output=True)
        hashes[f"seeded-layer-{n:02}"] = sha256(rgba_or_rgb_pixels(path.read_bytes())).hexdigest()
    return hashes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path,
                        help="compare directly to an explicit shipping Xplanet 1.6.2")
    parser.add_argument("--stock-assets", type=Path,
                        help="also check two labels using the 1.6.2 asset directory")
    seeds = parser.add_mutually_exclusive_group()
    seeds.add_argument("--seeded-layers", action="store_true",
                       help="also compare 72 seeded cases with the Apple-silicon receipt or --oracle")
    seeds.add_argument("--portable-seeded-layers", action="store_true",
                       help="also compare 69 shared cases; report the three known platform differences")
    parser.add_argument("--xp2-corrections", action="store_true",
                        help="require the separately measured XP2 corrections in seeded scenes")
    args = parser.parse_args()
    if args.xp2_corrections and not (args.seeded_layers or args.portable_seeded_layers):
        parser.error("--xp2-corrections requires seeded scenes")
    assets = args.stock_assets.resolve(strict=True) if args.stock_assets else None
    receipt = json.loads(RECEIPT.read_text())
    with TemporaryDirectory(prefix="xplanet-compat-check-") as folder:
        root = Path(folder)
        got = render_cases(args.renderer.resolve(strict=True), root / "candidate")
        if args.oracle:
            expected = render_cases(args.oracle.resolve(strict=True), root / "oracle")
        else:
            expected = receipt["expected"]
        if assets:
            got.update(render_stock_labels(args.renderer.resolve(strict=True),
                                           root / "stock-candidate", assets))
            if args.oracle:
                expected.update(render_stock_labels(args.oracle.resolve(strict=True),
                                                     root / "stock-oracle", assets))
            else:
                expected.update(receipt["stock_labels"])
        if args.seeded_layers or args.portable_seeded_layers:
            cases = seeded_layer_cases(args.renderer.resolve(strict=True), root / "seed-candidate")
            seeded_expected = (
                seeded_layer_cases(args.oracle.resolve(strict=True), root / "seed-oracle")
                if args.oracle else receipt["seeded_layers"]
            )
            if args.portable_seeded_layers and not args.xp2_corrections:
                for name in receipt["linux_x64_seeded_reference"]:
                    if cases[name] not in {seeded_expected[name], receipt["linux_x64_seeded_reference"][name]}:
                        # A new result is a regression, not an existing exception.
                        continue
                    print(name, "recorded platform result")
                    del cases[name]
                    del seeded_expected[name]
            got.update(cases)
            expected.update(seeded_expected)
    if got.keys() != expected.keys():
        raise SystemExit("Fixture names and receipt do not match")
    corrected = ()
    if args.xp2_corrections:
        expected, corrected = candidate_expectations(expected)
    for key in got:
        if got[key] != expected[key]:
            print(key, "DIFFERS")
        else:
            print(key, "intentional XP2 specular correction" if key in corrected else "exact")
    return int(got != expected)


if __name__ == "__main__":
    raise SystemExit(main())
