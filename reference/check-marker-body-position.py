#!/usr/bin/env python3
"""Replay original-C++ geometric named-body marker witnesses.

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
require_legacy_oracle(cpp, rust, "marker-body-position-1.6.2.json")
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
def compare(name,row,body='earth',projection='rectangular',lat=13,lon=25,mag=1,date=date):
    (root/'markers/pins').write_text(row+'\n')
    radius_line='radius_percent=50\n' if projection=='globe' else ''
    (root/(name+'.toml')).write_text(f"""schema_version=1
[target]
body='{body}'
magnify={mag}
[camera]
projection='{projection}'
latitude_deg={lat}
longitude_deg={lon}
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
    (root/(name+'.conf')).write_text(f'[{body}]\nmap=none\ncolor=0x28323C\nmarker_file=pins\nmagnify={mag}\n')
    datearg=date[:10].replace('-','')+'.'+date[11:19].replace(':','')
    args=['-searchdir',str(root),'-config',name+'.conf','-target',body,'-latitude',str(lat),'-longitude',str(lon),'-date',datearg,'-starfreq','0','-geometry','192x128','-num_times','1','-output',name+'-cpp.png']
    if projection=='globe':args.extend(['-radius','50'])
    else: args.extend(['-projection',projection])
    run(cpp,args,name+'-cpp')
    run(rust,['--scene',name+'.toml','--output',name+'-rust.png'],name+'-rust')
    result=stats(rgba_or_rgb_pixels((root/(name+'-rust.png')).read_bytes()),rgba_or_rgb_pixels((root/(name+'-cpp.png')).read_bytes()))
    print(name,json.dumps(result),flush=True)
    return result
style=' color=0xFF00FF symbolsize=5'
rows=[]
for body,other in [('earth','sun'),('mars','earth'),('jupiter','io')]:
  for label,row in [('bare',''),('named','position='+other+style),('ordered','symbolsize=5 position='+other+' color=0xFF00FF'),('same','27 position='+body+' 41'+style),('coords','27 41'+style),('radius','radius=1.4 position='+other+style)]:
    rows.append((body+'-rect-'+label,row,body,'rectangular',13,25,1,date))
for label,row in [('bare',''),('sun','position=sun'+style),('radius','radius=1.4 position=sun'+style),('hidden','position=sun min_radius=0.51'+style),('equal','position=sun min_radius=0.5 max_radius=0.5'+style)]:
    rows.append(('earth-globe-'+label,row,'earth','globe',-15,120,1,date))
for label,row in [('bare',''),('sun','position=sun'+style),('radius','radius=1.4 position=sun'+style)]:
    rows.append(('earth-far-'+label,row,'earth','globe',15,-60,1,date))
for label,row in [('bare',''),('sun','position=sun'+style),('radius','radius=1.4 position=sun'+style)]:
    rows.append(('earth-mag-'+label,row,'earth','globe',-15,120,1.4,date))
for label,row in [('bare',''),('io','position=io'+style),('radius-one','position=io radius=1'+style),('radius','radius=1.4 position=io'+style)]:
    rows.append(('jupiter-globe-'+label,row,'jupiter','globe',0,-135,1,date))
for label,row in [('bare',''),('moon','position=moon'+style),('sun','position=sun'+style)]:
    rows.append(('earth-lambert-'+label,row,'earth','lambert',13,25,1,date))
for label,row in [('bare',''),('moon','position=moon'+style),('sun','position=sun'+style)]:
    rows.append(('earth-epoch2-'+label,row,'earth','rectangular',13,25,1,'2026-12-04T09:02:00Z'))
results={}
for case in rows:
    results[case[0]]=compare(*case)
(root/'comparison.json').write_text(json.dumps(results,indent=2)+'\n')
require_receipt(results, pinned_cases("marker-body-position-1.6.2.json"))

assert all(stats["pixels"] == 0 for stats in results.values()), results
digest = lambda name: results[name]["rust_sha256"]
for body in ("earth","mars","jupiter"):
    prefix = body+"-rect-"
    assert digest(prefix+"bare") != digest(prefix+"named") == digest(prefix+"ordered") == digest(prefix+"radius")
    assert digest(prefix+"same") == digest(prefix+"coords") != digest(prefix+"bare")
assert digest("earth-globe-bare") == digest("earth-globe-hidden") != digest("earth-globe-sun") == digest("earth-globe-equal")
assert digest("earth-globe-radius") != digest("earth-globe-sun")
assert digest("earth-far-bare") == digest("earth-far-sun") == digest("earth-far-radius")
assert digest("earth-mag-bare") != digest("earth-mag-sun") != digest("earth-mag-radius")
assert digest("jupiter-globe-bare") != digest("jupiter-globe-io") != digest("jupiter-globe-radius")
assert digest("earth-lambert-bare") != digest("earth-lambert-moon") != digest("earth-lambert-sun")
assert digest("earth-epoch2-bare") != digest("earth-epoch2-moon") != digest("earth-epoch2-sun")
# Check marker-induced deltas rather than the changing illuminated surface.
def overlay_changes(case, bare):
    data = rgba_or_rgb_pixels((root/(case+"-rust.png")).read_bytes())
    clear = rgba_or_rgb_pixels((root/(bare+"-rust.png")).read_bytes())
    return {i//3 for i in range(0,len(data),3) if data[i:i+3] != clear[i:i+3]}
assert overlay_changes("earth-rect-named","earth-rect-bare") != overlay_changes("earth-epoch2-sun","earth-epoch2-bare")
print(f"{len(results)} exact visible and negative controls")
