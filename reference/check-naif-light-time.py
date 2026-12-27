#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare real original geometric and apparent NAIF cameras and SPICE annotations."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).parent
from fixture_png import write_rgb, rgba_or_rgb_pixels

rdir=HERE/'receipts'
CAM=json.loads((rdir/'authored-naif-camera-1.6.2.json').read_text())
ANN=json.loads((rdir/'authored-spice-1.6.2.json').read_text())
WIDTH,HEIGHT=720,360

def verify(path,digest):
    with path.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=digest:
            raise ValueError(f'wrong pinned input: {path.name}')

def check_pixels(path):
    pixels=rgba_or_rgb_pixels(path.read_bytes())
    if len(pixels)==WIDTH*HEIGHT*4:
        pixels=bytes(c for i,c in enumerate(pixels) if i%4!=3)
    assert len(pixels)==WIDTH*HEIGHT*3
    return pixels

def compare(name,light,orig,actual):
    a,b=orig,actual
    d=[i for i,(l,k) in enumerate(zip(a,b)) if l!=k]; px=sorted({i//3 for i in d}); bbox=[min(p%WIDTH for p in px),min(p//WIDTH for p in px),max(p%WIDTH for p in px),max(p//WIDTH for p in px)] if px else None
    row=dict(case=name,light_time=light,channels=len(d),pixels=len(px),max=max((abs(a[i]-b[i]) for i in d),default=0),bbox=bbox,original_sha256=hashlib.sha256(a).hexdigest(),rust_sha256=hashlib.sha256(b).hexdigest(),original_nonblack=sum(any(a[i:i+3]) for i in range(0,len(a),3)),rust_nonblack=sum(any(b[i:i+3]) for i in range(0,len(b),3)))
    print(row,flush=True);return row

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('renderer','oracle','spice-dir','font'):
        p.add_argument('--'+key,type=Path,required=True)
    p.add_argument('--de405',type=Path)
    p.add_argument('--json',type=Path)
    p.add_argument('--legacy-renderer',type=Path)
    args=p.parse_args();verify(args.oracle,CAM['oracle_executable_sha256']);verify(args.font,CAM['font_sha256'])
    r=args.renderer.resolve();c=args.oracle.resolve();rows=[];images={}
    with TemporaryDirectory(prefix='xp-naif-light-') as name:
        root=Path(name).resolve()
        for k,digest in CAM['kernel_sha256'].items():
            verify(args.spice_dir/k,digest);shutil.copyfile(args.spice_dir/k,root/k)
        if args.de405:
            digest=json.loads((rdir/'native-jpl-spice-1.6.2.json').read_text())['kernel_sha256']['de405.bin']
            verify(args.de405,digest);shutil.copyfile(args.de405,root/'de405.bin')
        (root/'fonts').mkdir();font=root/'fonts/FreeMonoBold.ttf';shutil.copyfile(args.font,font)
        write_rgb(root/'day.png',128,64,lambda x,y:(80+x,100+y,130))
        (root/'scene.conf').write_text('[saturn]\nmap=day.png\n[earth]\nmap=day.png\n')
        (root/'aim.conf').write_text('[earth]\nmap=none\n[saturn]\nmap=none\n')
        (root/'annotation.conf').write_text('[earth]\nmap=day.png\n')
        (root/'camera').write_text('');(root/'camera.krn').write_text('\n'.join(str(root/k) for k in CAM['kernel_sha256'])+'\n')
        (root/'voyager.krn').write_text((root/'camera.krn').read_text())
        camera_modes=[('analytic',False),('analytic',True)]
        if args.de405:camera_modes.append(('de405',False))
        for provider,label in camera_modes:
          for name,case in CAM['cases'].items():
            is_origin=name.startswith('origin-');target=case.get('target','earth');origin=case.get('observer_body',f"naif{case.get('observer_naif_id')}");aim=case.get('aim_naif_id');proj=case.get('projection','globe');fov=case.get('field_of_view_deg');maps='day="day.png"' if is_origin else 'solid_rgb=[0,0,255]'
            camera=[f'projection="{proj}"']
            for k in ('observer_body','observer_naif_id','aim_naif_id','field_of_view_deg'):
                if k in case:camera.append(f'{k}={json.dumps(case[k])}')
            for light in (False,True):
                scene=f'schema_version=1\n[target]\nbody="{target}"\n[camera]\n'+ '\n'.join(camera)+f'\nlight_time={str(light).lower()}\n[clock]\nutc="{CAM["utc"]}"\nseed=1\n[maps]\n{maps}\n[output]\nwidth=720\nheight=360\n[layers]\nstar_frequency=0\n[spice]\nkernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]\nbodies=[]\n'
                if provider=='de405':scene+='[ephemeris]\njpl_file="de405.bin"\n'
                if label:scene+='[label]\nfont="fonts/FreeMonoBold.ttf"\noffset="+10+10"\nsize=12\ncolor_rgb=[255,0,0]\ndate_format="%Y-%m-%d %H:%M:%S"\n'
                (root/'scene.toml').write_text(scene)
                original=[c,'-searchdir',str(root),'-config',str(root/('scene.conf' if is_origin else 'aim.conf')),'-date','19810825.180000','-num_times','1','-geometry','720x360','-starfreq','0','-origin',origin,'-target',f'naif{aim}' if aim is not None else target,'-font',str(font),'-fontsize','12','-output','cpp.png','-spice_file',str(root/'camera')]
                if proj!='globe':original+=['-projection',proj]
                if fov:original+=['-fov',str(fov)]
                if provider=='de405':original+=['-ephemeris_file',str(root/'de405.bin')]
                if label:original+=['-label','-labelpos','+10+10','-color','255,0,0','-date_format','%Y-%m-%d %H:%M:%S']
                if light:original+=['-light_time']
                for cmd in ([r,'--scene','scene.toml','--output','rust.png'],original):
                    run=subprocess.run(cmd,cwd=root,capture_output=True,timeout=60)
                    if run.returncode:raise ValueError(f'{name} {light} {cmd}: {run.stderr.decode(errors="replace")}')
                a,b=check_pixels(root/'cpp.png'),check_pixels(root/'rust.png');key='camera-'+name+('-de405' if provider=='de405' else '')+('-status' if label else '');rows.append(compare(key,light,a,b));images[(key,light)]=(a,b)
        for provider in ('analytic','de405') if args.de405 else ('analytic',):
            for name,record in ANN['records'].items():
                for light in (False,True):
                    (root/'voyager').write_text(record+'\n')
                    scene=f'schema_version=1\n[target]\nbody="earth"\n[camera]\nprojection="rectangular"\nlight_time={str(light).lower()}\n[clock]\nutc="{ANN["utc"]}"\nseed=1\n[maps]\nday="day.png"\n[output]\nwidth=720\nheight=360\n[layers]\nstar_frequency=0\n'
                    if record:scene+='spice_annotations=["voyager"]\n[spice]\nkernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]\nbodies=[]\n'
                    if provider=='de405':scene+='[ephemeris]\njpl_file="de405.bin"\n'
                    (root/'scene.toml').write_text(scene)
                    original=[c,'-searchdir',str(root),'-config','annotation.conf','-date','19810825.180000','-num_times','1','-geometry','720x360','-starfreq','0','-projection','rectangular','-font',str(font),'-fontsize','12','-output','cpp.png']
                    if record:original+=['-spice_file',str(root/'voyager')]
                    if provider=='de405':original+=['-ephemeris_file',str(root/'de405.bin')]
                    if light:original+=['-light_time']
                    for cmd in ([r,'--scene','scene.toml','--output','rust.png'],original):
                        run=subprocess.run(cmd,cwd=root,capture_output=True,timeout=60)
                        if run.returncode:raise ValueError(f'{provider} {name} {light} {cmd}: {run.stderr.decode(errors="replace")}')
                    a,b=check_pixels(root/'cpp.png'),check_pixels(root/'rust.png');key='annotation-'+provider+'-'+name;rows.append(compare(key,light,a,b));images[(key,light)]=(a,b)
        (root/'globe.conf').write_text('[saturn]\nmap=day.png\n[earth]\nmap=none\n')
        for scope,fov in [('saturn',.5),('saturn',.05),('aim',.1),('aim',.01)]:
          for light in (False,True):
            for name,row in [('control',''),('marker','-32 relative_to=399 "V2" color=0xff0000 symbolsize=4'),('trail','-32 relative_to=399 "V2" color=0xff0000 symbolsize=4 trail={-1,1,0.02}')]:
                (root/'voyager').write_text(row+'\n');maps='day="day.png"' if scope=='saturn' else 'solid_rgb=[0,0,255]';camera=f'observer_body="earth"\nfield_of_view_deg={fov}' + ('\naim_naif_id=-32' if scope=='aim' else '')
                scene=f'schema_version=1\n[target]\nbody="{"saturn" if scope=="saturn" else "earth"}"\n[camera]\n{camera}\nlight_time={str(light).lower()}\n[clock]\nutc="1981-08-25T18:00:00Z"\nseed=1\n[maps]\n{maps}\n[layers]\nstar_frequency=0\n'+('spice_annotations=["voyager"]\n' if row else '')+('[spice]\nkernels=["de440s.bsp","Voyager_2.m05016u.merged.bsp"]\nbodies=[]\n' if row or scope=='aim' else '')+f'[output]\nwidth={WIDTH}\nheight={HEIGHT}\n';(root/'scene.toml').write_text(scene)
                original=[c,'-searchdir',str(root),'-config','globe.conf' if scope=='saturn' else 'aim.conf','-date','19810825.180000','-num_times','1','-geometry',f'{WIDTH}x{HEIGHT}','-starfreq','0','-origin','earth','-target','saturn' if scope=='saturn' else 'naif-32','-fov',str(fov),'-font',str(font),'-fontsize','12','-output','cpp.png']+(['-spice_file','voyager'] if row or scope=='aim' else [])+(['-light_time'] if light else [])
                for cmd in ([r,'--scene','scene.toml','--output','rust.png'],original):
                    run=subprocess.run(cmd,cwd=root,capture_output=True,timeout=60)
                    if run.returncode:raise ValueError(f'{scope} {fov} {light} {name}: {run.stderr.decode(errors="replace")}')
                a,b=check_pixels(root/'cpp.png'),check_pixels(root/'rust.png');key=f'globe-{scope}-{fov}-{name}';rows.append(compare(key,light,a,b));images[(key,light)]=(a,b)
        if args.legacy_renderer:
            common=['-searchdir',str(root),'-config','scene.conf','-date','19810825.180000','-geometry','720x360','-starfreq','0','-origin','naif-32','-target','saturn','-fov','20','-font',str(font),'-fontsize','12','-spice_file','camera','-light_time','-num_times','2','-wait','0','-timewarp','0']
            for exe,tag in [(args.legacy_renderer.resolve(),'legacy-rust'),(c,'legacy-original')]:
                run=subprocess.run([exe,*common,'-output',tag+'.png'],cwd=root,capture_output=True,timeout=60)
                if run.returncode:raise ValueError(run.stderr.decode(errors='replace'))
            for i in range(2):
                a,b=check_pixels(root/f'legacy-original{i}.png'),check_pixels(root/f'legacy-rust{i}.png');rows.append(compare(f'legacy-repeat-{i}',True,a,b))
            assert check_pixels(root/'legacy-original0.png') != check_pixels(root/'legacy-original1.png'), 'inert legacy repetition'
    visibility=[]
    for (name,light),(a,b) in images.items():
        if light:
            prev=images[(name,False)][0];visibility.append(dict(case=name,retarded_vs_geometric_components=sum(x!=y for x,y in zip(prev,a))))
    for name in ('analytic','de405') if args.de405 else ('analytic',):
        for light in (False,True):
            for a,b in [('control','marker'),('marker','trail')]:
                x=images[(f'annotation-{name}-{a}',light)][0];y=images[(f'annotation-{name}-{b}',light)][0];visibility.append(dict(case=f'annotation-{name}-{a}-{b}',light_time=light,visible_components=sum(s!=t for s,t in zip(x,y))))
    for scope,fov in [('saturn',.5),('saturn',.05),('aim',.1),('aim',.01)]:
        for row in ('marker','trail'):
            masks=[]
            for light in (False,True):
                annotated=images[(f'globe-{scope}-{fov}-{row}',light)][0]
                control=images[(f'globe-{scope}-{fov}-control',light)][0]
                masks.append({i//3 for i in range(0,len(annotated),3) if annotated[i:i+3]!=control[i:i+3]})
            moved=len(masks[0]^masks[1]);visibility.append(dict(case=f'globe-{scope}-{fov}-{row}',retarded_overlay_mask_changed_pixels=moved))
            assert moved>0,f'inert retarded annotation mask {scope}/{fov}/{row}'
    report={'scope':'Original Xplanet 1.6.2, Apple silicon, pinned FreeType 2.15.0 and CSPICE N0067. Direct camera and rectangular/globe annotations only.', 'oracle_sha256':CAM['oracle_executable_sha256'], 'font_sha256':CAM['font_sha256'], 'kernel_sha256':CAM['kernel_sha256'], 'cases':rows,'visibility':visibility}
    if args.json:args.json.write_text(json.dumps(report,indent=2)+'\n')
    else:
        receipt=json.loads((rdir/'naif-spice-light-time-1.6.2.json').read_text())
        expected={(row['case'],row['light_time']):row for row in receipt['cases']}
        assert all(expected[(row['case'],row['light_time'])]==row for row in rows),'approved original receipt differs'
    assert all(row['channels']==0 and row['original_nonblack']>0 for row in rows), 'original comparison failed'
    print(f'{len(rows)}/{len(rows)} exact original decoded witnesses')

if __name__=='__main__':main()
