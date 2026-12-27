#!/usr/bin/env python3
"""Independent original 1.6.2 oracle for named path north and separation controls."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels as rgb, write_rgb

RECEIPT = Path(__file__).with_name('receipts') / 'camera-path-1.6.2.json'
BASE = ['-target','earth','-date','20261204.030200','-geometry','180x120','-starfreq','0']
GEOGRAPHIC = ['-latitude','13','-longitude','25']
CENTERS = ['globe','ancient','azimuthal','bonne','equal_area','gnomonic',
           'hemisphere','icosagnomonic','mollweide','orthographic','polyconic','tsc']


def projection(name):
    return [] if name == 'globe' else ['-projection',name]


def cases():
    for body,relative in [('moon','sun'),('moon','earth'),('mars','sun')]:
        flags=['-origin',body]
        yield f'{body}-{relative}-base',flags,None
        yield f'{body}-{relative}-path',flags+['-north','path','-path_relative_to',relative],f'{body}-{relative}-base'
    for body,relative in [('earth','sun'),('moon','earth')]:
        yield f'aim-{body}-{relative}',['-target','path','-origin',body,'-path_relative_to',relative,'-fov','150'],None
    yield 'aim-moon-sun',['-target','path','-origin','moon','-path_relative_to','sun','-fov','150'],'aim-moon-earth'
    for projection_name in ['globe','rectangular','orthographic']:
        base=projection(projection_name)+GEOGRAPHIC+['-range','1000']
        yield projection_name+'-base',base,None
        for other, angle in [('sun','30'),('moon','-10')]:
            flags=base+['-separation',f'{other}:{angle}']
            yield f'{projection_name}-{other}-sep',flags,projection_name+'-base'
            yield f'{projection_name}-{other}-north',flags+['-north','separation'],None if projection_name=='rectangular' else f'{projection_name}-{other}-sep'


def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,
                          env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path)
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--capture-original',action='store_true')
    args=parser.parse_args(); renderer=args.renderer.resolve(strict=True)
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    if args.capture_original and oracle is None:
        parser.error('capture requires original oracle')
    expected={} if args.capture_original else json.loads(RECEIPT.read_text())['expected']
    results={}
    with TemporaryDirectory(prefix='xp-camera-controls-') as name:
        root=Path(name)
        write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
        (root/'empty-stars').write_text('# no stars\n')
        (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\n[moon]\nmap=none\n')
        if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
            raise ValueError('expected independent Xplanet 1.6.2 binary')
        for name,flags,control in cases():
            common=BASE[2:] if '-target' in flags else BASE
            original=None
            if oracle:
                command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars',
                                '-num_times','1','-output','original.png',*common,*flags],root)
                original=rgb((root/'original.png').read_bytes())
                digest=hashlib.sha256(original).hexdigest()
                if name in expected and digest!=expected[name]:
                    raise ValueError(f'{name}: independent oracle drift')
            else:
                digest=expected[name]
            scene=f'{name}.toml'
            command(renderer,['--import-legacy','scene.conf','--write',scene,'--',*common,*flags],root)
            if not json.loads(command(renderer,['--validate','--scene',scene],root))['valid']:
                raise ValueError(f'{name}: invalid imported scene')
            candidate=rgb(command(renderer,['--scene',scene,'--output','-'],root))
            if (original is not None and candidate!=original) or hashlib.sha256(candidate).hexdigest()!=digest:
                raise ValueError(f'{name}: decoded RGB differs from original')
            if control and digest==results[control]:
                raise ValueError(f'{name}: inert control')
            results[name]=digest
            print(f'{name}: exact {digest}',flush=True)
    if args.capture_original:
        if RECEIPT.exists():
            raise ValueError('refusing to overwrite pinned oracle receipt')
        RECEIPT.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, 180x120 decoded RGB',
                                       'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21',
                                       'expected':results},indent=2)+'\n')
    elif results!=expected:
        raise ValueError('receipt case set changed')
    print(len(results),'exact camera witnesses (no tolerance)',flush=True)
    return 0


if __name__=='__main__':
    raise SystemExit(main())
