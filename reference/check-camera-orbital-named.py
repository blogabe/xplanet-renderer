#!/usr/bin/env python3
"""Independent exact oracle for above/below orbital-plane named retarded flat markers."""
import argparse,json,os,subprocess,hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from fixture_png import write_rgb,rgba_or_rgb_pixels as rgb
TLE="ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
parser=argparse.ArgumentParser(description='Orbital-plane flat retarded named marker witnesses')
parser.add_argument('renderer',type=Path)
parser.add_argument('--oracle',type=Path)
parser.add_argument('--capture-original',action='store_true')
args=parser.parse_args()
exe=args.renderer.resolve(strict=True)
oracle=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'camera-orbital-named-1.6.2.json'
if args.capture_original and (not oracle or receipt.exists()):
    parser.error('capture requires original oracle and unused receipt path')
expected={} if args.capture_original else json.loads(receipt.read_text())['expected']
results={}
def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout
with TemporaryDirectory(prefix='xp-numeric-probe-') as name:
    root=Path(name).resolve()
    write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
    (root/'empty-stars').write_text('# no stars\n')
    (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\nmarker_file=pins\n[moon]\nmap=none\n')
    if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
        raise ValueError('expected independent original 1.6.2 binary')
    modes=[]
    for side in ['above','below']:
        for proj in ['rectangular','orthographic','mercator','bonne','globe']:
            flags=['-origin',side,'-target','earth']
            if proj!='globe':flags+=['-projection',proj]
            camera=f"observer_orbital_plane='{side}'"
            if proj=='globe':
                flags+=['-range','3'];camera+="\nrange_body_radii=3"
            modes.append((side+'-'+proj,proj,camera,flags))
    for key,proj,cam,flags in modes:
      for light in [False,True]:
        prefix=f"""schema_version=1
[target]
body='earth'
[camera]
projection='{proj}'
{cam}
light_time={str(light).lower()}
"""
        if 'norad' in cam: prefix += 'norad_catalog="iss.tle"\n'
        scene=prefix+"""[clock]
utc='2004-01-05T12:28:00Z'
[maps]
day='day.png'
[layers]
star_frequency=0
markers=['pins']
[system.defaults.annotation]
body_label_max_radius_px=0
[output]
width=720
height=360
"""
        if 'naif' in cam: scene+='[spice]\nkernels=["de440s.bsp"]\nbodies=[]\n'
        (root/'scene.toml').write_text(scene)
        extra=['-spice_file','camera'] if 'naif' in cam else []
        if light: extra+=['-light_time']
        values={}
        for marker in (0,1):
            rows='position=moon color=0xFF00FF symbolsize=5\nposition=sun color=0xFFFF00 symbolsize=5\n'
            (root/'pins').write_text(rows if marker else '')
            name=f'{key}-light-time-{light}-marker-{marker}'
            original=None
            if oracle:
                command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-geometry','720x360','-starfreq','0','-date','20040105.122800','-num_times','1','-output','orig.png',*flags,*extra],root)
                original=rgb((root/'orig.png').read_bytes())
            digest=hashlib.sha256(original).hexdigest() if oracle else expected[name]
            if name in expected and digest!=expected[name]:
                raise ValueError(f'{name}: original drift')
            if proj=='globe' and light and marker:
                # The original neutral row is not a positive visibility
                # witness: require explicit refusal before publishing a frame.
                refused=subprocess.run([exe,'--scene','scene.toml','--output','-'],cwd=root,capture_output=True,timeout=60)
                assert refused.returncode and not refused.stdout
                assert b'globe orbital-plane origins' in refused.stderr
                assert digest==results[f'{key}-light-time-{light}-marker-0']
                results[name]=digest
                values[marker]=values[0]
                continue
            candidate=rgb(command(exe,['--scene','scene.toml','--output','-'],root))
            if hashlib.sha256(candidate).hexdigest()!=digest or (original is not None and candidate!=original):
                raise ValueError(f'{name}: decoded RGB differs from original')
            results[name]=digest
            values[marker]=candidate
        visible=sum(a!=b for a,b in zip(values[0],values[1]))
        if proj!='globe' and visible==0:
            raise ValueError(f'{key}: expected a visible named marker')
        if proj=='globe' and visible!=0:
            raise ValueError(f'{key}: expected neutral original globe control')
        print(key,light,'exact allowed frames; globe retarded marker refusal checked',visible,flush=True)
if args.capture_original:
    receipt.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, 720x360 decoded RGB, above/below flat named-marker visibility controls',
       'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21','expected':results},indent=2)+'\n')
elif expected!=results:
    raise ValueError('receipt case set changed')
print(len(results),'original orbital named-marker witnesses: 32 visible flat frames, 6 exact neutral globe frames, 2 original-neutral retarded globe refusals')
