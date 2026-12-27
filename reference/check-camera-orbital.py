#!/usr/bin/env python3
"""Independent exact oracle for authored above/below orbital-plane cameras."""
import argparse,json,os,subprocess,hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from fixture_png import write_rgb,rgba_or_rgb_pixels as rgb
parser=argparse.ArgumentParser(description='Above/below orbital-plane original witnesses')
parser.add_argument('renderer',type=Path)
parser.add_argument('--oracle',type=Path)
parser.add_argument('--capture-original',action='store_true')
args=parser.parse_args()
exe=args.renderer.resolve(strict=True)
oracle=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'camera-orbital-1.6.2.json'
if args.capture_original and (not oracle or receipt.exists()):
    parser.error('capture requires original oracle and unused receipt path')
expected={} if args.capture_original else json.loads(receipt.read_text())['expected']
results={}
globe_range_refusals={
    f'{body}-{side}-globe-range-light-time-{light}'
    for body in ('earth','moon')
    for side in ('above','below')
    for light in (False,True)
}
refused=set()
def command(executable,args,root):
    result=subprocess.run([str(executable),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if result.returncode:
        raise ValueError(f'{executable.name}: {args}: {result.stderr.decode(errors="replace")}')
    return result.stdout
with TemporaryDirectory(prefix='xp-numeric-probe-') as name:
    root=Path(name).resolve()
    write_rgb(root/'day.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
    (root/'empty-stars').write_text('\n'.join(f'{d} {a} 1' for d in range(-80,81,10) for a in range(24))+'\n')
    (root/'scene.conf').write_text('[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\ndraw_orbit=true\n[moon]\nmap=day.png\ndraw_orbit=true\n')
    if oracle and b'Xplanet 1.6.2' not in command(oracle,['-version'],root):
        raise ValueError('expected independent original 1.6.2 binary')
    modes=[]
    for body in ('earth','moon'):
      for side in ('above','below'):
        for proj in ['globe','rectangular','orthographic','mercator','gnomonic','bonne','lambert','peters','azimuthal','mollweide','polyconic','hemisphere','equal_area','icosagnomonic','tsc','ancient'] if body=='earth' else ['globe','rectangular','orthographic']:
            flags=['-origin',side,'-target',body]
            if proj!='globe': flags+=['-projection',proj]
            modes.append((f'{body}-{side}-{proj}',proj,f"observer_orbital_plane='{side}'",flags,body))
        modes.append((f'{body}-{side}-fov','globe',f"observer_orbital_plane='{side}'\nfield_of_view_deg=0.01",['-origin',side,'-target',body,'-fov','0.01'],body))
    for body in ('earth','moon'):
      for side in ('above','below'):
        for proj in ['globe','rectangular','orthographic']:
            flags=['-origin',side,'-target',body]
            if proj!='globe': flags+=['-projection',proj]
            modes.append((f'{body}-{side}-{proj}-range',proj,f"observer_orbital_plane='{side}'\nrange_body_radii=3",flags+['-range','3'],body))
            if proj!='rectangular':
                modes.append((f'{body}-{side}-{proj}-radius',proj,f"observer_orbital_plane='{side}'\nradius_percent=40",flags+['-radius','40'],body))
    for body in ('earth','moon'):
      for side in ('above','below'):
        for proj in ['rectangular','orthographic','mercator','bonne']:
            flags=['-origin',side,'-target',body,'-projection',proj,'-range','3']
            for framing,fval in [('fov','120'),('radius','40')]:
                if framing=='radius' and proj in ['rectangular','mercator']:continue
                key='field_of_view_deg' if framing=='fov' else 'radius_percent'
                camera=f"observer_orbital_plane='{side}'\nrange_body_radii=3\n{key}={fval}"
                modes.append((f'{body}-{side}-{proj}-combined-{framing}',proj,camera,flags+['-'+framing,fval],body))
    for key,proj,cam,flags,body in modes:
      for light in [False,True]:
        prefix=f"""schema_version=1
[target]
body='{body}'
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
[system.bodies.earth]
draw_orbit=true
[system.bodies.moon]
draw_orbit=true
[system.defaults.annotation]
body_label_max_radius_px=0
[output]
width=180
height=120
"""
        if body=='earth': scene+='[system.bodies.moon.maps]\nday="day.png"\n'
        else: scene+='[system.bodies.earth.maps]\nday="day.png"\n'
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
        if name in globe_range_refusals:
            rejection=subprocess.run([str(exe),'--scene','scene.toml','--output','-'],
                cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
            diagnostic=b'camera.observer_orbital_plane does not support camera.range_body_radii in globe projection'
            if not rejection.returncode or rejection.stdout or diagnostic not in rejection.stderr:
                raise ValueError(f'{name}: expected globe-range refusal without an image')
            results[name]=digest
            refused.add(name)
            print(name,'refused (original digest retained)',digest,flush=True)
            continue
        candidate=rgb(command(exe,['--scene','scene.toml','--output','-'],root))
        blank_controls={'moon-above-globe-radius-light-time-True','moon-below-globe-radius-light-time-True'}
        if (not any(candidate) and name not in blank_controls) or hashlib.sha256(candidate).hexdigest()!=digest or (original is not None and candidate!=original):
            raise ValueError(f'{name}: non-visible or unlike original')
        results[name]=digest
        print(name,'exact',digest,flush=True)
if args.capture_original:
    receipt.write_text(json.dumps({'source':'Xplanet 1.6.2 original, Apple silicon, 180x120 decoded RGB; explicit companion textures and orbit lines',
       'source_archive_sha256':'104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21','expected':results},indent=2)+'\n')
elif expected!=results:
    raise ValueError('receipt case set changed')
if refused != globe_range_refusals:
    raise ValueError('globe-range refusal case set changed')
print(len(results)-len(refused),'exact original orbital plane witnesses;',len(refused),'explicit globe-range refusals')
