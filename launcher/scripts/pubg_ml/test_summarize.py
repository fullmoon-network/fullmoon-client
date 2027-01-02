import copy
import unittest
from summarize import summarize


class HoldoutGateTest(unittest.TestCase):
    def setUp(self):
        self.manifest = dict(splits=dict(holdout=['lobby', 'EbKxv1FYYac', 'hard']),
                             videos={v: dict(frames=100) for v in ['lobby', 'EbKxv1FYYac', 'hard']})
        base = dict(model_sha256='model', binary_sha256='binary', embedded_model_verified=True,
                    frames=100, emission_sets_equal=True, verdict_mismatches=[], py_only=[],
                    rust_only=[], max_state_prob_diff=0., max_event_prob_diff=0.)
        self.rows = [dict(base, video=v, tp=tp, fp=fp, fn=fn, n_gt=tp+fn, pred_frames=tp+fp)
                     for v, tp, fp, fn in [('lobby', 0, 0, 0), ('EbKxv1FYYac', 8, 1, 1),
                                           ('hard', 8, 1, 1)]]

    def test_full_gate(self):
        self.assertTrue(summarize(self.rows, self.manifest, 'model')['passed'])

    def test_cannot_omit_low_score_video(self):
        with self.assertRaises(ValueError):
            summarize(self.rows[:-1], self.manifest, 'model')

    def test_primary_pass_does_not_hide_pooled_failure(self):
        self.rows[2].update(tp=0, fp=10, fn=9, pred_frames=10)
        result = summarize(self.rows, self.manifest, 'model')
        self.assertGreater(result['historical_eb_f1'], .7)
        self.assertFalse(result['passed'])

    def test_lobby_zero_is_exact_not_rounded_percent(self):
        self.rows[0].update(fp=1, pred_frames=1)
        self.assertFalse(summarize(self.rows, self.manifest, 'model')['passed'])

    def test_negative_or_noninteger_counts_rejected(self):
        for key, value in [('fp', -1), ('tp', 2.5), ('fn', True)]:
            rows = copy.deepcopy(self.rows)
            rows[1][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                summarize(rows, self.manifest, 'model')

    def test_stale_binary_model_nan_or_missing_capture_fail(self):
        changes = [dict(model_sha256='old'), dict(binary_sha256='old'),
                   dict(max_state_prob_diff=float('nan')), dict(embedded_model_verified=False),
                   dict(frames=99), dict(tp=9)]
        for change in changes:
            rows = copy.deepcopy(self.rows)
            rows[1].update(change)
            with self.subTest(change=change):
                self.assertFalse(summarize(rows, self.manifest, 'model')['passed'])


if __name__ == '__main__':
    unittest.main()
