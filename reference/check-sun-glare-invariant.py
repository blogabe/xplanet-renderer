#!/usr/bin/env python3
"""Pin the narrow white-on-white Sun glare correction, not an oracle tolerance."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
from tempfile import TemporaryDirectory

HERE=Path(__file__).resolve().parent
SPEC=importlib.util.spec_from_file_location('rayleigh_witness',HERE/'check-runtime-rayleigh.py')
R=importlib.util.module_from_spec(SPEC); SPEC.loader.exec_module(R)
RECEIPT=HERE/'receipts'/'xp2-glare-white.json'
CASES={
    'distant-saturated': ('distant-saturated',False),
    'distant-saturated-rgba': ('distant-saturated',True),
    'distant-no': ('distant-no',False),
}


def digest(data): return hashlib.sha256(data).hexdigest()


def diff(a,b,channels):
    if len(a)!=len(b): raise ValueError('frame size changed')
    offsets=[i for i,(x,y) in enumerate(zip(a,b)) if x!=y]
    return {'pixels':len({i//channels for i in offsets}), 'channels':len(offsets),
            'max_channel_delta':max((abs(a[i]-b[i]) for i in offsets),default=0),
            'offset_sha256':digest(b''.join(i.to_bytes(8,'little') for i in offsets))}


def authored(exe,root,name,rgba,settings):
    scene=root/(name+'.toml'); png=root/(name+'.png')
    R.run(exe,['--import-legacy','legacy.conf','--write',scene.name,'--',*settings],root)
    if rgba: scene.write_text(scene.read_text().replace('[output]','[output]\ntransparent=true'))
    R.run(exe,['--scene',scene,'--output',png],root)
    return R.pixels(png,rgba,settings)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer',type=Path)
    parser.add_argument('--oracle',type=Path)
    parser.add_argument('--pre-fix',type=Path)
    parser.add_argument('--no-glare-only',action='store_true',help='check original no-glare fixture through development compatibility CLI')
    parser.add_argument('--measure',action='store_true',help='print prospective receipt, never replace published hashes')
    args=parser.parse_args()
    if args.measure and not (args.oracle and args.pre_fix): parser.error('--measure requires original and pre-fix renderer')
    renderer=args.renderer.resolve(strict=True)
    original=args.oracle.resolve(strict=True) if args.oracle else None
    old=args.pre_fix.resolve(strict=True) if args.pre_fix else None
    receipt=json.loads(RECEIPT.read_text()) if RECEIPT.exists() else {}
    pinned=receipt.get('cases',{}) if not args.measure else {}
    result={}
    with TemporaryDirectory(prefix='xp-glare-invariant-') as name:
        root=Path(name);R.fixture(root)
        if original and b'Xplanet 1.6.2\n' not in R.run(original,['-version'],root): raise ValueError('expected Xplanet 1.6.2')
        if args.no_glare_only:
            config,settings,_=R.CASES['distant-saturated']
            (root/'legacy.conf').write_text(config)
            for label,exe in [('candidate',renderer),('original',original)]:
                if exe is None: continue
                png=root/(label+'-no-glare.png')
                R.run(exe,['-searchdir',root,'-config','legacy.conf','-starmap','empty-stars','-num_times','1','-output',png,*settings,'-glare','0'],root)
                sha=digest(R.pixels(png,False,settings))
                if sha!=receipt['no_glare_original_sha256']: raise ValueError(f'{label}: exact no-glare control mismatch: {sha}')
                print(label,'no-glare control exact',sha,flush=True)
            return 0
        for name,(case,rgba) in CASES.items():
            config,settings,_=R.CASES[case];(root/'legacy.conf').write_text(config)
            b=authored(renderer,root,name+'-new',rgba,settings); channels=4 if rgba else 3
            entry={'corrected_rust_sha256':digest(b)}
            if old:
                before=authored(old,root,name+'-old',rgba,settings)
                entry['pre_fix_rust_sha256']=digest(before)
                entry['pre_fix_to_corrected']=diff(before,b,channels)
                if any(x!=y and (x!=254 or y!=255 or (channels==4 and i%4==3)) for i,(x,y) in enumerate(zip(before,b))):
                    raise ValueError(f'{name}: correction changed anything other than 254→255 RGB')
                if name=='distant-no' and before!=b: raise ValueError('disabled atmosphere control changed')
            if original:
                png=root/(name+'-original.png')
                R.run(original,['-searchdir',root,'-config','legacy.conf','-starmap','empty-stars','-num_times','1',('-transpng' if rgba else '-output'),png,*settings],root)
                a=R.pixels(png,rgba,settings)
                entry['original_sha256']=digest(a)
                entry['original_to_corrected']=diff(a,b,channels)
                if any(x!=y and (x!=254 or y!=255 or (channels==4 and i%4==3)) for i,(x,y) in enumerate(zip(a,b))):
                    raise ValueError(f'{name}: corrected-original difference is not exclusively saturated RGB 254→255')
                if old: entry['original_to_pre_fix']=diff(a,before,channels)
                if name=='distant-no' and a!=b: raise ValueError('disabled original witness changed')
            if not args.measure:
                for key,value in entry.items():
                    if pinned[name].get(key)!=value: raise ValueError(f'{name}: {key} mismatch: {value}')
            print(name,json.dumps(entry),flush=True);result[name]=entry
    if args.measure: print(json.dumps(result,indent=2))
    return 0


if __name__=='__main__': raise SystemExit(main())
