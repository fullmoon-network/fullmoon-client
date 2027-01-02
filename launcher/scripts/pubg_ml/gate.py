"""Float32 reference of the fail-closed V3.1 Rust streaming gate.

Indices supplied by the caller are actual capture ticks, including skipped flat
frames. Missing frames do not advance EMA, health history, or temporal inputs.
"""
import numpy as np

DEFAULT = dict(state_min=.50, state_alpha=.75, event_alpha=.60, event_min=.52,
               raw_min=.45, confirm=2, rearm=.20, chicken_min=.55,
               gate_raw_min=.80,
               cooldown_ms=[0, 666, 666, 666, 4995, 9990])
CLASSES = ['none', 'knock', 'kill', 'headshot', 'death', 'chicken_dinner']


def health_present(hud):
    rgb = (np.clip(hud[:, -4:, :], -1, 1) + np.float32(1)) * np.float32(127.5)
    r, g, b = rgb
    white = ((77*r + 150*g + 29*b) / 256 >= 160) & (rgb.max(0)-rgb.min(0) <= 55)
    return bool(white.any(0).mean() >= .20 and white.mean() >= .04)


def is_flat(tensor):
    span = tensor.max() - tensor.min()
    return not np.isfinite(span) or span < np.float32(.02)


def simulate(ps, pe, health, params=None, indices=None):
    p = dict(DEFAULT, **(params or {}))
    sa, ea = np.float32(p['state_alpha']), np.float32(p['event_alpha'])
    one = np.float32(1)
    armed, run = [True]*6, [0]*6
    last = [None]*6
    ring, pos = [False]*10, 0
    se = ee = None
    emissions, verdicts = [], []
    for tick, s, e, h in zip(range(len(ps)) if indices is None else indices, ps, pe, health):
        if se is None:
            se, ee = s.copy(), e.copy()
        else:
            se = sa*se + (one-sa)*s
            ee = ea*ee + (one-ea)*e
        ring[pos], pos = bool(h), (pos+1) % 10
        st, raw, ev = int(se.argmax()), int(e.argmax()), int(ee.argmax())
        gate = se[st] >= np.float32(p['state_min']) and (st == 3 or st == 2 and (
            sum(ring) >= 2 or (raw == 5 and e[5] >= np.float32(p['chicken_min']))
            or e[raw] >= np.float32(p['gate_raw_min'])))
        allowed = [False, st == 2, st == 2, st == 2, st in (2,3), st == 2]
        for c in range(6):
            run[c] = min(255, run[c]+1) if gate and allowed[c] and raw == c and e[c] >= np.float32(p['raw_min']) else 0
            if not armed[c] and ee[c] < np.float32(p['rearm']):
                armed[c] = True
        if gate and allowed[ev] and ev and ee[ev] >= np.float32(p['event_min']) and run[ev] >= p['confirm']:
            cool = last[ev] is None or (int(tick)-last[ev])*333 >= p['cooldown_ms'][ev]
            if armed[ev] and cool:
                emissions.append((int(tick), ev, float(ee[ev])))
                armed[ev], last[ev], run[ev] = False, int(tick), 0
        verdicts.append(dict(i=int(tick), state=st, state_prob=float(se[st]), event=ev,
                             event_prob=float(ee[ev]), health_hud=bool(h), gate_open=bool(gate)))
    return emissions, verdicts
