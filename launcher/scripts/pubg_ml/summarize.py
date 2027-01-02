"""Close the fixed V3.1 holdout gate without omitting low-scoring videos.

Requires the full video-level holdout from the immutable V3 manifest. Reports
all per-video results and pooled gameplay F1, plus the historical Eb gate.
This tool never selects models, thresholds, tolerances, anchors, or splits.
"""
import argparse
import hashlib
import json
from pathlib import Path


def summarize(reports, manifest, model_sha256, minimum=.70):
    expected = manifest['splits']['holdout']
    names = [row['video'] for row in reports]
    if len(set(names)) != len(names) or set(names) != set(expected):
        raise ValueError('report must contain every holdout video exactly once')
    rows = {row['video']: row for row in reports}
    failures = []
    for vid in expected:
        row = rows[vid]
        if (row['model_sha256'] != model_sha256
                or not row.get('embedded_model_verified')
                or not row['emission_sets_equal']
                or row['verdict_mismatches'] or row['py_only'] or row['rust_only']
                or not 0 <= row['max_state_prob_diff'] <= .001
                or not 0 <= row['max_event_prob_diff'] <= .001):
            failures.append(f'{vid}: runtime/model parity')
        for key in ['frames', 'tp', 'fp', 'fn', 'n_gt', 'pred_frames']:
            if type(row[key]) is not int or row[key] < 0:
                raise ValueError(f'{vid}: invalid {key}')
        if row['pred_frames'] > row['frames']:
            failures.append(f'{vid}: multiple predictions counted per capture')
        if row['frames'] != manifest['videos'][vid]['frames']:
            failures.append(f'{vid}: incomplete capture')
        if row['tp'] + row['fn'] != row['n_gt'] or row['tp'] + row['fp'] != row['pred_frames']:
            failures.append(f'{vid}: invalid confusion counts')
    binary_hashes = {r.get('binary_sha256') for r in reports}
    if len(binary_hashes) != 1 or None in binary_hashes:
        failures.append('mixed/missing Rust binary identity')
    gameplay = [rows[v] for v in expected if rows[v]['n_gt'] > 0]
    guards = [rows[v] for v in expected if rows[v]['n_gt'] == 0]
    if not guards or not gameplay:
        raise ValueError('both a lobby guard and gameplay holdout are required')
    tp, fp, fn = (sum(r[k] for r in gameplay) for k in ['tp', 'fp', 'fn'])
    pooled = 2*tp/max(2*tp+fp+fn, 1)
    if pooled < minimum:
        failures.append(f'pooled gameplay F1 {pooled:.8f} < {minimum}')
    primary = rows['EbKxv1FYYac']
    primary_f1 = 2*primary['tp']/max(2*primary['tp']+primary['fp']+primary['fn'], 1)
    if primary_f1 < minimum:
        failures.append(f'Eb historical F1 {primary_f1:.8f} < {minimum}')
    lobby_predictions = sum(r['pred_frames'] for r in guards)
    lobby_frames = sum(r['frames'] for r in guards)
    if lobby_predictions:
        failures.append('lobby FPR is not zero')
    return dict(passed=not failures, failures=failures, threshold=minimum,
                model_sha256=model_sha256, binary_sha256=next(iter(binary_hashes)),
                protocol='frozen V3 video split; +/-3 original frames; greedy 1:1',
                gameplay=dict(tp=tp, fp=fp, fn=fn, f1=pooled,
                              precision=tp/max(tp+fp, 1), recall=tp/max(tp+fn, 1)),
                historical_eb_f1=primary_f1,
                lobby=dict(pred_frames=lobby_predictions, frames=lobby_frames,
                           frame_fpr=lobby_predictions/lobby_frames), videos=reports)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for name in ['report', 'manifest', 'model', 'out']:
        ap.add_argument('--'+name, required=True, type=Path)
    a = ap.parse_args()
    result = summarize(json.loads(a.report.read_text()), json.loads(a.manifest.read_text()),
                       hashlib.sha256(a.model.read_bytes()).hexdigest())
    with a.out.open('x') as out:
        out.write(json.dumps(result, indent=2, allow_nan=False)+'\n')
    print(json.dumps({k: v for k, v in result.items() if k != 'videos'}, allow_nan=False))
    if not result['passed']:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
