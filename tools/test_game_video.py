"""ROM-free tests for full-route Glimmer video replay."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from PIL import Image

import game_audio
import game_video as video
import official_playtest as play


class VideoTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.gif = self.work / 'review.gif'
        first = Image.new('RGB', (128, 128), (29, 43, 83))
        last = Image.new('RGB', (128, 128), (7, 3, 7))
        last.putpixel((127, 127), (255, 255, 255))
        first.save(self.gif, save_all=True, append_images=[last])
        self.first = b'\x4a\x19' * (128 * 128)
        self.last = bytes(video.FRAME_BYTES - 2) + b'\xff\xff'

    def test_exact_truncation_and_final_corner(self):
        native = self.first + self.last
        self.assertEqual(video.compare(self.gif, native, 2, 1), (2, 0, 0, None))
        changed = native[:-2] + b'\x34\x12'
        self.assertEqual(video.compare(self.gif, changed, 2, 1),
                         (1, 1, 1, (2, 2, 127, 127, 0xffff, 0x1234)))

    def test_numbered_screens_keep_duplicate_observations_and_numeric_order(self):
        stack = self.work / 'review.tiff'
        for index in range(11):
            frame = Image.new('RGB', (128, 128), (29, 43, 83))
            if index == 10:
                frame = Image.new('RGB', (128, 128))
                frame.putpixel((127, 127), (255, 255, 255))
            frame.save(self.work / f'probe_{index}.png')
        hashes, last = play.screen_sequence(self.work, 11, stack)
        self.assertEqual(hashes, video.pico.frame_hashes(stack, 11))
        self.assertEqual(last, (self.work / 'probe_10.png').read_bytes())
        self.assertEqual(video.compare(stack, self.first * 10 + self.last, 11, 1), (11, 0, 0, None))
        with self.assertRaisesRegex(ValueError, 'expected 12'):
            play.screen_sequence(self.work, 12)

    def test_full_step_captures_require_same_odd_steps_and_all_reviewed_draws(self):
        reviewed = ['first', 'last']
        frames = ['init', 'first', 'first', 'last']
        video.verify_steps(reviewed, frames, frames.copy())
        for changed in (frames[:-1], frames + ['extra'], ['other', *frames[1:]]):
            with self.assertRaises(ValueError):
                video.verify_steps(reviewed, frames, changed)
        with self.assertRaises(ValueError):
            video.verify_steps(reviewed[::-1], frames, frames)

    def test_no_offset_search_or_early_exit_at_30_hz(self):
        native = self.last + self.first + self.first + self.last
        self.assertEqual(video.compare(self.gif, native, 4, 2), (2, 0, 0, None))
        shifted = self.first + self.last + self.last + self.first
        self.assertEqual(video.compare(self.gif, shifted, 4, 2),
                         (0, 2, 2 * 128 * 128, (1, 2, 0, 0, 0x194a, 0)))

    def test_partial_or_extra_output_and_wrong_scale_are_blocked(self):
        with self.assertRaisesRegex(ValueError, 'callback intervals'):
            video.compare(self.gif, self.first + self.last + self.first, 3, 2)
        for native in (self.first, self.first + self.last[:-1], self.first + self.last + b'\x00'):
            with self.assertRaisesRegex(ValueError, 'complete SDK frames'):
                video.compare(self.gif, native, 2, 1)
        with self.assertRaisesRegex(ValueError, 'GIF frames'):
            video.compare(self.gif, self.first, 1, 1)
        Image.new('RGB', (256, 256)).save(self.gif)
        with self.assertRaisesRegex(ValueError, '128x128'):
            video.compare(self.gif, self.first, 1, 1)

    def test_trial_requires_matching_complete_lab_recording_and_gif(self):
        case_id, case = next(iter(video.routes().items()))
        path = self.work / 'roms' / case['cart']
        path.parent.mkdir()
        path.write_bytes(b'original test content')
        masks = bytes([36, 36, 0, 0])
        checksum = play.save_inputs(self.work, path.read_bytes(), masks)
        trial = dict(case=case_id, model=play.MODEL, player_sha256=video.pico.PLAYER,
                     choices=['up+a', 'idle'], moves=['up+a', 'idle'], hold=2,
                     recording_checksum=checksum, steps_per_update=2,
                     rgb_sha256=video.pico.frame_hashes(self.gif, 2))
        report = self.work / 'trial.json'
        report.write_text(json.dumps(trial))
        with patch.object(game_audio, 'STANDARD', self.work):
            self.assertEqual(video.load_trial(self.work), (path, masks, 2, self.gif))
            for change, reason in [({'moves': ['up+a']}, 'recording has 4'),
                                   ({'moves': ['idle', 'up+a']}, 'trial moves'),
                                   ({'moves': ['left', 'idle']}, 'invalid trial'),
                                   ({'steps_per_update': True}, 'steps per update'),
                                   ({'steps_per_update': 1}, 'expected 4 frames'),
                                   ({'recording_checksum': 'wrong'}, 'differs from trial'),
                                   ({'rgb_sha256': trial['rgb_sha256'][::-1]}, 'hashes'),
                                   ({'player_sha256': 'wrong'}, 'revision'),
                                   ({'model': 'offline'}, 'model'),
                                   ({'case': 'not-in-manifest'}, 'unknown gameplay case')]:
                with self.subTest(change=change), self.assertRaisesRegex(ValueError, reason):
                    report.write_text(json.dumps(trial | change))
                    video.load_trial(self.work)
            report.write_text(json.dumps(trial))
            path.write_bytes(b'other content')
            with self.assertRaisesRegex(ValueError, 'supplied cartridge'):
                video.load_trial(self.work)


if __name__ == '__main__':
    unittest.main()
