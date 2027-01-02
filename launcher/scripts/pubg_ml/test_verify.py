"""The verifier itself must fail closed on stale, partial, or invalid evidence."""
import unittest
import numpy as np
from verify_stream import validate_cache


class CacheContractTest(unittest.TestCase):
    def setUp(self):
        self.data = dict(n=np.array(4), idx=np.array([0, 2, 3]), flat=np.array([1]),
                         ps=np.full((3, 4), .25, np.float32),
                         pe=np.full((3, 6), 1/6, np.float32), health=np.ones(3, bool))
        self.meta = dict(n=4, flat=[1])

    def test_complete_capture_clock(self):
        self.assertEqual(validate_cache(self.data, self.meta), 4)

    def test_partial_duplicate_or_reordered_clock_rejected(self):
        for idx in [[0, 2], [0, 2, 2], [3, 2, 0], [-1, 2, 3]]:
            with self.subTest(idx=idx), self.assertRaises(ValueError):
                validate_cache(dict(self.data, idx=np.array(idx)), self.meta)

    def test_nonfinite_and_unnormalized_probabilities_rejected(self):
        for bad in [np.nan, np.inf, -.1, 1.1, .5]:
            d = dict(self.data, pe=self.data['pe'].copy())
            d['pe'][0, 0] = bad
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate_cache(d, self.meta)

    def test_silent_zip_truncation_rejected(self):
        for key in ['ps', 'pe', 'health']:
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate_cache(dict(self.data, **{key: self.data[key][:-1]}), self.meta)

    def test_empty_flat_cache_is_valid(self):
        d = dict(self.data, n=np.array(3), idx=np.arange(3), flat=np.array([]))
        self.assertEqual(validate_cache(d, dict(n=3, flat=[])), 3)

    def test_stale_metadata_rejected(self):
        with self.assertRaises(ValueError):
            validate_cache(self.data, dict(n=3, flat=[1]))
        with self.assertRaises(ValueError):
            validate_cache(self.data, dict(n=4, flat=[]))


if __name__ == '__main__':
    unittest.main()
