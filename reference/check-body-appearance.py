#!/usr/bin/env python3
"""Original 1.6.2/Rust authored body appearance visible positive controls."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT = Path(__file__).with_name('receipts') / 'body-appearance-1.6.2.json'
SETTINGS = ['-date', '20031202.000000', '-north', 'orbit', '-radius', '20',
            '-origin', 'neptune', '-geometry', '960x540', '-starfreq', '0']
COMMON = '[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\ncolor=0xCCCC99\nmagnify=24\n'
DAY = COMMON + 'map=moon-day.png\n'
LIGHT = 'shade=45\ntwilight=8\n'
BUMP = 'bump_map=moon-bump.png\nbump_scale=2\nbump_shade=20\n'
CLOUD = 'cloud_map=moon-cloud.png\ncloud_gamma=1.5\ncloud_threshold=8\n'
NIGHT = 'night_map=moon-night.png\n'
SPEC = 'specular_map=moon-specular.png\n'
BOUNDS = 'mapbounds={80,-170,-70,160}\n'
ALL = NIGHT+LIGHT+BUMP+CLOUD+SPEC
CASES = {
    'solid': COMMON+'map=none\n', 'day': DAY, 'lighting': DAY+LIGHT,
    'night': DAY+LIGHT+NIGHT, 'bump': DAY+LIGHT+BUMP,
    'specular': DAY+LIGHT+SPEC, 'cloud': DAY+LIGHT+CLOUD, 'bounds': DAY+BOUNDS,
    'all-no-bounds': DAY+ALL, 'all': DAY+ALL+BOUNDS,
    'all-orbit': DAY+ALL+BOUNDS+'draw_orbit=true\norbit={-.55,.5,2}\norbit_color=0x44DD88\n',
    'ssec': DAY+LIGHT+'cloud_map=ssec.png\ncloud_ssec=true\ncloud_gamma=1.5\ncloud_threshold=8\n',
    'inherited': '[default]\nmagnify=18\n'+LIGHT+BUMP+CLOUD+BOUNDS+'[earth]\nmap=moon-day.png\ncolor=0x335577\n[moon]\nmap=moon-day.png\ncolor=0xCCCC99\nmagnify=24\n'+NIGHT+SPEC,
    'inherited-override': '[default]\nmagnify=18\n'+LIGHT+BUMP+CLOUD+BOUNDS+'[earth]\nmap=moon-day.png\ncolor=0x335577\n[moon]\nmap=moon-day.png\ncolor=0xCCCC99\nmagnify=24\nshade=0\ntwilight=0\nbump_scale=0\n'+NIGHT+SPEC,
    'solid-bounds': '[default]\nmagnify=18\n'+BOUNDS+'[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=24\n',
    'late-default': COMMON+'map=moon-day.png\n'+LIGHT+BUMP+CLOUD+BOUNDS+'[default]\nmagnify=18\nshade=25\ntwilight=4\n',
}


def run(exe, args, root):
    result = subprocess.run([exe, *args], cwd=root, env={**os.environ, 'HOME': str(root), 'TZ':'UTC'}, capture_output=True, timeout=90)
    if result.returncode:
        raise ValueError(f'{args}: {result.stderr.decode(errors="replace")}')
    return result.stdout


def digest(path):
    pixels = rgba_or_rgb_pixels(path.read_bytes())
    if len(pixels) != 960*540*3:
        raise ValueError('unexpected RGB dimensions')
    return hashlib.sha256(pixels).hexdigest()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path)
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--measure',action='store_true',help='show original and authored hashes; cannot write receipts')
    args=parser.parse_args()
    renderer=args.renderer.resolve(strict=True)
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    if args.measure and not oracle: parser.error('--measure requires original oracle')
    expected=json.loads(RECEIPT.read_text())['expected'] if RECEIPT.is_file() else {}
    result={}
    with TemporaryDirectory(prefix='xp-body-appearance-') as folder:
        root=Path(folder)
        images=root/'images'; images.mkdir()
        for layer in ['day','night','bump','cloud','specular']:
            def pixel(x,y, layer=layer):
                r,g=x*3,y*7
                return (r//5,g//3,11) if layer in ('night','cloud') else (r,g,r^g)
            write_rgb(images/f'moon-{layer}.png',64,32,pixel)
        write_rgb(images/'ssec.png',640,350,lambda x,y: ((x+2*y)%256,)*3)
        (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        (root/'empty-stars').write_text('# intentionally empty\n')
        if oracle and b'Xplanet 1.6.2\n' not in run(oracle,['-version'],root):
            raise ValueError('expected Xplanet 1.6.2')
        for name, config in CASES.items():
            (root/'scene.conf').write_text(config)
            original=None
            if oracle:
                output=root/f'{name}-original.png'
                run(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output',output,*SETTINGS],root)
                original=digest(output)
                if name in expected and original!=expected[name]: raise ValueError(f'{name}: oracle drift; original {original} != {expected[name]}')
            try:
                scene=root/f'{name}.toml'
                run(renderer,['--import-legacy','scene.conf','--write',scene.name,'--',*SETTINGS],root)
                report=json.loads(run(renderer,['--validate','--scene',scene],root))
                if not report.get('valid'): raise ValueError(f'{name}: native validation refused')
                output=root/f'{name}-authored.png'
                run(renderer,['--scene',scene,'--output',output],root)
                authored=digest(output)
                result[name]=authored
            except ValueError as error:
                print(name,'FAIL',original,error,flush=True)
                if not args.measure: raise
                continue
            match=authored== (original or expected.get(name))
            print(name, 'exact' if match else 'DIFFERS', original or expected.get(name), authored,flush=True)
            if not match and not args.measure: return 1
            # Migrate two scenes with a hidden companion, then change only
            # the camera table of the *same* authored scene. The revealed
            # companion must match the independent pinned visible original.
            if name in ('day', 'inherited'):
                hidden = root/f'{name}-hidden.toml'
                hidden_args = ['-date','20031202.000000','-projection','orthographic',
                               '-latitude','13','-longitude','25','-geometry','960x540','-starfreq','0']
                run(renderer,['--import-legacy','scene.conf','--write',hidden.name,'--',*hidden_args],root)
                original_hidden = hidden.read_text()
                reframe = root/f'{name}-reframed.toml'
                rewritten, count = re.subn(r'(?ms)^\[camera\]\n.*?(?=^\[|\Z)',
                    "[camera]\nprojection='globe'\nobserver_body='neptune'\nnorth='orbit'\nradius_percent=20.0\nroll_deg=0.0\n\n", original_hidden)
                if count != 1: raise ValueError(f'{name}: hidden import has no unique camera table')
                reframe.write_text(rewritten)
                output = root/f'{name}-reframed.png'
                run(renderer,['--scene',reframe,'--output',output],root)
                if digest(output) != (original or expected.get(name)):
                    raise ValueError(f'{name}: later visible camera lost hidden body appearance')
                print(name, 'hidden import -> later visible camera exact', flush=True)
    if args.measure: print(json.dumps(result,indent=2)); return 0
    if result!=expected: raise ValueError('receipt mismatch')
    if result['solid']==result['day'] or result['day']==result['all'] or result['inherited']==result['inherited-override']:
        raise ValueError('positive control has no visible effect')
    return 0


if __name__=='__main__': raise SystemExit(main())
