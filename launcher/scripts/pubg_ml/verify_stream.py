"""Replay local frames through Rust, require parity with Python, report fixed GT F1.

Requires fresh probability caches from cache.py, the *same embedded* ONNX model,
and the Rust test binary printed by `cargo test --offline -j 2 pubg_events`.
No network access. Fails on incomplete runs, drift, gate differences, or any
emission-set mismatch. Evaluates the unchanged +/-3-frame, 1:1 GT protocol.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import threading
import time
import numpy as np
from PIL import Image
from gate import CLASSES, simulate
from metrics import metrics

STATES = ['lobby_menu','loading','in_match_alive','in_match_dead']


def validate_cache(d, meta):
    """Reject malformed/partial caches before replay, including silent zip truncation."""
    n = int(d['n'])
    idx, flat = np.asarray(d['idx']), np.asarray(d['flat'])
    if n <= 0 or meta['n'] != n or meta['flat'] != flat.tolist():
        raise ValueError('cache metadata/count mismatch')
    for name, values in [('idx', idx), ('flat', flat)]:
        if values.ndim != 1 or not np.issubdtype(values.dtype, np.integer):
            # numpy encodes an empty list as float64; it contains no bad indices.
            if values.size or values.ndim != 1:
                raise ValueError(f'invalid {name} indices')
        if np.any(np.diff(values) <= 0):
            raise ValueError(f'non-increasing {name} indices')
    if not np.array_equal(np.sort(np.concatenate([idx, flat])), np.arange(n)):
        raise ValueError('cache does not partition the full capture clock')
    for name, width in [('ps', 4), ('pe', 6)]:
        values = np.asarray(d[name])
        if (values.shape != (len(idx), width) or not np.isfinite(values).all()
                or np.any(values < 0) or np.any(values > 1)
                or not np.allclose(values.sum(axis=1), 1, atol=1e-5, rtol=0)):
            raise ValueError(f'invalid {name} probabilities')
    if np.asarray(d['health']).shape != (len(idx),) or d['health'].dtype != np.bool_:
        raise ValueError('invalid health history')
    return n


def verify(vid, a):
    d = np.load(a.cache/(vid+'.npz'))
    meta = json.loads((a.cache/(vid+'.json')).read_text())
    if meta['model_sha256'] != hashlib.sha256(a.model.read_bytes()).hexdigest():
        raise ValueError('cache/model hash mismatch')
    expected_n = validate_cache(d, meta)
    files = sorted((a.frames/vid).glob('*.jpg'))
    if len(files) != expected_n:
        raise ValueError('frame count changed since caching')
    digest = hashlib.sha256()
    em, verdict = simulate(d['ps'],d['pe'],d['health'],indices=d['idx'])
    pys = {(f,c) for f,c,_ in em}
    pyv = {v['i']:v for v in verdict}
    flat = set(d['flat'].tolist())
    start = time.monotonic()
    proc = subprocess.Popen([str(a.binary),'pubg_events::tests::ml_probe_stream',
                             '--ignored','--exact','--nocapture','--test-threads=1'],
                            env=dict(os.environ,PUBG_ML='1'), stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    failures=[]
    def feed():
        try:
            for path in files:
                digest.update(path.name.encode()); digest.update(hashlib.sha256(path.read_bytes()).digest())
                with Image.open(path) as im:
                    if im.size != (640,360):
                        raise ValueError(f'Expected 640x360: {path}')
                    proc.stdin.write(im.convert('RGB').tobytes())
            proc.stdin.close()
        except Exception as e:
            failures.append(repr(e))
            proc.stdin.close()
    th=threading.Thread(target=feed,daemon=True)
    th.start()
    rust, rows, mismatches = set(), [], []
    diffs={'state_prob':0.,'event_prob':0.}
    frame_count=0
    headers=[]
    target=a.out/(vid+'.jsonl')
    if target.exists():
        proc.kill(); proc.wait()
        raise FileExistsError(target)
    with target.open('w') as out:
        for line in proc.stdout:
            if b'"probe_protocol"' in line:
                headers.append(json.loads(line[line.find(b'{'):]))
                continue
            k=line.find(b'{"events"')
            if k<0:
                continue
            j=json.loads(line[k:]); out.write(json.dumps(j,separators=(',',':'))+'\n')
            i=j['i']
            if i != frame_count:
                mismatches.append(dict(frame=i,error='non-sequential frame index'))
            frame_count+=1
            m=j.get('ml')
            if i in flat:
                if m is not None or j['events'] or not j['non_gameplay']:
                    mismatches.append(dict(frame=i,error='flat frame did not fail closed'))
                continue
            pv=pyv.get(i)
            if m is None or pv is None:
                mismatches.append(dict(frame=i,error='missing verdict'))
                continue
            for field,expected in [('state',STATES[pv['state']]),('event',CLASSES[pv['event']]),
                                   ('health_hud',pv['health_hud']),('gate_open',pv['gate_open'])]:
                if m[field] != expected:
                    mismatches.append(dict(frame=i,field=field,rust=m[field],python=expected))
            for field in diffs:
                if not np.isfinite(m[field]):
                    mismatches.append(dict(frame=i, field=field, error='non-finite probability'))
                diff=abs(m[field]-pv[field]); diffs[field]=max(diffs[field],diff)
            for e in j['events']:
                # Headshot+kill is one predicted frame, classified headshot.
                c=CLASSES.index(e['k'])
                if c == 2 and any(x['k']=='headshot' for x in j['events']):
                    continue
                rust.add((i,c)); rows.append((i,c,e['c']))
    stderr=proc.stderr.read().decode(errors='replace')
    rc=proc.wait(); th.join(timeout=10)
    (a.out/(vid+'.stderr')).write_text(stderr)
    if failures or rc or th.is_alive() or frame_count != expected_n:
        raise RuntimeError(dict(vid=vid,returncode=rc,errors=failures,frames=frame_count,expected=expected_n))
    if headers != [dict(probe_protocol=1, model_sha256=meta['model_sha256'], ml_enabled=True)]:
        raise ValueError('wrong/stale embedded Rust model or missing probe identity')
    if digest.hexdigest() != meta['frames_sha256']:
        raise ValueError('frame content changed since caching')
    gt_path=a.labels/('events_v3_'+vid+'.json')
    gt=json.loads(gt_path.read_text())['events']
    report=dict(video=vid,frames=frame_count,flat_frames=sorted(flat),**metrics(rows,gt),
                n_gt=len(gt),pred_frames=len(rust),emission_sets_equal=rust==pys,
                py_only=sorted(pys-rust),rust_only=sorted(rust-pys),verdict_mismatches=mismatches,
                max_state_prob_diff=diffs['state_prob'], max_event_prob_diff=diffs['event_prob'],
                frame_fpr=len(rust)/frame_count if not gt else None,
                model_sha256=meta['model_sha256'],frames_sha256=meta['frames_sha256'],
                binary_sha256=hashlib.sha256(a.binary.read_bytes()).hexdigest(),
                embedded_model_verified=True,
                gt_sha256=hashlib.sha256(gt_path.read_bytes()).hexdigest(),
                wall_seconds=time.monotonic()-start)
    (a.out/(vid+'.json')).write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(report),flush=True)
    if rust != pys or mismatches or max(diffs.values()) > .001:
        raise AssertionError('Rust/Python parity failed; see report')
    return report


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for arg in ['binary','model','cache','frames','labels','out']:
        ap.add_argument('--'+arg,required=True,type=Path)
    ap.add_argument('videos',nargs='+')
    a=ap.parse_args(); a.out.mkdir(parents=True,exist_ok=True)
    reports=[verify(vid,a) for vid in a.videos]
    (a.out/'report.json').write_text(json.dumps(reports,indent=2)+'\n')


if __name__ == '__main__':
    main()
