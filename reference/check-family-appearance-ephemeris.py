#!/usr/bin/env python3
"""Original native DE405 + visible Voyager annotation + target/companion Rayleigh."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from fixture_png import rgba_or_rgb_pixels

HERE = Path(__file__).parent
RECEIPT = HERE / 'receipts/family-appearance-ephemeris-1.6.2.json'
SPEC = importlib.util.spec_from_file_location('runtime_rayleigh', HERE/'check-runtime-rayleigh.py')
RAYLEIGH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RAYLEIGH)


def run(exe, args, root):
    p = subprocess.run([str(exe), *map(str,args)], cwd=root, env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=90)
    if p.returncode:
        raise ValueError(f'{args}: {p.stderr.decode(errors="replace")}')
    return p.stdout


def verify(path, expected):
    with path.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=expected:
            raise ValueError(f'wrong pinned input: {path.name}')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for key in ('renderer','oracle','de405','spice-dir','font'):
        parser.add_argument('--'+key,required=True,type=Path)
    args=parser.parse_args()
    receipt=json.loads(RECEIPT.read_text())
    source=json.loads((HERE/'receipts/native-jpl-spice-1.6.2.json').read_text())
    verify(args.oracle,source['oracle_executable_sha256'])
    verify(args.font,source['font_sha256'])
    inputs={k:args.spice_dir/k for k in source['kernel_sha256'] if k!='de405.bin'}
    inputs['de405.bin']=args.de405
    with TemporaryDirectory(prefix='xp-family-appearance-ephemeris-') as name:
        root=Path(name).resolve()
        RAYLEIGH.fixture(root)
        for k,path in inputs.items():
            verify(path,source['kernel_sha256'][k])
            shutil.copyfile(path,root/k)
        (root/'fonts').mkdir()
        font=root/'fonts/FreeMonoBold.ttf'
        shutil.copyfile(args.font,font)
        (root/'voyager.krn').write_text('\n'.join(str(root/k) for k in inputs if k!='de405.bin')+'\n')
        (root/'voyager').write_text('-32 {} relative_to=399 color=0xff0000 symbolsize=4\n')
        for body in ('titan','saturn'):
            results={}
            for case,air,annotation in [('both',True,True),('air',True,False),('annotation',False,True),('off',False,False)]:
                if body=='titan':
                    cfg='[titan]\nmap=day.png\nmagnify=4\n'+(RAYLEIGH.AIR.format(recipe='extended') if air else '')+'[saturn]\nmap=none\ncolor=0x335577\n'
                    maps='[maps]\nday="day.png"\n[system.bodies.titan]\nmagnify=4\n[system.bodies.saturn]\ncolor_rgb=[51,85,119]\n[system.bodies.saturn.maps]\nno_default_map=true\n'
                    lighting='[lighting.rayleigh]\n' if air else ''
                else:
                    cfg='[saturn]\nmap=none\ncolor=0x335577\n[titan]\nmap=day.png\nmagnify=4\n'+(RAYLEIGH.AIR.format(recipe='extended') if air else '')
                    maps='[maps]\nsolid_rgb=[51,85,119]\n[system.bodies.titan]\nmagnify=4\n[system.bodies.titan.maps]\nday="day.png"\n'
                    lighting='[system.bodies.titan.lighting.rayleigh]\n' if air else ''
                if air: lighting+='recipe="scattering/extended.recipe"\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n'
                scene=f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\nobserver_body="earth"\nfield_of_view_deg=0.1\n[clock]\nutc="1981-08-25T18:00:00Z"\nseed=1\n[output]\nwidth=960\nheight=540\n[layers]\nstar_frequency=0\n'+('spice_annotations=["voyager"]\n[spice]\nkernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]\nbodies=[]\n' if annotation else '')+'[ephemeris]\njpl_file="de405.bin"\n'+maps+lighting
                (root/'scene.conf').write_text(cfg)
                (root/'scene.toml').write_text(scene)
                original=['-searchdir',root,'-config','scene.conf','-target',body,'-origin','earth','-date','19810825.180000','-num_times','1','-geometry','960x540','-starfreq','0','-fov','0.1','-starmap','empty-stars','-font',font,'-fontsize','12','-output','cpp.png','-ephemeris_file',root/'de405.bin']
                if annotation: original+=['-spice_file',root/'voyager']
                run(args.oracle.resolve(),original,root)
                if not json.loads(run(args.renderer.resolve(),['--validate','--scene','scene.toml'],root)).get('valid'):
                    raise ValueError('native mixed scene refused')
                report=json.loads(run(args.renderer.resolve(),['--scene-dependencies-v1','--scene','scene.toml','--project-root',root],root))
                roles=[e['role'] for e in report['entries']]
                if roles.count('ephemeris.jpl_file')!=1 or roles.count('rayleigh.recipe')!=int(air) or roles.count('rayleigh.table')!=274*int(air) or roles.count('spice.kernels')!=2*int(annotation) or roles.count('layers.spice_annotations')!=int(annotation):
                    raise ValueError(f'wrong mixed dependency inventory: {body} {case}')
                run(args.renderer.resolve(),['--scene','scene.toml','--output','rust.png'],root)
                a=rgba_or_rgb_pixels((root/'cpp.png').read_bytes())
                b=rgba_or_rgb_pixels((root/'rust.png').read_bytes())
                key=f'{body}-{case}'
                if len(a)!=960*540*3 or a!=b or hashlib.sha256(a).hexdigest()!=receipt['sha256'][key]:
                    raise ValueError(f'mixed original witness differs: {key}')
                results[case]=a
                print(key,'exact',receipt['sha256'][key],flush=True)
            for x,y in [('both','air'),('both','annotation'),('air','off'),('annotation','off')]:
                count=sum(results[x][i:i+3]!=results[y][i:i+3] for i in range(0,len(results[x]),3))
                if count!=receipt['visible'][f'{body}-{x}-{y}'] or not count:
                    raise ValueError(f'inert or drifting control {body} {x} {y}')
                print(body,x,y,'visibly changed pixels',count,flush=True)
        print('8/8 mixed original family witnesses exact')


if __name__=='__main__':
    main()
