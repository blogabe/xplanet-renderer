#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare independently authored TOML scenes with the shipping 1.6.2 renderer."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
import random
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb
from xp2_pixel_corrections import candidate_expectations

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "receipts" / "toml-runtime-1.6.2.json"
UTC = "2026-12-04T03:02:00Z"
LEGACY_DATE = "20261204.030200"
WIDTH, HEIGHT = 160, 100
PROJECTIONS = (
    "globe", "orthographic", "mollweide", "azimuthal", "hemisphere",
    "polyconic", "ancient", "bonne", "equal_area", "gnomonic",
    "icosagnomonic", "tsc", "rectangular", "mercator", "lambert", "peters",
)
LAYERS = ("day", "night", "cloud", "specular", "bump")
LEGACY_MAP = {name: f"{name}_map" if name != "day" else "map" for name in LAYERS}


def assets(root):
    different_pixels = {
        "day": lambda x, y: ((2*x+y) % 256, (x+3*y) % 256, (3*x+2*y) % 256),
        "night": lambda x, y: ((20+x*3+y*5) % 128, (x+y) % 50, (y*7) % 80),
        "cloud": lambda x, y: ((x*11+y*17) % 256,) * 3,
        "specular": lambda x, y: ((x*3+y*5) % 256,) * 3,
        "bump": lambda x, y: ((x*7+y*9) % 256,) * 3,
    }
    for name in LAYERS:
        write_rgb(root / f"{name}.png", 128, 64, different_pixels[name])
    write_rgb(root / "background.png", WIDTH, HEIGHT,
              lambda x, y: (x % 64, y % 70, (x+2*y) % 103))
    (root / "empty-stars").write_text("# intentionally empty\n", encoding="ascii")
    write_rgb(root / "pin.png", 5, 5, lambda x, y: (255, x*19, y*23))
    (root / "pins").write_text("13 25 image=pin.png\n", encoding="ascii")
    (root / "arcs").write_text("10 -5 -25 14 color={55,83,254} thickness=4\n", encoding="ascii")


def scenes():
    for projection in PROJECTIONS:
        yield f"projection-{projection}", projection, (), {}
    yield "night-globe", "globe", ("night",), {}
    yield "cloud-lambert", "lambert", ("cloud",), {}
    yield "specular-orthographic", "orthographic", ("specular",), {}
    yield "bump-globe", "globe", ("bump",), {}
    yield "combined-globe", "globe", ("night", "cloud", "specular", "bump"), {}
    yield "tuned-cloud", "lambert", ("cloud",), {"cloud_gamma": 0.75, "cloud_threshold": 45}
    yield "tuned-bump", "globe", ("bump",), {"bump_scale": 2, "bump_shade": 30}
    yield "marker-layer", "globe", (), {"markers": True}
    yield "arc-layer", "globe", (), {"arcs": True}
    yield "marker-and-arc-layers", "globe", (), {"markers": True, "arcs": True}
    yield "image-background", "globe", (), {"background_image": True}
    yield "turned-globe", "globe", (), {"roll": 31}
    yield "night-lighting", "globe", (), {"shade": 62, "twilight": 14}
    yield "lunar-observer", "globe", (), {"body": "moon", "observer": "earth", "fov": 8.4}
    yield "local-solar-camera", "globe", (), {"localtime": 18, "north": "galactic", "roll": 8}


def migrated_scenes():
    # These additional cases exercise the shipping CLI importer itself.
    yield "import-earth-night", "globe", ("night",), {"black_background": True}
    yield "import-earth-cloud", "lambert", ("cloud",), {
        "black_background": True, "cloud_gamma": 0.75, "cloud_threshold": 45,
    }
    yield "import-earth-bump", "orthographic", ("bump",), {
        "black_background": True, "bump_scale": 2, "bump_shade": 30,
    }
    yield "import-moon", "globe", (), {
        "black_background": True, "body": "moon", "observer": "earth", "fov": 8.4,
    }


def seeded_scenes():
    """Re-express all 72 controlled cloud/specular cases in authored TOML."""
    rng = random.Random(20261204)
    for n in range(72):
        layers = (("cloud",), ("specular",), ("cloud", "specular"))[n % 3]
        shade, twilight = rng.randrange(1, 99), rng.randrange(0, 12)
        gamma = rng.choice((.65, .75, 1.25, 1.75, 2.25))
        threshold = rng.randrange(0, 101)
        location = rng.randrange(-75, 76), rng.randrange(-175, 176)
        projection = rng.choice(("rectangular", "orthographic", "lambert")) if n % 4 else "globe"
        yield f"seeded-layer-{n:02}", projection, layers, {
            "shade": shade, "twilight": twilight, "cloud_gamma": gamma,
            "cloud_threshold": threshold, "location": location, "black_background": True,
        }


def fixture(root, projection, layers, options):
    body = options.get("body", "earth")
    toml = [
        "schema_version = 1", "[target]", f'body = "{body}"',
        "[camera]", f'projection = "{projection}"',
    ]
    argv = ["-body", body, "-date", LEGACY_DATE, "-geometry", f"{WIDTH}x{HEIGHT}",
            "-starfreq", "0", "-starmap", "empty-stars", "-num_times", "1"]
    if projection != "globe":
        argv += ["-projection", projection]
    location = options.get("location")
    if location is None and projection == "globe" and body != "moon" and "localtime" not in options:
        location = (13, 25)
    if location is not None:
        lat, lon = location
        toml += [f"latitude_deg = {lat}", f"longitude_deg = {lon}"]
        argv += ["-latitude", str(lat), "-longitude", str(lon)]

    for key, field, flag in (
        ("roll", "roll_deg", "-rotate"), ("observer", "observer_body", "-origin"),
        ("fov", "field_of_view_deg", "-fov"), ("localtime", "local_solar_time_hours", "-localtime"),
        ("north", "north", "-north"),
    ):
        if key in options:
            toml += [f"{field} = {json.dumps(options[key])}"]
            argv += [flag, str(options[key])]
    toml += ["[clock]", f'utc = "{UTC}"', "[maps]"]
    legacy = [f"[{body}]"]
    for layer in ("day", *layers):
        name = f"{layer}.png"
        toml += [f'{layer} = "{name}"']
        legacy += [f"{LEGACY_MAP[layer]}={name}"]
    for key in ("cloud_threshold", "cloud_gamma", "bump_scale", "bump_shade"):
        if key in options:
            toml += [f"{key} = {options[key]}"]
            legacy += [f"{key}={options[key]}"]
    toml += ["[layers]", "star_frequency = 0"]
    for key, name, legacy_key in (("markers", "pins", "marker_file"), ("arcs", "arcs", "arc_file")):
        if key in options:
            toml += [f'{key} = ["{name}"]']
            legacy += [f"{legacy_key}={name}"]
    if "shade" in options:
        toml += ["[lighting]", f'night_shade_percent = {options["shade"]}',
                 f'twilight_deg = {options["twilight"]}']
        legacy += [f'shade={options["shade"]}', f'twilight={options["twilight"]}']
    toml += ["[output]", f"width = {WIDTH}", f"height = {HEIGHT}"]
    if "background_image" in options:
        toml += ['background_image = "background.png"']
        argv += ["-background", "background.png"]
    elif not options.get("black_background"):
        toml += ["background_rgb = [0, 0, 128]"]
        argv += ["-background", "0x000080"]
    (root / "scene.toml").write_text("\n".join(toml) + "\n", encoding="ascii")
    (root / "scene.conf").write_text("\n".join(legacy) + "\n", encoding="ascii")
    return argv


def command(executable, args, root):
    run = subprocess.run([executable, *args], cwd=root, capture_output=True, timeout=45)
    if run.returncode:
        raise ValueError(f"{args}: {run.stderr.decode(errors='replace').strip()}")
    return run.stdout


def fingerprint(raw):
    if struct.unpack_from(">II", raw, 16) != (WIDTH, HEIGHT):
        raise ValueError("unexpected fixture PNG dimensions")
    return sha256(rgba_or_rgb_pixels(raw)).hexdigest()


def candidate(executable, root, legacy_argv=None):
    check = subprocess.run(
        [executable, "-config", "scene.conf", "-output", "must-not-exist.png"],
        cwd=root, capture_output=True, timeout=45,
    )
    if (check.returncode == 0 or check.stdout or b"--import-legacy" not in check.stderr
            or (root / "must-not-exist.png").exists()):
        raise ValueError("candidate is not the strict TOML runtime")
    scene = "scene.toml"
    if legacy_argv is not None:
        scene = "imported.toml"
        (root / scene).unlink(missing_ok=True)
        # The reference uses these controls only to run once and turn stars off.
        # Neither -num_times nor the unused empty starmap is scene information.
        semantic_args = [
            part for index in range(0, len(legacy_argv), 2)
            if legacy_argv[index] not in {"-num_times", "-starmap"}
            for part in legacy_argv[index:index+2]
        ]
        command(executable, ["--import-legacy", "scene.conf", "--write", scene,
                             "--", *semantic_args], root)
    report = json.loads(command(executable, ["--validate", "--scene", scene], root))
    if report.get("valid") is not True:
        raise ValueError(f"unexpected TOML validation report: {report}")
    digest = fingerprint(command(executable, ["--scene", scene, "--output", "-"], root))
    if legacy_argv is not None:
        output = root / "migrated.png"
        output.unlink(missing_ok=True)
        command(executable, ["--scene", scene, "--output", output], root)
        if fingerprint(output.read_bytes()) != digest:
            raise ValueError("migrated TOML differs between file and stdout PNG output")
    return digest


def oracle(executable, argv, root):
    out = root / "reference.png"
    out.unlink(missing_ok=True)
    command(executable, ["-searchdir", root, "-config", "scene.conf", *argv, "-output", out], root)
    return fingerprint(out.read_bytes())



def authored_p2_portable_receipts(exe, require_current=False):
    """Run the additive Apple-silicon receipts in the existing strict CI lane.

    Older published binaries can still replay the historical corpus. A
    currently advertised feature must also pass its independent pinned
    original controls. No external binaries, assets or optional codecs
    are needed for these portable checks.
    """
    apple = sys.platform == "darwin" and platform.machine() == "arm64"
    linux = sys.platform == "linux" and platform.machine() == "x86_64"
    if not (apple or linux):
        return
    report = json.loads(command(exe, ["--capabilities"], HERE))
    features = set(report.get("scene_features", []))
    controls = (
        ("camera.observer_opposite_body", "check-camera-controls.py"),
        ("camera.observer_orbital_plane", "check-camera-orbital.py"),
        ("camera.observer_orbital_plane", "check-camera-orbital-named.py"),
        ("camera.path_relative_to", "check-camera-path.py"),
        ("camera.path_relative_to", "check-camera-separation-north.py"),
        ("camera.observer_track_mode", "check-camera-track.py"),
        ("camera.observer_track_mode", "check-camera-track-hours.py"),
        ("layers.arc_spacing_deg", "check-global-arc-style.py"),
        ("system.body_grid.v1", "check-body-grid.py"),
        ("system.body_satellites.v1", "check-body-satellites.py"),
        ("layers.sky_markers", "check-sky-markers.py"),
        ("records.markers.companion_body_position.v1", "check-companion-named-markers.py"),
        ("records.markers.companion_body_position.track_light_time.v1", "check-companion-named-track-lighttime.py"),
        ("layers.sun_glare_ratio", "check-authored-appearance-status.py"),
    )
    for feature, script in controls:
        if script == "check-global-arc-style.py" and not apple:
            continue
        if require_current and feature not in features:
            raise ValueError(f"current strict renderer is missing advertised feature {feature}")
        if feature in features:
            subprocess.run(
                [sys.executable, "-B", str(HERE / script), str(exe)],
                check=True, timeout=180,
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path,
                        help="compare live with an explicit Xplanet 1.6.2 binary")
    parser.add_argument("--xp2-corrections", action="store_true",
                        help="require the separately measured intentional XP2 pixel corrections")
    parser.add_argument("--require-current-features", action="store_true",
                        help="fail if a current CI feature is missing instead of skipping its receipt")
    args = parser.parse_args()
    exe = args.renderer.resolve(strict=True)
    reference = args.oracle.resolve(strict=True) if args.oracle else None
    legacy_receipt = json.loads((HERE / "receipts" / "phase0-audit-1.6.2.json").read_text())
    expected = {} if reference else {
        **json.loads(RECEIPT.read_text())["expected"], **legacy_receipt["seeded_layers"],
    }
    actual = {}
    with TemporaryDirectory(prefix="xplanet-toml-compat-") as folder:
        root = Path(folder)
        assets(root)
        if reference and b"Xplanet 1.6.2\n" not in command(reference, ["-version"], root):
            raise ValueError("expected a shipping Xplanet 1.6.2 comparison binary")
        for name, projection, layers, options in (*scenes(), *seeded_scenes()):
            argv = fixture(root, projection, layers, options)
            actual[name] = candidate(exe, root)
            if reference:
                expected[name] = oracle(reference, argv, root)
        for name, projection, layers, options in migrated_scenes():
            argv = fixture(root, projection, layers, options)
            actual[name] = candidate(exe, root, argv)
            if reference:
                expected[name] = oracle(reference, argv, root)
    if reference and any(expected[name] != digest for name, digest in legacy_receipt["seeded_layers"].items()):
        raise ValueError("the live oracle disagrees with the pinned seeded corpus")
    if actual.keys() != expected.keys():
        raise ValueError("fixture names and receipt do not agree")
    corrected = ()
    if args.xp2_corrections:
        expected, corrected = candidate_expectations(expected)
    for name, digest in actual.items():
        if digest == expected[name]:
            print(name, "intentional XP2 specular correction" if name in corrected else "exact")
        else:
            print(name, "DIFFERS", "expected", expected[name], "actual", digest)
    # Check that the fixture really exercises the claimed visible effect.
    controls = {
        "night-globe": "projection-globe", "cloud-lambert": "projection-lambert",
        "specular-orthographic": "projection-orthographic", "bump-globe": "projection-globe",
        "combined-globe": "night-globe", "tuned-cloud": "cloud-lambert",
        "tuned-bump": "bump-globe", "marker-layer": "projection-globe",
        "arc-layer": "projection-globe", "marker-and-arc-layers": "marker-layer",
        "image-background": "projection-globe", "turned-globe": "projection-globe",
        "night-lighting": "projection-globe", "local-solar-camera": "projection-globe",
    }
    inert = [name for name, control in controls.items() if actual[name] == actual[control]]
    if inert:
        print("No visible effect in fixture(s):", ", ".join(inert))
    failed = bool(actual != expected or inert)
    if not failed and args.xp2_corrections:
        authored_p2_portable_receipts(exe, args.require_current_features)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
