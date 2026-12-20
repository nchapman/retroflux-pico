"""Synthetic checks for Signal Run's RGB565 comparison."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from signal_run import DRAWS, SIZE, compare


class SignalTests(unittest.TestCase):
    def test_quantization_and_first_difference_per_panel(self):
        count = DRAWS * SIZE * SIZE
        native = bytearray(b'\x4a\x19' * count)
        for draw, x, y in [(2, 97, 94), (5, 99, 95), (120, 127, 127)]:
            offset = ((draw - 1) * SIZE * SIZE + y * SIZE + x) * 2
            native[offset:offset+2] = b'\x00\x00'
        self.assertEqual(compare(bytes([29, 43, 83]) * count, native), {
            'rng': {'pixels': 2, 'first': (2, 97, 94, 0x194a, 0)},
            'palette': {'pixels': 1, 'first': (120, 127, 127, 0x194a, 0)},
        })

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
