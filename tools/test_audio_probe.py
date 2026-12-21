"""Tests for the audio diagnostic, without a licensed player or cartridge."""
from contextlib import redirect_stdout
import hashlib
from io import StringIO
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import wave

import audio_clock
import game_audio
import game_inputs
from audio_probe import LENGTH, SPAN, aligned, compare, read_wav


class AudioClockTests(unittest.TestCase):
    def test_pace_full_pages_at_callback_boundaries(self):
        for stride in (1, 2):
            with self.subTest(stride=stride), tempfile.TemporaryFile() as fifo:
                fifo.write(bytes(300000))
                fifo.seek(0)
                packets = []
                def output():
                    for step in range(stride, 301, stride):
                        yield audio_clock.MARK + str(step).encode()
                        packets.append(fifo.tell())
                    yield audio_clock.DONE + str(stride).encode()
                self.assertEqual(audio_clock.drive(output(), fifo.fileno(), 300), stride)
                # Drain one silent page before updates, then charge the first
                # callback at step six. Include the prime in page rounding.
                self.assertEqual(packets[6 // stride - 2], 4096)
                self.assertEqual(packets[6 // stride - 1], 8192)
                self.assertEqual(packets[60 // stride - 1], 12 * 4096)
                self.assertEqual(packets[-1], 54 * 4392 // 4096 * 4096 + 4096 - 4 * 4096)

    def test_remaining_mask_clock_requires_every_60hz_step_in_order(self):
        for values in (('r2', 'r1', 'r0'), ('r2', 'r0'), ('r1', 'r0'), ('r2', '2', 'r0')):
            with self.subTest(values=values), tempfile.TemporaryFile() as fifo:
                fifo.write(bytes(4096))
                fifo.seek(0)
                trace = [audio_clock.MARK + v.encode() for v in values] + [audio_clock.DONE + b'1']
                if values == ('r2', 'r1', 'r0'):
                    self.assertEqual(audio_clock.drive(trace, fifo.fileno(), 3), 1)
                else:
                    with self.assertRaises(ValueError):
                        audio_clock.drive(trace, fifo.fileno(), 3)

    def test_remaining_pair_clock_paces_two_steps_per_mask(self):
        with tempfile.TemporaryFile() as fifo:
            fifo.write(bytes(8192))
            fifo.seek(0)
            trace = [audio_clock.MARK + v for v in (b'p2', b'p1', b'p0')] + [audio_clock.DONE + b'2']
            self.assertEqual(audio_clock.drive(trace, fifo.fileno(), 6), 2)
            self.assertEqual(fifo.tell(), 8192)

    def test_clock_drains_a_page_across_partial_reads(self):
        output = [audio_clock.MARK + str(i).encode() for i in (2, 4, 6)]
        output.append(audio_clock.DONE + b'2')
        with tempfile.TemporaryFile() as fifo:
            fifo.write(bytes(8192))
            fifo.seek(0)
            read = audio_clock.os.read
            with patch.object(audio_clock.os, 'read', lambda fd, n: read(fd, min(n, 1000))):
                audio_clock.drive(output, fifo.fileno(), 6)
            self.assertEqual(fifo.tell(), 8192)

    def test_reject_non_silent_startup_before_reading_guest_steps(self):
        with tempfile.TemporaryFile() as fifo:
            fifo.write(bytes(4095) + b'\x01')
            fifo.seek(0)
            with self.assertRaisesRegex(ValueError, 'silent'):
                audio_clock.drive([], fifo.fileno(), 6)

    def test_missing_steps_and_short_fifo_reads_fail_closed(self):
        with tempfile.TemporaryFile() as fifo:
            fifo.write(bytes(4096))
            mark = audio_clock.MARK
            for lines in ([mark + b'1', mark + b'3'], [audio_clock.DONE + b'1'],
                          [mark + b'2', audio_clock.DONE + b'2']):
                fifo.seek(0)
                with self.subTest(lines=lines), self.assertRaises(ValueError):
                    audio_clock.drive(lines, fifo.fileno(), 6)

            steps = [mark + b'2', mark + b'4', mark + b'6']
            fifo.seek(0)
            with self.assertRaisesRegex(ValueError, 'FIFO underrun'):
                audio_clock.drive(steps, fifo.fileno(), 6)
            fifo.write(bytes(4096))
            fifo.seek(0)
            with self.assertRaisesRegex(ValueError, 'missing audio clock completion'):
                audio_clock.drive(steps, fifo.fileno(), 6)


class AudioProbeTests(unittest.TestCase):
    def test_malformed_route_or_empty_pin_is_an_input_error(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(game_inputs, 'ROOT', Path(directory)):
            manifest = Path(directory) / 'suites/gameplay/inputs.json'
            manifest.parent.mkdir(parents=True)
            for data, pin in [(b'{}', ''), (b'[]', None), (b'{"cart": {}}', None)]:
                manifest.write_bytes(data)
                digest = hashlib.sha256(data).hexdigest()
                manifest.with_suffix('.sha256').write_text(
                    f'{digest}  suites/gameplay/inputs.json' if pin is None else pin)
                with self.subTest(data=data), self.assertRaises(ValueError):
                    game_inputs.routes()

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

    def test_full_paced_window_requires_every_sample_and_stable_repeats(self):
        silence = bytes(2 * audio_clock.BUFFER)
        changed = silence[:-2] + b'\x01\x00'
        with redirect_stdout(StringIO()) as output:
            reference = game_audio.full_reference(silence, silence, 6)
            self.assertTrue(game_audio.full_match(reference, silence))
            self.assertFalse(game_audio.full_match(reference, changed))
            self.assertFalse(game_audio.full_match(reference, silence[:-2]))
            with self.assertRaisesRegex(ValueError, 'unstable'):
                game_audio.full_reference(silence, changed, 6)
            with self.assertRaisesRegex(ValueError, 'expected'):
                game_audio.full_reference(silence, silence, 12)
        self.assertIn('raw sample 2195', output.getvalue())

    def test_onset_diagnostic_cannot_turn_a_late_attack_into_a_match(self):
        samples = struct.pack('<hhh', 0, 1, 2)
        with redirect_stdout(StringIO()) as output:
            self.assertFalse(game_audio.full_match(game_audio.samples_from(samples),
                                                   struct.pack('<hhh', 1, 2, 3)))
        self.assertIn('onset diagnostic only: 2/2 exact', output.getvalue())

    def test_game_window_compares_internal_silence_without_realigning(self):
        raw = struct.pack('<h', -5) + bytes(2 * (game_audio.LENGTH - 1))
        with redirect_stdout(StringIO()) as output:
            reference = game_audio.aligned('A', bytes(6) + raw + bytes(8))
            replay = game_audio.aligned('B', raw)
            self.assertTrue(game_audio.compare('matched', reference, replay))
            replay[-1] = 3
            self.assertFalse(game_audio.compare('changed', reference, replay))
        self.assertIn('first diff 44099', output.getvalue())
        with self.assertRaises(ValueError):
            game_audio.aligned('short', raw[0:-2])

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
