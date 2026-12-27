#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise the strict importer against independently rendered 1.6.2 fixtures.

Normal verification is entirely offline. --capture-original is deliberately
separate from candidate execution and prints a prospective receipt to stdout.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / 'receipts' / 'importer-original-1.6.2.json'
DATE = '20261204.030200'
FONT_SHA = '16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af'
SOURCE_SHA = '104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21'
ENV = {**os.environ, 'TZ': 'UTC', 'LC_ALL': 'C'}


def digest(data):
    return sha256(data).hexdigest()


def run(exe, args, folder, success=True):
    p = subprocess.run([exe, *args], cwd=folder, env=ENV, capture_output=True, timeout=45)
    if success and p.returncode:
        raise ValueError(f'{args}: {p.stderr.decode(errors="replace")}')
    return p


def fingerprint(png, size):
    if struct.unpack_from('>II', png, 16) != size:
        raise ValueError('unexpected PNG dimensions')
    px = rgba_or_rgb_pixels(png)
    if len(px) != size[0] * size[1] * 3:
        raise ValueError('expected RGB8 decoded PNG')
    return digest(px)


def assets(folder):
    write_rgb(folder / 'day.png', 128, 64, lambda x, y: (2*x+y & 255, x+3*y & 255, 3*x+2*y & 255))
    write_rgb(folder / 'night.png', 128, 64, lambda x, y: (16, 30+y%20, 30))
    write_rgb(folder / 'pin.png', 5, 5, lambda x, y: (255, x*19, y*23))
    (folder / 'empty-stars').write_text('# intentionally empty\n', encoding='ascii')
    (folder / 'pins').write_text('55 35 image=pin.png\n-25 45 image=pin.png\n20 90 image=pin.png\n', encoding='ascii')
    (folder / 'arcs').write_text('18 20 61 46 color={55,83,254} thickness=4 spacing=2\n', encoding='ascii')
    (folder / 'satellites').mkdir()
    (folder / 'satellites' / 'iss.tle').write_text(
        'ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n'
        '2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n', encoding='ascii')
    (folder / 'satellites' / 'iss').write_text('25544 "" color={255,0,255} trail={ground,-5,10,2}\n', encoding='ascii')
    (folder / 'satellites' / 'sat-caption').write_text('25544 "ISS"\n', encoding='ascii')
    shutil.copyfile(folder / 'satellites' / 'iss.tle', folder / 'satellites' / 'sat-caption.tle')
    (folder / 'caption').write_text('0 0 "Marker" color=0xff0000 symbolsize=3\n', encoding='ascii')


def cases():
    base = '[earth]\nmap=day.png\n'
    yield 'earth-control', base, [], None, None, False
    yield 'target-shade', base+'shade=5\n', [], None, 'earth-control', False
    yield 'hidden-secondary-map', base+'[moon]\nmap=day.png\n', [], None, None, False
    yield 'hidden-inherited-shade', '[default]\nshade=5\n'+base, [], None, 'earth-control', False
    yield 'hidden-inherited-grid', '[default]\ngrid=true\n'+base, [], ('line 2:', 'grid', 'secondary'), 'earth-control', False
    yield 'hidden-inherited-marker', '[default]\nmarker_file=pins\n'+base, [], None, 'earth-control', False
    # Original applies a later default at the transition and at EOF. Use color
    # alone because it is representable for all bodies (including companions).
    solid='[earth]\nmap=none\n'
    yield 'ordered-color-early', '[default]\ncolor=0x9a6010\n'+solid, [], None, None, False
    yield 'ordered-color-eof', solid+'color=0x259060\n[default]\ncolor=0x9a6010\n', [], None, None, False
    yield 'ordered-color-transition', solid+'color=0x259060\n[default]\ncolor=0x9a6010\n[moon]\n', [], None, None, False
    yield 'ordered-color-override', '[default]\ncolor=0x9a6010\n'+solid+'color=0x259060\n', [], None, 'ordered-color-early', False
    for body in ('jupiter', 'saturn'):
        args = ['-body', body, '-latitude', '18', '-longitude', '35', '-projection', 'globe']
        conf = f'[{body}]\nmap=day.png\n'
        yield f'{body}-control', conf, args, None, None, False
        yield f'{body}-markers', conf+'marker_file=pins\n', args, None, f'{body}-control', False
        yield f'{body}-arcs', conf+'arc_file=arcs\n', args, None, f'{body}-control', False
    satargs = ['-projection','rectangular','-date','20040105.124000']
    yield 'satellite-control', base, satargs, None, None, False
    yield 'satellite-explicit-color', base+'satellite_file=iss\n', satargs, None, 'satellite-control', False
    labelargs=['-projection','rectangular','-date','20040105.122810']
    yield 'font-control', base, labelargs, None, None, True
    yield 'marker-font12', base+'marker_file=caption\n', labelargs+['-fontsize','12'], ('-fontsize',), 'font-control', True
    yield 'marker-font24', base+'marker_file=caption\n', labelargs+['-fontsize','24'], ('-fontsize',), 'marker-font12', True
    yield 'marker-font-body18', base+'marker_file=caption\nmarker_fontsize=18\n', labelargs+['-fontsize','24'], ('-fontsize',), 'marker-font24', True
    yield 'satellite-default-red', base+'satellite_file=sat-caption\n', labelargs+['-fontsize','12'], ('-fontsize',), 'font-control', True
    yield 'satellite-default-green', '[default]\nmarker_color={0,255,0}\n'+base+'satellite_file=sat-caption\n', labelargs+['-fontsize','12'], ('-fontsize',), 'satellite-default-red', True
    yield 'satellite-font24', '[default]\nmarker_color={0,255,0}\n'+base+'satellite_file=sat-caption\n', labelargs+['-fontsize','24'], ('-fontsize',), 'satellite-default-green', True
    observerargs=['-origin','moon','-label_body','moon','-labelpos','+5+5','-fontsize','12','-font','FreeMonoBold.ttf','-date_format','%Y-%m-%d','-projection','globe']
    yield 'observer-label', base, observerargs, ('-label_body',), None, True


def case_args(args):
    # Choose one occurrence for each argument; original and importer receive
    # exactly the same setting order and no duplicate aliases.
    opts = {'-body':'earth','-date':DATE,'-geometry':'320x256','-starfreq':'0',
            '-projection':'orthographic','-latitude':'13','-longitude':'25'}
    opts.update(zip(args[::2], args[1::2]))
    if opts.get('-origin'):
        del opts['-latitude']; del opts['-longitude']
    if opts.get('-projection') == 'rectangular':
        del opts['-latitude']; del opts['-longitude']
        opts['-geometry']='480x320'
    if opts['-projection'] == 'globe':
        del opts['-projection']
    return [item for pair in opts.items() for item in pair], tuple(int(x) for x in opts['-geometry'].split('x'))


def file_state(folder):
    return {str(p.relative_to(folder)): digest(p.read_bytes()) for p in folder.rglob('*') if p.is_file()}


def candidate(exe, folder, flags, size, refusal):
    before = file_state(folder)
    path = 'imported.toml'
    result=run(exe,['--import-legacy','scene.conf','--write',path,'--',*flags],folder,success=False)
    if refusal:
        err=result.stderr.decode(errors='replace')
        if result.returncode == 0 or result.stdout or not all(term in err for term in refusal) or file_state(folder) != before:
            raise ValueError(f'not a clean named refusal: rc={result.returncode} stderr={err!r}')
        return None
    if result.returncode:
        raise ValueError(result.stderr.decode(errors='replace'))
    after=file_state(folder)
    if set(after)-set(before) != {path} or any(after.get(k)!=v for k,v in before.items()):
        raise ValueError('importer unexpectedly modified input files')
    report=json.loads(run(exe,['--validate','--scene',path],folder).stdout)
    if report.get('valid') is not True:
        raise ValueError('imported scene failed validation')
    stdout=fingerprint(run(exe,['--scene',path,'--output','-'],folder).stdout,size)
    run(exe,['--scene',path,'--output','actual.png'],folder)
    if fingerprint((folder/'actual.png').read_bytes(),size)!=stdout:
        raise ValueError('file and stdout transports disagree')
    return stdout


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path,nargs='?')
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--capture-original',action='store_true')
    parser.add_argument('--font',type=Path,help='the pinned original FreeMonoBold.ttf (required for the separate text lane)')
    args=parser.parse_args()
    if args.capture_original and (not args.oracle or args.renderer):
        parser.error('capture requires only an independent --oracle, not a candidate')
    if not args.capture_original and not args.renderer:
        parser.error('offline verification requires renderer')
    exe=args.renderer.resolve(strict=True) if args.renderer else None
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    font=args.font.resolve(strict=True) if args.font else None
    if font and digest(font.read_bytes()) != FONT_SHA:
        parser.error('font does not match the pinned original')
    pinned={} if args.capture_original else json.loads(RECEIPT.read_text())['cases']
    receipts={}; errors=[]
    with TemporaryDirectory(prefix='xp-importer-original-') as tmp:
        root=Path(tmp)
        if oracle:
            version=run(oracle,['-version'],root).stdout.decode(errors='replace')
            if 'Xplanet 1.6.2' not in version or (font and 'FreeType' not in version):
                raise ValueError('the independent oracle is not qualified for these cases')
        features = set(json.loads(run(exe, ['--capabilities'], root).stdout).get('scene_features', [])) if exe else set()
        for name,conf,opts,refusal,control,text in cases():
            if text != bool(font):
                continue
            folder=root/name; folder.mkdir(); assets(folder)
            if font:
                (folder/'fonts').mkdir(); shutil.copyfile(font,folder/'fonts'/'FreeMonoBold.ttf')
            (folder/'scene.conf').write_text(conf,encoding='ascii')
            flags,size=case_args(opts)
            original_flags=['-searchdir','.', '-config','scene.conf','-num_times','1','-starmap','empty-stars',*flags]
            if font:
                if '-font' not in original_flags:
                    original_flags += ['-font','FreeMonoBold.ttf']
                original_flags=['fonts/FreeMonoBold.ttf' if a=='FreeMonoBold.ttf' else a for a in original_flags]
            receipt={'input_sha256':file_state(folder),'argv':original_flags,'size':list(size),'refusal':list(refusal or ()), 'different_from':control}
            if oracle:
                run(oracle,[*original_flags,'-output','original.png'],folder)
                receipt['original_rgb_sha256']=fingerprint((folder/'original.png').read_bytes(),size)
                (folder/'original.png').unlink()
            elif name in pinned:
                receipt['original_rgb_sha256']=pinned[name]['original_rgb_sha256']
            receipts[name]=receipt
            if not args.capture_original and receipt != pinned.get(name):
                errors.append(f'{name}: exact fixture/original receipt mismatch')
                continue
            if exe:
                try:
                    # Preserve the historical original receipt, including its
                    # former refusal. A renderer advertising scoped grids must
                    # now import and render that exact independently pinned case.
                    required_refusal = refusal
                    if name == 'hidden-inherited-grid' and 'system.body_grid.v1' in features:
                        required_refusal = None
                    if name == 'observer-label' and 'label.body' in features:
                        required_refusal = None
                    actual=candidate(exe,folder,flags,size,required_refusal)
                    if not required_refusal and actual != receipt['original_rgb_sha256']:
                        raise ValueError(f'decoded digest differs: {actual} expected {receipt["original_rgb_sha256"]}')
                    print(name, 'named refusal' if required_refusal else 'exact')
                except ValueError as e:
                    errors.append(f'{name}: {e}')
        for name,r in receipts.items():
            if r['different_from'] and r['original_rgb_sha256']==receipts[r['different_from']]['original_rgb_sha256']:
                errors.append(f'{name}: original fixture effect is inert')
        if not font:
            for name in ('ordered-color-eof', 'ordered-color-transition'):
                if receipts[name]['original_rgb_sha256'] != receipts['ordered-color-early']['original_rgb_sha256']:
                    errors.append(f'{name}: original default transition did not match early default')
            if receipts['hidden-secondary-map']['original_rgb_sha256'] != receipts['earth-control']['original_rgb_sha256']:
                errors.append('hidden secondary fixture is not invisible')
        if args.capture_original:
            if errors:
                raise ValueError('\n'.join(errors))
            print(json.dumps({'schema':1,'original_source_sha256':SOURCE_SHA,'original_binary_sha256':digest(oracle.read_bytes()),'original_platform':platform.system()+' '+platform.machine(),'original_version':version,'cases':receipts},indent=2))
        else:
            for e in errors:
                print(e)
            expected={name for name,_,_,_,_,text in cases() if text==bool(font)}
            if receipts.keys()!=expected:
                raise ValueError('fixture coverage changed')
            print(f'{len(receipts)-len(errors)}/{len(receipts)} cases accepted (text lane={bool(font)})')
    return int(bool(errors))


if __name__=='__main__':
    raise SystemExit(main())
