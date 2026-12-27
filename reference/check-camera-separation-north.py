#!/usr/bin/env python3
"""Independent original 1.6.2 oracle for zero separation and true secondary-body north alignment."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels as rgb, write_rgb

RECEIPT = Path(__file__).with_name('receipts') / 'camera-separation-north-1.6.2.json'
BASE = ['-target','earth','-date','20261204.030200','-geometry','180x120','-starfreq','0']
GEOGRAPHIC = ['-latitude','13','-longitude','25']

def cases():
    # Near-zero controls distinguish the exact original sign convention;
    # the light-time pairs exercise the original true-position north reference.
    base=GEOGRAPHIC+['-range','1000','-north','separation']
    for other, angle in [('sun','0'),('sun','0.001'),('moon','-10'),('mars','30'),('mercury','-179.99')]:
        flags=base+['-separation',f'{other}:{angle}']
        name=f'{other}-{angle}'
        yield f'{name}-geometric',flags
        yield f'{name}-retarded',flags+['-light_time']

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
    with TemporaryDirectory(prefix='xp-separation-north-') as name:
        root=Path(name)
        write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
        (root/'empty-stars').write_text('# no stars\n')
        (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\n[moon]\nmap=none\n')
        if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
            raise ValueError('expected independent Xplanet 1.6.2 binary')
        for name,flags in cases():
            common=BASE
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
            command(renderer,['--import-legacy','scene.conf','--write',scene,'--',*common,
                              *[flag for flag in flags if flag!='-light_time']],root)
            # The existing importer deliberately leaves -light_time to authored TOML.
            if '-light_time' in flags:
                path=root/scene
                path.write_text(path.read_text().replace('[camera]','[camera]\nlight_time=true'))
            if not json.loads(command(renderer,['--validate','--scene',scene],root))['valid']:
                raise ValueError(f'{name}: invalid imported scene')
            candidate=rgb(command(renderer,['--scene',scene,'--output','-'],root))
            if (original is not None and candidate!=original) or hashlib.sha256(candidate).hexdigest()!=digest:
                raise ValueError(f'{name}: decoded RGB differs from original')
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
    print(len(results),'exact separation-north witnesses (no tolerance)',flush=True)
    return 0


if __name__=='__main__':
    raise SystemExit(main())
