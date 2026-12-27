#!/usr/bin/env python3
"""Independent 1.6.2 oracle for sky marker coordinates, icons and target independence."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels
from fixture_png import write_rgb

RECEIPT = Path(__file__).with_name('receipts') / 'sky-markers-1.6.2.json'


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
    with TemporaryDirectory(prefix='xp-sky-markers-') as tmp:
        root = Path(tmp)
        (root/'empty-stars').write_text('# no stars\n')
        (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        write_rgb(root/'pin.png',5,5,lambda x,y:(255,x*19,y*23))
        write_rgb(root/'other.png',5,5,lambda x,y:(x*19,255,y*23))
        (root/'sky').write_text(''.join(f'{d} {ra}.0 image=pin.png\n' for d in range(-60,61,15) for ra in range(24)))
        (root/'pixel').write_text('30 40 image=other.png position=absolute\n100 150 image=pin.png position=absolute\n')
        (root/'ground').write_text('25 15 image=pin.png\n-25 -15 image=other.png\n')
        def run(exe, flags):
            out = subprocess.run([str(exe),*map(str,flags)],cwd=root, capture_output=True, timeout=90, env={**os.environ,'HOME':str(root),'TZ':'UTC'})
            if out.returncode:
                raise ValueError(f'{flags}: {out.stderr.decode(errors="replace")}')
            return out.stdout
        common = ['-date','20260621.000000','-target','earth','-latitude','0','-longitude','0','-geometry','960x540','-starfreq','0']
        globe = ['-range','10','-fov','65']
        base='[earth]\nmap=none\ncolor={80,100,120}\n'
        cases=[
            ('bare',globe,None,[],[]),
            ('sky',globe,None,['sky'],[]),
            ('pixel',globe,None,['pixel'],[]),
            ('combined',globe,None,['sky','pixel'],[]),
            ('ground',globe,'ground',[],[]),
            ('ground-and-sky',globe,'ground',['sky'],[]),
            ('rotated',globe,None,['sky'],['-rotate','45']),
            ('rotated-bare',globe,None,[],['-rotate','45']),
        ]
        if oracle and 'Xplanet 1.6.2' not in run(oracle,['-version']).decode(errors='replace'):
            raise ValueError('expected independent 1.6.2 oracle')
        for name, projection, ground_file, sky_file, options in cases:
            (root/'scene.conf').write_text(base+(f'marker_file={ground_file}\n' if ground_file else ''))
            flags=common+projection+options+[word for f in sky_file for word in ('-marker_file',f)]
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
        for positive, control in [('ground','bare'),('sky','bare'),('pixel','bare'),('combined','sky'),('ground-and-sky','ground'),('rotated','rotated-bare')]:
            if observed[positive]==observed[control]: raise ValueError(f'{positive}: inert original control')
    if args.capture_original: print(json.dumps({'expected':observed},indent=2))
    else: print(f'{len(observed)} exact original decoded-pixel controls')

if __name__=='__main__': main()
