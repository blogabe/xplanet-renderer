#!/usr/bin/env python3
"""Original 1.6.2 audit corrections: hemisphere limits and pre-halo body culling.

The named exact cases are hard gates. The optional native lane additionally
pins specifically identified existing one-code-value residuals by both hashes,
not by a general numerical tolerance. No private data is used.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels as rgb

HERE=Path(__file__).parent
RECEIPT=HERE/'receipts/audit-geometry-1.6.2.json'
RAYLEIGH=runpy.run_path(str(HERE/'check-runtime-rayleigh.py'))
NORAD=runpy.run_path(str(HERE/'check-norad-camera.py'))

def run(exe,args,root,good=True):
    p=subprocess.run([str(exe),*map(str,args)], cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=60)
    if good and p.returncode:
        raise ValueError(f'{exe.name}: {args}: {p.stderr.decode(errors="replace")}')
    return p

def digest(data): return hashlib.sha256(data).hexdigest()

def compare(name,a,b,channels,observed):
    if len(a)!=len(b) or len(a)%channels:
        raise ValueError(f'{name}: image size/channel mismatch')
    row=dict(original_sha256=digest(a),candidate_sha256=digest(b),pixels=sum(a[i:i+channels]!=b[i:i+channels] for i in range(0,len(a),channels)),channels=sum(x!=y for x,y in zip(a,b)),max=max(abs(x-y) for x,y in zip(a,b)))
    observed[name]=row
    print(name,row,flush=True)
    return row

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--renderer',type=Path,required=True)
    parser.add_argument('--legacy-renderer',type=Path,required=True)
    parser.add_argument('--oracle',type=Path,required=True)
    parser.add_argument('--spk',type=Path)
    parser.add_argument('--font',type=Path)
    parser.add_argument('--measure',action='store_true',help='emit measurements only; no receipt is written')
    args=parser.parse_args();B=args.renderer.resolve(strict=True);D=args.legacy_renderer.resolve(strict=True);P=args.oracle.resolve(strict=True)
    if bool(args.spk)!=bool(args.font):parser.error('native lane requires both SPK and matching FreeType font')
    expected={} if args.measure else json.loads(RECEIPT.read_text())['cases']; observed={}
    with TemporaryDirectory(prefix='xp-audit-geometry-') as name:
        root=Path(name);RAYLEIGH['fixture'](root);(root/'markers').mkdir()
        (root/'iss.tle').write_text(NORAD['TLE']);(root/'iss').write_text('# no annotations\n')
        def source(name,conf,options,alpha=False,authored=True,note=None):
            (root/'legacy.conf').write_text(conf)
            legacy=['-searchdir',root,'-config','legacy.conf','-starmap','empty-stars','-num_times','1',*options]
            output=['-transpng' if alpha else '-output','original.png'];run(P,[*legacy,*output],root);a=rgb((root/'original.png').read_bytes())
            run(D,[*legacy,'-transpng' if alpha else '-output','legacy.png'],root);b=rgb((root/'legacy.png').read_bytes())
            if a!=b and 'residual' not in name: raise ValueError(f'{name}: legacy candidate differs')
            if authored:
                scene=root/(name+'.toml')
                output=run(B,['--import-legacy','legacy.conf','--write',scene.name,'--',*options],root)
                if note and note not in output.stderr.decode():raise ValueError(f'{name}: missing normalization note')
                if alpha:scene.write_text(scene.read_text().replace('[output]','[output]\ntransparent=true'))
                if not json.loads(run(B,['--validate','--scene',scene],root).stdout)['valid']:raise ValueError(f'{name}: validation refused')
                b=rgb(run(B,['--scene',scene,'--output','-'],root).stdout)
                if a!=b:raise ValueError(f'{name}: authored candidate differs')
            compare(name,a,b,4 if alpha else 3,observed)
            return a
        if not args.spk:
            hemi=['-target','earth','-date','20261204.030200','-geometry','300x300','-latitude','13','-longitude','25','-starfreq','0','-projection','hemisphere']
            cfg='[earth]\nmap=day.png\nmarker_file=pins\n'
            for radius,threshold in [('default',.225),('30',.15)]:
                images={}
                for label,field,offset in [('min-below','min_radius',-.025),('min-equal','min_radius',0),('min-above','min_radius',.025),('max-below','max_radius',-.025),('max-equal','max_radius',0),('max-above','max_radius',.025)]:
                    (root/'markers/pins').write_text(f'10 20 {{}} color={{255,0,255}} symbolsize=6 {field}={threshold+offset:.3f}\n')
                    key=f'hemisphere-{radius}-{label}'
                    images[label]=source(key,cfg,hemi+([] if radius=='default' else ['-radius',radius]))
                assert images['min-below']==images['min-equal']==images['max-equal']==images['max-above']
                assert images['min-above']==images['max-below']!=images['min-equal']
            io='[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\n[jupiter]\nmap=none\ncolor=0x335577\n[io]\nmap=none\ncolor=0xCCCC99\n'
            air=RAYLEIGH['AIR'].format(recipe='extended').replace('rayleigh_limb_scale=1.5','rayleigh_limb_scale=10000')
            for body,date in [('earth','20310625.000000'),('moon','20240906.000000')]:
                options=['-target',body,'-origin','jupiter','-date',date,'-geometry','300x300','-radius','15','-starfreq','0']
                for alpha in (False,True):
                    pix='rgba' if alpha else 'rgb';off=source(f'halo-{body}-{pix}-off',io,options,alpha);on=source(f'halo-{body}-{pix}-on',io+air,options,alpha);assert off==on
            # All six explicit/inherited legacy no-op cases retain the exact image.
            for body in ('earth','jupiter','saturn'):
                options=['-target',body,'-date','20261204.030200','-geometry','160x120','-starfreq','0']+(['-projection','rectangular'] if body=='earth' else [])
                plain=f'[{body}]\nmap=day.png\n';air=RAYLEIGH['AIR'].format(recipe='extended')
                off=source(f'import-{body}-off',plain,options)
                for inherited in (False,True):
                    conf=('[default]\n'+air+plain if inherited else plain+air)
                    kind='inherited' if inherited else 'explicit'
                    on=source(f'import-{body}-{kind}',conf,options,note='projected flat maps' if body=='earth' else 'flattened Jupiter and Saturn');assert off==on
            for name,body,fov,roll,north in [('sun','sun',1,60,'orbit'),('mercury','mercury',45,31,'body'),('moon','moon',75,60,'terrestrial'),('saturn-residual-a','saturn',5,0,'galactic'),('saturn-residual-b','saturn',5,60,'galactic'),('saturn-residual-c','saturn',1,31,'galactic')]:
                conf='[earth]\nmap=day.png\nsatellite_file=iss\n[moon]\nmap=day.png\n'+(f'[{body}]\nmap=day.png\n' if body not in ('earth','moon') else '')
                options=['-target',body,'-origin','norad25544','-date',NORAD['DATE'],'-geometry','180x120','-starfreq','0','-fov',str(fov),'-rotate',str(roll),'-north',north]
                a=source(f'norad-{name}',conf,options,authored=False)
                scene=f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\nobserver_norad_id=25544\nnorad_catalog="iss.tle"\nfield_of_view_deg={fov}\nnorth="{north}"\nroll_deg={roll}\n[clock]\nutc="{NORAD["UTC"]}"\nseed=1\n[maps]\nday="day.png"\n[layers]\nstar_frequency=0\n[output]\nwidth=180\nheight=120\n'
                for companion in ('earth','moon'):
                    if body!=companion:scene+=f'\n[system.bodies.{companion}.maps]\nday="day.png"\n'
                (root/'norad.toml').write_text(scene);b=rgb(run(B,['--scene','norad.toml','--output','-'],root).stdout)
                if 'residual' in name:
                    assert observed[f'norad-{name}']['candidate_sha256']==digest(b)
                else: assert a==b
            # Original legacy near-moon pointing correction; independent import must remain exact.
            conf='[earth]\nmap=day.png\n[moon]\nmap=day.png\n[jupiter]\nmap=none\n[io]\nmap=none\n'+RAYLEIGH['AIR'].format(recipe='extended').replace('rayleigh_limb_scale=1.5','rayleigh_limb_scale=10000')
            source('near-phobos',conf,['-target','earth','-origin','phobos','-date','20350310.053841','-geometry','180x120','-starfreq','0','-fov','45'])
        if args.spk:
            spk=args.spk.resolve(strict=True);font=args.font.resolve(strict=True)
            (root/'fonts').mkdir();shutil.copyfile(font,root/'fonts/FreeMonoBold.ttf');shutil.copyfile(spk,root/'de440s.bsp');(root/'camera').write_text('# no annotations\n');(root/'camera.krn').write_text(str(root/'de440s.bsp')+'\n')
            for name,observer,body,utc,light in [('earth-jupiter-geometric',399,'jupiter','2014-10-07T00:00:00Z',False),('earth-jupiter-apparent',399,'jupiter','2014-10-07T00:00:00Z',True),('jupiter-venus-geometric',5,'venus','2022-12-08T00:06:22Z',False),('jupiter-venus-apparent',5,'venus','2022-12-08T00:06:22Z',True),('earth-venus-apparent-residual-a',399,'venus','2022-12-08T00:06:22Z',True),('earth-venus-apparent-residual-b',399,'venus','2005-05-15T08:46:50Z',True),('moon-jupiter-geometric-residual',301,'jupiter','2009-01-14T22:45:16Z',False),('moon-venus-apparent-residual',301,'venus','2005-05-15T08:46:50Z',True)]:
                (root/'legacy.conf').write_text(f'[{body}]\nmap=day.png\n');date=utc[:10].replace('-','')+'.'+utc[11:19].replace(':','')
                scene=f'schema_version=1\n[target]\nbody="{body}"\n[camera]\nprojection="globe"\nobserver_naif_id={observer}\nfield_of_view_deg=30\nlight_time={str(light).lower()}\n[clock]\nutc="{utc}"\nseed=1\n[maps]\nday="day.png"\n[layers]\nstar_frequency=0\n[spice]\nkernels=["de440s.bsp"]\nbodies=[]\n[output]\nwidth=300\nheight=300\n';(root/'naif.toml').write_text(scene)
                base=['-searchdir',root,'-config','legacy.conf','-spice_file','camera','-date',date,'-geometry','300x300','-starfreq','0','-starmap','empty-stars','-num_times','1','-target',body,'-origin',f'naif{observer}','-fov','30']+(['-light_time'] if light else [])
                run(P,[*base,'-output','original.png'],root);a=rgb((root/'original.png').read_bytes());b=rgb(run(B,['--scene','naif.toml','--output','-'],root).stdout);run(D,[*base,'-output','legacy.png'],root);assert b==rgb((root/'legacy.png').read_bytes());row=compare('naif-'+name,a,b,3,observed)
                if 'residual' not in name and row['channels']:raise ValueError(name+' differs')
    if args.measure:
        print(json.dumps(observed,indent=2));return 0
    for name,row in observed.items():
        if expected.get(name)!=row:raise ValueError(f'{name}: exact receipt drift')
    print(len(observed),'exact pinned witnesses/explicit residual identities; no tolerance',flush=True)
    return 0
if __name__=='__main__':raise SystemExit(main())
