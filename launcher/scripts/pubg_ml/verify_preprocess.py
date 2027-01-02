"""Compare every f32 input byte of sampled local frames, independently of ONNX."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import threading
import numpy as np
from PIL import Image
from preprocess import prepare


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for k in ['binary','frames','out']:
        ap.add_argument('--'+k,required=True,type=Path)
    ap.add_argument('--samples',type=int,default=64)
    ap.add_argument('videos',nargs='+')
    a=ap.parse_args();expected=[];raws=[]
    if a.samples < 1:
        raise ValueError('--samples must be positive')
    if a.out.exists():
        raise FileExistsError(a.out)
    for vid in a.videos:
        files=sorted((a.frames/vid).glob('*.jpg'))
        if not files:raise ValueError(vid)
        selected=np.unique(np.linspace(0,len(files)-1,a.samples,dtype=int))
        for i in selected:
            with Image.open(files[i]) as im:
                rgb=np.asarray(im.convert('RGB'))
            assert rgb.shape == (360,640,3)
            expected.append(dict(video=vid,frame=int(i),sha256=[hashlib.sha256(t.astype('<f4').tobytes()).hexdigest() for t in prepare(rgb)]))
            raws.append(rgb.tobytes())
    p=subprocess.Popen([str(a.binary),'pubg_events::tests::ml_preprocess_probe_stream',
                        '--exact','--ignored','--nocapture','--test-threads=1'],
                       stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    errors=[]
    def feed():
        try:
            for raw in raws:p.stdin.write(raw)
            p.stdin.close()
        except Exception as e:errors.append(repr(e))
    th=threading.Thread(target=feed,daemon=True);th.start();actual=[]
    for line in p.stdout:
        k=line.find(b'{"input_i"')
        if k>=0:actual.append(json.loads(line[k:]))
    err=p.stderr.read().decode(errors='replace');rc=p.wait();th.join(timeout=5)
    if rc or errors or th.is_alive() or len(actual)!=len(expected):
        raise RuntimeError(dict(returncode=rc,errors=errors,stderr=err,frames=len(actual),expected=len(expected)))
    mismatches=[]
    for i,(want,got) in enumerate(zip(expected,actual)):
        if got['input_i'] != i or got['sha256'] != want['sha256']:
            mismatches.append(dict(expected=want,actual=got))
    report=dict(frames=len(actual),tensors=4*len(actual),mismatches=mismatches,
                binary_sha256=hashlib.sha256(a.binary.read_bytes()).hexdigest(),
                max_input_lsb_diff=0 if not mismatches else None, frames_detail=expected)
    a.out.write_text(json.dumps(report,indent=2)+'\n')
    print('frames',len(actual),'tensors',4*len(actual),'mismatches',len(mismatches),flush=True)
    if mismatches:raise AssertionError('input tensor bytes differ')


if __name__=='__main__':main()
