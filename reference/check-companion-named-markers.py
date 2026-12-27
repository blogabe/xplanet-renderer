#!/usr/bin/env python3
"""Independent 1.6.2 oracle for primary and globe companion named-body marker positions."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT=Path(__file__).with_name('receipts')/'companion-named-markers-1.6.2.json'
BASE='[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
MARKER='marker_file=names\n'
ARGS=['-date','20040105.124000','-north','orbit','-radius','20','-origin','mars','-geometry','960x540','-starfreq','0','-target','moon']
def cases():
    yield 'bare',BASE,ARGS
    yield 'primary',BASE+MARKER,ARGS
    yield 'companion',BASE.replace('[moon]',MARKER+'[moon]'),ARGS
    yield 'combined',BASE.replace('[moon]',MARKER+'[moon]')+MARKER,ARGS
    yield 'same-body',BASE.replace('[moon]','marker_file=same-body\n[moon]'),ARGS
    yield 'light-bare',BASE,ARGS+['-light_time']
    yield 'light-primary',BASE+MARKER,ARGS+['-light_time']
    yield 'light-companion',BASE.replace('[moon]',MARKER+'[moon]'),ARGS+['-light_time']


def main():
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('renderer',type=Path,nargs='?'); p.add_argument('--oracle',type=Path); p.add_argument('--capture-original',action='store_true'); a=p.parse_args()
    if a.capture_original and (not a.oracle or a.renderer): p.error('capture original alone')
    if not a.capture_original and not a.renderer: p.error('candidate required')
    old=a.oracle.resolve(strict=True) if a.oracle else None; new=a.renderer.resolve(strict=True) if a.renderer else None
    expected={} if a.capture_original else json.loads(RECEIPT.read_text())['expected']; observed={}
    with TemporaryDirectory(prefix='xp-companion-named-') as tmp:
        root=Path(tmp); write_rgb(root/'pin.png',5,5,lambda x,y:(128,128,128)); write_rgb(root/'other.png',5,5,lambda x,y:(64,192,128)); (root/'names').write_text(''.join(f'position={body} image=pin.png\n' for body in ['sun','mercury','venus','mars','jupiter','saturn','uranus','neptune'])); (root/'same-body').write_text(''.join(f'{lat} {lon} position=earth image=other.png\n' for lat in (-55,-25,25,55) for lon in range(0,360,45))); (root/'empty-stars').write_text('# no stars\n'); (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        def run(exe,args):
            c=subprocess.run([str(exe),*map(str,args)],cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=90)
            if c.returncode: raise ValueError(f'{args}: {c.stderr.decode(errors="replace")}')
            return c.stdout
        if old and 'Xplanet 1.6.2' not in run(old,['-version']).decode(errors='replace'): raise ValueError('expected independent 1.6.2 oracle')
        for name,conf,flags in cases():
            (root/'scene.conf').write_text(conf)
            if old:
                run(old,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output','original.png',*flags]); original=hashlib.sha256(rgba_or_rgb_pixels((root/'original.png').read_bytes())).hexdigest()
                if name in expected and original!=expected[name]: raise ValueError(f'{name}: independent oracle drift')
            else: original=expected[name]
            observed[name]=original
            if new:
                scene=root/'scene.toml'; scene.unlink(missing_ok=True); run(new,['--import-legacy','scene.conf','--write',scene.name,'--',*[f for f in flags if f!='-light_time']]); scene.write_text(scene.read_text().replace('[camera]','[camera]\nlight_time=true')) if '-light_time' in flags else None; report=json.loads(run(new,['--validate','--scene',scene])); assert report['valid']; candidate=hashlib.sha256(rgba_or_rgb_pixels(run(new,['--scene',scene,'--output','-']))).hexdigest()
                if candidate!=original: raise ValueError(f'{name}: authored {candidate} differs from original {original}')
            print(name,original,flush=True)
    for control_a,control_b in [('bare','primary'),('bare','companion'),('primary','combined'),('bare','same-body'),('light-bare','light-companion')]:
        if observed[control_a]==observed[control_b]: raise ValueError(f'inert independent control {control_a}/{control_b}')
    if a.capture_original: print(json.dumps({'expected':observed},indent=2))
    else: print(f'{len(observed)} exact original decoded-pixel controls')

if __name__=='__main__': main()
