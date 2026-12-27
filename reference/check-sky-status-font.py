#!/usr/bin/env python3
"""Independent 1.6.2 + matching FreeType witness for sky text inheriting the status font."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT = Path(__file__).with_name('receipts') / 'sky-status-font-1.6.2.json'
FONT_SHA = '16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af'
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('renderer', type=Path, nargs='?')
parser.add_argument('--oracle', type=Path)
parser.add_argument('--font', type=Path, required=True)
parser.add_argument('--capture-original', action='store_true')
args=parser.parse_args()
if args.capture_original and (args.renderer or not args.oracle):
    parser.error('capture original alone')
if not args.capture_original and not args.renderer:
    parser.error('renderer required')
font=args.font.resolve(strict=True)
assert hashlib.sha256(font.read_bytes()).hexdigest()==FONT_SHA
old=args.oracle.resolve(strict=True) if args.oracle else None
new=args.renderer.resolve(strict=True) if args.renderer else None
expected={} if args.capture_original else json.loads(RECEIPT.read_text())['expected']
observed={}
with TemporaryDirectory(prefix='xp-sky-label-status-font-') as name:
    root=Path(name)
    (root/'fonts').mkdir()
    shutil.copyfile(font, root/'fonts/FreeMonoBold.ttf')
    (root/'empty-stars').write_text('# no stars\n')
    (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
    (root/'scene.conf').write_text('[earth]\nmap=none\ncolor={80,100,120}\n')
    def execute(exe, flags):
        run=subprocess.run([exe,*map(str,flags)],cwd=root, capture_output=True, timeout=90,
                           env={**os.environ,'HOME':str(root),'TZ':'UTC'})
        if run.returncode:
            raise ValueError(f'{flags}: {run.stderr.decode(errors="replace")}')
        return run.stdout
    if old:
        version=execute(old,['-version']).decode(errors='replace')
        assert 'Xplanet 1.6.2' in version and 'FreeType (version 2.15.0)' in version
    base=['-date','20260621.000000','-target','earth','-latitude','0','-longitude','0','-geometry','960x540','-starfreq','0','-range','10','-fov','65']
    label=['-labelpos','+5+5','-font','FreeMonoBold.ttf','-color','0xff0000','-fontsize','12','-date_format','%Y-%m-%d']
    row='80 60 position=absolute image=none {Sky text}'
    cases=[
        ('status-only',label,None),
        ('status-inherited',label,row),
        ('status-explicit',label,row+' font=FreeMonoBold.ttf'),
        ('sky-only',[],row),
        ('status-and-custom-size',label,row+' fontsize=18 color=0xff5500'),
    ]
    for key,options,text in cases:
        (root/'sky').write_text(text+'\n' if text else '# empty\n')
        flags=base+options+['-marker_file','sky']
        if old:
            execute(old,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output','original.png',*flags])
            original=hashlib.sha256(rgba_or_rgb_pixels((root/'original.png').read_bytes())).hexdigest()
            if key in expected and original!=expected[key]:
                raise ValueError(f'{key}: independent original drift')
        else:
            original=expected[key]
        observed[key]=original
        if new:
            scene=root/'scene.toml'
            scene.unlink(missing_ok=True)
            execute(new,['--import-legacy','scene.conf','--write',scene.name,'--',*flags])
            assert json.loads(execute(new,['--validate','--scene',scene]))['valid']
            actual=hashlib.sha256(rgba_or_rgb_pixels(execute(new,['--scene',scene,'--output','-']))).hexdigest()
            if actual!=original:
                raise ValueError(f'{key}: authored {actual} differs from original {original}')
        print(key,original,flush=True)
    assert observed['status-only']!=observed['status-inherited']
    assert observed['status-inherited']==observed['status-explicit']
    assert observed['status-inherited']!=observed['status-and-custom-size']
if args.capture_original:
    print(json.dumps({'source':'Xplanet 1.6.2, matching FreeType 2.15.0','font_sha256':FONT_SHA,'expected':observed},indent=2))
else:
    assert observed==expected
    print(f'{len(observed)} exact original decoded-pixel controls')
