"""Tests for the audio diagnostic, without a licensed player or cartridge."""
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import struct
import tempfile
import unittest
import wave

from audio_probe import LENGTH, SPAN, aligned, compare, read_wav


class AudioProbeTests(unittest.TestCase):
    def test_align_once_and_preserve_internal_silence(self):
        raw = struct.pack('<hh', -42, 12) + bytes(2 * (LENGTH - 2))
        start, samples = aligned(bytes(24) + raw + bytes(10))
        self.assertEqual(start, 12)
        self.assertEqual(list(samples[:3]), [-42, 12, 0])
        changed = samples[:]
        changed[SPAN] = -1
        with redirect_stdout(StringIO()) as output:
            self.assertFalse(compare(samples, changed))
        self.assertIn('first diff 0', output.getvalue())

    def test_silence_short_recordings_and_late_sound_are_errors(self):
        for raw in [bytes(2 * LENGTH), b'\x01\x00', b'\x01\x00' * (LENGTH + 1)]:
            with self.subTest(size=len(raw)), self.assertRaises(ValueError):
                aligned(raw)

    def test_require_mono_22050_hz_signed_16_bit_recording(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'probe.wav'
            for channels, width, rate in [(2, 2, 22050), (1, 1, 22050), (1, 2, 44100)]:
                with wave.open(str(path), 'wb') as wav:
                    wav.setparams((channels, width, rate, 0, 'NONE', 'not compressed'))
                    wav.writeframes(b'\x01\x00' * LENGTH)
                with self.assertRaisesRegex(ValueError, 'expected mono'):
                    read_wav(path)


if __name__ == '__main__':
    unittest.main()
