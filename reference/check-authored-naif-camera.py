#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Optional pinned original NAIF camera witness, with local real Voyager SPKs."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import write_rgb, rgba_or_rgb_pixels

RECEIPT = Path(__file__).parent / 'receipts/authored-naif-camera-1.6.2.json'


def verify(path, expected):
    with path.open('rb') as f:
        if hashlib.file_digest(f, 'sha256').hexdigest() != expected:
            raise ValueError(f'wrong pinned input: {path.name}')


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ('renderer', 'oracle', 'spice-dir', 'font'):
        p.add_argument('--'+key, type=Path, required=True)
    args = p.parse_args()
    r = json.loads(RECEIPT.read_text())
    verify(args.oracle, r['oracle_executable_sha256'])
    verify(args.font, r['font_sha256'])
    with TemporaryDirectory(prefix='xp-naif-camera-') as name:
        root = Path(name).resolve()
        for k, expected in r['kernel_sha256'].items():
            verify(args.spice_dir/k, expected)
            shutil.copyfile(args.spice_dir/k, root/k)
        (root/'fonts').mkdir()
        font=root/'fonts/FreeMonoBold.ttf'
        shutil.copyfile(args.font, font)
        write_rgb(root/'day.png', 128, 64, lambda x,y: (80+x,100+y,130))
        (root/'scene.conf').write_text('[saturn]\nmap=day.png\n[earth]\nmap=day.png\n')
        (root/'aim.conf').write_text('[earth]\nmap=none\n[saturn]\nmap=none\n')
        (root/'camera').write_text('')
        (root/'camera.krn').write_text('\n'.join(str(root/k) for k in r['kernel_sha256'])+'\n')
        for name, case in r['cases'].items():
            is_origin=name.startswith('origin-')
            target=case.get('target','earth')
            origin=case.get('observer_body',f"naif{case.get('observer_naif_id')}")
            aim=case.get('aim_naif_id')
            proj=case.get('projection','globe')
            fov=case.get('field_of_view_deg')
            maps='day="day.png"' if is_origin else 'solid_rgb=[0,0,255]'
            camera=[f'projection="{proj}"']
            for k in ('observer_body','observer_naif_id','aim_naif_id','field_of_view_deg'):
                if k in case:
                    camera.append(f'{k}={json.dumps(case[k])}')
            scene=f'''schema_version=1
[target]
body="{target}"
[camera]
'''+ '\n'.join(camera)+f'''
[clock]
utc="{r['utc']}"
seed=1
[maps]
{maps}
[output]
width=720
height=360
[layers]
star_frequency=0
[spice]
kernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]
bodies=[]
'''
            (root/'scene.toml').write_text(scene)
            actual=[str(args.renderer.resolve()), '--scene', 'scene.toml', '--output', 'rust.png']
            original=[str(args.oracle.resolve()), '-searchdir', str(root), '-config', str(root/('scene.conf' if is_origin else 'aim.conf')), '-date', '19810825.180000', '-num_times', '1', '-geometry', '720x360', '-starfreq', '0', '-origin', origin, '-target', f'naif{aim}' if aim is not None else target, '-font', str(font), '-fontsize', '12', '-output', 'cpp.png', '-spice_file', str(root/'camera')]
            if proj!='globe': original+=['-projection',proj]
            if fov: original+=['-fov',str(fov)]
            for command, output in [(actual,'rust.png'),(original,'cpp.png')]:
                subprocess.run(command,cwd=root,check=True,capture_output=True,timeout=60)
                pix=rgba_or_rgb_pixels((root/output).read_bytes())
                if len(pix)==720*360*4:
                    pix=bytes(c for i,c in enumerate(pix) if i%4!=3)
                if hashlib.sha256(pix).hexdigest()!=case['rgb_sha256']:
                    raise ValueError(f'{name} {output} does not match pinned original')
                if sum(any(pix[i:i+3]) for i in range(0,len(pix),3))!=case['nonblack_pixels']:
                    raise ValueError(f'{name} {output}: nonblack witness differs')
            print(name,'exact',case['rgb_sha256'])
        print('4/4 original native NAIF camera witnesses exact')


if __name__=='__main__':
    main()
