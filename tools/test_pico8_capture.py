"""ROM-free checks for the optional PICO-8 diagnostic harness."""
import os
import tempfile
import unittest
from pathlib import Path

from PIL import Image

from pico8_capture import DEFAULT, frame_hashes, instrument, pads, run


def event(frame, *buttons, player=1):
    return dict(frame=frame, player=player, buttons=buttons, left=[0, 0], right=[0, 0])


class CaptureTests(unittest.TestCase):
    def test_direction_chords_and_actions_hold_until_replaced(self):
        changes = [event(1, 'Left', 'B'), event(1, player=2), event(3, 'Up', 'A'), event(4)]
        self.assertEqual(pads(changes, 5), b'1111240000')

    def test_invalid_inputs_are_not_silently_dropped(self):
        for row in [event(0), event(4), event(1, 'Start'), event(1, 'A', player=2),
                    dict(event(1), left=[1, 0])]:
            with self.subTest(row=row), self.assertRaises(ValueError):
                pads([row], 3)

    def test_wrapper_preserves_graphics_sections_and_cart_order(self):
        code = b'function _draw() cls(1) end\n'
        gfx = b'__gfx__\n11112222\n__sfx__\n0000\n'
        output = instrument(b'__lua__\n' + code + gfx, b'11')
        self.assertTrue(output.endswith(gfx))
        self.assertLess(output.index(b'srand(1)'), output.index(code))
        self.assertLess(output.index(code), output.index(b'local __rf_update'))

    def test_reject_external_code_and_reserved_names(self):
        for source in [b'__gfx__', b'__lua__\n#include other.lua', b'__lua__\n__rf_step=2']:
            with self.assertRaises(ValueError):
                instrument(source, b'00')

    def test_truncated_capture_is_not_accepted(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'capture.gif'
            Image.new('RGB', (128, 128)).save(path)
            with self.assertRaises(ValueError):
                frame_hashes(path, 2)
            self.assertEqual(len(frame_hashes(path, 1)), 1)


@unittest.skipUnless(os.environ.get('TEST_PICO8') == '1', 'requires a trusted local PICO-8')
class NativeTests(unittest.TestCase):
    def test_disabling_repeats_keeps_new_presses_but_not_default_repeat_edges(self):
        source = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
function _init() poke(0x5f5c,255) end
function _update60() if btnp(5) then printh('press') end end
function _draw() cls(3) end
'''
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / 'home').mkdir()
            (work / 'out').mkdir()
            # Hold through the default 30-tick repeat, release, then press again.
            data = instrument(source, b'20' * 32 + b'0020')
            (work / 'probe.p8').write_bytes(data)
            lines = run(DEFAULT, work, 'probe.p8', 5)
            self.assertIn(b'retroflux:complete:1', lines)
            self.assertEqual(lines.count(b'press'), 2)

    def test_both_host_schedules_keep_the_native_callback(self):
        source = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
function _update()
 if not _update60 then printh("native callback") end
end
function _draw() cls(1) end
'''
        for deferred in (False, True):
            with tempfile.TemporaryDirectory() as directory:
                work = Path(directory)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                data = instrument(source, b'0000', host_steps=deferred)
                (work / 'probe.p8').write_bytes(data)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:2', lines)
                self.assertEqual(lines.count(b'native callback'), 1)

    def test_host_steps_observe_the_framebuffer_even_when_draw_is_skipped(self):
        source = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
n=0
function _init() cls(0) end
function _update() n+=1 cls(n) end
function _draw() cls(7) end
'''
        # Drive the original fixture's public callbacks explicitly. Omit
        # draws on updates one and three, including the last boundary.
        expected = [(0, 0, 0), (29, 43, 83), (29, 43, 83),
                    (255, 241, 232), (255, 241, 232), (0, 135, 81)]
        for half in (False, True):
            with self.subTest(half=half), tempfile.TemporaryDirectory() as directory:
                work = Path(directory)
                (work / 'home').mkdir()
                (work / 'out').mkdir()
                data = instrument(source, b'00' * 6, host_steps=half)
                data += b'''
_init()
for i=1,3 do
 if _update60 then _update60() _draw() end
 (_update60 or _update)()
 if i==2 then _draw() end
end
(_update60 or _update)()
'''
                (work / 'probe.p8').write_bytes(data)
                lines = run(DEFAULT, work, 'probe.p8', 5)
                self.assertIn(b'retroflux:complete:2', lines)
                self.assertEqual(len(list((work / 'out').glob('*.png'))), len(expected))
                for i, rgb in enumerate(expected):
                    with Image.open(work / 'out' / f'probe_{i}.png') as frame:
                        self.assertEqual(frame.convert('RGB').getpixel((0, 0)), rgb)

    def test_callback_installed_by_init_samples_odd_steps(self):
        source = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
function _init()
 _update=function() printh('mask:'..btn()..':'..btnp()) end
end
function _update() stop('wrong callback') end
function _draw() cls(3) end
'''
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / 'home').mkdir()
            (work / 'out').mkdir()
            data = instrument(source, b'100010000100')
            (work / 'probe.p8').write_bytes(data)
            lines = run(DEFAULT, work, 'probe.p8', 5)
            self.assertIn(b'retroflux:complete:2', lines)
            self.assertEqual([line for line in lines if line.startswith(b'mask:')],
                             [b'mask:16:16', b'mask:16:0', b'mask:1:1'])
            self.assertEqual(len(frame_hashes(work / 'out/probe_0.gif', 3)), 3)


if __name__ == '__main__':
    unittest.main()
