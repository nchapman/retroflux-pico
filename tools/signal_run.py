"""Compare Signal Run diagnostics and gameplay with a private PICO-8 baseline."""
import argparse
from array import array
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile

from PIL import Image
from pico8_capture import DEFAULT, PRIVATE, ROOT, run

PAGES = ('display base hidden palette shapes lines patterns sprites map font '
         'math rng memory lua input sfx music timing curves lettering bits tables system sweeps arcade').split()
PAGE_LENGTH = 120
BOOT = len(PAGES) * PAGE_LENGTH
# One sample per instrument, plus the original 120 consecutive gameplay draws.
SAMPLES = [*range(1, BOOT + 1, 15), *range(BOOT + 1, BOOT + 121)]
DRAWS = len(SAMPLES)
READOUTS = {
    'math': 'third floor overflow div0 sqrt sin atan2 rotate',
    'rng': 'first second zero after-zero seed42 negative fraction pick',
    'memory': 'clip pen sprite-page screen-page byte word overlap alias',
    'lua': 'iteration capture substring split yield return',
    'bits': 'not or xor shl shr lshr rotr clamp',
    'tables': 'meta raw select inext next deli iterate pairs',
    'system': 'poke4 reload save string clock pixel channel reset',
    'timing': 'time updates phase60 phase30',
}
SIZE = 128
CART = ROOT / 'examples/signal-run.p8'
# Sample the completed draw before the next update. GIF recording can change pixels.
HOOK = b'''
local original_update=_update60
local draws=0
function _update60()
 if draws>0 and (draws>%d or draws%%15==1) then extcmd('screen',1) end
 if draws==%d then printh('signal:complete') stop() end
 original_update()
 draws+=1
end
''' % (BOOT, SAMPLES[-1])


# Public functions observed in the 0.2.7 cart environment, not the SDK's
# registration table. A new public name must be exercised or classified.
CART_API = set("""
abs add all assert atan2 band bnot bor btn btnp bxor camera cartdata ceil chr
circ circfill clip cls cocreate color coresume cos costatus count cursor del
deli dget dset fget fillp flr foreach fset getmetatable inext ipairs line lshr
map mapdraw max memcpy memset menuitem mget mid min mset music next ord oval
ovalfill pack pairs pal palt peek peek2 peek4 pget poke poke2 poke4 print
printh pset rawequal rawget rawlen rawset rect rectfill reload reset rnd rotl
rotr rrect rrectfill select setmetatable sfx sget sgn shl shr sin split spr
sqrt srand sset sspr stat sub t time tline tonum tostr tostring type unpack yield
""".split())
# Not safe or meaningful inside an automatically advancing _update60 cart.
HOST_API = set("""
backup cd cstore dir exit export extcmd flip folder help holdframe import info
install_demos install_games keyconfig load login ls mkdir reboot run save
scoresub serial set_draw_slice shutdown splore stop trace
""".split())


def coverage_probe():
    # The player can inline builtins, so replacing globals misses calls.
    # Trace direct calls in this original fixture only, never in comparisons.
    header, body = CART.read_bytes().split(b'__lua__\n')
    names = b'|'.join(name.encode() for name in sorted(CART_API))
    body = re.sub(rb'\b(' + names + rb')\(', rb'__watch("\1",\1)(', body)
    return header + b"""__lua__
local seen={}
local function __watch(k,f) seen[k]=true return f end
for k,v in pairs(_ENV) do
 if type(v)=='function' and sub(k,1,1)!='_' then printh('public:'..k) end
end
""" + body + b"""
_init()
for i=1,#names do
 enter(i)
 age=-1
 _update60()
 _draw()
end
for k in pairs(seen) do printh('called:'..k) end
stop()
"""


def check_coverage(binary, work):
    (work / 'api.p8').write_bytes(coverage_probe())
    lines = run(binary, work, 'api.p8', 15)
    public = {s[7:].decode() for s in lines if s.startswith(b'public:')}
    called = {s[7:].decode() for s in lines if s.startswith(b'called:')}
    expected = CART_API | HOST_API
    if public != expected:
        raise ValueError(f'public API inventory changed: {sorted(public ^ expected)}')
    if called != CART_API:
        raise ValueError(f'Signal Run call coverage changed: {sorted(called ^ CART_API)}')
    print(f'Signal Run: {len(called)} gameplay functions called; '
          f'{len(HOST_API)} host and control functions excluded')


def region(x, y):
    if y < 12:
        return 'hud'
    if y < 66:
        return 'runway'
    if y < 80 or 82 <= y < 88:
        return 'labels'
    if y >= 120:
        return 'palette'
    return ('lines', 'tiles', 'math', 'rng')[x // 32]


def capture(binary, source):
    binary = binary.resolve(strict=True)
    if not binary.is_file():
        raise ValueError('expected a trusted PICO-8 executable')
    root = PRIVATE / 'captures'
    root.mkdir(exist_ok=True, parents=True)
    # Isolate the instrumented API audit from the unmodified pixel comparison.
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        (work / 'home').mkdir()
        (work / 'out').mkdir()
        check_coverage(binary, work)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        (work / 'home').mkdir()
        output = work / 'out'
        output.mkdir()
        (work / 'signal.p8').write_bytes(source)
        lines = run(binary, work, 'signal.p8', 30 + SAMPLES[-1] / 60)
        if b'signal:complete' not in lines or len(list(output.glob('*.png'))) != DRAWS:
            raise ValueError('incomplete official capture')
        frames = bytearray()
        for i in range(DRAWS):
            with Image.open(output / f'signal_{i}.png') as image:
                if image.size != (SIZE, SIZE):
                    raise ValueError('expected unscaled screenshots')
                frames.extend(image.convert('RGB').tobytes())
        dest = Path(tempfile.mkdtemp(prefix='signal-', dir=root))
        (dest / 'frames.rgb').write_bytes(frames)
        meta = {'source': hashlib.sha256(source).hexdigest(),
                'binary': hashlib.sha256(binary.read_bytes()).hexdigest(),
                'frames': hashlib.sha256(frames).hexdigest()}
        (dest / 'summary.json').write_text(json.dumps(meta, indent=2) + '\n')
        print('Reference:', dest.relative_to(ROOT))
        return dest


def word(frame, slot):
    """Decode the cart's two-row, low-bit-first 16.16 readout, without OCR."""
    start = 114 * SIZE + slot * 32
    value = 0
    for bit, color in enumerate(frame[start:start+32]):
        if color not in (0x5aa9, 0xff64):  # inks 5 and 10 in RGB565
            # A rendering difference must not discard the other probe results.
            return None
        if color == 0xff64:
            value |= 1 << bit
    return value


def hex_word(value):
    return 'invalid ink' if value is None else f'{value:08x}'


def compare(rgb, native):
    count = SIZE * SIZE * DRAWS
    if len(rgb) != count * 3 or len(native) != count * 2:
        raise ValueError(f'expected {DRAWS} complete 128x128 frames on both sides')
    pixels = array('H', native)
    if sys.byteorder != 'little':
        pixels.byteswap()
    errors, values = {}, {}
    for sample, draw in enumerate(SAMPLES):
        page = PAGES[(draw-1) // PAGE_LENGTH] if draw <= BOOT else None
        start = sample * SIZE * SIZE
        frame = pixels[start:start+SIZE*SIZE]
        data = rgb[3*start:3*(start+SIZE*SIZE)]
        reference = array('H', (((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)
                               for r, g, b in zip(data[::3], data[1::3], data[2::3])))
        if reference == frame:
            continue
        for pos, (expected, actual) in enumerate(zip(reference, frame)):
            if expected != actual:
                y, x = divmod(pos, SIZE)
                key = page or 'game/' + region(x, y)
                record = errors.setdefault(key, {'pixels': 0, 'first': (draw, x, y, expected, actual)})
                record['pixels'] += 1
        for slot, label in enumerate(READOUTS.get(page, '').split()):
            expected, actual = word(reference, slot), word(frame, slot)
            if expected != actual:
                values.setdefault(f'{page}/{label}', (draw, expected, actual))
    return errors, values


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--binary', type=Path, default=DEFAULT, help='trusted PICO-8 executable')
    mode.add_argument('--reference', type=Path, help='reuse a previous capture offline')
    args = parser.parse_args()
    os.umask(0o077)
    source = CART.read_bytes() + HOOK
    dest = args.reference or capture(args.binary, source)
    meta = json.loads((dest / 'summary.json').read_text())
    if not isinstance(meta, dict):
        raise ValueError('invalid capture metadata')
    rgb = (dest / 'frames.rgb').read_bytes()
    if (meta['source'] != hashlib.sha256(source).hexdigest() or
            meta['frames'] != hashlib.sha256(rgb).hexdigest()):
        raise ValueError('stale source or damaged capture; capture a fresh reference')
    command = ['cargo', 'run', '--release', '--locked', '--example', 'signal_run']
    native = subprocess.check_output(command, cwd=ROOT, timeout=600)
    errors, values = compare(rgb, native)
    print(f'{DRAWS} samples over {SAMPLES[-1]} draws (official -> native RGB565)')
    print('Exact at all samples:', ', '.join(p for p in PAGES if p not in errors) or 'none')
    print(f'{len(errors)} regions differ:')
    for key, record in errors.items():
        draw, x, y, expected, actual = record['first']
        print(f"{key:8} {record['pixels']:7} pixels; first draw {draw} at ({x},{y}): "
              f'{expected:04x} -> {actual:04x}')
    for label, (draw, expected, actual) in values.items():
        print(f'{label} at draw {draw} (raw 16.16): {hex_word(expected)} -> {hex_word(actual)}')
    return int(bool(errors))


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, OSError, KeyError, subprocess.SubprocessError) as error:
        print(f'comparison failed: {error}', file=sys.stderr)
        sys.exit(2)
