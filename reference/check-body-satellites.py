#!/usr/bin/env python3
"""Independent 1.6.2 oracle for inherited and companion Earth satellite selectors."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT=Path(__file__).with_name('receipts')/'body-satellites-1.6.2.json'
BASE='[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
SAT='satellite_file=iss\n'
ARGS=['-date','20040105.124000','-north','orbit','-radius','20','-origin','mars','-geometry','960x540','-starfreq','0']
FLAT=['-date','20040105.124000','-geometry','960x540','-projection','rectangular','-starfreq','0']
TLE="""ISS (ZARYA)
1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701
2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643
"""
def cases():
    yield 'bare',BASE,ARGS
    yield 'primary',BASE.replace('[moon]',SAT+'[moon]'),ARGS
    yield 'inherited',BASE.replace('[earth]',SAT+'[earth]'),ARGS
    yield 'flat-bare',BASE,FLAT
    yield 'flat-primary',BASE.replace('[moon]',SAT+'[moon]'),FLAT
    yield 'companion-bare',BASE,ARGS+['-target','moon']
    yield 'companion',BASE.replace('[moon]',SAT+'[moon]'),ARGS+['-target','moon']
    yield 'companion-inherited',BASE.replace('[earth]',SAT+'[earth]'),ARGS+['-target','moon']
    yield 'flat-companion-bare',BASE,FLAT+['-target','moon']
    yield 'flat-companion',BASE.replace('[moon]',SAT+'[moon]'),FLAT+['-target','moon']


def main():
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('renderer',type=Path,nargs='?'); p.add_argument('--oracle',type=Path); p.add_argument('--capture-original',action='store_true'); a=p.parse_args()
    if a.capture_original and (not a.oracle or a.renderer): p.error('capture original alone')
    if not a.capture_original and not a.renderer: p.error('candidate required')
    old=a.oracle.resolve(strict=True) if a.oracle else None; new=a.renderer.resolve(strict=True) if a.renderer else None
    expected={} if a.capture_original else json.loads(RECEIPT.read_text())['expected']; observed={}
    with TemporaryDirectory(prefix='xp-body-satellites-') as tmp:
        root=Path(tmp); (root/'satellites').mkdir(); (root/'satellites/iss.tle').write_text(TLE); (root/'satellites/iss').write_text('25544 "" color={255,0,255} thickness=3 trail={ground,-30,10,2} circle=-15\n'); (root/'empty-stars').write_text('# no stars\n'); (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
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
                scene=root/'scene.toml'; scene.unlink(missing_ok=True); run(new,['--import-legacy','scene.conf','--write',scene.name,'--',*flags]); report=json.loads(run(new,['--validate','--scene',scene])); assert report['valid']; candidate=hashlib.sha256(rgba_or_rgb_pixels(run(new,['--scene',scene,'--output','-']))).hexdigest()
                if candidate!=original: raise ValueError(f'{name}: authored {candidate} differs from original {original}')
            print(name,original,flush=True)
    for equal_a,equal_b in [('primary','inherited'),('companion','companion-inherited'),('flat-companion-bare','flat-companion')]:
        if observed[equal_a]!=observed[equal_b]: raise ValueError(f'negative control differs: {equal_a}/{equal_b}')
    for control_a,control_b in [('bare','primary'),('flat-bare','flat-primary'),('companion-bare','companion')]:
        if observed[control_a]==observed[control_b]: raise ValueError(f'inert independent control {control_a}/{control_b}')
    if a.capture_original: print(json.dumps({'expected':observed},indent=2))
    else: print(f'{len(observed)} exact original decoded-pixel controls')

if __name__=='__main__': main()
