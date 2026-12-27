#!/usr/bin/env python3
"""Independent 1.6.2 oracle for authored appearance and status switches."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT = Path(__file__).parent / "receipts/authored-appearance-status-1.6.2.json"
NO_LABEL_RECEIPT = Path(__file__).parent / "receipts/authored-star-exposure-no-label-1.6.2.json"
DIMENSIONS = (480, 320)
DATE = "20040105.122810"

def run(binary, args, root):
    proc = subprocess.run([str(binary), *map(str, args)], cwd=root,
                          env={**os.environ, "TZ": "America/Los_Angeles"}, capture_output=True, timeout=60)
    if proc.returncode:
        raise ValueError(f"{args}: {proc.stderr.decode(errors='replace')}")
    return proc.stdout

def digest(path):
    pixels = rgba_or_rgb_pixels(path.read_bytes())
    if len(pixels) == DIMENSIONS[0] * DIMENSIONS[1] * 4:
        pixels = bytes(v for i, v in enumerate(pixels) if i % 4 != 3)
    if len(pixels) != DIMENSIONS[0] * DIMENSIONS[1] * 3:
        raise ValueError(f"{path}: unexpected decoded RGB length")
    return hashlib.sha256(pixels).hexdigest()

def definitions(font):
    # name -> body, additional legacy args, reference control (None for base), expectation
    cases = {}
    def add(name, body, args, control=None, equal=False):
        cases[name] = body, args, control, equal
    add("sun-omitted", "sun", ["-radius","8"])
    add("sun-explicit-default", "sun", ["-radius","8","-glare","28"], "sun-omitted", True)
    add("sun-glare-off", "sun", ["-radius","8","-glare","0"], "sun-omitted")
    add("sun-glare-small", "sun", ["-radius","8","-glare","2"], "sun-glare-off")
    add("jupiter-omitted", "jupiter", [])
    add("jupiter-grs-zero", "jupiter", ["-grs_longitude","0"], "jupiter-omitted")
    add("jupiter-grs-90", "jupiter", ["-grs_longitude","90"], "jupiter-grs-zero")
    add("jupiter-grs-negative", "jupiter", ["-grs_longitude","-90"], "jupiter-grs-zero")
    add("earth-control", "earth", [])
    add("earth-grs-no-op", "earth", ["-grs_longitude","0"], "earth-control", True)
    star = ["-starmap", "stars.txt", "-fov","80"]
    # A tiny target or companion can acquire an automatic red name label.
    # Preserve the original FreeType witnesses and independently qualify
    # a no-label control under both renderer profiles. A portable build
    # must not compare its no-text pixels to an FT-only pin.
    for prefix in (("star", "star-no-label") if font else ("star-no-label",)):
        base = f"{prefix}-omitted"
        add(base, "earth", star)
        add(f"{prefix}-explicit-default", "earth", star+["-base_magnitude","10","-log_magstep","0.4"], base, True)
        add(f"{prefix}-base", "earth", star+["-base_magnitude","4"], base)
        add(f"{prefix}-step", "earth", star+["-log_magstep","0.2"], base)
        add(f"{prefix}-step-zero", "earth", star+["-log_magstep","0"], base)
    if font:
        label = ["-labelpos","+5+5","-font","FreeMonoBold.ttf","-color","0xff0000","-fontsize","12"]
        add("label-omitted", "earth", label)
        add("label-title", "earth", label+["-label_string","Test observer"], "label-omitted")
        add("label-empty-title", "earth", label+["-label_string",""], "label-omitted", True)
        add("label-body", "earth", label+["-origin","moon","-label_body","moon"])
        add("label-body-control", "earth", label+["-origin","moon"], "label-body")
        add("label-altitude", "earth", label+["-label_altitude"], "label-omitted")
        add("label-utc", "earth", label+["-utclabel"], "label-omitted")
        add("label-gmt-alias", "earth", label+["-gmtlabel"], "label-utc", True)
    return cases

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path)
    parser.add_argument("--font", type=Path)
    ns = parser.parse_args()
    renderer = ns.renderer.resolve(strict=True)
    oracle = ns.oracle.resolve(strict=True) if ns.oracle else None
    expected = json.loads(RECEIPT.read_text())
    no_label = json.loads(NO_LABEL_RECEIPT.read_text())
    font = ns.font.resolve(strict=True) if ns.font else None
    font_hash = hashlib.sha256(font.read_bytes()).hexdigest() if font else None
    if font and expected and font_hash != expected["font_sha256"]:
        raise ValueError("the supplied font does not match the pinned original font")
    hashes = {}
    errors = []
    with tempfile.TemporaryDirectory(prefix="xplanet-authored-appearance-") as directory:
        root = Path(directory).resolve()
        if oracle and b"Xplanet 1.6.2\n" not in run(oracle, ["-version"], root):
            raise ValueError("expected an Xplanet 1.6.2 original")
        write_rgb(root / "day.png", 128, 64, lambda x, y: (80+x, 70+y*2, x+y))
        (root / "stars.txt").write_text("".join(
            f"{dec} {ra} {1+(ra%8)}\n" for dec in range(-75,76,15) for ra in range(24)
        ))
        if font:
            shutil.copyfile(font, root / "FreeMonoBold.ttf")
        for name, (body, extra, control, equal) in definitions(font).items():
            suppress_names = name.startswith("star-no-label-")
            config = "[default]\nmax_radius_for_label=0\n" if suppress_names else ""
            (root/"scene.conf").write_text(config + f"[{body}]\nmap=day.png\n")
            legacy = ["-target",body,"-date",DATE,"-geometry",f"{DIMENSIONS[0]}x{DIMENSIONS[1]}",
                      "-starfreq","0","-latitude","13","-longitude","25", *extra]
            # A named observer and explicit geographic origin are distinct authored modes.
            if "-origin" in extra:
                legacy = ["-target",body,"-date",DATE,"-geometry",f"{DIMENSIONS[0]}x{DIMENSIONS[1]}","-starfreq","0",*extra]
            try:
                output = root / "scene.toml"
                output.unlink(missing_ok=True)
                run(renderer, ["--import-legacy","scene.conf","--write",output.name,"--",*legacy], root)
                parsed = tomllib.loads(output.read_text())
                for legacy_flag, table, field in [
                    ("-glare", "layers", "sun_glare_ratio"),
                    ("-grs_longitude", "camera", "grs_longitude_deg"),
                    ("-base_magnitude", "layers", "star_base_magnitude"),
                    ("-log_magstep", "layers", "star_log_step"),
                    ("-starmap", "layers", "stars"),
                    ("-label_string", "label", "title"),
                    ("-label_body", "label", "body"),
                    ("-label_altitude", "label", "altitude"),
                    ("-utclabel", "label", "utc"),
                ]:
                    expected_key = legacy_flag in extra or (legacy_flag == "-utclabel" and "-gmtlabel" in extra)
                    if (field in parsed.get(table, {})) != expected_key:
                        raise ValueError(f"{legacy_flag}: importer did not preserve presence/omission")
                if suppress_names:
                    if parsed["system"]["defaults"]["annotation"]["body_label_max_radius_px"] != 0:
                        raise ValueError("import omitted the inherited name-label suppression")
                report = json.loads(run(renderer, ["--validate","--scene",output],root))
                if not report.get("valid"):
                    raise ValueError(f"validation refused {report}")
                candidate = root/f"{name}-candidate.png"
                run(renderer,["--scene",output,"--output",candidate],root)
                actual = digest(candidate)
                if oracle:
                    old = root/f"{name}-oracle.png"
                    run(oracle,["-searchdir",root,"-config","scene.conf",*legacy,"-num_times","1","-output",old],root)
                    orig = digest(old)
                    if actual != orig:
                        before = rgba_or_rgb_pixels(old.read_bytes())
                        after = rgba_or_rgb_pixels(candidate.read_bytes())
                        n = sum(a!=b for a,b in zip(before,after))
                        raise ValueError(f"original differs ({n} channel differences, candidate {actual}, oracle {orig})")
                expected_hash = (no_label if suppress_names else expected)["cases"][name]
                if actual != expected_hash:
                    raise ValueError("candidate disagrees with pinned receipt")
                hashes[name] = actual
                if control and (actual == hashes.get(control)) != equal:
                    raise ValueError(f"unexpected control relation: {control}, expected equality={equal}")
                print(f"{name}: exact", file=os.sys.stderr)
            except ValueError as exc:
                errors.append(f"{name}: {exc}")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"{len(hashes)} authored appearance/status original-pixel controls passed")
if __name__ == "__main__":
    main()
