#!/usr/bin/env python3
"""Check bounded generator coefficients against independent 1.6.2 witnesses.

Apple silicon is the numerical qualification lane. The original executable
is optional for offline checks; when supplied, replay both independent
generation and original-render controls without rewriting the receipt.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "receipts/scattering-generation-1.6.2.json"
RECIPE = """INCIDENCE 3
0 45 90
EMISSION 3
0 45 90
TANGENT_HEIGHT 3
0 5 10
TEMPLATES disk%03d.CODEC limb%03d.CODEC
WAVELENGTHS 3
700 510 440
RADIUS 6378.140
SCALE_HEIGHT 8000
INDEX_OF_REFRACTION 1.000293
DENSITY 2.6867774e25
"""


def run(exe, args, folder, timeout=90):
    result = subprocess.run(
        [str(exe), *map(str, args)], cwd=folder, capture_output=True,
        env={**os.environ, "TZ": "UTC"}, timeout=timeout,
    )
    if result.returncode:
        raise ValueError(f"{args}: {result.stderr.decode(errors='replace')}")
    return result.stdout


def coefficient_bytes(path, codec):
    raw = path.read_bytes()
    if codec == "bin":
        if len(raw) != 24 + 27 * 8 or struct.unpack_from("=3Q", raw) != (3, 3, 3):
            raise ValueError(f"Bad native binary table {path.name}")
        return struct.pack("<27d", *struct.unpack_from("=27d", raw, 24))
    if struct.unpack_from(">II", raw, 16) != (3, 9):
        raise ValueError(f"Bad PNG table {path.name}")
    rgba = rgba_or_rgb_pixels(raw)
    if len(rgba) != 108:
        raise ValueError(f"Bad RGBA table {path.name}")
    return b"".join(bytes((rgba[i+3], rgba[i], rgba[i+1], rgba[i+2])) for i in range(0,108,4))


def table_set(folder, codec):
    return {
        f"{family}{phase:03}.{codec}": coefficient_bytes(folder / f"{family}{phase:03}.{codec}", codec)
        for family in ("disk", "limb") for phase in range(181)
    }


def digest(tables):
    sha = hashlib.sha256()
    for name,payload in sorted(tables.items()):
        name = name.encode()
        sha.update(struct.pack("<Q", len(name)))
        sha.update(name)
        sha.update(struct.pack("<Q", len(payload)))
        sha.update(payload)
    return sha.hexdigest()


def render(exe, folder, name, recipe=None):
    text = "[earth]\nmap=day.png\n"
    if recipe is not None:
        text += (f"rayleigh_file={recipe}\nrayleigh_scale=1.2\n"
                 "rayleigh_limb_scale=1.5\nrayleigh_emission_weight=0.3\n")
    conf = folder / f"{name}.conf"
    conf.write_text(text)
    dest = folder / f"{name}.png"
    run(exe, [
        "-searchdir", folder, "-config", conf, "-body", "earth",
        "-date", "20261204.030200", "-geometry", "1024x768", "-radius", "60",
        "-latitude", "13", "-longitude", "25", "-starfreq", "0",
        "-starmap", "empty-stars", "-num_times", "1", "-output", dest,
    ], folder)
    raw = dest.read_bytes()
    w,h = struct.unpack_from(">II", raw, 16)
    pixels = rgba_or_rgb_pixels(raw)
    if len(pixels) == w*h*4:
        pixels = bytes(c for i,c in enumerate(pixels) if i%4 != 3)
    if (w,h) != (1024,768) or len(pixels) != w*h*3:
        raise ValueError("Unexpected original render dimensions")
    return pixels


def stock_digest(folder):
    """Stream the complete native stock set; don't hold 100 MiB in RAM."""
    sha=hashlib.sha256()
    names=sorted(f"earth{family}{phase:03}.bin" for family in ("Disk","Limb") for phase in range(181))
    for name in names:
        rows=91 if "Disk" in name else 101
        raw=(folder/name).read_bytes()
        if struct.unpack_from("=3Q",raw)!=(3,121,rows) or len(raw)!=24+3*121*rows*8:
            raise ValueError(f"Bad stock coefficient dimensions: {name}")
        label=name.encode()
        sha.update(struct.pack("<Q",len(label)))
        sha.update(label)
        sha.update(struct.pack("<Q",len(raw)-24))
        sha.update(raw[24:])
    return sha.hexdigest()


def stock_check(exe, oracle, root, source, receipt):
    raw=source.read_bytes()
    if hashlib.sha256(raw).hexdigest()!=receipt["recipe_sha256"]:
        raise ValueError("Not the qualified stock recipe")
    recipe=root/"earthRayleigh"
    recipe.write_bytes(raw)
    result=json.loads(run(exe,["--generate-scattering-tables",recipe.name,"--project-root",root,"--output-dir","rust-stock"],root,timeout=900))
    generated=root/"rust-stock"
    if result["plan"]["coefficients"]!=receipt["coefficients"] or result["total_files"]!=363 or result["total_bytes"]!=receipt["total_bytes"] or stock_digest(generated)!=receipt["sha256"]:
        raise ValueError("Corrected stock coefficient witness changed")
    if (generated/recipe.name).read_bytes()!=raw:
        raise ValueError("Stock recipe copy changed")
    if oracle:
        ref=root/"original-stock"
        ref.mkdir()
        (ref/recipe.name).write_bytes(raw)
        run(oracle,["-searchdir",ref,"-create_scattering_tables",ref/recipe.name],ref,timeout=900)
        if stock_digest(ref)!=receipt["original_sha256"]:
            raise ValueError("Independent stock original receipt changed")
        if any((ref/p.name).read_bytes()!=p.read_bytes() for p in generated.glob("*.bin")):
            raise ValueError("Independent complete stock coefficient difference")
    print(f"stock: {receipt['coefficients']:,} coefficients exact, 362 tables ({receipt['sha256']})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--oracle", type=Path)
    parser.add_argument("--stock-recipe", type=Path, help="optionally run the complete pinned stock Earth recipe")
    args = parser.parse_args()
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        raise SystemExit("Pinned scattering coefficient lane requires qualified Apple silicon")
    exe = args.renderer.resolve(strict=True)
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    receipt = json.loads(RECEIPT.read_text())
    with TemporaryDirectory(prefix="xp-scattering-oracle-") as tmp:
        root = Path(tmp).resolve()
        generated = {}
        original = {}
        for codec in ("bin","png"):
            recipe_name = f"tiny-compatible-{codec}"
            source = root / recipe_name
            source.write_text(RECIPE.replace("CODEC",codec),encoding="ascii")
            output = root / f"rust-{codec}"
            report = json.loads(run(exe,["--generate-scattering-tables",recipe_name,"--project-root",root,"--output-dir",output.name],root))
            if report["total_files"] != 363 or len(list(output.iterdir())) != 363:
                raise ValueError("Expected complete table set")
            if (output/recipe_name).read_bytes() != source.read_bytes():
                raise ValueError("Recipe copy differs")
            tables = table_set(output,codec)
            if digest(tables) != receipt["tiny"][codec]["sha256"]:
                raise ValueError(f"{codec}: coefficient receipt changed")
            generated[codec] = output / recipe_name
            print(f"{codec}: 9,774 coefficients exact to pinned reference ({digest(tables)})")
            if oracle:
                ref = root / f"original-{codec}"
                ref.mkdir()
                ref_recipe = ref/recipe_name
                ref_recipe.write_bytes(source.read_bytes())
                run(oracle,["-searchdir",ref,"-create_scattering_tables",ref_recipe],ref)
                if table_set(ref,codec) != tables:
                    raise ValueError(f"{codec}: independent original coefficient mismatch")
                original[codec] = ref_recipe
        if oracle:
            folder=root/"render"; folder.mkdir()
            write_rgb(folder/"day.png",128,64,lambda x,y:(80+x,100+y,130))
            (folder/"empty-stars").write_text("")
            control=render(oracle,folder,"control")
            if hashlib.sha256(control).hexdigest()!=receipt["render"]["control_sha256"]:
                raise ValueError("Original control receipt changed")
            for codec in ("bin","png"):
                a=render(oracle,folder,f"original-{codec}",original[codec])
                b=render(oracle,folder,f"generated-{codec}",generated[codec])
                changed=sum(a[i:i+3]!=control[i:i+3] for i in range(0,len(a),3))
                if a!=b or hashlib.sha256(a).hexdigest()!=receipt["render"]["active_sha256"] or changed!=receipt["render"]["positive_control_changed_pixels"]:
                    raise ValueError(f"{codec}: independent original render mismatch or masked control")
                print(f"{codec}: independent original and generated table renders exact; positive control {changed:,} pixels")
        if args.stock_recipe:
            stock_check(exe,oracle,root,args.stock_recipe.resolve(strict=True),receipt["stock"])


if __name__ == "__main__":
    main()
