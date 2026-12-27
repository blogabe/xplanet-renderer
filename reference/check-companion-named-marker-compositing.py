#!/usr/bin/env python3
"""Varied-channel icon comparison: original vs preexisting Rust legacy vs authored companion markers."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fixture_png import rgba_or_rgb_pixels, write_rgb

RECEIPT=Path(__file__).with_name('receipts')/'companion-named-marker-compositing.json'
BASE='[default]\nmagnify=18\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=none\ncolor=0xCCCC99\nmagnify=40\n'
MARKER='marker_file=names\n'
ARGS=['-date','20040105.124000','-north','orbit','-radius','20','-origin','mars','-geometry','960x540','-starfreq','0','-target','moon']
def cases():
    yield 'bare',BASE,ARGS
    yield 'primary',BASE+MARKER,ARGS
    yield 'companion',BASE.replace('[moon]',MARKER+'[moon]'),ARGS
    yield 'combined',BASE.replace('[moon]',MARKER+'[moon]')+MARKER,ARGS
    yield 'same-body',BASE.replace('[moon]','marker_file=same-body\n[moon]'),ARGS
    yield 'light-bare',BASE,ARGS+['-light_time']
    yield 'light-primary',BASE+MARKER,ARGS+['-light_time']
    yield 'light-companion',BASE.replace('[moon]',MARKER+'[moon]'),ARGS+['-light_time']


def main():
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('renderer',type=Path,nargs='?'); p.add_argument('--oracle',type=Path); p.add_argument('--legacy-renderer',type=Path,required=True); p.add_argument('--capture-original',action='store_true'); a=p.parse_args()
    if not a.oracle or not a.renderer: p.error('original, prior development renderer and current renderer required')
    old=a.oracle.resolve(strict=True); new=a.renderer.resolve(strict=True); legacy=a.legacy_renderer.resolve(strict=True)
    expected={} if a.capture_original else json.loads(RECEIPT.read_text()); observed={}
    with TemporaryDirectory(prefix='xp-companion-named-') as tmp:
        root=Path(tmp); write_rgb(root/'pin.png',5,5,lambda x,y:(255,x*19,y*23)); write_rgb(root/'other.png',5,5,lambda x,y:(x*19,255,y*23)); (root/'names').write_text(''.join(f'position={body} image=pin.png\n' for body in ['sun','mercury','venus','mars','jupiter','saturn','uranus','neptune'])); (root/'same-body').write_text(''.join(f'{lat} {lon} position=earth image=other.png\n' for lat in (-55,-25,25,55) for lon in range(0,360,45))); (root/'empty-stars').write_text('# no stars\n'); (root/'rgb.txt').write_text('0 0 0 black\n255 255 255 white\n')
        def run(exe,args):
            c=subprocess.run([str(exe),*map(str,args)],cwd=root,env={**os.environ,'HOME':str(root),'TZ':'UTC'},capture_output=True,timeout=90)
            if c.returncode: raise ValueError(f'{args}: {c.stderr.decode(errors="replace")}')
            return c.stdout
        if old and 'Xplanet 1.6.2' not in run(old,['-version']).decode(errors='replace'): raise ValueError('expected independent 1.6.2 oracle')
        for name,conf,flags in cases():
            (root/'scene.conf').write_text(conf)
            args=['-searchdir',root,'-config','scene.conf','-starmap','empty-stars','-num_times','1','-output','original.png',*flags]
            run(old,args)
            original=rgba_or_rgb_pixels((root/'original.png').read_bytes())
            run(legacy,[*args[:9], 'legacy.png',*args[10:]])
            prior=rgba_or_rgb_pixels((root/'legacy.png').read_bytes())
            scene=root/'scene.toml'; scene.unlink(missing_ok=True)
            run(new,['--import-legacy','scene.conf','--write',scene.name,'--',*[f for f in flags if f!='-light_time']])
            if '-light_time' in flags: scene.write_text(scene.read_text().replace('[camera]','[camera]\nlight_time=true'))
            current=rgba_or_rgb_pixels(run(new,['--scene',scene,'--output','-']))
            if len(original)!=len(prior) or len(prior)!=len(current): raise ValueError('bad dimensions')
            difference=[abs(a-b) for a,b in zip(original,current)]
            digest=lambda x: hashlib.sha256(x).hexdigest()
            result={'original':digest(original),'prior_legacy':digest(prior),'current_authored':digest(current),'differing_pixels':sum(any(difference[i:i+3]) for i in range(0,len(difference),3)),'differing_channels':sum(bool(x) for x in difference),'max_channel_difference':max(difference)}
            observed[name]=result
            print(name,result,flush=True)
            if prior!=current: raise ValueError(f'{name}: authored change differs from prior legacy pixels')
            if name in expected and result!=expected[name]: raise ValueError(f'{name}: evidence changed')
    if a.capture_original: print(json.dumps(observed,indent=2))
    else: print(f'{len(observed)} prior legacy and current authored exact comparisons')

if __name__=='__main__': main()
