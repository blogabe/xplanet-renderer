#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare authored NORAD cameras against the original 1.6.2 executable."""
import argparse
from hashlib import sha256
from pathlib import Path
import subprocess
import json
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb
from oracle_identity import pinned_cases, require_legacy_oracle, require_receipt

TLE = (
    "ISS (ZARYA)\n"
    "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n"
    "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
)
DATE = "20040105.122800"
UTC = "2004-01-05T12:28:00Z"


def command(executable, args, folder):
    run = subprocess.run([executable, *args], cwd=folder, capture_output=True, timeout=45)
    if run.returncode:
        raise ValueError(f"{args}: {run.stderr.decode(errors='replace')}")
    return run.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path, required=True)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    renderer, oracle = args.renderer.resolve(strict=True), args.oracle.resolve(strict=True)
    require_legacy_oracle(oracle, renderer, "norad-camera-1.6.2.json")
    failed = False
    receipt = []
    images = {}
    with TemporaryDirectory(prefix="xplanet-norad-camera-") as directory:
        root = Path(directory)
        write_rgb(root / "day.png", 64, 32, lambda x, y: (3*x, 7*y, (x+64*y)%255))
        (root / "iss.tle").write_text(TLE, encoding="ascii")
        (root / "iss").write_text("# intentionally no visible annotation\n", encoding="ascii")
        (root / "empty-stars").write_text("# intentionally empty\n", encoding="ascii")
        (root / "legacy.conf").write_text("[earth]\nmap=day.png\nsatellite_file=iss\n[moon]\nmap=day.png\n", encoding="ascii")
        for case, body, camera, legacy in [
            ("satellite-earth", "earth", "observer_norad_id=25544", ["-target","earth","-origin","norad25544"]),
            ("satellite-moon", "moon", "observer_norad_id=25544\nfield_of_view_deg=1.0", ["-target","moon","-origin","norad25544","-fov","1"]),
            ("moon-satellite", "earth", 'aim_norad_id=25544\nobserver_body="moon"\nfield_of_view_deg=1.0', ["-target","norad25544","-origin","moon","-fov","1"]),
            ("satellite-earth-close", "earth", "observer_norad_id=25544\nfield_of_view_deg=65", ["-target","earth","-origin","norad25544","-fov","65"]),
            ("satellite-moon-rolled", "moon", "observer_norad_id=25544\nfield_of_view_deg=1.0\nroll_deg=60", ["-target","moon","-origin","norad25544","-fov","1","-rotate","60"]),
            ("moon-earth-control", "earth", 'observer_body="moon"\nfield_of_view_deg=1.0', ["-target","earth","-origin","moon","-fov","1"]),
        ]:
            scene = (
                f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\n'
                f'{camera}\n' + ('norad_catalog="iss.tle"\n' if "norad_id" in camera else "") +
                f'[clock]\nutc="{UTC}"\n[maps]\nday="day.png"\n'
                '[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n'
            )
            (root / "scene.toml").write_text(scene, encoding="ascii")
            actual = rgba_or_rgb_pixels(command(renderer, ["--scene","scene.toml","--output","-"], root))
            command(oracle, ["-searchdir",str(root),"-config","legacy.conf","-date",DATE,
                             "-geometry","128x96","-starfreq","0","-starmap","empty-stars","-num_times","1",
                             *legacy,"-output","oracle.png"], root)
            expected = rgba_or_rgb_pixels((root / "oracle.png").read_bytes())
            images[case] = actual
            receipt.append({"case":case,"decoded_sha256":sha256(actual).hexdigest(),"oracle_sha256":sha256(expected).hexdigest(),"different_components":sum(x != y for x,y in zip(actual, expected)),"components":len(actual)})
            if actual != expected:
                count = sum(x != y for x,y in zip(actual,expected))
                print(f"{case}: DIFFERS ({count} components), candidate {sha256(actual).hexdigest()}, oracle {sha256(expected).hexdigest()}")
                failed = True
            elif not any(actual):
                print(f"{case}: inert all-black result")
                failed = True
            else:
                print(f"{case}: exact {sha256(actual).hexdigest()}")
    for a,b in [("satellite-earth","satellite-earth-close"),("satellite-moon","satellite-moon-rolled"),("moon-satellite","moon-earth-control")]:
        if images[a] == images[b]:
            print(f"inert control {a}/{b}")
            failed = True
    require_receipt(receipt, pinned_cases("norad-camera-1.6.2.json"))
    if args.json:
        args.json.write_text(json.dumps({"utc":UTC,"cases":receipt},indent=2)+"\n")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
