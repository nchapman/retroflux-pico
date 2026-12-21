"""ROM-free checks for the reviewed gameplay gate."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import gameplay


class GameplayTests(unittest.TestCase):
    def test_deterministic_batch_omits_only_known_unstable_routes(self):
        with tempfile.TemporaryDirectory() as tmp:
            folders = []
            for name in gameplay.routes():
                folder = Path(tmp) / name
                folder.mkdir()
                folders.append(str(folder))
                trial = dict(case=name, recording_checksum=name, rgb_sha256=['a'], steps_per_update=1)
                event = dict(recording_checksum=name, frame=1, event='Jump')
                (folder / 'trial.json').write_text(json.dumps(trial))
                (folder / 'event.json').write_text(json.dumps(event))
            for flags in ([], ['--deterministic-only']):
                output = io.StringIO()
                with (patch('sys.argv', ['gameplay.py', *flags, *folders]),
                      patch.object(gameplay, 'doctor'), redirect_stdout(output),
                      patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess([], 0)) as run):
                    self.assertEqual(gameplay.main(), 0)
                replayed = {Path(call.args[0][4]).name for call in run.call_args_list}
                skipped = set(gameplay.routes()) - replayed
                expected = {'birds-with-guns', 'islander', 'omega-enforcer-x', 'pat-shooter',
                            'pico-tennis', 'pullfrog'} if flags else set()
                self.assertEqual(skipped, expected)
                self.assertIn(f'{len(replayed)} matched', output.getvalue())
                if flags:
                    self.assertIn('6 skipped', output.getvalue())
                    self.assertIn('birds-with-guns: skipped (unstable official video)', output.getvalue())

    def test_stalled_channel_is_blocked_not_a_difference(self):
        with patch.object(subprocess, 'run', side_effect=subprocess.TimeoutExpired('capture', 1200)):
            self.assertEqual(gameplay.run('game_audio.py', Path('trial')), 'blocked')

    def test_event_must_be_visible_and_bound_to_the_same_recording(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            trial = dict(recording_checksum='verified', rgb_sha256=['first', 'last'])
            (folder / 'trial.json').write_text(json.dumps(trial))
            event = dict(recording_checksum='verified', frame=2, event='First jump')
            path = folder / 'event.json'
            path.write_text(json.dumps(event))
            self.assertEqual(gameplay.reviewed(folder), (trial, event))
            for change in ({'frame': 0}, {'frame': 3}, {'frame': True}, {'event': ' '},
                           {'recording_checksum': 'other'}):
                path.write_text(json.dumps(event | change))
                with self.subTest(change=change), self.assertRaises(ValueError):
                    gameplay.reviewed(folder)

    def test_observable_matches_do_not_fill_in_missing_coverage(self):
        trial = dict(steps_per_update=1)
        self.assertEqual(gameplay.status('matched', 'matched', trial), 'matched')
        for other in ({'steps_per_update': 2}, {'compact': 1}):
            self.assertEqual(gameplay.status('matched', 'matched', trial | other), 'blocked')
        for stride in (1, 2):
            compact = dict(steps_per_update=stride, compact=stride)
            self.assertEqual(gameplay.status('matched', 'matched', compact, full='matched'), 'blocked')
            self.assertEqual(gameplay.status('matched', 'matched', compact, full='matched',
                                             checked_audio='matched'), 'matched')
            self.assertEqual(gameplay.status('matched', 'matched', compact, full='blocked',
                                             checked_audio='matched'), 'blocked')
        slow = {'steps_per_update': 2}
        self.assertEqual(gameplay.status('matched', 'matched', slow, full='matched'), 'matched')
        self.assertEqual(gameplay.status('matched', 'matched', slow, full='blocked'), 'blocked')
        self.assertEqual(gameplay.status('matched', 'matched', slow, full='differing'), 'differing')
        self.assertEqual(gameplay.status('matched', 'blocked', trial), 'blocked')
        self.assertEqual(gameplay.status('differing', 'blocked', trial), 'differing')
        self.assertEqual(gameplay.status('matched', 'differing', trial), 'differing')
