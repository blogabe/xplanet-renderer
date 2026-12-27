#!/usr/bin/env python3
"""Independent 1.6.2 dot-color witnesses for target day maps and importer."""
from pathlib import Path
from tempfile import TemporaryDirectory
from hashlib import sha256
import argparse
import json
import os
import subprocess
from fixture_png import write_rgb, rgba_or_rgb_pixels

RECEIPT=Path(__file__).with_name('receipts')/'primary-point-color-1.6.2.json'
ARGS=['-date','20031202.000000','-origin','sun','-north','orbit','-radius','0.1','-geometry','320x240','-starfreq','0']
CASES={
    'earth-default':('[earth]\nmap=day.png\n','earth'),
    'earth-stock-defaults':('[default]\nshade=30\ntwilight=6\ngrid=false\ngrid1=6\ngrid2=15\nrandom_origin=true\nrandom_target=true\n[earth]\nmap=day.png\n','earth'),
    'earth-dot':('[earth]\nmap=day.png\ncolor=0xE931A6\n','earth'),
    'earth-inherited':('[default]\ncolor=0xE931A6\n[earth]\nmap=day.png\n','earth'),
    'earth-override':('[default]\ncolor=0x25B95D\n[earth]\nmap=day.png\ncolor=0xE931A6\n','earth'),
    'moon-default':('[moon]\nmap=day.png\n','moon'),
    'moon-dot':('[moon]\nmap=day.png\ncolor=0x91E9A6\n','moon'),
}

def run(exe,args,root):
    p=subprocess.run([exe,*args],cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if p.returncode:
        raise ValueError(f"{args}: {p.stderr.decode(errors='replace')}")
    return p.stdout

def digest(data):
    pixels=rgba_or_rgb_pixels(data)
    if len(pixels)!=320*240*3:
        raise ValueError('unexpected image dimensions')
    return sha256(pixels).hexdigest()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path,nargs='?')
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--capture-original',action='store_true')
    args=parser.parse_args()
    if args.capture_original and (args.renderer or not args.oracle):
        parser.error('capture independent original without candidate')
    if not args.capture_original and not args.renderer:
        parser.error('candidate required')
    renderer=args.renderer.resolve(strict=True) if args.renderer else None
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    expected={} if args.capture_original else json.loads(RECEIPT.read_text())['expected']
    results={}
    with TemporaryDirectory(prefix='xp-primary-point-color-') as tmp:
        root=Path(tmp)
        write_rgb(root/'day.png',64,32,lambda x,y:(x*3,y*6,39))
        (root/'empty-stars').write_text('# no stars\n')
        (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        for name,(conf,body) in CASES.items():
            (root/'scene.conf').write_text(conf)
            flags=['-body',body,*ARGS]
            if oracle:
                path=root/'original.png'
                run(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output',path,*flags],root)
                actual=digest(path.read_bytes())
                if name in expected and actual!=expected[name]:
                    raise ValueError(f'{name}: independent oracle drift')
            else: actual=expected[name]
            results[name]=actual
            if renderer:
                scene=root/f'{name}.toml'
                # Import at a visible scale where changing dot color would not
                # affect the map. Then reframe that same authored document to
                # a subpixel body; this catches the old silent importer loss.
                visible=flags.copy()
                visible[visible.index('-radius')+1]='20'
                run(renderer,['--import-legacy','scene.conf','--write',scene.name,'--',*visible],root)
                import re
                text,count=re.subn(r'(?m)^radius_percent = [^\n]+$', 'radius_percent = 0.1',scene.read_text())
                if count!=1: raise ValueError('unique radius not found')
                scene.write_text(text)
                if '[maps]' not in text: raise ValueError('expected top-level maps shorthand')
                got=digest(run(renderer,['--scene',scene,'--output','-'],root))
                if got!=actual: raise ValueError(f'{name}: {got} differs from original {actual}')
            print(name,actual,flush=True)
    if args.capture_original: print(json.dumps(results,indent=2))
    if results['earth-stock-defaults']!=results['earth-default']:
        raise ValueError('stock defaults are not inert')
    if results['earth-default']==results['earth-dot'] or results['moon-default']==results['moon-dot']:
        raise ValueError('dot control is inert')
    return 0
if __name__=='__main__': raise SystemExit(main())
