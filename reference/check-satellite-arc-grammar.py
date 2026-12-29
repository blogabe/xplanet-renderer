#!/usr/bin/env python3
"""Replay original-C++ visible satellite/arc grammar witnesses.

Requires equivalent FreeType builds and the pinned original FreeMonoBold.ttf.
Use a new empty output directory; no project or installed data is modified.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path

from fixture_png import rgba_or_rgb_pixels
from oracle_identity import pinned_cases, require_legacy_oracle, require_receipt

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--rust", required=True, type=Path)
parser.add_argument("--oracle", required=True, type=Path)
parser.add_argument("--font", required=True, type=Path)
parser.add_argument("--output-dir", required=True, type=Path)
args = parser.parse_args()
rust = args.rust.resolve(strict=True)
cpp = args.oracle.resolve(strict=True)
require_legacy_oracle(cpp, rust, "satellite-arc-grammar-1.6.2.json")
font = args.font.resolve(strict=True)
assert hashlib.sha256(font.read_bytes()).hexdigest() == "16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af"
root = args.output_dir.resolve()
root.mkdir()
(root/'satellites').mkdir(exist_ok=True)
(root/'arcs').mkdir(exist_ok=True)
(root/'fonts').mkdir(exist_ok=True)
shutil.copyfile(font, root/'fonts/FreeMonoBold.ttf')
(root/'satellites/iss.tle').write_text('''ISS (ZARYA)
1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701
2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643
''')
date='2004-01-05T12:40:00Z'
def stats(one,two):
    assert len(one)==len(two)==192*128*3,(len(one),len(two))
    ds=[abs(a-b) for a,b in zip(one,two)]
    return dict(pixels=sum(any(ds[i:i+3]) for i in range(0,len(ds),3)),channels=sum(x!=0 for x in ds),max=max(ds),rust_sha256=hashlib.sha256(one).hexdigest(),cpp_sha256=hashlib.sha256(two).hexdigest())
def run(exe,args,name):
    p=subprocess.run([str(exe),*args],cwd=root,env={**os.environ,'TZ':'UTC'},capture_output=True,timeout=45)
    (root/(name+'.stderr')).write_bytes(p.stderr)
    if p.returncode: raise RuntimeError(f'{name} rc={p.returncode} {p.stderr.decode(errors="replace")[:2000]}')
def compare(name,sat,arc,cpp_sat=None,projection='rectangular'):
    (root/'satellites/iss').write_text(sat+'\n')
    (root/'arcs/tracks').write_text(arc+'\n')
    (root/(name+'.toml')).write_text(f"""schema_version=1
[camera]
projection='{projection}'
latitude_deg=13
longitude_deg=25
[clock]
utc='{date}'
[maps]
solid_rgb=[40,50,60]
[layers]
star_frequency=0
satellites=['satellites/iss']
arcs=['arcs/tracks']
[output]
width=192
height=128
""")
    (root/(name+'.conf')).write_text('[earth]\nmap=none\ncolor=0x28323C\nsatellite_file=iss\narc_file=tracks\n')
    if cpp_sat is not None:(root/'satellites/iss').write_text(cpp_sat+'\n')
    args=['-searchdir',str(root),'-config',name+'.conf','-target','earth','-latitude','13','-longitude','25','-date','20040105.124000','-starfreq','0','-geometry','192x128','-num_times','1','-output',name+'-cpp.png']
    if projection!='globe':args.extend(['-projection',projection])
    run(cpp,args,name+'-cpp')
    (root/'satellites/iss').write_text(sat+'\n')
    run(rust,['--scene',name+'.toml','--output',name+'-rust.png'],name+'-rust')
    result=stats(rgba_or_rgb_pixels((root/(name+'-rust.png')).read_bytes()),rgba_or_rgb_pixels((root/(name+'-cpp.png')).read_bytes()))
    print(name,json.dumps(result),flush=True)
    return result
orbit='color=0xFF00FF trail={orbit,-10,0,2}'
arc='color=0x00FFFF 9 radius=1 -6 arc_thickness=3 25 radius=1.1 52'
rows=[
 ('bare-arc-control','', '', None),
 ('arc-canonical','', '9 -6 25 52 color=0x00FFFF thickness=3 radius=1 radius=1.1',None),
 ('arc-interleaved','',arc,None),
 ('control',f'25544 "" thickness=3 {orbit}',arc,None),
 ('repeated',f'25544 {{}} circle=10 arc_thickness=3 {orbit} altcirc=-30',arc,None),
 ('interleaved',f'circle=10 arc_thickness=3 25544 {{}} {orbit} altcirc=-30',arc,None),
 ('repeat-canonical',f'25544 "" thickness=3 {orbit} altcirc=10 altcirc=-30',arc,None),
 ('ground-circle','25544 {} color=0xFF00FF arc_thickness=3 trail={ground,-10,0,2} circle=-30',arc,None),
 ('ground-bare','25544 "" color=0xFF00FF thickness=3 trail={ground,-10,0,2}',arc,None),
 ('pre-id-empty',f'{{}} 25544 thickness=3 {orbit}',arc,f'25544 {{}} thickness=3 {orbit}'),
]
rows.extend([
      ('pre-id-empty-legacy','{} 25544 font=FreeMonoBold.ttf fontsize=12 circle=15',arc,None),
      ('brace-hash','25544 {ISS # one} color=0xFF00FF font=FreeMonoBold.ttf fontsize=12 circle=15',arc,None),
      ('title-before','{ISS # one} color=0xFF00FF font=FreeMonoBold.ttf 25544 fontsize=12 circle=15',arc,None),
      ('quote-hash','25544 "ISS # one" color=0xFF00FF font=FreeMonoBold.ttf fontsize=12 altcirc=15',arc,None),
      ('absent-title','25544 color=0xFF00FF font=FreeMonoBold.ttf fontsize=12 altcirc=15',arc,None),
])
results={}
for name,sat,track,old in rows:
    results[name]=compare(name,sat,track,old)
(root/'comparison.json').write_text(json.dumps(results,indent=2)+'\n')
require_receipt(results, pinned_cases("satellite-arc-grammar-1.6.2.json"))

# No accidental pass through a hidden or no-op overlay.
exact = [name for name in results if name != "pre-id-empty-legacy"]
assert all(results[name]["pixels"] == 0 for name in exact), results
assert results["pre-id-empty-legacy"]["pixels"] > 0
digest = lambda name: results[name]["rust_sha256"]
assert digest("bare-arc-control") != digest("arc-canonical") == digest("arc-interleaved")
assert digest("control") != digest("repeated") == digest("repeat-canonical") == digest("interleaved")
assert digest("ground-circle") == digest("ground-bare")
assert digest("pre-id-empty") == digest("control")
assert digest("brace-hash") == digest("quote-hash") == digest("title-before") != digest("absent-title")
print(f"{len(exact)} exact; one intentional legacy empty-title difference")
