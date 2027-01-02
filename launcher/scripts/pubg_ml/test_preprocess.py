import hashlib
from fractions import Fraction
import json
from pathlib import Path
import unittest
import numpy as np
from preprocess import prepare, sample_u8


def pattern(w, h):
    y, x = np.indices((h, w))
    return np.stack([(7*x+13*y)%256, (3*x+29*y)%256, (11*x+5*y)%256], 2).astype(np.uint8)


def golden():
    cases = [dict(w=w,h=h,content=None) for w,h in [(640,360),(321,181),(13,7),(1920,1080)]]
    cases += [dict(w=641,h=359,content=[-17,11,280,192,r,f])
              for r in [0,90,180,270] for f in [False,True]]
    for case in cases:
        case['sha256'] = [hashlib.sha256(t.tobytes()).hexdigest()
                          for t in prepare(pattern(case['w'],case['h']),case['content'])]
    return cases


class PreprocessTest(unittest.TestCase):
    def test_golden(self):
        self.assertEqual(golden(), json.loads(Path(__file__).with_name('preprocess_golden.json').read_text()))

    def test_independent_fraction_sampler_all_transforms(self):
        # Scalar Fraction oracle, intentionally not the vectorised axis helper.
        rgb = pattern(17, 11)
        rect = (13, 19, 279, 151)
        for rotation in [0, 90, 180, 270]:
            for flipped in [False, True]:
                content = (-17, 11, 280, 192, rotation, flipped)
                actual = sample_u8(rgb, rect, 7, 5, content)
                for j in range(5):
                    for i in range(7):
                        u = (13 + Fraction(2*i+1, 14)*279) / 320
                        v = (19 + Fraction(2*j+1, 10)*151) / 180
                        if flipped:
                            u = 1-u
                        x, y = {0: (u,v), 90: (1-v,u),
                                180: (1-u,1-v), 270: (v,1-u)}[rotation]
                        x = (-17 + x*280)*Fraction(17,320)-Fraction(1,2)
                        y = (11 + y*192)*Fraction(11,180)-Fraction(1,2)
                        x0, y0 = x.numerator//x.denominator, y.numerator//y.denominator
                        wx, wy = x-x0, y-y0
                        for c in range(3):
                            def at(xx, yy):
                                return int(rgb[max(0,min(10,yy)),max(0,min(16,xx)),c])
                            value = (at(x0,y0)*(1-wx)*(1-wy) + at(x0+1,y0)*wx*(1-wy)
                                     + at(x0,y0+1)*(1-wx)*wy + at(x0+1,y0+1)*wx*wy)
                            self.assertEqual(int(actual[c,j,i]), round(value),
                                             (rotation,flipped,i,j,c))

    def test_half_lsb_ties_even(self):
        rgb = np.asarray([[[0,1,2],[1,2,3]]],dtype=np.uint8)
        # One output pixel covers both source pixels with weights 1/2.
        self.assertEqual(sample_u8(rgb,(0,0,320,180),1,1)[:,0,0].tolist(), [0,2,2])

    def test_constant_and_clipping(self):
        for byte in [0,1,127,128,254,255]:
            ts=prepare(np.full((9,17,3),byte,np.uint8),(-900,-300,100,100,270,True))
            for t in ts:
                self.assertTrue(np.all(t == np.float32(byte)/np.float32(127.5)-np.float32(1)))


if __name__ == '__main__':
    unittest.main()
