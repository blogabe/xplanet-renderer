#!/usr/bin/env python3
"""Independent 1.6.2 oracle for companion named-body latest/interpolated track light time."""
import argparse,os,subprocess,hashlib,sys,json,tempfile
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent))
from fixture_png import write_rgb, rgba_or_rgb_pixels as rgb
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('renderer',type=Path);p.add_argument('--oracle',type=Path)
args=p.parse_args()
new=args.renderer.resolve(strict=True);old=args.oracle.resolve(strict=True) if args.oracle else None
receipt=Path(__file__).with_name('receipts')/'companion-named-marker-track-light-time-1.6.2.json'
expected=json.loads(receipt.read_text())['expected']
base='[default]\nmagnify=18\nmax_radius_for_label=0\n[earth]\nmap=none\ncolor=0x335577\nsatellite_file=iss\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
tle="ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n"
rows=''.join(f'position={body} image=pin.png\n' for body in ['sun','mercury','venus','mars','jupiter','saturn','uranus','neptune'])
def execute(exe,args,root):
    r=subprocess.run([exe,*map(str,args)], cwd=root, env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=45)
    if r.returncode: raise ValueError(f'{exe.name}: {r.stderr.decode(errors="replace").strip()}')
    return r.stdout
def get(exe,args,root):
    try:return rgb(execute(exe,args,root))
    except (ValueError,subprocess.TimeoutExpired) as e:return str(e)
def measure(a,b):
    if not isinstance(a,bytes) or not isinstance(b,bytes): return {'error':str(a) if isinstance(a,str) else str(b)}
    return dict(pixels=sum(any(abs(a[j]-b[j]) for j in range(i,i+3)) for i in range(0,len(a),3)),channels=sum(x!=y for x,y in zip(a,b)),max=max(abs(x-y) for x,y in zip(a,b)),a=hashlib.sha256(a).hexdigest(),b=hashlib.sha256(b).hexdigest())
with tempfile.TemporaryDirectory(prefix='xp-companion-named-track-') as tmp:
    root=Path(tmp); write_rgb(root/'pin.png',5,5,lambda x,y:(128,128,128)); (root/'empty-stars').write_text('# no stars\n'); (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n'); (root/'iss').write_text('# none\n'); (root/'iss.tle').write_text(tle)
    (root/'track.txt').write_text('20040105.110000 2 13 25\n20040105.140000 3 -20 80\n')
    # named target, synthetic track anchored on Mars, actual numerical kernels, opposite camera, both indirect aim types.
    modes=[
      ('track-mars-latest','moon',"observer_body='mars'\nobserver_track='track.txt'\nobserver_track_mode='latest'",['-origin','mars','-target','moon','-dynamic_origin','track.txt'],False),
      ('track-mars-interpolated','moon',"observer_body='mars'\nobserver_track='track.txt'",['-origin','mars','-target','moon','-origin_file','track.txt','-interpolate_origin_file'],False),
      ('track-sun-latest','earth',"observer_body='sun'\nobserver_track='track.txt'\nobserver_track_mode='latest'",['-origin','sun','-target','earth','-dynamic_origin','track.txt'],False),
      ('track-sun-interpolated','earth',"observer_body='sun'\nobserver_track='track.txt'",['-origin','sun','-target','earth','-origin_file','track.txt','-interpolate_origin_file'],False),
    ]
    for key,target,cam,flags,spk in modes:
      companion='moon' if target=='earth' else 'earth'
      for light in [False,True]:
       out={}
       for enabled in [0,1]:
        conf=base.replace('[moon]','marker_file=pins\n[moon]') if companion=='earth' else base+'marker_file=pins\n'
        (root/'scene.conf').write_text(conf)
        (root/'pins').write_text(rows if enabled else '')
        color='204,204,153' if target=='moon' else '51,85,119'
        scene=f"""schema_version=1
[target]
body='{target}'
[camera]
projection='globe'
north='orbit'
radius_percent=20
{cam}
light_time={str(light).lower()}
"""
        if 'norad' in cam:scene+='norad_catalog="iss.tle"\n'
        scene+=f"""[clock]
utc='2004-01-05T12:40:00Z'
[maps]
solid_rgb=[{color}]
[layers]
star_frequency=0
[system.defaults]
magnify=18
[system.defaults.annotation]
body_label_max_radius_px=0
[system.bodies.earth]
color_rgb=[51,85,119]
[system.bodies.earth.maps]
no_default_map=true
[system.bodies.moon]
color_rgb=[204,204,153]
magnify=40
[system.bodies.moon.maps]
no_default_map=true
[system.bodies.{companion}.layers]
markers=['pins']
[output]
width=960
height=540
"""
        scene=scene.replace(f"[system.bodies.{target}.maps]\nno_default_map=true\n","")
        if "field_of_view_deg" in cam:scene=scene.replace("radius_percent=20\n","")
        if spk:scene+='[spice]\nkernels=["de440s.bsp"]\nbodies=[]\n'
        if key.endswith('-jpl'):scene+='[ephemeris]\njpl_file="de405.bin"\n'
        (root/'scene.toml').write_text(scene)
        extra=['-spice_file','camera'] if spk else []
        if key.endswith('-jpl'):extra+=['-ephemeris_file','de405.bin']
        if light:extra+=['-light_time']
        name=f'{key}-light-time-{light}-marker-{enabled}'
        if old:
            execute(old,['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-geometry','960x540','-date','20040105.124000','-num_times','1','-output','orig.png','-north','orbit','-radius','20','-starfreq','0',*flags,*extra],root)
            a=rgb((root/'orig.png').read_bytes())
            assert hashlib.sha256(a).hexdigest()==expected[name], f'{name}: independent oracle drift'
        b=rgb(execute(new,['--scene','scene.toml','--output','-'],root))
        assert hashlib.sha256(b).hexdigest()==expected[name], f'{name}: decoded RGB differs from original'
        assert json.loads(execute(new,['--validate','--scene','scene.toml'],root))['valid']
        if key.startswith('track-sun-'):
            # No observer_body is exactly equivalent to the documented Sun
            # anchor (including the companion light-time preflight).
            (root/'scene.toml').write_text(scene.replace("observer_body='sun'\n", ''))
            assert json.loads(execute(new,['--validate','--scene','scene.toml'],root))['valid']
            assert rgb(execute(new,['--scene','scene.toml','--output','-'],root)) == b, f'{name}: implicit Sun differs'
            execute(new,['--scene-dependencies-v1','--scene','scene.toml','--project-root',root],root)
        out[enabled]=b
       visible=sum(out[0][i:i+3]!=out[1][i:i+3] for i in range(0,len(out[0]),3))
       assert visible>0, f'{key}: expected active companion marker'
       print(key,light,'two exact frames;',visible,'visible changed pixels',flush=True)
print('16 independently pinned original track companion witnesses; 8 implicit Sun equivalents')
