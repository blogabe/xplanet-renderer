#!/usr/bin/env python3
"""Independent exact oracle for authored track sampling and endpoint clamping."""
import argparse,hashlib,json,os,subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from fixture_png import write_rgb,rgba_or_rgb_pixels as rgb
parser=argparse.ArgumentParser(description='Exact original track local solar hour witnesses')
parser.add_argument('renderer',type=Path)
parser.add_argument('--oracle',type=Path)
parser.add_argument('--capture-original',action='store_true')
args=parser.parse_args()
exe=args.renderer.resolve(strict=True)
oracle=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'camera-track-hours-1.6.2.json'
if args.capture_original and (not oracle or receipt.exists()):
    parser.error('capture requires original oracle and unused receipt path')
expected={} if args.capture_original else json.loads(receipt.read_text())['expected']
results={}
def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout
with TemporaryDirectory(prefix='xp-track-probe-') as name:
    root=Path(name)
    write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
    (root/'empty-stars').write_text('# no stars\n')
    (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\n[moon]\nmap=none\n')
    if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
        raise ValueError('expected independent Xplanet 1.6.2 oracle')
    (root/'track.txt').write_text('20261204.0 2 13 25 23.0\n20261204.060000 3 -20 80 1.0\n20261204.120000 4 25 110 0.0\n')
    dates=['20261203.230000','20261204.000000','20261204.030200','20261204.060000','20261204.120000','20261204.130000']
    isos=['2026-12-03T23:00:00Z','2026-12-04T00:00:00Z','2026-12-04T03:02:00Z','2026-12-04T06:00:00Z','2026-12-04T12:00:00Z','2026-12-04T13:00:00Z']
    for mode in ['interpolated','step','latest']:
      for date,iso in zip(dates,isos):
        trackkey='-dynamic_origin' if mode=='latest' else '-origin_file'
        flags=[trackkey,'track.txt']
        if mode=='interpolated':flags+=['-interpolate_origin_file']
        if mode=='step':
            idx=0 if date<'20261204.060000' else 1 if date<'20261204.120000' else 2
            (root/'step.txt').write_text((root/'track.txt').read_text().splitlines()[idx]+'\n')
            flags=[trackkey,'step.txt']
        original=None
        if oracle:
            command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-target','earth','-origin','earth','-geometry','180x120','-starfreq','0','-date',date,'-num_times','1','-wait','0','-output',f'orig-{mode}-{date}.png',*flags],root)
            selected=sorted(root.glob(f'orig-{mode}-{date}*.png'))[0]
            original=rgb(selected.read_bytes())
        key=f'{mode}-{date}'
        digest=hashlib.sha256(original).hexdigest() if oracle else expected[key]
        if key in expected and digest!=expected[key]:
            raise ValueError(f'{key}: independent original drift')
        scene=f"""schema_version=1
[target]
body='earth'
[camera]
observer_body='earth'
observer_track='track.txt'
observer_track_mode='{mode}'
{'' if mode=='latest' else 'observer_track_clamp=true'}
[clock]
utc='{iso}'
[maps]
day='day.png'
[layers]
star_frequency=0
[system.defaults.annotation]
body_label_max_radius_px=0
[output]
width=180
height=120
"""
        (root/'scene.toml').write_text(scene)
        candidate=rgb(command(exe,['--scene','scene.toml','--output','-'],root))
        if hashlib.sha256(candidate).hexdigest()!=digest or (original is not None and candidate!=original):
            raise ValueError(f'{key}: decoded RGB differs from original')
        results[key]=digest
        print(key,'exact',digest,flush=True)
    for mode in ('interpolated','step','latest'):
        assert len({v for k,v in results.items() if k.startswith(mode+'-')})>1
    assert results['step-20261204.030200']!=results['interpolated-20261204.030200']
    assert results['latest-20261204.030200']!=results['interpolated-20261204.030200']
if args.capture_original:
    receipt.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, 180x120 decoded RGB; each stepped witness is an independent single-row sequence at explicit map epoch',
        'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21','expected':results},indent=2)+'\n')
elif expected!=results:
    raise ValueError('receipt case set changed')
print(len(results),'exact original track local solar hour witnesses')
