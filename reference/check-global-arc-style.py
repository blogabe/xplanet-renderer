#!/usr/bin/env python3
"""Independent 1.6.2 oracle for bounded global arc spacing and sky thickness."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT = Path(__file__).with_name('receipts') / 'global-arc-style-1.6.2.json'


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('renderer', type=Path, nargs='?')
    p.add_argument('--oracle', type=Path)
    p.add_argument('--capture-original', action='store_true')
    args = p.parse_args()
    if args.capture_original and (args.renderer or not args.oracle):
        p.error('capture original alone')
    if not args.capture_original and not args.renderer:
        p.error('candidate required')
    renderer = args.renderer.resolve(strict=True) if args.renderer else None
    oracle = args.oracle.resolve(strict=True) if args.oracle else None
    expected = {} if args.capture_original else json.loads(RECEIPT.read_text())['expected']
    observed = {}
    with TemporaryDirectory(prefix='xp-global-arc-style-') as tmp:
        root = Path(tmp)
        (root/'empty-stars').write_text('# no stars\n')
        (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        sky = ''.join(f'{d} {ra}.0 {d+10} {ra}.7 color=0xff00ff\n' for d in range(-60,61,15) for ra in range(24))
        ground = ''.join(f'{d} {lng} {d+23} {lng+40} color=0x44ccff\n' for d in range(-55,55,18) for lng in range(-160,160,40))
        (root/'ground').write_text(ground)
        (root/'sky').write_text(sky)
        (root/'ground-row').write_text(ground.replace('\n',' spacing=2 thickness=3\n'))
        (root/'sky-row').write_text(sky.replace('\n',' spacing=2 thickness=3\n'))
        def run(exe, flags):
            out = subprocess.run([str(exe),*map(str,flags)],cwd=root, capture_output=True, timeout=90, env={**os.environ,'HOME':str(root),'TZ':'UTC'})
            if out.returncode:
                raise ValueError(f'{flags}: {out.stderr.decode(errors="replace")}')
            return out.stdout
        common = ['-date','20260621.000000','-target','earth','-latitude','0','-longitude','0','-geometry','960x540','-starfreq','0']
        globe = ['-range','10','-fov','65']
        flat = ['-projection','rectangular']
        base='[earth]\nmap=none\ncolor={80,100,120}\n'
        cases=[
            ('bare',globe,None,None,[]),
            ('ground',globe,'ground',None,[]),
            ('ground-spacing',globe,'ground',None,['-arc_spacing','2']),
            ('ground-global-thickness-neutral',globe,'ground',None,['-arc_thickness','3']),
            ('sky',globe,None,'sky',[]),
            ('sky-spacing',globe,None,'sky',['-arc_spacing','2']),
            ('sky-thick',globe,None,'sky',['-arc_thickness','3']),
            ('combined',globe,'ground','sky',['-arc_spacing','2','-arc_thickness','3']),
            ('row-override',globe,'ground-row','sky-row',['-arc_spacing','4','-arc_thickness','7']),
            ('row-override-control',globe,'ground-row','sky-row',['-arc_spacing','2','-arc_thickness','3']),
            ('flat-bare',flat,None,None,[]),
            ('flat-ground',flat,'ground',None,[]),
            ('flat-spacing',flat,'ground',None,['-arc_spacing','2']),
        ]
        if oracle and 'Xplanet 1.6.2' not in run(oracle,['-version']).decode(errors='replace'):
            raise ValueError('expected independent 1.6.2 oracle')
        for name, projection, ground_file, sky_file, options in cases:
            (root/'scene.conf').write_text(base+(f'arc_file={ground_file}\n' if ground_file else ''))
            flags=common+projection+options+(['-arc_file',sky_file] if sky_file else [])
            if oracle:
                run(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output','original.png',*flags])
                original=hashlib.sha256(rgba_or_rgb_pixels((root/'original.png').read_bytes())).hexdigest()
                if name in expected and original!=expected[name]: raise ValueError(f'{name}: independent oracle drift')
            else: original=expected[name]
            observed[name]=original
            if renderer:
                scene=root/'scene.toml'
                scene.unlink(missing_ok=True)
                run(renderer,['--import-legacy','scene.conf','--write',scene.name,'--',*flags])
                report=json.loads(run(renderer,['--validate','--scene',scene]))
                if not report.get('valid'): raise ValueError(f'{name}: authored validate refused')
                got=hashlib.sha256(rgba_or_rgb_pixels(run(renderer,['--scene',scene,'--output','-']))).hexdigest()
                if got!=original: raise ValueError(f'{name}: authored {got} differs from original {original}')
            print(name,original,flush=True)
        if observed['ground']!=observed['ground-global-thickness-neutral'] or observed['row-override']!=observed['row-override-control']:
            raise ValueError('original scoped thickness or row override changed')
        for positive, control in [('ground','bare'),('ground-spacing','ground'),('sky','bare'),('sky-thick','sky'),('flat-ground','flat-bare'),('flat-spacing','flat-ground')]:
            if observed[positive]==observed[control]: raise ValueError(f'{positive}: inert original control')
    if args.capture_original: print(json.dumps({'expected':observed},indent=2))
    else: print(f'{len(observed)} exact original decoded-pixel controls')

if __name__=='__main__': main()
