#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Opt-in packed DE200/405/406 original image and strict coverage witnesses.

No network access or bundled large ephemeris data. Supply the official local
binary files named de200.bin, de405.bin, de406.bin in --data. The receipt
records their source URLs and locally computed exact hashes.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels, write_rgb

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / 'receipts' / 'jpl-classic-1.6.2.json'
DATE = '20261205.000000'
UTC = '2026-12-05T00:00:00Z'
BASE = '''schema_version=1
[target]
body="earth"
[camera]
{camera}
[clock]
utc="{utc}"
seed=91
[maps]
{maps}
[layers]
star_frequency=0.0
[output]
width={w}
height={h}
[ephemeris]
jpl_file="de.bin"
'''
ORBIT = '''
[system.bodies.earth]
draw_orbit=true
orbit_window=[-0.01,0.01,2.0]
orbit_color_rgb=[68,221,136]
'''
SOLID = 'solid_rgb=[80,100,130]'
GRADIENT = 'day="gradient.png"'
FIXED = 'projection="orthographic"\nlatitude_deg=13.0\nlongitude_deg=25.0'
OBSERVER = 'projection="orthographic"\nobserver_body="mars"'
GLOBE = 'projection="globe"\nobserver_body="mars"\nfield_of_view_deg=30.0'


def run(exe, argv, folder, ok=True):
    p = subprocess.run([exe, *map(str, argv)], cwd=folder, capture_output=True, timeout=60)
    if ok and p.returncode:
        raise ValueError(f'{argv}: {p.stderr.decode(errors="replace")} {p.stdout[:300]!r}')
    return p


def fingerprint(png, size):
    if struct.unpack_from('>II', png, 16) != size:
        raise ValueError('unexpected PNG dimensions')
    raw = rgba_or_rgb_pixels(png)
    if len(raw) != size[0] * size[1] * 3:
        raise ValueError('expected RGB PNG')
    return sha256(raw).hexdigest()


def file_hash(path):
    h = sha256()
    with path.open('rb') as f:
        while block := f.read(1024*1024):
            h.update(block)
    return h.hexdigest()


def make_scene(folder, camera, maps, size, utc=UTC, orbit=False):
    scene = folder / 'scene.toml'
    scene.write_text(BASE.format(camera=camera, maps=maps, utc=utc, w=size[0], h=size[1]) + (ORBIT if orbit else ''), encoding='ascii')
    return scene


def fixtures():
    yield 'earth-orthographic', FIXED, SOLID, (64,64), False, ['-projection','orthographic','-latitude','13','-longitude','25']
    yield 'mars-geometric', OBSERVER, GRADIENT, (320,256), False, ['-projection','orthographic','-origin','mars']
    yield 'mars-retarded', OBSERVER+'\nlight_time=true', GRADIENT, (320,256), False, ['-projection','orthographic','-origin','mars','-light_time']
    yield 'orbit-off', GLOBE, SOLID, (320,256), False, ['-origin','mars','-fov','30']
    yield 'orbit-on', GLOBE, SOLID, (320,256), True, ['-origin','mars','-fov','30']


def original_render(exe, folder, size, maps, orbit, options):
    lines = '[earth]\n' + ('map=gradient.png\n' if maps==GRADIENT else 'map=none\ncolor=0x506482\n')
    if orbit:
        lines += 'draw_orbit=true\norbit={-.01,.01,2}\norbit_color=0x44DD88\n'
    (folder/'scene.conf').write_text(lines, encoding='ascii')
    path = folder / 'original.png'
    run(exe, ['-searchdir', folder, '-config','scene.conf','-body','earth','-date',DATE,
              '-geometry',f'{size[0]}x{size[1]}','-starfreq','0','-num_times','1',
              '-ephemeris_file',folder/'de.bin','-output',path,*options],folder)
    return fingerprint(path.read_bytes(), size)


def validate(exe, folder):
    out = run(exe,['--validate','--scene','scene.toml'],folder)
    report = json.loads(out.stdout)
    if report.get('valid') is not True or not any(item.get('code')=='jpl_source' for item in report.get('diagnostics', [])):
        raise ValueError('native DE selection was not established')


def refuse(exe, folder):
    target=folder/'must-not-exist.png'
    for args in (['--validate','--scene','scene.toml'],['--scene','scene.toml','--output',target],['--frame-pipe','scene','--scene','scene.toml']):
        p=run(exe,args,folder,ok=False)
        if p.returncode==0 or target.exists() or b'JPL' not in p.stdout+p.stderr:
            raise ValueError(f'coverage refusal failed: {args}')
        if args[0]!='--validate' and p.stdout:
            raise ValueError('coverage failure wrote frame bytes')


def check_moon_orbit(renderer, oracle, folder, expected):
    """Single-provider lunar trail must retain original relative geometry."""
    size = (320, 256)
    results = {}
    for tag in ('off','on'):
        orbit = tag == 'on'
        scene = BASE.format(camera='projection="globe"\nlatitude_deg=13.0\nlongitude_deg=25.0\nfield_of_view_deg=20.0', maps=SOLID, utc=UTC, w=size[0], h=size[1]).replace('body="earth"','body="moon"')
        if orbit:
            scene += ORBIT.replace('system.bodies.earth','system.bodies.moon').replace('-0.01,0.01','-0.1,0.1')
        (folder/'scene.toml').write_text(scene)
        validate(renderer,folder)
        png = run(renderer,['--scene','scene.toml','--output','-'],folder).stdout
        pipe = run(renderer,['--frame-pipe','scene','--scene','scene.toml'],folder).stdout
        if fingerprint(png,size) != expected[tag] or fingerprint(pipe,size) != expected[tag]:
            raise ValueError(f'DE405 lunar orbit {tag}: strict renderer differs from pinned original')
        if oracle:
            cfg = '[moon]\nmap=none\ncolor=0x506482\n'
            if orbit:
                cfg += 'draw_orbit=true\norbit={-.1,.1,2}\norbit_color=0x44DD88\n'
            (folder/'scene.conf').write_text(cfg)
            path = folder/'moon-original.png'
            run(oracle,['-searchdir',folder,'-config','scene.conf','-target','moon','-date',DATE,'-geometry','320x256','-starfreq','0','-num_times','1','-ephemeris_file',folder/'de.bin','-latitude','13','-longitude','25','-fov','20','-output',path],folder)
            if fingerprint(path.read_bytes(),size) != expected[tag]:
                raise ValueError(f'DE405 lunar orbit {tag}: fresh original differs from receipt')
        results[tag] = rgba_or_rgb_pixels(png)
        print(f'DE405 Moon orbit {tag}: exact {expected[tag]}')
    changed = sum(results['off'][i:i+3] != results['on'][i:i+3] for i in range(0,len(results['off']),3))
    if changed != expected['changed_rgb_pixels']:
        raise ValueError(f'DE405 Moon orbit control changed {changed} pixels')
    print(f'2/2 additional single-provider Moon witnesses exact; {changed} visible control pixels')


def check_eclipse(renderer, oracle, folder, expected):
    """Real DE405 Earth solar eclipse, including retarded implicit Moon."""
    size = (1440,720)
    write_rgb(folder/'eclipse-day.png',*size,lambda x,y:(200,200,200))
    write_rgb(folder/'eclipse-night.png',*size,lambda x,y:(20,20,20))
    (folder/'scene.conf').write_text('[earth]\nmap=eclipse-day.png\nnight_map=eclipse-night.png\nshade=10\n')
    for tag,case in expected.items():
        utc=case['utc']
        light='true' if case['light_time'] else 'false'
        scene=BASE.format(camera='projection="rectangular"\nlatitude_deg=13.0\nlongitude_deg=25.0\nlight_time='+light,maps='day="eclipse-day.png"\nnight="eclipse-night.png"',utc=utc,w=size[0],h=size[1])+'\n[lighting]\nnight_shade_percent=10\n'
        (folder/'scene.toml').write_text(scene)
        validate(renderer,folder)
        actual=run(renderer,['--scene','scene.toml','--output','-'],folder).stdout
        if fingerprint(actual,size)!=case['rgb_sha256']:
            raise ValueError(f'{tag}: DE405 occultation differs from original')
        if oracle:
            path=folder/'eclipse-original.png'
            args=['-searchdir',folder,'-config','scene.conf','-target','earth','-date',utc[:10].replace('-','')+'.'+utc[11:19].replace(':',''),'-geometry','1440x720','-starfreq','0','-num_times','1','-ephemeris_file',folder/'de.bin','-projection','rectangular','-latitude','13','-longitude','25','-output',path]
            if case['light_time']:args+=['-light_time']
            run(oracle,args,folder)
            if fingerprint(path.read_bytes(),size)!=case['rgb_sha256']:
                raise ValueError(f'{tag}: original DE405 occultation differs from receipt')
        pixels=rgba_or_rgb_pixels(actual)
        x=round((-103.37+180)*4);y=round((90-26.07)*4)
        site=list(pixels[3*(y*1440+x):3*(y*1440+x)+3]);near=list(pixels[3*(y*1440+x+32):3*(y*1440+x+32)+3])
        if site!=case['site_rgb'] or near!=case['near_rgb']:
            raise ValueError(f'{tag}: eclipse positive/negative pixel control changed')
        print(f'DE405 {tag}: exact; occultation site {site[0]}, nearby {near[0]}')
    print('3/3 additional original eclipse witnesses exact')


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('renderer',type=Path)
    ap.add_argument('--data',required=True,type=Path)
    ap.add_argument('--oracle',type=Path)
    args=ap.parse_args()
    renderer=args.renderer.resolve(strict=True)
    oracle=args.oracle.resolve(strict=True) if args.oracle else None
    receipt=json.loads(RECEIPT.read_text())
    if oracle and file_hash(oracle)!=receipt['oracle_binary_sha256']:
        raise ValueError('live original differs from pinned 1.6.2 oracle executable')
    tested=0
    for v,meta in receipt['ephemerides'].items():
        path=(args.data/f'de{v}.bin').resolve(strict=True)
        if path.stat().st_size != meta['size'] or file_hash(path)!=meta['sha256']:
            raise ValueError(f'DE{v} source differs from pinned official binary')
        with TemporaryDirectory(prefix=f'xp-classic-de{v}-') as temp:
            folder=Path(temp).resolve()
            shutil.copyfile(path,folder/'de.bin')
            write_rgb(folder/'gradient.png',128,64,lambda x,y:(2*x+y&255,x+3*y&255,3*x+2*y&255))
            actual={}
            for name,camera,maps,size,orbit,options in fixtures():
                make_scene(folder,camera,maps,size,orbit=orbit)
                validate(renderer,folder)
                stdout=run(renderer,['--scene','scene.toml','--output','-'],folder).stdout
                actual[name]=fingerprint(stdout,size)
                run(renderer,['--scene','scene.toml','--output','native.png'],folder)
                pipe=run(renderer,['--frame-pipe','scene','--scene','scene.toml'],folder).stdout
                if actual[name]!=fingerprint((folder/'native.png').read_bytes(),size) or actual[name]!=fingerprint(pipe,size):
                    raise ValueError(f'DE{v} {name} transport mismatch')
                if oracle and original_render(oracle,folder,size,maps,orbit,options)!=meta['original_rgb_sha256'][name]:
                    raise ValueError(f'DE{v} {name}: original executable no longer matches pinned receipt')
                if actual[name]!=meta['original_rgb_sha256'][name]:
                    raise ValueError(f'DE{v} {name}: pixel hash {actual[name]} differs from original {meta["original_rgb_sha256"][name]}')
                print(f'DE{v} {name}: exact {actual[name]}')
                tested+=1
            if 'moon_orbit_original' in meta:
                check_moon_orbit(renderer, oracle, folder, meta['moon_orbit_original'])
            if 'earth_eclipse_original' in meta:
                check_eclipse(renderer, oracle, folder, meta['earth_eclipse_original'])
            for a,b in [('mars-geometric','mars-retarded'),('orbit-off','orbit-on')]:
                if actual[a]==actual[b]: raise ValueError(f'DE{v} {b}: inert control')
            make_scene(folder,FIXED,SOLID,(64,64),meta['outside_utc']); refuse(renderer,folder)
            make_scene(folder,GLOBE,GRADIENT,(320,256),meta['upper_geometric_utc']); validate(renderer,folder)
            make_scene(folder,GLOBE,GRADIENT,(320,256),meta['upper_geometric_utc'],orbit=True); refuse(renderer,folder)
            if meta.get('lower_geometric_utc'):
                make_scene(folder,OBSERVER,GRADIENT,(320,256),meta['lower_geometric_utc']); validate(renderer,folder)
                make_scene(folder,OBSERVER+'\nlight_time=true',GRADIENT,(320,256),meta['lower_geometric_utc']); refuse(renderer,folder)
            print(f'DE{v}: direct and sampled coverage refusals exact')
    if tested!=15:raise ValueError('original case count changed')
    print('15/15 original decoded RGB witnesses exact; actual light-time and orbit controls observable')


if __name__=='__main__':
    main()
