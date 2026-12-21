"""Check the official GIF recorder independently of framebuffer comparisons."""
import hashlib
from pathlib import Path
import tempfile

from PIL import Image

import pico8_capture as pico

# Standard and alternate screen colors, in display register order.
COLORS = [bytes.fromhex(c) for c in '''
000000 1d2b53 7e2553 008751 ab5236 5f574f c2c3c7 fff1e8
ff004d ffa300 ffec27 00e436 29adff 83769c ff77a8 ffccaa
291814 111d35 422136 125359 742f29 49333b a28879 f3ef7d
be1250 ff6c24 a8e72e 00b543 065ab5 754665 ff6e59 ff9d81
'''.split()]


def record_still(rgb, stride):
    """Feed one lossless screen to the pinned player, not a GIF approximation."""
    pixels = [rgb[i:i + 3] for i in range(0, len(rgb), 3)]
    colors = sorted(set(pixels))
    if len(colors) > 16:
        raise ValueError('screen needs more than 16 simultaneous colors')
    indices = {color: format(i, 'x') for i, color in enumerate(colors)}
    registers = [COLORS.index(c) for c in colors]
    palette = ','.join(str(n if n < 16 else n + 112) for n in registers)
    gfx = '\n'.join(''.join(indices[p] for p in pixels[i:i + 128]) for i in range(0, len(pixels), 128))
    source = f'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
function _update{'60' if stride == 1 else ''}() end
function _draw()
 poke(0x5f10,{palette})
 memcpy(0x6000,0,8192)
end
__gfx__
{gfx}
'''
    with tempfile.TemporaryDirectory(dir=pico.PRIVATE) as tmp:
        work = Path(tmp)
        (work / 'home').mkdir()
        (work / 'out').mkdir()
        (work / 'probe.p8').write_bytes(pico.instrument(source.encode(), b'00' * 24))
        lines = pico.run(pico.DEFAULT, work, 'probe.p8', 10)
        if f'retroflux:complete:{stride}'.encode() not in lines:
            raise ValueError('GIF recorder probe did not complete')
        with Image.open(work / 'out/probe_0.png') as screen:
            if screen.size != (128, 128) or screen.convert('RGB').tobytes() != rgb:
                raise ValueError('GIF recorder probe changed the input screen')
        return pico.frame_hashes(work / 'out/probe_0.gif', 24 // stride)


def verify_gif(reviewed, stack, stride):
    # On a solid-color fixture the alternate palette changes the recorder's
    # first ten 60 Hz or six 30 Hz frames, not the screen. Test that entire
    # interval regardless of SDK output. Later RGB must match directly.
    opening = 10 if stride == 1 else 6
    recordings = {}
    with Image.open(stack) as screens:
        if screens.n_frames != len(reviewed) * stride:
            raise ValueError('incomplete GIF cross-check')
        for i, expected in enumerate(reviewed):
            screens.seek((i + 1) * stride - 1)
            rgb = screens.convert('RGB').tobytes()
            digest = hashlib.sha256(rgb).hexdigest()
            if i < opening:
                if digest not in recordings:
                    recordings[digest] = record_still(rgb, stride)
                digest = recordings[digest][i]
            if digest != expected:
                raise ValueError(f'official recorder disagrees with reviewed GIF at observation {i + 1}')
