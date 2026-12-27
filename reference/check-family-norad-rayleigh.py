#!/usr/bin/env python3
"""Independent 1.6.2 NORAD camera and active atmosphere mixed witnesses."""
import argparse
import os
import hashlib
import subprocess
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import importlib.util
from fixture_png import rgba_or_rgb_pixels

R=Path(__file__).parent
spec=importlib.util.spec_from_file_location('runtime',R/'check-runtime-rayleigh.py')
runtime=importlib.util.module_from_spec(spec); spec.loader.exec_module(runtime)
spec=importlib.util.spec_from_file_location('norad',R/'check-norad-camera.py')
norad=importlib.util.module_from_spec(spec); spec.loader.exec_module(norad)
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--renderer',type=Path,required=True)
parser.add_argument('--oracle',type=Path,required=True)
args=parser.parse_args()
oracle=args.oracle.resolve(strict=True)
renderer=args.renderer.resolve(strict=True)
expected=json.loads((R/'receipts/family-norad-rayleigh-1.6.2.json').read_text())['expected']
def run(exe,args,root):
 p=subprocess.run([str(exe),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
 if p.returncode: raise RuntimeError(f'{exe} {args}: {p.stderr.decode()} {p.stdout.decode()[:500]}')
 return p.stdout
with TemporaryDirectory(prefix='xp-family-norad-air-') as name:
 root=Path(name).resolve(); runtime.fixture(root)
 (root/'iss.tle').write_text(norad.TLE)
 (root/'iss').write_text('# no annotations\n')
 for body in ['earth','moon']:
  results={}
  for air in [False,True]:
   conf='[earth]\nmap=day.png\nsatellite_file=iss\n'+(runtime.AIR.format(recipe='extended') if air and body=='earth' else '')+'[moon]\nmap=day.png\n'+(runtime.AIR.format(recipe='extended') if air and body=='moon' else '')
   (root/'legacy.conf').write_text(conf)
   fov='\nfield_of_view_deg=1.0' if body=='moon' else ''
   scene=f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\nobserver_norad_id=25544\nnorad_catalog="iss.tle"{fov}\n[clock]\nutc="{norad.UTC}"\n[maps]\nday="day.png"\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n'
   if air:scene+='[lighting.rayleigh]\nrecipe="scattering/extended.recipe"\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n'
   (root/'scene.toml').write_text(scene)
   args=['-searchdir',root,'-config','legacy.conf','-target',body,'-origin','norad25544','-date',norad.DATE,'-geometry','128x96','-starfreq','0','-starmap','empty-stars','-num_times','1','-output','cpp.png']
   if fov:args+=['-fov','1']
   run(oracle,args,root)
   run(renderer,['--validate','--scene','scene.toml'],root)
   run(renderer,['--scene','scene.toml','--output','rust.png'],root)
   a=rgba_or_rgb_pixels((root/'cpp.png').read_bytes()); b=rgba_or_rgb_pixels((root/'rust.png').read_bytes())
   label=f"{body}-{'on' if air else 'off'}"
   if len(a)!=128*96*3 or a!=b or hashlib.sha256(a).hexdigest()!=expected[label]:
    raise ValueError(f"{label}: original/candidate/pinned RGB disagreement")
   results[air]=a
   print(label, expected[label], flush=True)
  changed=sum(results[True][i:i+3]!=results[False][i:i+3] for i in range(0,len(results[True]),3))
  if changed!=128*96:
   raise ValueError(f"{body}: expected all pixels changed; got {changed}")
  print(body, 'visible', changed, flush=True)
