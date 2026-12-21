"""ROM-free checks for combining independent native profile passes."""
import unittest

import profile_run as profile


class ProfileTests(unittest.TestCase):
    def setUp(self):
        self.case = dict(first=2, trials=[])
        self.identity = dict(first=2, content_id='a' * 64, digest='b' * 64)
        self.counters = {'cpu.dispatch': [0, 3], 'dist.cpu.op.add': [0, 1],
                         'dist.cpu.op.call': [0, 2], 'api.calls': [0, 1], 'dist.api.math': [0, 1]}

    def test_window_bounds_and_defaults(self):
        self.assertEqual(profile.window(1, None, None), 120)
        self.assertEqual(profile.window(3599, None, 3600), 2)
        self.assertEqual(profile.window(3600, 1, None), 1)
        for args in [(0, 3, 3), (2, 3, 3), (4, None, 3), (1, 0, None), (3600, 2, None)]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                profile.window(*args)

    def test_matching_passes_preserve_trial_order_and_idle_steps(self):
        for trial in ([17, 19], [11, 20]):
            profile.add_pass(self.case, dict(self.identity, ns=trial), 2, False)
        profile.add_pass(self.case, dict(self.identity, counters=self.counters), 2, True)
        self.assertEqual(self.case['trials'], [[17, 19], [11, 20]])
        self.assertEqual(self.case['counters'], self.counters)

    def test_refuses_changed_identity_or_window(self):
        profile.add_pass(self.case, dict(self.identity, ns=[1, 2]), 2, False)
        for key, value in [('digest', 'c' * 64), ('content_id', 'd' * 64), ('first', 1)]:
            row = dict(self.identity, counters=self.counters)
            row[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                profile.add_pass(self.case, row, 2, True)

    def test_rejects_invalid_times_and_inconsistent_per_step_work(self):
        for counters in ([], {'bad': 1}, None):
            with self.assertRaises(ValueError):
                profile.add_pass(self.case, dict(self.identity, counters=counters), 2, True)
        for times in (1, [1], [0, 1], [True, 4], [1, 2**53]):
            with self.assertRaises(ValueError):
                profile.add_pass(self.case, dict(self.identity, ns=times), 2, False)
        for dispatch in ([0], [1, 2], [-1, 4]):
            self.counters['cpu.dispatch'] = dispatch
            with self.assertRaises(ValueError):
                profile.add_pass(self.case, dict(self.identity, counters=self.counters), 2, True)


if __name__ == '__main__':
    unittest.main()
