#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Optional original witness for simultaneous native DE405 and SPICE annotations."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import write_rgb, rgba_or_rgb_pixels

RECEIPT = Path(__file__).parent / 'receipts/native-jpl-spice-1.6.2.json'


def verify(path, expected):
    if hashlib.file_digest(path.open('rb'), 'sha256').hexdigest() != expected:
        raise ValueError(f'wrong pinned input: {path.name}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('renderer', 'oracle', 'de405', 'spice-dir', 'font'):
        parser.add_argument('--' + key, required=True, type=Path)
    args = parser.parse_args()
    r = json.loads(RECEIPT.read_text())
    verify(args.oracle, r['oracle_executable_sha256'])
    verify(args.font, r['font_sha256'])
    inputs = {k: args.spice_dir / k for k in r['kernel_sha256'] if k != 'de405.bin'}
    inputs['de405.bin'] = args.de405
    for k, path in inputs.items():
        verify(path, r['kernel_sha256'][k])
    with TemporaryDirectory(prefix='xp-native-jpl-spice-') as name:
        folder = Path(name).resolve()
        for k, path in inputs.items():
            shutil.copyfile(path, folder / k)
        (folder / 'fonts').mkdir()
        font = folder / 'fonts/FreeMonoBold.ttf'
        shutil.copyfile(args.font, font)
        write_rgb(folder / 'day.png', 128, 64, lambda x, y: (80+x, 100+y, 130))
        (folder / 'scene.conf').write_text('[earth]\nmap=day.png\n')
        (folder / 'voyager.krn').write_text('\n'.join(str(folder / k) for k in inputs if k != 'de405.bin')+'\n')
        results = {}
        scene = '''schema_version=1
[target]
body="earth"
[camera]
projection="rectangular"
[clock]
utc="1981-08-25T18:00:00Z"
seed=1
[maps]
day="day.png"
[output]
width=720
height=360
[layers]
star_frequency=0
'''
        for case, record in r['records'].items():
            (folder/'voyager').write_text(record+'\n')
            authored = scene
            if record:
                authored += '''spice_annotations=["voyager"]
[spice]
kernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]
bodies=[]
'''
            authored += '\n[ephemeris]\njpl_file="de405.bin"\n'
            (folder/'scene.toml').write_text(authored)
            original = [str(args.oracle.resolve()), '-searchdir', str(folder), '-config', 'scene.conf', '-date', '19810825.180000', '-num_times', '1', '-geometry', '720x360', '-starfreq', '0', '-projection', 'rectangular', '-font', str(font), '-fontsize', '12', '-output', 'cpp.png', '-ephemeris_file', str(folder/'de405.bin')]
            if record:
                original += ['-spice_file', str(folder/'voyager')]
            actual = [str(args.renderer.resolve()), '--scene', 'scene.toml', '--output', 'rust.png']
            hashes = []
            for command, output in [(original, 'cpp.png'), (actual, 'rust.png')]:
                subprocess.run(command, cwd=folder, check=True, capture_output=True, timeout=60)
                pixels = rgba_or_rgb_pixels((folder/output).read_bytes())
                if len(pixels) == 720*360*4:
                    pixels = bytes(c for i,c in enumerate(pixels) if i%4 != 3)
                hashes.append(hashlib.sha256(pixels).hexdigest())
            if hashes != [r['expected'][case]]*2:
                raise ValueError(f'{case}: original/renderer mismatch: {hashes}')
            results[case] = hashes[0]
            print(case, 'exact', hashes[0])
        for a,b in r['different_controls']:
            if results[a] == results[b]:
                raise ValueError(f'inert control: {a} versus {b}')
        print('5/5 simultaneous native DE405 and SPICE annotation witnesses exact')


if __name__ == '__main__':
    main()
