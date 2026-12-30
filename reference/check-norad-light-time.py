#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check direct NORAD light-time cameras against original 1.6.2, no fonts."""
import argparse
import json
from hashlib import sha256
from pathlib import Path
import subprocess
import shutil
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb
from oracle_identity import pinned_cases, require_legacy_oracle, require_receipt

TLE = (
    "ISS (ZARYA)\n"
    "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n"
    "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
)
OMM = (
    "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,"
    "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n"
    "Test object,25544,2004-01-05T12:28:00Z,15.66405366,0.0006431,"
    "51.6297,78.4979,344.6528,119.5204,0,0,0\n"
    "Second object,12345,2004-01-05T12:28:00Z,15.66405366,0.0006431,"
    "51.6297,78.4979,344.6528,299.5204,0,0,0\n"
)
UTC = "2004-01-05T12:28:00Z"


def run(executable, args, folder):
    p = subprocess.run([executable, *args], cwd=folder, capture_output=True, timeout=45)
    if p.returncode:
        raise ValueError(f"{args}: {p.stderr.decode(errors='replace')}")
    return p.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path, required=True)
    parser.add_argument("--json", type=Path)
    parser.add_argument("--de405", type=Path, help="optional official packed DE405 file")
    parser.add_argument("--legacy-renderer", type=Path, help="development renderer with legacy CLI for a two-frame sequence")
    args = parser.parse_args()
    renderer, oracle = args.renderer.resolve(strict=True), args.oracle.resolve(strict=True)
    require_legacy_oracle(oracle, renderer, "norad-light-time-1.6.2.json")
    rows = []
    frames = {}
    failed = False
    controls = [
        ("satellite-earth", "earth", "observer_norad_id=25544", ["-target", "earth", "-origin", "norad25544"], "iss"),
        ("satellite-moon", "moon", "observer_norad_id=25544\nfield_of_view_deg=1.0", ["-target", "moon", "-origin", "norad25544", "-fov", "1"], "iss"),
        ("moon-satellite", "earth", 'aim_norad_id=25544\nobserver_body="moon"\nfield_of_view_deg=1.0', ["-target", "norad25544", "-origin", "moon", "-fov", "1"], "iss"),
        ("named-moon", "moon", 'observer_body="earth"\nfield_of_view_deg=1.0', ["-target", "moon", "-origin", "earth", "-fov", "1"], "iss"),
        ("named-earth", "earth", 'observer_body="moon"\nfield_of_view_deg=1.0', ["-target", "earth", "-origin", "moon", "-fov", "1"], "iss"),
        ("dual-norad", "earth", 'observer_norad_id=25544\naim_norad_id=12345\nfield_of_view_deg=80', ["-target", "norad12345", "-origin", "norad25544", "-fov", "80"], "pair"),
    ]
    with TemporaryDirectory(prefix="xplanet-norad-light-") as folder:
        root = Path(folder)
        write_rgb(root / "gradient.png", 64, 32, lambda x, y: (3*x, 7*y, (x+64*y)%255))
        write_rgb(root / "solid.png", 64, 32, lambda x, y: (120, 170, 210))
        (root / "iss.tle").write_text(TLE, encoding="ascii")
        (root / "pair.omm.csv").write_text(OMM, encoding="ascii")
        for name in ("iss", "pair", "empty-stars"):
            (root / name).write_text("# intentionally empty\n", encoding="ascii")
        # The first 40 witnesses reproduce the diagnosed matrix. A single
        # explicit OMM controls the dual observer/aim; two more epochs and
        # a nonzero roll make the correction visible beyond one instant.
        cases = []
        for control in controls:
            for texture in ("gradient", "solid"):
                for size in ((128,96),(320,240)):
                    for light in (False, True):
                        cases.append((control, texture, size, light, UTC, 0))
        for control in controls[:3] + controls[5:]:
            for instant in ("2004-01-05T12:43:00Z", "2004-01-05T13:28:00Z"):
                for light in (False, True):
                    cases.append((control, "gradient", (320,240), light, instant, 37))
        # Larger orbiting pair may look into black space; its opposite orbit
        # is deliberately chosen so the visible Earth lies between them.
        for (name, body, camera, legacy, stem), texture, size, light, utc, roll in cases:
            w,h=size
            key=(name, texture, w, h, utc, roll, light)
            scene = f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\n{camera}\n'
            if "norad_id" in camera:
                scene += f'norad_catalog="{stem}.{"tle" if stem == "iss" else "omm.csv"}"\n'
            scene += f'light_time={str(light).lower()}\nroll_deg={roll}\n[clock]\nutc="{utc}"\n[maps]\nday="{texture}.png"\n[layers]\nstar_frequency=0\n[output]\nwidth={w}\nheight={h}\n'
            (root / "scene.toml").write_text(scene, encoding="ascii")
            earth_map = f"{texture}.png" if body == "earth" else "none"
            moon_map = f"{texture}.png" if body == "moon" else "none"
            (root / "legacy.conf").write_text(f"[earth]\nmap={earth_map}\nsatellite_file={stem}\n[moon]\nmap={moon_map}\n", encoding="ascii")
            actual = rgba_or_rgb_pixels(run(renderer, ["--scene", "scene.toml", "--output", "-"], root))
            date = utc[:10].replace("-", "") + "." + utc[11:19].replace(":", "")
            run(oracle, ["-searchdir", str(root), "-config", "legacy.conf", "-date", date,
                         "-geometry", f"{w}x{h}", "-starfreq", "0", "-starmap", "empty-stars", "-num_times", "1",
                         *(["-light_time"] if light else []), *legacy, "-rotate", str(roll), "-output", "oracle.png"], root)
            expected = rgba_or_rgb_pixels((root / "oracle.png").read_bytes())
            count=sum(a!=b for a,b in zip(actual,expected))
            frames[key] = actual
            rows.append(dict(case=name, texture=texture, width=w, height=h, utc=utc, roll=roll,
                             light_time=light, decoded_sha256=sha256(actual).hexdigest(),
                             oracle_sha256=sha256(expected).hexdigest(), different_components=count,
                             components=len(actual)))
            if actual != expected or not any(actual):
                failed=True
                print(f"{key}: {count} differences, nonzero={bool(any(actual))}", flush=True)
            else:
                print(f"{key}: exact", flush=True)
        if args.de405:
            # The native DE reader requires a contained real file; copy the
            # caller-supplied official archive into this temporary fixture.
            shutil.copyfile(args.de405, root / "de.bin")
            for name, body, camera, legacy, stem in controls[:3]:
                for light in (False, True):
                    scene = f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\n{camera}\nnorad_catalog="iss.tle"\nlight_time={str(light).lower()}\n[clock]\nutc="{UTC}"\n[maps]\nday="gradient.png"\n[layers]\nstar_frequency=0\n[ephemeris]\njpl_file="de.bin"\n[output]\nwidth=320\nheight=240\n'
                    (root / "scene.toml").write_text(scene, encoding="ascii")
                    earth_map = "gradient.png" if body == "earth" else "none"
                    moon_map = "gradient.png" if body == "moon" else "none"
                    (root / "legacy.conf").write_text(f"[earth]\nmap={earth_map}\nsatellite_file={stem}\n[moon]\nmap={moon_map}\n", encoding="ascii")
                    actual=rgba_or_rgb_pixels(run(renderer,["--scene","scene.toml","--output","-"],root))
                    run(oracle,["-ephemeris_file","de.bin","-searchdir",str(root),"-config","legacy.conf","-date","20040105.122800","-geometry","320x240","-starfreq","0","-starmap","empty-stars","-num_times","1",*(["-light_time"] if light else []),*legacy,"-output","oracle.png"],root)
                    expected=rgba_or_rgb_pixels((root/"oracle.png").read_bytes())
                    count=sum(a!=b for a,b in zip(actual,expected))
                    rows.append(dict(case=name,ephemeris="DE405",texture="gradient",width=320,height=240,utc=UTC,roll=0,light_time=light,decoded_sha256=sha256(actual).hexdigest(),oracle_sha256=sha256(expected).hexdigest(),different_components=count,components=len(actual)))
                    failed |= actual != expected or not any(actual)
                    print(f"DE405 {name} light_time={light}: {'exact' if count == 0 else str(count)+' differences'}")
        if args.legacy_renderer:
            (root / "legacy.conf").write_text("[earth]\nmap=none\nsatellite_file=iss\n[moon]\nmap=gradient.png\n", encoding="ascii")
            common=["-searchdir",str(root),"-config","legacy.conf","-date","20040105.122800","-geometry","320x240","-starfreq","0","-starmap","empty-stars","-num_times","2","-wait","0","-timewarp","0","-light_time","-target","moon","-origin","norad25544","-fov","1"]
            for exe, tag in [(args.legacy_renderer.resolve(strict=True), "legacy-rust"),(oracle,"legacy-oracle")]:
                run(exe,[*common,"-output",tag+".png"],root)
            sequence=[]
            for i in range(2):
                actual=rgba_or_rgb_pixels((root/f"legacy-rust{i}.png").read_bytes())
                expected=rgba_or_rgb_pixels((root/f"legacy-oracle{i}.png").read_bytes())
                count=sum(a!=b for a,b in zip(actual,expected)); sequence.append(actual)
                rows.append(dict(case="stateful-legacy-repeat",frame=i,texture="gradient",width=320,height=240,utc=UTC,roll=0,light_time=True,decoded_sha256=sha256(actual).hexdigest(),oracle_sha256=sha256(expected).hexdigest(),different_components=count,components=len(actual)))
                failed |= actual != expected or not any(actual)
                print(f"legacy same-epoch frame {i}: {'exact' if count == 0 else str(count)+' differences'}")
            difference=sum(a!=b for a,b in zip(*sequence))
            print(f"original stateful repeat changed {difference} components; authored fresh frame remains deterministic")
            failed |= difference == 0
        for key, frame in frames.items():
            if not key[-1] or key[0] not in ("satellite-moon", "moon-satellite"):
                continue
            if frame == frames[(*key[:-1],False)]:
                failed=True
                print(f"inert light-time correction: {key}")
    expected = [
        row for row in pinned_cases("norad-light-time-1.6.2.json")
        if (row.get("ephemeris") != "DE405" or args.de405)
        and (row.get("case") != "stateful-legacy-repeat" or args.legacy_renderer)
    ]
    require_receipt(rows, expected)
    if args.json:
        args.json.write_text(json.dumps({"scope":"Original 1.6.2 no-font direct geometric and apparent globe cameras; authored deterministic per-frame initial origin zero and legacy stateful repeat, optional official DE405.", "cases":rows},indent=2)+"\n")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
