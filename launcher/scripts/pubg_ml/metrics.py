"""Fixed V3 evaluation protocol: same-kind +/-3 capture ticks, greedy 1:1."""
from gate import CLASSES


def metrics(emissions, gt, tol=3):
    pairs = []
    for pi, (frame, kind, _) in enumerate(emissions):
        for gi, g in enumerate(gt):
            compatible = CLASSES[kind] == g['kind'] or kind == 3 and g['kind'] == 'kill'
            if compatible and abs(frame-g['frame']) <= tol:
                pairs.append((abs(frame-g['frame']), frame, gi, pi))
    used_g, used_p = set(), set()
    for _, _, gi, pi in sorted(pairs):
        if gi not in used_g and pi not in used_p:
            used_g.add(gi); used_p.add(pi)
    tp, fp, fn = len(used_g), len(emissions)-len(used_p), len(gt)-len(used_g)
    return dict(tp=tp,fp=fp,fn=fn,f1=2*tp/max(2*tp+fp+fn,1),
                precision=tp/max(tp+fp,1), recall=tp/max(tp+fn,1))
