"""Build fresh V3.1 probability caches from authorised local JPEG frames.

python cache.py --model model.onnx --frames /path/frames --out /path/cache VID...
No downloads. Flat frames are excluded; idx retains the original capture clock.
"""
import argparse
import hashlib
import json
from pathlib import Path
import time
import numpy as np
import onnxruntime as ort
from PIL import Image
from preprocess import prepare
from gate import health_present, is_flat


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for arg in ['model', 'frames', 'out']:
        ap.add_argument('--'+arg, required=True, type=Path)
    ap.add_argument('videos', nargs='+')
    a = ap.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    opt = ort.SessionOptions()
    opt.intra_op_num_threads, opt.inter_op_num_threads = 2, 1
    sess = ort.InferenceSession(str(a.model), opt, providers=['CPUExecutionProvider'])
    for vid in a.videos:
        target = a.out / (vid+'.npz')
        if target.exists():
            raise FileExistsError(target)  # never silently reuse stale probabilities
        start = time.monotonic()
        ps, pe, health, idx, flat = [], [], [], [], []
        previous = None
        files = sorted((a.frames / vid).glob('*.jpg'))
        if not files:
            raise ValueError(f'No frames for {vid}')
        digest = hashlib.sha256()
        for i, path in enumerate(files):
            digest.update(path.name.encode())
            digest.update(hashlib.sha256(path.read_bytes()).digest())
            with Image.open(path) as im:
                rgb = np.asarray(im.convert('RGB'))
            ts = prepare(rgb)
            if is_flat(ts[0]) or is_flat(ts[1]):
                flat.append(i)
                continue
            bprev, cprev = previous or ts[2:]
            feed = dict(zip(['frame','hud','banner','center','banner_prev','center_prev'],
                            [t[None] for t in (*ts,bprev,cprev)]))
            sl, el = sess.run(None, feed)
            def softmax(x):
                ex = np.exp(x[0]-x.max(), dtype=np.float32)
                # Match Rust's left-to-right f32 reduction, not pairwise sum.
                total = np.float32(0)
                for value in ex:
                    total += value
                return ex/total
            ps.append(softmax(sl)); pe.append(softmax(el)); health.append(health_present(ts[1])); idx.append(i)
            previous = ts[2:]
            if i % 1000 == 0:
                print(vid, i, '/',len(files), round(time.monotonic()-start,1), flush=True)
        np.savez_compressed(target, ps=np.asarray(ps), pe=np.asarray(pe), health=health, idx=idx,
                            n=len(files), flat=flat)
        meta = dict(video=vid, n=len(files), flat=flat, model_sha256=hashlib.sha256(a.model.read_bytes()).hexdigest(),
                    frames_sha256=digest.hexdigest(), wall_seconds=time.monotonic()-start)
        target.with_suffix('.json').write_text(json.dumps(meta, indent=2)+'\n')
        print('DONE',meta,flush=True)


if __name__ == '__main__':
    main()
