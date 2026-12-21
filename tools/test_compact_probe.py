"""ROM-free checks for the optional compact callback probe."""
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest

from audio_clock import BUFFER, record_paced
from audio_probe import read_pcm
from compact_probe import instrument
from pico8_capture import DEFAULT, frame_hashes, run, screen_hook


HEADER = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
'''
CART = HEADER + b'''function _update60() end
function _draw() cls(3) end
'''


class CompactTests(unittest.TestCase):
    def test_held_chords_repeat_and_reset_at_both_rates(self):
        for stride, callback in [(1, b'_update60'), (2, b'_update')]:
            with self.subTest(stride=stride):
                cart = CART.replace(b'_update60', callback)
                # Ignore intervening releases at 30 Hz. Keep the last odd step.
                inputs = (b'21' + b'00' * (stride - 1)) * (38 // stride + 1)
                inputs += b'01' * stride + b'21'
                out = instrument(cart, inputs, stride, False)
                values = re.search(rb'split\("([0-9,]+)"\)', out)[1]
                words = [int(word) for word in values.split(b',')]
                self.assertEqual([v & 255 for v in words], [33] * (38 // stride + 1) + [1, 33])
                self.assertEqual([(i * stride, v >> 8) for i, v in enumerate(words) if v >> 8],
                                 [(0, 33), (30, 33), (38, 33), (38 + 2 * stride, 32)])

    def test_only_instrument_executable_callback_and_direct_flip(self):
        extra = b'''-- function _update() flip()
--[[function _update60() flip()]]
// flip()
srand(7) x=[=[flip()]=] y="flip()" z='flip()'
function f() obj.flip() obj:flip() myflip() obj.flip=true end
'''
        tail = b'__gfx__\n1234\n__sfx__\n0000\n'
        cart = CART.replace(HEADER, HEADER + extra).replace(b'_update60() end', b'_update60() flip() end')
        out = instrument((cart + tail).replace(b'\n', b'\r\n'), b'00', 1, False)
        self.assertTrue(out.endswith(tail))
        self.assertIn(extra, out)
        self.assertLess(out.index(b'srand(1)'), out.index(b'srand(7)'))
        self.assertRegex(out, rb'_update60\(\)\s+__rf_tick\(\)\s+flip\(\)\s+__rf_tick\(\)')
        self.assertIn(b'retroflux:complete:1', out)
        self.assertNotIn(b'retroflux:clock:', out)
        self.assertNotIn(b'audio_', out)
        self.assertNotIn(b'rec_frames', screen_hook(out))

    def test_checked_replay_rejects_unverified_boundaries(self):
        repeat = CART.replace(b'() end', b'() repeat\n flip()\n until true end')
        for cart in (CART + b'local f=flip', CART.replace(b'() end', b'() flip() end'),
                     repeat + b'local alias=flip',
                     repeat.replace(b' flip()', b' if (x) flip()')):
            with self.assertRaisesRegex(ValueError, 'flip'):
                instrument(cart, b'0000', 1, True, checked=True)
        with self.assertRaisesRegex(ValueError, 'flip'):
            instrument(repeat.replace(b'_update60', b'_update'), b'0000', 2, True, checked=True)
        with self.assertRaisesRegex(ValueError, 'paired'):
            instrument(CART.replace(b'_update60', b'_update'), b'0100', 2, True, checked=True)
        with self.assertRaisesRegex(ValueError, 'draw'):
            instrument(HEADER + b'function _update() end', b'0000', 2, False,
                       screens=True, checked=True, host=True)

    def test_audio_includes_its_own_clock_not_video(self):
        out = instrument(CART.replace(b'_update60', b'_update'), b'3f10', 2, True)
        for name in (b'audio_rec', b'audio_end', b'retroflux:clock:', b'retroflux:complete:2'):
            self.assertEqual(out.count(name), 1)
        for name in (b'rec_frames', b'video', b'screen'):
            self.assertNotIn(name, out)

    def test_reject_invalid_inputs_or_ambiguous_callbacks(self):
        for value in [b'', b'0', b'0g', b'40', b'00 01', b'00' * 3601]:
            with self.subTest(value=value[:8]), self.assertRaises(ValueError):
                instrument(CART, value, 1, False)
        for stride in (0, True, 2, 3):
            with self.subTest(stride=stride), self.assertRaises(ValueError):
                instrument(CART, b'00', stride, False)
        with self.assertRaises(ValueError):
            instrument(CART, b'00', 1, 'false')
        for cart in (b'__gfx__', CART + b'__rf_step=0', CART + b'#include file.lua',
                     CART + b'function flip() end', CART + b'flip=f',
                     CART + b'function _update() end', CART + b'_update60=f',
                     CART.replace(b'function _update', b'local function _update')):
            with self.subTest(cart=cart), self.assertRaises(ValueError):
                instrument(cart, b'00', 1, False)


@unittest.skipUnless(os.environ.get('TEST_PICO8') == '1', 'requires a trusted local PICO-8')
class NativeTests(unittest.TestCase):
    def test_checked_host_replay_samples_each_step_and_blocks_changed_repeats(self):
        cart = HEADER + b'''function _init() cls(0) end
function _update() assert(not _ENV["_update60"]) printh('press:'..btnp()) end
function _draw() cls(btn()) end
'''
        for deferred, register in ((False, 0), (True, 0), (False, 255), (True, 255)):
            with self.subTest(deferred=deferred, register=register), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                source = cart.replace(b'cls(0)', f'cls(0) poke(0x5f5c,{register})'.encode())
                data = instrument(source, b'01010202', 2, False, screens=True, checked=True, host=deferred)
                (work / 'probe.p8').write_bytes(data)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                if register:
                    self.assertNotIn(b'retroflux:complete:2', lines)
                    continue
                self.assertIn(b'retroflux:complete:2', lines)
                self.assertEqual([x for x in lines if x.startswith(b'press:')], [b'press:1', b'press:2'])
                hashes = [frame_hashes(work / 'out' / f'probe_{i}.png', 1)[0] for i in range(4)]
                self.assertEqual(hashes[1], hashes[2])
                self.assertEqual(len(set(hashes)), 3)

    def test_init_reads_unpressed_buttons_and_update_can_draw(self):
        cart = HEADER + b'''function _init() printh('initial:'..tostr(btnp(4))) end
function _update60() cls(btnp(4) and 7 or 0) end
'''
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            (work / 'home').mkdir()
            (work / 'out').mkdir()
            probe = screen_hook(instrument(cart, b'1010', 1, False))
            (work / 'probe.p8').write_bytes(probe)
            lines = run(DEFAULT, work, 'probe.p8', 5)
            self.assertIn(b'initial:false', lines)
            self.assertIn(b'retroflux:complete:1', lines)
            self.assertEqual(len(list((work / 'out').glob('*.png'))), 2)

    def test_pressed_mask_repeats_at_default_delay_and_period(self):
        cart = CART.replace(b'_update60() end', b"_update60() printh('press:'..btnp()) end")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            (work / 'home').mkdir()
            (work / 'out').mkdir()
            data = instrument(cart, b'3f' * 39 + b'0020', 1, False)
            (work / 'probe.p8').write_bytes(data)
            lines = run(DEFAULT, work, 'probe.p8', 5)
            presses = [int(line[6:]) for line in lines if line.startswith(b'press:')]
            self.assertIn(b'retroflux:complete:1', lines)
            self.assertEqual(len(presses), 41)
            self.assertEqual([(i, mask) for i, mask in enumerate(presses) if mask],
                             [(0, 63), (30, 63), (38, 63), (40, 32)])

    @unittest.skipUnless(sys.platform == 'darwin', 'paced clock requires macOS')
    def test_last_clock_can_release_a_whole_audio_buffer(self):
        # The 60th input crosses a buffer boundary. Closing the WAV in the
        # same tick as that clock can drop the tenth and final buffer.
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            data = instrument(CART, b'00' * 60, 1, True)
            self.assertEqual(record_paced(DEFAULT, work, data, 60, compact=True), 1)
            self.assertEqual(len(read_pcm(work / 'probe_0.wav')), 10 * BUFFER * 2)

    def test_audio_clock_precedes_draw_and_the_next_update(self):
        cart = HEADER + b'''function _update()
 printh('update')
 flip()
 printh('resume')
end
function _draw() printh('draw') end
'''
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            (work / 'home').mkdir()
            (work / 'out').mkdir()
            (work / 'probe.p8').write_bytes(instrument(cart, b'00' * 4, 2, True))
            lines = run(DEFAULT, work, 'probe.p8', 5)
            self.assertEqual([line for line in lines if line in (b'update', b'resume', b'draw')
                              or line.startswith(b'retroflux:clock:')],
                             [b'update', b'retroflux:clock:2', b'resume', b'retroflux:clock:4', b'draw'])

    def test_delegated_callbacks_keep_paired_input_and_both_screen_schedules(self):
        cart = HEADER + b'''scene={}
function scene.step() printh('press:'..tostr(btnp"4")) end
function scene.paint() cls(btn(4) and 7 or 1) end
function _update() scene.step() end
function _draw() scene.paint() end
'''
        for audio, host in ((True, None), (False, False), (False, True)):
            with self.subTest(audio=audio, host=host), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                probe = instrument(cart, b'101010100000', 2, audio, screens=not audio,
                                   checked=True, host=host)
                (work / 'probe.p8').write_bytes(probe)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:2', lines)
                self.assertEqual([x for x in lines if x.startswith(b'press:')],
                                 [b'press:true', b'press:false', b'press:false'])
                if audio:
                    self.assertEqual([x for x in lines if x.startswith(b'retroflux:clock:')],
                                     [f'retroflux:clock:p{i}'.encode() for i in (2, 1, 0)])
                else:
                    self.assertEqual(len(list((work / 'out').glob('*.png'))), 6)

    def test_checked_repeat_yields_clock_every_resume_and_update(self):
        cart = HEADER + b'''function _update60()
 local n=0
 repeat
  printh("mask:"..btn())
  n+=1
  flip()
 until n==2
 repeat
  printh("mask:"..btn())
  cls(3)
  flip()
 until true
end
function _draw() printh("mask:"..btn()) cls(4) end
'''
        for audio in (True, False):
            with self.subTest(audio=audio), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                data = instrument(cart, b'0102040810', 1, audio, screens=not audio, checked=True)
                (work / 'probe.p8').write_bytes(data)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:1', lines)
                self.assertEqual([x for x in lines if x.startswith(b'mask:')],
                                 [b'mask:1', b'mask:2', b'mask:4', b'mask:8', b'mask:16'])
                if audio:
                    self.assertEqual([x for x in lines if x.startswith(b'retroflux:clock:')],
                                     [f'retroflux:clock:{i}'.encode() for i in range(1, 6)])
                else:
                    self.assertEqual(len(list((work / 'out').glob('*.png'))), 5)

    def test_checked_loop_flip_observes_each_mask_once_and_finishes_inside_loop(self):
        cart = HEADER + b'''function _update60()
 local b=4
 printh('press:'..tostr(btnp(b)))
 for i=1,2 do flip() end
end
function _draw() cls(4) end
'''
        for audio in (False, True):
            with self.subTest(audio=audio), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                data = instrument(cart, b'1000001010', 1, audio, screens=not audio, checked=True)
                (work / 'probe.p8').write_bytes(data)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:1', lines)
                self.assertEqual([x for x in lines if x.startswith(b'press:')],
                                 [b'press:true', b'press:true'])
                if audio:
                    self.assertEqual([x for x in lines if x.startswith(b'retroflux:clock:')],
                                     [f'retroflux:clock:r{i}'.encode() for i in (4, 3, 2, 1, 0)])
                else:
                    self.assertEqual(len(list((work / 'out').glob('*.png'))), 5)

    def test_inputs_across_flip_and_update_boundaries(self):
        cart = HEADER + b'''function sample()
 printh('mask:'..btn()..':'..btnp()..':'..tostr(btnp(5))..':'..tostr(btnp(5,1)))
end
function _update()
 sample()
 flip()
 sample()
end
function _draw() cls(3) end
'''
        for mode in ('gif', 'screens', 'audio'):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                probe = instrument(cart, b'2000200001002100', 2, mode == 'audio')
                if mode == 'screens':
                    probe = screen_hook(probe)
                (work / 'probe.p8').write_bytes(probe)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:2', lines)
                self.assertEqual([line for line in lines if line.startswith(b'mask:')],
                                 [b'mask:32:32:true:false', b'mask:32:0:false:false',
                                  b'mask:1:1:false:false', b'mask:33:32:true:false'])
                if mode == 'audio':
                    self.assertEqual([line for line in lines if line.startswith(b'retroflux:clock:')],
                                     [f'retroflux:clock:{i}'.encode() for i in (2, 4, 6, 8)])
                elif mode == 'screens':
                    self.assertEqual(len(list((work / 'out').glob('probe_*.png'))), 4)
                else:
                    frame_hashes(work / 'out/probe_0.gif', 4)
                    self.assertTrue((work / 'out/probe_0.png').is_file())


if __name__ == '__main__':
    unittest.main()
