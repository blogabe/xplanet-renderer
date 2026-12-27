#!/usr/bin/env python3
"""Independent 1.6.2 oracle for inherited, primary and companion grids."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT=Path(__file__).with_name('receipts')/'body-grid-1.6.2.json'
BASE='[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
GRID='grid=true\ngrid1=3\ngrid2=5\ngrid_color=12,230,90\n'
ARGS=['-date','20030827.000000','-north','orbit','-radius','20','-origin','mars','-geometry','960x540','-starfreq','0']
FLAT=['-date','20030827.000000','-geometry','960x540','-projection','orthographic','-latitude','13','-longitude','25','-starfreq','0']


def cases():
    yield 'bare',BASE,ARGS
    yield 'primary',BASE.replace('[moon]',GRID+'[moon]'),ARGS
    yield 'companion',BASE+GRID,ARGS
    yield 'inherited',BASE.replace('[earth]',GRID+'[earth]'),ARGS
    yield 'primary-off',BASE.replace('[earth]',GRID+'[earth]').replace('[moon]','grid=false\n[moon]'),ARGS
    yield 'companion-off',BASE.replace('[earth]',GRID+'[earth]')+'grid=false\n',ARGS
    yield 'companion-local-style',BASE.replace('[earth]',GRID+'[earth]')+'grid_color=255,0,180\ngrid2=9\n',ARGS
    yield 'disabled-inherited-density',BASE.replace('[earth]',GRID.replace('grid=true','grid=false')+'[earth]')+'grid=true\n',ARGS
    yield 'late-default',BASE+GRID+'[default]\n'+GRID.replace('grid_color=12,230,90','grid_color=20,50,240'),ARGS
    yield 'flat-bare',BASE,FLAT
    yield 'flat-inherited',BASE.replace('[earth]',GRID+'[earth]'),FLAT
    yield 'flat-companion-only',BASE+GRID,FLAT
    yield 'flat-primary-off',BASE.replace('[earth]',GRID+'[earth]').replace('[moon]','grid=false\n[moon]'),FLAT


def main():
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('renderer',type=Path,nargs='?'); p.add_argument('--oracle',type=Path); p.add_argument('--capture-original',action='store_true'); a=p.parse_args()
    if a.capture_original and (not a.oracle or a.renderer): p.error('capture original alone')
    if not a.capture_original and not a.renderer: p.error('candidate required')
    old=a.oracle.resolve(strict=True) if a.oracle else None; new=a.renderer.resolve(strict=True) if a.renderer else None
    expected={} if a.capture_original else json.loads(RECEIPT.read_text())['expected']; observed={}
    with TemporaryDirectory(prefix='xp-body-grid-') as tmp:
        root=Path(tmp); (root/'empty-stars').write_text('# no stars\n'); (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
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
    for equal_a,equal_b in [('companion','primary-off'),('primary','companion-off'),('companion','disabled-inherited-density'),('flat-bare','flat-companion-only'),('flat-bare','flat-primary-off')]:
        if observed[equal_a]!=observed[equal_b]: raise ValueError(f'negative control differs: {equal_a}/{equal_b}')
    for control_a,control_b in [('bare','primary'),('bare','companion'),('primary','inherited'),('companion','inherited'),('inherited','companion-local-style'),('inherited','late-default'),('flat-bare','flat-inherited')]:
        if observed[control_a]==observed[control_b]: raise ValueError(f'inert independent control {control_a}/{control_b}')
    if a.capture_original: print(json.dumps({'expected':observed},indent=2))
    else: print(f'{len(observed)} exact original decoded-pixel controls')

if __name__=='__main__': main()
