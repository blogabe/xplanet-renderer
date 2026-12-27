#!/usr/bin/env python3
"""Independent exact oracle for typed numeric path references and observer path orientation."""
import argparse,json,os,subprocess,shutil,hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from fixture_png import write_rgb,rgba_or_rgb_pixels as rgb
TLE="ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
parser=argparse.ArgumentParser(description='Numeric and named path orientation original witnesses')
parser.add_argument('renderer',type=Path)
parser.add_argument('--oracle',type=Path)
parser.add_argument('--spk',type=Path,required=True)
parser.add_argument('--capture-original',action='store_true')
args=parser.parse_args()
exe=args.renderer.resolve(strict=True)
oracle=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'camera-numeric-path-1.6.2.json'
if args.capture_original and (not oracle or receipt.exists()):
    parser.error('capture requires original oracle and unused receipt path')
expected={} if args.capture_original else json.loads(receipt.read_text())['expected']
results={}
spk_sha=hashlib.sha256(args.spk.read_bytes()).hexdigest()
prior=json.loads((receipt.parent/'named-marker-light-time-1.6.2.json').read_text())
if spk_sha!=prior['de440s_sha256']:
    raise ValueError('wrong DE440s input digest')
def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout
with TemporaryDirectory(prefix='xp-numeric-probe-') as name:
    root=Path(name).resolve()
    write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
    (root/'empty-stars').write_text('\n'.join(f'{d} {a} 1' for d in range(-80,81,10) for a in range(24))+'\n')
    (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\nsatellite_file=iss\n[moon]\nmap=none\n')
    (root/'iss.tle').write_text(TLE);(root/'iss').write_text('# no visible markers\n')
    shutil.copyfile(args.spk,root/'de440s.bsp')
    (root/'camera').write_text('');(root/'camera.krn').write_text(str(root/'de440s.bsp')+'\n')
    if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
        raise ValueError('expected independent original 1.6.2 binary')
    modes=[]
    origins=[('moon',"observer_body='moon'"),('naif301','observer_naif_id=301'),('norad25544','observer_norad_id=25544')]
    refs=[('earth',"path_relative_to='earth'"),('naif399','path_relative_naif_id=399'),('naif301','path_relative_naif_id=301'),('norad25544','path_relative_norad_id=25544')]
    for origin,okey in origins:
      for ref,rkey in refs:
        if origin==ref or (origin=='moon' and ref=='naif301'):continue
        for scope in ['north','aim']:
            camera=okey+'\n'+rkey
            flags=['-origin',origin,'-path_relative_to',ref]
            if scope=='north':
                camera+="\nnorth='path'";flags+=['-target','earth','-north','path']
            else:
                camera+="\naim_along_path=true\nfield_of_view_deg=120";flags+=['-target','path','-fov','120']
            modes.append((f'{origin}-{ref}-{scope}','globe',camera,flags))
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
stars='empty-stars'
[system.defaults.annotation]
body_label_max_radius_px=0
[output]
width=180
height=120
"""
        if 'naif' in cam: scene+='[spice]\nkernels=["de440s.bsp"]\nbodies=[]\n'
        (root/'scene.toml').write_text(scene)
        extra=['-spice_file','camera'] if 'naif' in cam else []
        if light: extra+=['-light_time']
        name=f'{key}-light-time-{light}'
        original=None
        if oracle:
            command(oracle,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-geometry','180x120','-starfreq','0','-date','20040105.122800','-num_times','1','-output','orig.png',*flags,*extra],root)
            original=rgb((root/'orig.png').read_bytes())
        digest=hashlib.sha256(original).hexdigest() if oracle else expected[name]
        if name in expected and digest!=expected[name]:
            raise ValueError(f'{name}: independent oracle drift')
        candidate=rgb(command(exe,['--scene','scene.toml','--output','-'],root))
        if not any(candidate) or hashlib.sha256(candidate).hexdigest()!=digest or (original is not None and candidate!=original):
            raise ValueError(f'{name}: non-visible or unlike original')
        results[name]=digest
        if light and digest==results[f'{key}-light-time-False']:
            raise ValueError(f'{name}: inert retarded camera')
        print(name,'exact',digest,flush=True)
if args.capture_original:
    receipt.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, CSPICE N0067, 180x120 decoded RGB; synthetic star grid makes along-path aim visible',
       'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21','spk_sha256':spk_sha,'expected':results},indent=2)+'\n')
elif expected!=results:
    raise ValueError('receipt case set changed')
print(len(results),'exact original numeric path witnesses')
