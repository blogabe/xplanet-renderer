#!/usr/bin/env python3
"""Replay original-C++ marker geometry and record grammar witnesses.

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
require_legacy_oracle(cpp, rust, "marker-grammar-1.6.2.json")
font = args.font.resolve(strict=True)
assert hashlib.sha256(font.read_bytes()).hexdigest() == "16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af"
root = args.output_dir.resolve()
root.mkdir()
(root/'markers').mkdir(exist_ok=True)
(root/'fonts').mkdir(exist_ok=True)
shutil.copyfile(font, root/'fonts/FreeMonoBold.ttf')
date='2026-12-04T03:02:00Z'
def stats(one,two):
    assert len(one)==len(two)==192*128*3,(len(one),len(two))
    ds=[abs(a-b) for a,b in zip(one,two)]
    return dict(pixels=sum(any(ds[i:i+3]) for i in range(0,len(ds),3)),channels=sum(x!=0 for x in ds),max=max(ds),rust_sha256=hashlib.sha256(one).hexdigest(),cpp_sha256=hashlib.sha256(two).hexdigest())
def run(exe,args,name):
    p=subprocess.run([str(exe),*args],cwd=root,env={**os.environ,'TZ':'UTC'},capture_output=True,timeout=45)
    (root/(name+'.stderr')).write_bytes(p.stderr)
    if p.returncode: raise RuntimeError(f'{name} rc={p.returncode} {p.stderr.decode(errors="replace")[:2000]}')
def compare(name,row,body='earth',projection='globe',magnify=1,radius=50):
    (root/'markers/pins').write_text(row+'\n')
    radius_line=f"radius_percent={radius}\n" if projection not in ('rectangular','lambert') else ""
    (root/(name+'.toml')).write_text(f"""schema_version=1
[target]
body='{body}'
magnify={magnify}
[camera]
projection='{projection}'
latitude_deg=13
longitude_deg=25
{radius_line}[clock]
utc='{date}'
[maps]
solid_rgb=[40,50,60]
[layers]
star_frequency=0
markers=['markers/pins']
[output]
width=192
height=128
""")
    (root/(name+'.conf')).write_text(f'[{body}]\nmap=none\ncolor=0x28323C\nmarker_file=pins\nmagnify={magnify}\n')
    args=['-searchdir',str(root),'-config',name+'.conf','-target',body,'-latitude','13','-longitude','25','-date','20261204.030200','-starfreq','0','-geometry','192x128','-num_times','1','-output',name+'-cpp.png']
    if projection not in ('rectangular','lambert'):args.extend(['-radius',str(radius)])
    if projection!='globe':args.extend(['-projection',projection])
    run(cpp,args,name+'-cpp')
    run(rust,['--scene',name+'.toml','--output',name+'-rust.png'],name+'-rust')
    result=stats(rgba_or_rgb_pixels((root/(name+'-rust.png')).read_bytes()),rgba_or_rgb_pixels((root/(name+'-cpp.png')).read_bytes()))
    print(name,json.dumps(result),flush=True)
    return result
surface='27 41 color=0xFF00FF symbolsize=5'
pix='20 25 position=absolute color=0xFF00FF symbolsize=5'
rows=[]
for body in ['earth','mars','jupiter']:
  for label,row in [('bare',''),('surface',surface),('radius-one',surface+' radius=1'),('lift','radius=1.4 27 color=0xFF00FF 41 symbolsize=5'),('far','-27 -140 color=0xFF00FF radius=1.4')]:
    rows.append((body+'-'+label,row,body,'globe',1,50))
for label,row in [('pixel',pix),('pixel-radius',pix+' radius=3'),('min-hidden',pix+' min_radius_for_markers=0.51'),('max-hidden',pix+' max_radius=0.49'),('min-equal',pix+' min_radius=0.5'),('max-equal',pix+' max_radius=0.5'),('between',pix+' min_radius=0.49 max_radius=0.51')]:
    rows.append(('earth-'+label,row,'earth','globe',1,50))
for label,row in [('surface',surface),('lift',surface+' radius=1.4'),('equal',pix+' min_radius=0.5 max_radius=0.5'),('hidden',pix+' min_radius=0.51')]:
    rows.append(('magnified-'+label,row,'earth','globe',1.4,50))
for projection in ['rectangular','lambert','azimuthal','equal_area','orthographic']:
    for label,row in [('bare',''),('surface',surface),('radius',surface+' radius=3'),('min-hidden',surface+' min_radius=1.1'),('max-hidden',surface+' max_radius=0.4'),('equal',surface+(' min_radius=1 max_radius=1' if projection in ('azimuthal','equal_area') else (' min_radius=0.5 max_radius=0.5' if projection=='orthographic' else ' min_radius=0.45 max_radius=0.45')))]:
        rows.append((projection+'-'+label,row,'earth',projection,1,50))
rows.extend([('locale', '20 25 position=absolute image=none {%H:%M # UTC} timezone=UTC lang=C font=FreeMonoBold.ttf','earth','rectangular',1,50),('locale-control','20 25 position=absolute image=none {%H:%M # UTC} timezone=UTC font=FreeMonoBold.ttf','earth','rectangular',1,50)])
results={}
for name,row,body,projection,mag,radius in rows:
    results[name]=compare(name,row,body,projection,mag,radius)
(root/'comparison.json').write_text(json.dumps(results,indent=2)+'\n')
require_receipt(results, pinned_cases("marker-grammar-1.6.2.json"))

assert all(stats["pixels"] == 0 for stats in results.values()), results
digest = lambda name: results[name]["rust_sha256"]
for body in ("earth", "mars", "jupiter"):
    assert digest(body+"-bare") == digest(body+"-far") != digest(body+"-surface") != digest(body+"-lift")
assert digest("earth-surface") == digest("earth-radius-one")
assert digest("mars-surface") == digest("mars-radius-one")
assert digest("jupiter-surface") != digest("jupiter-radius-one")
assert digest("earth-pixel") == digest("earth-pixel-radius") == digest("earth-min-equal") == digest("earth-max-equal") == digest("earth-between")
assert digest("earth-min-hidden") == digest("earth-max-hidden") == digest("earth-bare") != digest("earth-pixel")
assert digest("magnified-surface") != digest("magnified-lift")
assert digest("magnified-equal") != digest("magnified-hidden")
for projection in ("rectangular","lambert","azimuthal","equal_area","orthographic"):
    assert digest(projection+"-surface") == digest(projection+"-radius") == digest(projection+"-equal")
    assert digest(projection+"-bare") == digest(projection+"-min-hidden") == digest(projection+"-max-hidden") != digest(projection+"-surface")
assert digest("locale") == digest("locale-control")
assert "[unsupported_marker_language]" in (root/"locale-rust.stderr").read_text()
print(f"{len(results)} exact visible and negative controls")
