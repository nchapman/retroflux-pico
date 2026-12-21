import math
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import tempfile
import unittest
import wave

import audio_review as review
import game_audio


def tone(hz, length=review.RATE):
    return [round(6000 * math.sin(math.tau * i * hz / review.RATE)) for i in range(length)]


class ListeningTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.note = tone(440)
        cls.frames = review.features(cls.note)

    def test_magnitude_ignores_polarity_but_preserves_level(self):
        inverse = review.features([-x for x in self.note])
        self.assertEqual(review.compare(self.frames, inverse), (0, []))
        half = review.features([x / 2 for x in self.note])
        self.assertAlmostEqual(review.compare(self.frames, half)[0], 100 / math.sqrt(5))

    def test_octave_change_separates_bands_at_equal_volume(self):
        octave = review.features(tone(880))
        self.assertGreater(review.compare(self.frames, octave)[0], 90)
        self.assertEqual(review.compare(self.frames, octave), review.compare(octave, self.frames))

    def test_dropouts_get_localized_even_in_a_longer_note(self):
        damaged = self.note.copy()
        damaged[6500:12000] = [0] * 5500
        other = review.features(damaged)
        score, windows = review.compare(self.frames, other)
        self.assertGreater(windows[0][1], score)
        self.assertAlmostEqual(windows[0][0] * review.HOP, 6500, delta=review.HOP)
        for i, (start, _) in enumerate(windows):
            for other_start, _ in windows[:i]:
                self.assertGreaterEqual(abs(start - other_start), review.WINDOW)
        side, start, length = review.missing_sound(self.frames, other)
        self.assertEqual(side, 'right')
        self.assertTrue(6500 <= start * review.HOP < 7500)
        self.assertGreater(length * review.HOP, 4000)

    def test_attack_lag_changes_without_realignment(self):
        original, delayed = [0] * (200 * review.HOP), [0] * (200 * review.HOP)
        for frame in [20, 47, 79, 121, 158, 173]:
            original[frame * review.HOP] = 16000
            delayed[(frame + (1 if frame < 100 else 5)) * review.HOP] = 16000
        a, b = review.features(original), review.features(delayed)
        self.assertEqual(review.timing(a, b), '+11.6/+58.0')
        self.assertGreater(review.compare(a, b)[0], 0)

    def test_short_silence_and_full_scale_at_end(self):
        with redirect_stdout(StringIO()) as output:
            review.report([0, 0], [0, 0], [-32768, 32767])
        self.assertIn('full-scale samples 2', output.getvalue())
        self.assertIn('A:B: 0.000', output.getvalue())
        self.assertIn('A:SDK: 100.000', output.getvalue())
        self.assertIn('?/?', output.getvalue())

    def test_empty_or_unequal_inputs_are_not_scored(self):
        for tracks in [([], [], []), ([1], [1], [1, 2])]:
            with self.assertRaises(ValueError):
                review.report(*tracks)

    def test_optional_wavs_preserve_all_three_takes_even_when_unstable(self):
        a = bytes(game_audio.BUFFER * 2)
        b = b'\x00\x80' + a[2:]
        sdk = a[:-2] + b'\xff\x7f'
        with tempfile.TemporaryDirectory() as root, redirect_stdout(StringIO()):
            with self.assertRaisesRegex(ValueError, 'unstable'):
                game_audio.review_match(a, b, 6, sdk, save_root=Path(root))
            dest, = Path(root).iterdir()
            for name, expected in [('official-a', a), ('official-b', b), ('sdk', sdk)]:
                with wave.open(str(dest / f'{name}.wav'), 'rb') as track:
                    self.assertEqual((track.getnchannels(), track.getsampwidth(), track.getframerate()),
                                     (1, 2, 22050))
                    self.assertEqual(track.readframes(track.getnframes()), expected)

    def test_unavailable_output_directory_does_not_override_raw_results(self):
        a = bytes(game_audio.BUFFER * 2)
        b = b'\x01\x00' + a[2:]
        with tempfile.TemporaryDirectory() as root, redirect_stdout(StringIO()) as output:
            missing = Path(root) / 'missing'
            self.assertTrue(game_audio.review_match(a, a, 6, a, save_root=missing))
            self.assertFalse(game_audio.review_match(a, a, 6, b, save_root=missing))
            with self.assertRaisesRegex(ValueError, 'unstable'):
                game_audio.review_match(a, b, 6, b, save_root=missing)
        self.assertIn('unavailable', output.getvalue())

    def test_failed_last_track_leaves_no_partial_wavs(self):
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaises(TypeError):
                review.save_wavs(root, bytes(8), bytes(8), None)
            self.assertEqual(list(Path(root).iterdir()), [])

    def test_review_never_overrides_exact_results(self):
        a = bytes(game_audio.BUFFER * 2)
        changed = a[:-2] + b'\x01\x00'
        with redirect_stdout(StringIO()) as output:
            self.assertTrue(game_audio.review_match(a, a, 6, a))
            self.assertFalse(game_audio.review_match(a, a, 6, changed))
            self.assertFalse(game_audio.review_match(a, a, 6, a[:-2]))
            with self.assertRaisesRegex(ValueError, 'unstable'):
                game_audio.review_match(a, changed, 6, changed)
            with self.assertRaisesRegex(ValueError, 'expected'):
                game_audio.review_match(a, a, 12, a)
        self.assertEqual(output.getvalue().count('B:SDK:'), 3)
        self.assertIn('raw sample 2195', output.getvalue())
