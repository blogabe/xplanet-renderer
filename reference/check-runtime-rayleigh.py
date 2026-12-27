#!/usr/bin/env python3
"""Apple-silicon original Rayleigh runtime and authored scene witnesses."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT = Path(__file__).with_name("receipts") / "runtime-rayleigh-1.6.2.json"
RECIPE = """INCIDENCE 3
0 90 180
EMISSION 3
0 45 90
TANGENT_HEIGHT 3
0 1000 2000
TEMPLATES disk%03d.bin limb%03d.bin
WAVELENGTHS 3
700 510 440
RADIUS 6378.140
SCALE_HEIGHT 1000000
INDEX_OF_REFRACTION 1.000293
DENSITY 2.6867774e25
"""
AIR = ("rayleigh_file=scattering/{recipe}.recipe\nrayleigh_scale=1.2\n"
       "rayleigh_limb_scale=1.5\nrayleigh_emission_weight=0.3\n")
PRIMARY = ['-body','earth','-date','20261204.030200','-geometry','1024x768',
           '-radius','60','-latitude','13','-longitude','25','-starfreq','0']
COMPANION = ['-target','jupiter','-origin','earth','-date','20261204.030200',
             '-fov','.1','-geometry','960x540','-starfreq','0']
EARTH = "[earth]\nmap=day.png\n"
IO = "[jupiter]\nmap=none\ncolor=0x335577\n[io]\nmap=none\ncolor=0xAAAA99\nmagnify=2\n"
CASES = {
    "primary": (EARTH+AIR.format(recipe='earth'), PRIMARY, False),
    "primary-no": (EARTH, PRIMARY, False),
    "primary-zero": (EARTH+AIR.format(recipe='earth').replace('scale=1.2','scale=0'), PRIMARY, False),
    "companion": (IO+AIR.format(recipe='extended'), COMPANION, False),
    "companion-no": (IO, COMPANION, False),
    "companion-zero": (IO+AIR.format(recipe='extended').replace('scale=1.2','scale=0'), COMPANION, False),
    "companion-rgba": (IO+AIR.format(recipe='extended'), COMPANION, True),
    "companion-no-rgba": (IO, COMPANION, True),
    "inherited": ("[default]\n"+AIR.format(recipe='extended')+IO, COMPANION, False),
    "inherited-io-zero": ("[default]\n"+AIR.format(recipe='extended')+IO+"rayleigh_scale=0\n", COMPANION, False),
    "inherited-io-other": ("[default]\n"+AIR.format(recipe='extended')+IO+AIR.format(recipe='earth'), COMPANION, False),
}
# This distant, magnified and saturated witness is deliberately not included in
# the exact-match claim. It remains a named, independently reproducible gap.
DISTANT = ['-date','20031202.000000','-north','orbit','-radius','20',
           '-origin','neptune','-geometry','960x540','-starfreq','0']
DISTANT_CONF = ('[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n'
                '[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=24\n')
CASES['distant-saturated'] = (DISTANT_CONF+AIR.format(recipe='earth'), DISTANT, False)
CASES['distant-no'] = (DISTANT_CONF, DISTANT, False)



def fixture(root):
    scattering = root/"scattering"; scattering.mkdir()
    for recipe, text in [('earth', RECIPE), ('extended', RECIPE.replace('0 1000 2000','0 10000 20000').replace('disk%','wideDisk%').replace('limb%','wideLimb%'))]:
        (scattering/(recipe+".recipe")).write_text(text)
        families = ['disk','limb'] if recipe == 'earth' else ['wideDisk','wideLimb']
        for family in families:
            for phase in range(181):
                payload = struct.pack('=3Q27d',3,3,3,*[.13+phase/1000+(i//9)*.07 for i in range(27)])
                (scattering/f'{family}{phase:03}.bin').write_bytes(payload)
    (root/'empty-stars').write_text('# no stars\n')
    (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
    write_rgb(root/'day.png',64,32,lambda x,y:(x*3,y*3,(x^y)*3))


def run(exe,args,root):
    result=subprocess.run([str(exe),*map(str,args)], cwd=root, env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=90)
    if result.returncode:
        raise ValueError(f'{exe} {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout


def pixels(path,rgba,settings):
    raw=path.read_bytes()
    w,h=map(int,settings[settings.index('-geometry')+1].split('x'))
    data=rgba_or_rgb_pixels(raw)
    if struct.unpack_from('>2I',raw,16)!=(w,h) or len(data)!=w*h*(4 if rgba else 3):
        raise ValueError(f'{path.name}: wrong dimensions or alpha')
    return data


def stock_witness(renderer, oracle, root, source, expected):
    """Reuse the independently qualified complete stock binary table set."""
    generator = json.loads(RECEIPT.with_name("scattering-generation-1.6.2.json").read_text())["stock"]
    recipe = (source/"earthRayleigh").read_bytes()
    if hashlib.sha256(recipe).hexdigest()!=generator["recipe_sha256"]:
        raise ValueError("stock recipe differs from generator receipt")
    target = root/"scattering"
    (target/"earthRayleigh").write_bytes(recipe)
    sha=hashlib.sha256()
    for name in sorted(f"earth{family}{phase:03}.bin" for family in ("Disk","Limb") for phase in range(181)):
        rows=91 if "Disk" in name else 101
        path=source/name
        raw=path.read_bytes()
        if len(raw)!=24+3*121*rows*8 or struct.unpack_from("=3Q",raw)!=(3,121,rows):
            raise ValueError(f"stock dimensions changed: {name}")
        label=name.encode()
        sha.update(struct.pack("<Q",len(label)))
        sha.update(label)
        sha.update(struct.pack("<Q",len(raw)-24))
        sha.update(raw[24:])
        (target/name).write_bytes(raw)
    if sha.hexdigest()!=generator["sha256"]: raise ValueError("stock coefficients changed")
    (root/"stock.conf").write_text(EARTH+AIR.format(recipe="earthRayleigh").replace("earthRayleigh.recipe","earthRayleigh"))
    run(renderer,["--import-legacy","stock.conf","--write","stock.toml","--",*PRIMARY],root)
    if not json.loads(run(renderer,["--validate","--scene","stock.toml"],root)).get("valid"):
        raise ValueError("stock native scene refused")
    authored=root/"stock-authored.png"
    run(renderer,["--scene","stock.toml","--output",authored],root)
    b=pixels(authored,False,PRIMARY)
    if hashlib.sha256(b).hexdigest()!=expected["sha256"]: raise ValueError("stock authored image drift")
    if oracle:
        original=root/"stock-original.png"
        run(oracle,["-searchdir",root,"-config","stock.conf","-starmap","empty-stars","-num_times","1","-output",original,*PRIMARY],root)
        if pixels(original,False,PRIMARY)!=b: raise ValueError("stock original image difference")
    print("full stock original-qualified runtime image exact",expected["sha256"],flush=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path)
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--stock-table-dir',type=Path,help='optional complete original-qualified stock generation directory')
    parser.add_argument('--measure',action='store_true',help='report original measurements; do not write receipt')
    args=parser.parse_args()
    if args.measure and not args.oracle: parser.error('--measure requires original oracle')
    renderer=args.renderer.resolve(strict=True)
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    receipt=json.loads(RECEIPT.read_text()) if RECEIPT.exists() else {}
    expected=receipt.get('sha256',{})
    known=receipt.get('named_difference',{})
    samples={}
    measured={}
    failed=False
    with TemporaryDirectory(prefix='xp-runtime-rayleigh-') as folder:
        root=Path(folder)
        fixture(root)
        if oracle and b'Xplanet 1.6.2\n' not in run(oracle,['-version'],root): raise ValueError('expected Xplanet 1.6.2')
        for name,(config,settings,rgba) in CASES.items():
            (root/'legacy.conf').write_text(config)
            original=root/'original.png'; authored=root/'authored.png'; scene=root/(name+'.toml')
            run(renderer,['--import-legacy','legacy.conf','--write',scene.name,'--',*settings],root)
            if rgba: scene.write_text(scene.read_text().replace('[output]','[output]\ntransparent = true'))
            if not json.loads(run(renderer,['--validate','--scene',scene],root)).get('valid'):
                raise ValueError('native scene refused')
            run(renderer,['--scene',scene,'--output',authored],root)
            b=pixels(authored,rgba,settings)
            digest=hashlib.sha256(b).hexdigest()
            samples[name]=b; measured[name]=digest
            reference=expected.get(name)
            if oracle:
                output=['-transpng',original] if rgba else ['-output',original]
                run(oracle,['-searchdir',root,'-config','legacy.conf','-starmap','empty-stars','-num_times','1',*output,*settings],root)
                a=pixels(original,rgba,settings)
                reference=hashlib.sha256(a).hexdigest()
                if name == 'distant-saturated':
                    difference = dict(original_sha256=reference, rust_sha256=digest,
                                      differing_channels=sum(x!=y for x,y in zip(a,b)),
                                      max_channel_delta=max(abs(x-y) for x,y in zip(a,b)))
                    print(name, 'named difference', json.dumps(difference), flush=True)
                    if not args.measure and difference!={k:known.get(k) for k in difference}: raise ValueError('named witness changed')
                    continue
                if not args.measure and reference!=expected.get(name): raise ValueError(f'{name}: independent oracle drift')
                if a!=b:
                    failed=True
                    print(name,'DIFFERS',reference,digest,'channels',sum(x!=y for x,y in zip(a,b)),'max',max(abs(x-y) for x,y in zip(a,b)),flush=True)
                    continue
            if name == 'distant-saturated':
                if digest!=known.get('rust_sha256'): raise ValueError('named Rust witness changed')
                print(name,'named separately pinned Rust hash',digest,flush=True)
                continue
            if digest!=reference:
                failed=True
                print(name,'DIFFERS',reference,digest,flush=True)
            else:
                print(name,'exact',digest,flush=True)
        # A recipe leaf outside its own logical table directory, a linked
        # parent, and a linked phase must preserve the independently pinned
        # primary RGB frame. This witness cannot depend on Windows symlink
        # privileges; portable linked-data policy is tested separately.
        if os.name == 'posix':
            linked = root / 'scattering'
            real = root / 'real-scattering'
            linked.rename(real)
            linked.symlink_to(real.name, target_is_directory=True)
            recipe = real / 'earth.recipe'
            phase = real / 'disk091.bin'
            recipe.rename(root / 'recipe-copy')
            phase.rename(root / 'phase-copy')
            recipe.symlink_to('../recipe-copy')
            phase.symlink_to('../phase-copy')
            try:
                settings = CASES['primary'][1]
                authored = root / 'linked.png'
                run(renderer, ['--scene', root / 'primary.toml', '--output', authored], root)
                data = pixels(authored, False, settings)
                if data != samples['primary']:
                    raise ValueError('contained Rayleigh links changed the pinned primary RGB frame')
                if oracle:
                    (root / 'linked.conf').write_text(CASES['primary'][0])
                    original = root / 'linked-original.png'
                    run(oracle, ['-searchdir',root,'-config','linked.conf','-starmap','empty-stars','-num_times','1','-output',original,*settings], root)
                    if pixels(original, False, settings) != data:
                        raise ValueError('contained Rayleigh links differ from original')
                print('linked-primary exact', hashlib.sha256(data).hexdigest(), flush=True)
            finally:
                recipe.unlink()
                phase.unlink()
                (root / 'recipe-copy').rename(recipe)
                (root / 'phase-copy').rename(phase)
                linked.unlink()
                real.rename(linked)
        for enabled,disabled,channels in [('primary','primary-no',3),('companion','companion-no',3),('companion-rgba','companion-no-rgba',4),('inherited','inherited-io-zero',3),('inherited','inherited-io-other',3)]:
            a,b=samples[enabled],samples[disabled]
            changed=sum(a[i:i+channels]!=b[i:i+channels] for i in range(0,len(a),channels))
            halo=sum(a[i:i+channels]!=b[i:i+channels] and b[i:i+channels]==bytes(channels) for i in range(0,len(a),channels))
            print(enabled,disabled,'visible',changed,'new halo',halo,flush=True)
            if not changed: raise ValueError('invisible control')
            if enabled in ('primary','companion','companion-rgba') and not halo: raise ValueError('missing halo control')
        for body in ('primary','companion'):
            if samples[body+'-zero']!=samples[body+'-no']: raise ValueError('zero scale not identical to omission')
        if args.stock_table_dir: stock_witness(renderer,oracle,root,args.stock_table_dir.resolve(strict=True),receipt['stock_runtime'])
        if args.measure: print(json.dumps(measured,indent=2))
    if failed: raise SystemExit(1)


if __name__=='__main__':
    main()
