#!/usr/bin/env python3
"""Compare live-data recovery to the released 2.2.4 and original 1.6.2."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import shutil
import tempfile
from fixture_png import rgba_or_rgb_pixels, write_rgb
from oracle_identity import pinned_cases, require_legacy_oracle, require_receipt, require_pinned_input

TLE = ('ISS (ZARYA)\n'
       '1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n'
       '2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n')
HEADER = ('OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,'
          'RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n')
CONTROL = '25544 "" color=0xE196CE trail={ground,-10,0,5}\n'
DECAY = '12345 "" color=0x00FF00 trail={ground,-10,0,5}\n'


def run(exe, args, folder):
    p = subprocess.run([exe, *args], cwd=folder, env={**os.environ,"TZ":"UTC"}, capture_output=True, timeout=30)
    if p.returncode:
        raise ValueError(f'{exe}: {args}: {p.stderr.decode(errors="replace")}')
    return p


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('renderer', type=Path)
    parser.add_argument('--released', type=Path, required=True)
    parser.add_argument('--oracle', type=Path, required=True)
    parser.add_argument('--font', type=Path, required=True)
    parser.add_argument('--json', type=Path)
    args = parser.parse_args()
    candidate, released, oracle = (p.resolve(strict=True) for p in (args.renderer,args.released,args.oracle))
    require_legacy_oracle(oracle, candidate, "optional-overlay-recovery-1.6.2-and-2.2.4.json")
    require_pinned_input(released, "optional-overlay-recovery-1.6.2-and-2.2.4.json", "released_sha256")
    require_pinned_input(args.font, "optional-overlay-recovery-1.6.2-and-2.2.4.json", "font_sha256")
    rows = []
    with tempfile.TemporaryDirectory(prefix='xp-optional-data-') as name:
        root = Path(name)
        for group in ('satellites','markers','images','fonts'):
            (root/group).mkdir()
        shutil.copyfile(args.font,root/'fonts/FreeMonoBold.ttf')
        (root/'satellites/iss.tle').write_text(TLE)
        (root/'satellites/iss').write_text(CONTROL)
        write_rgb(root/'images/pin.png', 5, 5, lambda x, y: (255,0,0))
        (root/'images/broken.png').write_text('not a complete image')
        (root/'markers/pins').write_text('40 20 image=pin.png\n')
        def compare(name, selectors, marker_rows, stamp='2004-01-05T12:40:00Z', original=True):
            (root/'markers/pins').write_text(marker_rows)
            scene = f'''schema_version=1
[camera]
projection='rectangular'
latitude_deg=13
longitude_deg=25
[clock]
utc='{stamp}'
[maps]
solid_rgb=[40,50,60]
[layers]
star_frequency=0
satellites={json.dumps(['satellites/'+v for v in selectors])}
markers=['markers/pins']
[output]
width=192
height=128
'''
            (root/'scene.toml').write_text(scene)
            new = run(candidate,['--scene','scene.toml','--output','-'],root)
            old = run(released,['--scene','scene.toml','--output','-'],root)
            new_pixels, old_pixels = map(rgba_or_rgb_pixels, (new.stdout,old.stdout))
            assert new_pixels == old_pixels, (name,'released mismatch')
            v=run(candidate,['--validate','--scene','scene.toml'], root)
            report=json.loads(v.stdout)
            assert report['valid']
            warnings=[d for d in report['diagnostics'] if d['severity']=='warning']
            row={'case':name,'released_exact':True,'rgb_channels':len(new_pixels),'sha256':hashlib.sha256(new_pixels).hexdigest(),'warnings':len(warnings)}
            if original:
                config='[earth]\nmap=none\ncolor=0x28323C\nmarker_file=pins\n'+''.join('satellite_file='+v+'\n' for v in selectors)
                (root/'legacy.conf').write_text(config)
                date=stamp[:10].replace('-','')+'.'+stamp[11:19].replace(':','')
                run(oracle,['-searchdir',str(root),'-config','legacy.conf','-target','earth','-latitude','13','-longitude','25','-date',date,'-starfreq','0','-geometry','192x128','-num_times','1','-projection','rectangular','-output','original.png'],root)
                cpp=rgba_or_rgb_pixels((root/'original.png').read_bytes())
                delta=[abs(a-b) for a,b in zip(new_pixels,cpp)]
                assert len(new_pixels)==len(cpp)
                mismatched=sum(v!=0 for v in delta)
                row['original_exact']=mismatched==0
                if name=='decayed-tle':
                    # Released 2.2.4 already refuses this extreme synthetic
                    # orbit; 1.6.2 displays it. Preserve shipped data recovery.
                    assert mismatched
                    row.update(original_differing_channels=mismatched, original_differing_pixels=sum(any(delta[i:i+3]) for i in range(0,len(delta),3)), original_max_delta=max(delta), original_sha256=hashlib.sha256(cpp).hexdigest())
                else:
                    assert not mismatched,(name,'original mismatch')
            if name in {'missing-selector','missing-catalog','unknown-id','corrupt-marker-icon','corrupt-satellite-icon','decayed-omm','five-day-decayed-omm','decayed-tle'}:
                assert warnings, name
            rows.append(row)
            print(json.dumps(row),flush=True)
            return new_pixels
        markers='40 20 image=pin.png\n'
        blank=compare('blank',[], '')
        marker_only=compare('healthy-marker',[],markers)
        assert marker_only != blank
        control=compare('healthy',['iss'],markers)
        assert control != marker_only
        assert control==compare('missing-selector',['iss','not-published'],markers)
        (root/'satellites/no-catalog').write_text('12345 "" color=0x00FF00\n')
        assert control==compare('missing-catalog',['iss','no-catalog'],markers)
        (root/'satellites/iss').write_text(CONTROL+DECAY)
        assert control==compare('unknown-id',['iss'],markers)
        (root/'satellites/iss').write_text(CONTROL)
        assert control==compare('corrupt-marker-icon',['iss'],markers+'10 10 image=broken.png\n')
        (root/'satellites/iss').write_text(CONTROL.strip()+' image=broken.png\n')
        compare('corrupt-satellite-icon',['iss'],markers)
        (root/'satellites/iss').write_text(CONTROL)
        (root/'satellites/iss.tle').unlink()
        healthy='Healthy,25544,2004-02-09T06:00:00Z,15.66405360,0.0006431,51.6297,78.4979,344.6528,119.5204,0,0,0\n'
        decaying='Decayed,12345,2004-01-05T12:28:09.630624Z,15.66405360,0.0006431,51.6297,78.4979,344.6528,119.5204,0.01,0,0\n'
        (root/'satellites/iss.omm.csv').write_text(HEADER+healthy+decaying)
        control=compare('healthy-omm',['iss'],markers,'2004-02-09T06:00:00Z',False)
        (root/'satellites/iss').write_text(CONTROL+DECAY)
        assert control==compare('decayed-omm',['iss'],markers,'2004-02-09T06:00:00Z',False)
        healthy=healthy.replace('2004-02-09T06:00:00Z','2004-01-10T12:28:00Z')
        decaying=decaying.replace('15.66405360','16.2')
        (root/'satellites/iss.omm.csv').write_text(HEADER+healthy+decaying)
        (root/'satellites/iss').write_text(CONTROL)
        healthy_five=compare('five-day-healthy-omm',['iss'],markers,'2004-01-10T12:28:00Z',False)
        (root/'satellites/iss').write_text(CONTROL+DECAY)
        assert healthy_five==compare('five-day-decayed-omm',['iss'],markers,'2004-01-10T12:28:00Z',False)
        # Matching TLE high-drag case; recompute checksums rather than
        # discarding malformed lines and mistaking parsing for decay.
        def line_checksum(line):
            value=sum(int(c) if c.isdigit() else 1 if c=='-' else 0 for c in line[:68]) % 10
            return line[:68]+str(value)
        _, a, b = TLE.splitlines()
        good_a=line_checksum(a[:18]+'04040.25000000'+a[32:])
        bad_a=line_checksum(a[:2]+'12345'+a[7:53]+' 10000+1'+a[61:])
        bad_b=line_checksum(b[:2]+'12345'+b[7:52]+'16.20000000'+b[63:])
        (root/'satellites/iss.omm.csv').unlink()
        (root/'satellites/iss.tle').write_text('Healthy\n'+good_a+'\n'+b+'\nDecayed\n'+bad_a+'\n'+bad_b+'\n')
        (root/'satellites/iss').write_text(CONTROL)
        healthy_tle=compare('healthy-tle',['iss'],markers,'2004-02-09T06:00:00Z',True)
        (root/'satellites/iss').write_text(CONTROL+DECAY)
        assert healthy_tle==compare('decayed-tle',['iss'],markers,'2004-02-09T06:00:00Z',True)
    require_receipt(rows, pinned_cases("optional-overlay-recovery-1.6.2-and-2.2.4.json"))
    if args.json:
        digest=lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
        receipt={'description':'Optional live overlay recovery, exact decoded RGB vs released 2.2.4 and original 1.6.2 where supported','released_sha256':digest(released),'candidate_sha256':digest(candidate),'oracle_sha256':digest(oracle),'font_sha256':digest(args.font),'cases':rows}
        args.json.write_text(json.dumps(receipt,indent=2)+'\n')


if __name__ == '__main__':
    main()
