"""Synthetic checks for Signal Run's RGB565 comparison."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from signal_run import BOOT, DRAWS, SAMPLES, SIZE, compare, word


class SignalTests(unittest.TestCase):
    def test_quantization_and_first_difference_per_panel(self):
        count = DRAWS * SIZE * SIZE
        native = bytearray(b'\x4a\x19' * count)
        for draw, x, y in [(16, 9, 55), (BOOT+2, 97, 94), (BOOT+5, 99, 95),
                           (BOOT+120, 127, 127)]:
            offset = (SAMPLES.index(draw) * SIZE * SIZE + y * SIZE + x) * 2
            native[offset:offset+2] = b'\x00\x00'
        errors, values = compare(bytes([29, 43, 83]) * count, native)
        self.assertEqual(values, {})
        self.assertEqual(errors, {
            'display': {'pixels': 1, 'first': (16, 9, 55, 0x194a, 0)},
            'game/rng': {'pixels': 2, 'first': (BOOT+2, 97, 94, 0x194a, 0)},
            'game/palette': {'pixels': 1, 'first': (BOOT+120, 127, 127, 0x194a, 0)},
        })

    def test_numeric_differences_survive_an_unreadable_word(self):
        count = DRAWS * SIZE * SIZE
        native = bytearray(b'\xa9\x5a' * count)
        for draw in (1321, 1336):
            start = SAMPLES.index(draw) * SIZE * SIZE
            native[2*(start+114*SIZE)] = 0  # wrong ink in first word
            sign = 2*(start+116*SIZE-1)
            native[sign:sign+2] = b'\x64\xff'  # sign bit in last word
        errors, values = compare(bytes([95, 87, 79]) * count, native)
        self.assertEqual(errors['rng']['pixels'], 4)
        self.assertEqual(values, {'rng/first': (1321, 0, None),
                                  'rng/pick': (1321, 0, 0x80000000)})

    def test_last_word_keeps_sign_and_fraction_bits(self):
        frame = [0x5aa9] * (SIZE * SIZE)
        frame[116 * SIZE - 32] = frame[116 * SIZE - 1] = 0xff64
        self.assertEqual(word(frame, 7), 0x80000001)
        frame[116 * SIZE - 1] = 0
        self.assertIsNone(word(frame, 7))

    def test_non_object_metadata_is_a_capture_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, 'summary.json').write_text('[]')
            Path(tmp, 'frames.rgb').touch()
            result = subprocess.run([sys.executable, '-B', Path(__file__).with_name('signal_run.py'),
                                     '--reference', tmp], capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn(b'comparison failed:', result.stderr)

    def test_truncated_replay_cannot_match(self):
        with self.assertRaises(ValueError):
            compare(b'', b'')


if __name__ == '__main__':
    unittest.main()
