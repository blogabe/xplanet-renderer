#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Original pinned named marker light-time controls (analytic; optional local DE/SPK)."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels

RECEIPT = Path(__file__).parent / 'receipts/named-marker-light-time-1.6.2.json'


def verify(path, expected):
    with path.open('rb') as f:
        if hashlib.file_digest(f, 'sha256').hexdigest() != expected:
            raise ValueError(f'wrong pinned input: {path.name}')


def run(cmd,root):
    p=subprocess.run(cmd,cwd=root,capture_output=True,timeout=60)
    if p.returncode:
        raise ValueError(f'{cmd}: {p.stderr.decode(errors="replace")} {p.stdout[:800]!r}')
    return p.stdout


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('renderer','font'):
        p.add_argument('--'+key,type=Path,required=True)
    for key in ('oracle','de405','spk'):
        p.add_argument('--'+key,type=Path)
    args=p.parse_args()
    r=json.loads(RECEIPT.read_text())
    verify(args.font,r['font_sha256'])
    if args.oracle: verify(args.oracle,r['oracle_sha256'])
    if args.de405: verify(args.de405,r['de405_sha256'])
    if args.spk: verify(args.spk,r['de440s_sha256'])
    with TemporaryDirectory(prefix='xp-named-retarded-') as name:
        root=Path(name).resolve()
        (root/'markers').mkdir();(root/'fonts').mkdir()
        shutil.copyfile(args.font,root/'fonts/FreeMonoBold.ttf')
        if args.de405: shutil.copyfile(args.de405, root/'de.bin')
        if args.spk:
            shutil.copyfile(args.spk,root/'de440s.bsp')
            (root/'kernel-list').write_text('')
            (root/'kernel-list.krn').write_text(str(root/'de440s.bsp')+'\n')
        count=0
        for tag,c in r['cases'].items():
            provider=c['provider'];body=c['host'];other=c['position'];proj=c['projection'];origin=c['observer_body']
            if provider in ('jpl','mixed') and not args.de405:continue
            if provider in ('spice','mixed') and not args.spk:continue
            results={}
            for light in (0,1):
                for marker in (0,1):
                    label=f'{light}-{marker}'
                    (root/'markers/pins').write_text('position='+other+' color=0xFF00FF symbolsize=5\n' if marker else '')
                    (root/'scene.conf').write_text(f'[{body}]\nmap=none\ncolor=0x28323C\nmarker_file=pins\n')
                    cam=f'projection="{proj}"\n';cam+=f'observer_body="{origin}"\n' if origin else 'latitude_deg=-15.0\nlongitude_deg=120.0\n';cam+='radius_percent=50\n' if proj=='globe' else '';cam+='light_time=true\n' if light else ''
                    scene=f'''schema_version=1
[target]
body="{body}"
[camera]
{cam}[clock]
utc="{r['utc']}"
seed=1
[maps]
solid_rgb=[40,50,60]
[layers]
star_frequency=0
markers=["markers/pins"]
[output]
width=720
height=360
'''
                    if provider in ('jpl','mixed'):scene+='\n[ephemeris]\njpl_file="de.bin"\n'
                    if provider in ('spice','mixed'):scene+='\n[spice]\nkernels=["de440s.bsp"]\nbodies=["earth","moon"]\n'
                    (root/'scene.toml').write_text(scene)
                    renderer=str(args.renderer.resolve())
                    run([renderer,'--validate','--scene','scene.toml'],root)
                    actual=rgba_or_rgb_pixels(run([renderer,'--scene','scene.toml','--output','-'],root))
                    if marker and light:
                        pipe=rgba_or_rgb_pixels(run([renderer,'--frame-pipe','scene','--scene','scene.toml'],root))
                        if pipe!=actual:raise ValueError(f'{tag} transport mismatch')
                    if hashlib.sha256(actual).hexdigest()!=c['original_sha256'][label]:raise ValueError(f'{tag} {label}: renderer differs from pinned original')
                    if args.oracle:
                        oa=[str(args.oracle.resolve()),'-searchdir',str(root),'-config','scene.conf','-target',body,'-date','20261204.030200','-starfreq','0','-geometry','720x360','-num_times','1','-output','original.png']
                        if origin:oa+=['-origin',origin]
                        else:oa+=['-latitude','-15','-longitude','120']
                        if proj=='globe':oa+=['-radius','50']
                        else:oa+=['-projection',proj]
                        if light:oa+=['-light_time']
                        if provider in ('jpl','mixed'):oa+=['-ephemeris_file',str(root/'de.bin')]
                        if provider in ('spice','mixed'):oa+=['-spice_file',str(root/'kernel-list'),'-spice_ephemeris','399','-spice_ephemeris','301']
                        run(oa,root)
                        original=rgba_or_rgb_pixels((root/'original.png').read_bytes())
                        if original!=actual:raise ValueError(f'{tag} {label}: fresh original differs')
                    results[(light,marker)]=actual;count+=1
            def overlay(l):return {i//3 for i in range(0,len(results[(l,0)]),3) if results[(l,0)][i:i+3]!=results[(l,1)][i:i+3]}
            if [len(overlay(l)) for l in (0,1)]!=c['visible_pixels'] or len(overlay(0)^overlay(1))!=c['retarded_marker_diff_pixels']:
                raise ValueError(f'{tag}: visible illumination-independent marker delta differs')
            print(f'{tag}: 4 exact; retarded marker delta {c["retarded_marker_diff_pixels"]} pixels',flush=True)
        print(f'{count} exact original decoded RGB witnesses')


if __name__=='__main__':main()
