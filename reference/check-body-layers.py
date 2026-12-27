#!/usr/bin/env python3
"""Independent 1.6.2 body-scoped ground annotation witnesses (no fonts)."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import shutil
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT = Path(__file__).with_name("receipts") / "body-layers-1.6.2.json"
ARGS = ['-date','20030827.000000','-north','orbit','-radius','20',
        '-origin','mars','-geometry','960x540','-starfreq','0']
BASE = '[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
CASES = {
    'control': BASE,
    'primary-markers': BASE.replace('[moon]', 'marker_file=pins\n[moon]'),
    'primary-arcs': BASE.replace('[moon]', 'arc_file=arcs\n[moon]'),
    'companion-markers': BASE + 'marker_file=pins\n',
    'companion-arcs': BASE + 'arc_file=arcs\n',
    'inherited': BASE.replace('[earth]','marker_file=pins\narc_file=arcs\n[earth]'),
    'ordered-inherited-local': BASE.replace('[earth]','marker_file=pins\narc_file=arcs\n[earth]') + 'marker_file=other-pins\narc_file=other-arcs\n',
}

def command(executable,args,root,good=True):
    run=subprocess.run([executable,*args], cwd=root,
                       env={**os.environ,'HOME':str(root),'TZ':'UTC'},
                       capture_output=True, timeout=90)
    if good and run.returncode:
        raise ValueError(f"{args}: {run.stderr.decode(errors='replace')}")
    return run

def digest(data):
    pixels=rgba_or_rgb_pixels(data)
    if len(pixels)!=960*540*3:
        raise ValueError("unexpected RGB dimensions")
    return sha256(pixels).hexdigest()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path,nargs='?')
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--capture-original',action='store_true')
    parser.add_argument('--font',type=Path,help='pinned stock FreeMonoBold.ttf; optional matching FreeType 2.15.0 text lane')
    args=parser.parse_args()
    if args.capture_original and (args.renderer or not args.oracle):
        parser.error('capture original alone')
    if not args.capture_original and not args.renderer:
        parser.error('renderer is required for verification')
    exe=args.renderer.resolve(strict=True) if args.renderer else None
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    font=args.font.resolve(strict=True) if args.font else None
    if font and sha256(font.read_bytes()).hexdigest() != '16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af':
        raise ValueError('font differs from pinned original')
    receipt_field='text_expected' if font else 'expected'
    expected={} if args.capture_original else json.loads(RECEIPT.read_text())[receipt_field]
    cases=CASES if not font else {
        'control': BASE,
        'primary': BASE.replace('[moon]','marker_file=captions\n[moon]'),
        'companion': BASE+'marker_file=captions\n',
        'inherited': BASE.replace('[earth]','marker_file=captions\n[earth]'),
    }
    if oracle:
        version=command(oracle,['-version'],Path.cwd()).stdout.decode(errors='replace')
        if 'Xplanet 1.6.2' not in version or (font and 'FreeType (version 2.15.0)' not in version):
            raise ValueError('independent original oracle is not qualified for this lane')

    results={}
    with TemporaryDirectory(prefix='xp-body-layers-') as tmp:
        root=Path(tmp)
        (root/'empty-stars').write_text('# no stars\n')
        write_rgb(root/'pin.png',5,5,lambda x,y:(255,x*19,y*23))
        write_rgb(root/'other.png',5,5,lambda x,y:(x*19,255,y*23))
        for filename,image,delta in [('pins','pin.png',0),('other-pins','other.png',10)]:
            (root/filename).write_text(''.join(f'{lat} {lon+delta} image={image}\n'
                    for lat in (-55,-25,25,55) for lon in range(0,360,45)))
        for filename,delta,color in [('arcs',0,'{55,83,254}'),('other-arcs',10,'{255,182,55}')]:
            (root/filename).write_text(''.join(f'18 {lon+delta} 61 {lon+30+delta} color={color} thickness=4 spacing=2\n'
                    for lon in range(0,360,45)))
        if font:
            (root/'fonts').mkdir()
            shutil.copyfile(font,root/'fonts/FreeMonoBold.ttf')
            (root/'captions').write_text(''.join(f'{lat} {lon} "M{lat:+03d}/{lon:03d}" fontsize=12 font=FreeMonoBold.ttf color=0xff5500 symbolsize=3\n' for lat in (-22,22) for lon in range(0,360,90)))
        for name,conf in cases.items():
            (root/'scene.conf').write_text(conf)
            if oracle:
                output=root/'original.png'
                command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output',output,*ARGS],root)
                actual=digest(output.read_bytes())
                if name in expected and actual!=expected[name]:
                    raise ValueError(f'{name}: independent oracle drift')
            else:
                actual=expected[name]
            results[name]=actual
            if exe:
                authored=root/f'{name}.toml'
                command(exe,['--import-legacy','scene.conf','--write',authored.name,'--',*ARGS],root)
                if name.startswith('inherited') or name=='ordered-inherited-local':
                    if '[system.defaults.layers]' not in authored.read_text():
                        raise ValueError('inherited settings were not retained as shared prefix')
                report=json.loads(command(exe,['--validate','--scene',authored],root).stdout)
                if not report.get('valid'): raise ValueError(f'{name}: native validation refused {report}')
                got=digest(command(exe,['--scene',authored,'--output','-'],root).stdout)
                if got!=actual: raise ValueError(f'{name}: authored {got} differs from original {actual}')
                if name in ('primary-markers','primary-arcs'):
                    field='markers' if name.endswith('markers') else 'arcs'
                    import re
                    text=authored.read_text()
                    text,count=re.subn(rf'(?m)^{field} = \[.*?\]\n','',text,count=1)
                    if count!=1: raise ValueError('target shorthand not emitted')
                    text+=f'\n[system.bodies.earth.layers]\n{field}=["{ "pins" if field=="markers" else "arcs" }"]\n'
                    direct=root/f'{name}-nested.toml'; direct.write_text(text)
                    if digest(command(exe,['--scene',direct,'--output','-'],root).stdout)!=actual:
                        raise ValueError('nested target layers differ from shorthand')

            print(name, actual,flush=True)
    for name in cases:
        if name!='control' and results[name]==results['control']:
            raise ValueError(f'{name}: inert positive control')
    if not font and results['inherited']==results['ordered-inherited-local']:
        raise ValueError('local extensions are inert')
    if args.capture_original:
        print(json.dumps(results,indent=2))
    return 0
if __name__=='__main__': raise SystemExit(main())
