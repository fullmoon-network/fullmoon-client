"""V3.1 reference: exact pixel-centre bilinear -> uint8 ties-to-even -> CHW f32.

No float coordinates: half-LSB decisions must not depend on NumPy, SIMD/FMA,
or a resize library. Matches pubg_events::ml, including ContentMap transforms.
Only numpy is needed; no model, network, or game process access.
"""
from math import gcd
import numpy as np

ROIS = [((0, 0, 320, 180), 160, 90),
        ((110, 114, 105, 24), 160, 44), ((212, 2, 106, 50), 160, 48),
        ((78, 4, 164, 48), 160, 44), ((78, 60, 164, 54), 160, 48),
        ((110, 158, 100, 16), 160, 16),
        ((106, 112, 112, 28), 224, 56), ((78, 60, 164, 54), 224, 72)]


def _axis(start, span, count, canon, origin, extent, size, dest_canon, reverse):
    result = []
    for i in range(count):
        n, d = 2 * start * count + (2 * i + 1) * span, 2 * count * canon
        if reverse:
            n = d - n
        # Map normalised window coordinate to output pixels, then shift -1/2.
        num = 2 * (origin * d + n * extent) * size - d * dest_canon
        den = 2 * d * dest_canon
        lo, rem = divmod(num, den)
        g = gcd(rem, den)
        result.append((max(0, min(size-1, lo)), max(0, min(size-1, lo+1)), rem//g, den//g))
    return np.asarray(result, dtype=np.int64)


def sample_u8(rgb, rect, out_w, out_h, content=None):
    h, w, _ = rgb.shape
    x, y, cw, ch, rotation, flipped = content or (0, 0, 320, 180, 0, False)
    rx, ry, rw, rh = rect
    # Which window axis supplies each output axis, and is it reversed?
    swap = rotation in (90, 270)
    rev_x = (rotation in (90, 180)) ^ (flipped and not swap)
    rev_y = (rotation in (180, 270)) ^ (flipped and swap)
    if swap:
        ax = _axis(ry, rh, out_h, 180, x, cw, w, 320, rev_x)[:, None, :]
        ay = _axis(rx, rw, out_w, 320, y, ch, h, 180, rev_y)[None, :, :]
    else:
        ax = _axis(rx, rw, out_w, 320, x, cw, w, 320, rev_x)[None, :, :]
        ay = _axis(ry, rh, out_h, 180, y, ch, h, 180, rev_y)[:, None, :]
    x0, x1, wx, dx = (ax[..., k] for k in range(4))
    y0, y1, wy, dy = (ay[..., k] for k in range(4))
    den = (dx * dy)[..., None]
    # int64 is sufficient for these fixed output sizes / canonical geometry.
    assert int(den.max()) <= np.iinfo(np.int64).max // 255
    wx, wy, dx, dy = (a[..., None] for a in (wx, wy, dx, dy))
    pixels = rgb.astype(np.int64)
    num = (pixels[y0, x0] * (dx-wx) * (dy-wy) + pixels[y0, x1] * wx * (dy-wy)
           + pixels[y1, x0] * (dx-wx) * wy + pixels[y1, x1] * wx * wy)
    q, rem = np.divmod(num, den)
    q += (2*rem > den) | ((2*rem == den) & ((q & 1) != 0))
    return q.astype(np.uint8).transpose(2, 0, 1)


def prepare_u8(rgb, content=None):
    """Return frame, hud, banner, center uint8 CHW, before normalisation."""
    parts = [sample_u8(rgb, rect, w, h, content) for rect, w, h in ROIS]
    return parts[0], np.concatenate(parts[1:6], axis=1), parts[6], parts[7]


def prepare(rgb, content=None):
    return tuple(t.astype(np.float32) / np.float32(127.5) - np.float32(1.0)
                 for t in prepare_u8(rgb, content))
