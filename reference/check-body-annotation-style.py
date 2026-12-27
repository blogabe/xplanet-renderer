#!/usr/bin/env python3
"""Independent 1.6.2 body annotation styling and radius threshold witnesses."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT=Path(__file__).with_name('receipts')/'body-annotation-style-1.6.2.json'
ARGS=['-date','20030827.000000','-north','orbit','-radius','20',
      '-origin','mars','-geometry','960x540','-starfreq','0']
FLAT=['-date','20030827.000000','-geometry','960x540','-projection','orthographic',
      '-latitude','13','-longitude','25','-starfreq','0']
BASE='[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
FILES='marker_file=pins\narc_file=arcs\n'
STYLES='marker_color={0,180,255}\narc_color={255,150,15}\narc_thickness=3\n'
OVERRIDE='marker_color={255,11,220}\narc_color={10,200,40}\narc_thickness=5\n'
LAYERS=BASE.replace('[moon]',FILES+'[moon]')+FILES

def cases(text):
    if not text:
        yield 'control',BASE,ARGS
        yield 'layers',LAYERS,ARGS
        yield 'primary-style',LAYERS.replace('[moon]',STYLES+'[moon]'),ARGS
        yield 'companion-style',LAYERS+STYLES,ARGS
        yield 'inherited',LAYERS.replace('[earth]',STYLES+'[earth]'),ARGS
        yield 'local-override',LAYERS.replace('[earth]',STYLES+'[earth]')+OVERRIDE,ARGS
        yield 'hidden-primary',LAYERS.replace('[moon]','min_radius_for_markers=1000\n[moon]'),ARGS
        yield 'hidden-companion',LAYERS+'min_radius_for_markers=1000\n',ARGS
        yield 'hidden-both',LAYERS.replace('[earth]','min_radius_for_markers=1000\n[earth]'),ARGS
        yield 'zero-override',LAYERS.replace('[earth]','min_radius_for_markers=1000\n[earth]')+'min_radius_for_markers=0\n',ARGS
        yield 'flat-threshold-control',LAYERS,FLAT
        yield 'flat-threshold-high',LAYERS.replace('[earth]','min_radius_for_markers=1000\n[earth]'),FLAT
        yield 'late-default',LAYERS.replace('[moon]',STYLES+'[moon]')+OVERRIDE+'[default]\nmagnify=18\n'+STYLES+'[moon]\nmagnify=40\n',ARGS
        yield 'orbit-thin',BASE+'draw_orbit=true\norbit={-.1,.1,2}\n',ARGS
        yield 'orbit-thick',BASE+'draw_orbit=true\norbit={-.1,.1,2}\narc_thickness=5\n',ARGS
    else:
        cap='marker_file=captions\n'
        shared=BASE.replace('[moon]',cap+'[moon]')+cap
        font='marker_font=body.ttf\nmarker_fontsize=16\n'+STYLES
        yield 'text-control',BASE,ARGS
        yield 'text-layers',shared,ARGS
        yield 'text-primary',shared.replace('[moon]',font+'[moon]'),ARGS
        yield 'text-companion',shared+font,ARGS
        yield 'text-inherited',shared.replace('[earth]',font+'[earth]'),ARGS
        yield 'text-row-override',shared.replace('[moon]',font+'[moon]').replace('marker_file=captions','marker_file=explicit',1)+font,ARGS
        primary_args=[('10' if i>0 and ARGS[i-1]=='-radius' else item) for i,item in enumerate(ARGS)]
        yield 'body-label-primary-control',BASE,primary_args
        yield 'body-label-primary',BASE.replace('[moon]','min_radius_for_label=0\nmax_radius_for_label=1000\ntext_color={66,244,99}\n[moon]'),primary_args
        yield 'body-label-companion',BASE+'min_radius_for_label=0\nmax_radius_for_label=1000\ntext_color={66,244,99}\n',ARGS
        yield 'body-label-disabled',BASE.replace('[earth]','min_radius_for_label=0\nmax_radius_for_label=1000\ntext_color={66,244,99}\n[earth]')+'max_radius_for_label=0\n',ARGS

def command(executable,args,root):
    run=subprocess.run([executable,*args],cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=90)
    if run.returncode:
        raise ValueError(f"{args}: {run.stderr.decode(errors='replace')}")
    return run.stdout

def digest(data):
    pixels=rgba_or_rgb_pixels(data)
    if len(pixels)!=960*540*3:
        raise ValueError("unexpected RGB dimensions")
    return sha256(pixels).hexdigest()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path,nargs='?')
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--font',type=Path)
    parser.add_argument('--capture-original',action='store_true')
    args=parser.parse_args()
    if args.capture_original and (args.renderer or not args.oracle):
        parser.error('capture independent original without candidate')
    if not args.capture_original and not args.renderer:
        parser.error('candidate required')
    renderer=args.renderer.resolve(strict=True) if args.renderer else None
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    font=args.font.resolve(strict=True) if args.font else None
    if font and sha256(font.read_bytes()).hexdigest()!='16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af':
        raise ValueError('wrong stock font')
    if oracle:
        version=command(oracle,['-version'],Path.cwd()).decode(errors='replace')
        if 'Xplanet 1.6.2' not in version or (font and 'FreeType (version 2.15.0)' not in version):
            raise ValueError('independent original oracle not qualified for this lane')
    expected={} if args.capture_original else json.loads(RECEIPT.read_text())['text_expected' if font else 'expected']
    result={}
    with TemporaryDirectory(prefix='xp-annotation-style-') as tmp:
        root=Path(tmp)
        (root/'empty-stars').write_text('# no stars\n')
        (root/'pins').write_text(''.join(f'{lat} {lon} symbolsize=3\n' for lat in (-55,-25,25,55) for lon in range(0,360,45)))
        (root/'arcs').write_text(''.join(f'18 {lon} 61 {lon+30} spacing=2\n' for lon in range(0,360,45)))
        (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        if font:
            (root/'fonts').mkdir()
            for filename in ['FreeMonoBold.ttf','body.ttf']:
                shutil.copyfile(font,root/'fonts'/filename)
            (root/'captions').write_text(''.join(f'{lat} {lon} "M{lat:+03d}/{lon:03d}" symbolsize=3\n' for lat in (-22,22) for lon in range(0,360,90)))
            (root/'explicit').write_text(''.join(f'{lat} {lon} "M{lat:+03d}/{lon:03d}" symbolsize=3 color=0xff5500 font=FreeMonoBold.ttf fontsize=9\n' for lat in (-22,22) for lon in range(0,360,90)))
        for name,conf,flags in cases(bool(font)):
            (root/'scene.conf').write_text(conf)
            if oracle:
                path=root/'original.png'
                command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output',path,*flags],root)
                actual=digest(path.read_bytes())
                if name in expected and actual!=expected[name]: raise ValueError(f'{name}: independent oracle drift')
            else: actual=expected[name]
            result[name]=actual
            if renderer:
                scene=root/f'{name}.toml'
                command(renderer,['--import-legacy','scene.conf','--write',scene.name,'--',*flags],root)
                report=json.loads(command(renderer,['--validate','--scene',scene],root))
                if not report.get('valid'): raise ValueError(f'{name}: native validation refused {report}')
                got=digest(command(renderer,['--scene',scene,'--output','-'],root))
                if got!=actual: raise ValueError(f'{name}: authored {got} differs from original {actual}')
            print(name,actual,flush=True)
    if args.capture_original: print(json.dumps(result,indent=2))
    if not font:
        if result['hidden-both']!=result['control'] or result['zero-override']!=result['hidden-primary'] or result['flat-threshold-high']!=result['flat-threshold-control']:
            raise ValueError('original threshold controls do not establish expected behavior')
        for name in ['primary-style','companion-style','inherited','local-override','hidden-primary','hidden-companion']:
            if result[name]==result['layers']: raise ValueError(f'{name}: inert control')
        if result['orbit-thin']==result['orbit-thick']: raise ValueError('orbit thickness inert')
    else:
        for name in ['text-primary','text-companion','text-inherited','text-row-override']:
            if result[name]==result['text-layers']: raise ValueError(f'{name}: inert text styling')
        if result['body-label-primary']==result['body-label-primary-control'] or result['body-label-companion']==result['text-control']:
            raise ValueError('inert body label')
        if result['body-label-disabled']!=result['text-control']:
            raise ValueError('explicit max radius zero did not disable inherited label')
    return 0
if __name__=='__main__': raise SystemExit(main())
