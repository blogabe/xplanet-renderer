#!/usr/bin/env python3
"""Independent exact oracle for mixed classic DE405 and SPICE retarded named markers."""
import argparse,json,os,subprocess,shutil,hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from fixture_png import write_rgb,rgba_or_rgb_pixels as rgb
TLE="ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
parser=argparse.ArgumentParser(description='Mixed real DE405/SPK retarded named marker witnesses')
parser.add_argument('renderer',type=Path)
parser.add_argument('--oracle',type=Path)
parser.add_argument('--spk',type=Path,required=True)
parser.add_argument('--de405',type=Path,required=True)
parser.add_argument('--capture-original',action='store_true')
args=parser.parse_args()
exe=args.renderer.resolve(strict=True)
oracle=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'camera-named-markers-jpl-spk-1.6.2.json'
if args.capture_original and (not oracle or receipt.exists()):
    parser.error('capture requires original oracle and unused receipt path')
expected={} if args.capture_original else json.loads(receipt.read_text())['expected']
results={}
spk_sha=hashlib.sha256(args.spk.read_bytes()).hexdigest()
de_sha=hashlib.sha256(args.de405.read_bytes()).hexdigest()
prior=json.loads((receipt.parent/'named-marker-light-time-1.6.2.json').read_text())
if spk_sha!=prior['de440s_sha256'] or de_sha!=prior['de405_sha256']:
    raise ValueError('wrong DE440s or DE405 input digest')
def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout
with TemporaryDirectory(prefix='xp-numeric-probe-') as name:
    root=Path(name).resolve()
    write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
    (root/'empty-stars').write_text('# no stars\n')
    (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\nsatellite_file=iss\nmarker_file=pins\n[moon]\nmap=none\n')
    (root/'iss.tle').write_text(TLE);(root/'iss').write_text('# no visible markers\n')
    shutil.copyfile(args.spk,root/'de440s.bsp')
    shutil.copyfile(args.de405,root/'de405.bin')
    (root/'camera').write_text('');(root/'camera.krn').write_text(str(root/'de440s.bsp')+'\n')
    if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
        raise ValueError('expected independent original 1.6.2 binary')
    modes=[
      ('jpl-naif-rect','rectangular','observer_naif_id=301',['-origin','naif301','-target','earth','-projection','rectangular']),
      ('jpl-naif-ortho','orthographic','observer_naif_id=301',['-origin','naif301','-target','earth','-projection','orthographic']),
      ('jpl-naif-globe','globe','observer_naif_id=301',['-origin','naif301','-target','earth']),
      ('jpl-naif-norad','globe','observer_naif_id=301\naim_norad_id=25544\nfield_of_view_deg=5',['-origin','naif301','-target','norad25544','-fov','5']),
      ('jpl-norad-naif','globe','observer_norad_id=25544\naim_naif_id=399\nfield_of_view_deg=100',['-origin','norad25544','-target','naif399','-fov','100']),
      ('jpl-naif-aim','globe',"observer_body='moon'\naim_naif_id=399\nfield_of_view_deg=5",['-origin','moon','-target','naif399','-fov','5']),
    ]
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
        scene+='[ephemeris]\njpl_file="de405.bin"\n'
        if 'naif' in cam: scene+='[spice]\nkernels=["de440s.bsp"]\nbodies=[]\n'
        (root/'scene.toml').write_text(scene)
        extra=['-spice_file','camera'] if 'naif' in cam else []
        extra+=['-ephemeris_file','de405.bin']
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
            candidate=rgb(command(exe,['--scene','scene.toml','--output','-'],root))
            if name in expected and digest!=expected[name]:
                raise ValueError(f'{name}: independent oracle drift')
            if hashlib.sha256(candidate).hexdigest()!=digest or (original is not None and candidate!=original):
                raise ValueError(f'{name}: decoded RGB differs from original')
            results[name]=digest
            values[marker]=candidate
        visible=sum(a!=b for a,b in zip(values[0],values[1]))
        if key!='jpl-norad-naif' and visible==0:
            raise ValueError(f'{key}: expected a visible named marker')
        print(key,light,'two exact frames, marker changed components',visible,flush=True)
if args.capture_original:
    receipt.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, DE405 classic packed file + CSPICE N0067 DE440s, 720x360 RGB, bare/marked controls',
       'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21','spk_sha256':spk_sha,'de405_sha256':de_sha,'expected':results},indent=2)+'\n')
elif expected!=results:
    raise ValueError('receipt case set changed')
print(len(results),'exact original DE405/SPK named marker witnesses')
