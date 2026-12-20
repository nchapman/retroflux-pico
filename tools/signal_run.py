"""Compare Signal Run's attract mode with a private PICO-8 screenshot baseline."""
import argparse
from array import array
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from PIL import Image
from pico8_capture import DEFAULT, PRIVATE, ROOT, run

DRAWS = 120
SIZE = 128
CART = ROOT / 'examples/signal-run.p8'
# Sample the completed draw before the next update. GIF recording can change pixels.
HOOK = b'''
local original_update=_update60
local draws=0
function _update60()
 if draws>0 then extcmd('screen',1) end
 if draws==%d then printh('signal:complete') stop() end
 original_update()
 draws+=1
end
''' % DRAWS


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
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        (work / 'home').mkdir()
        output = work / 'out'
        output.mkdir()
        (work / 'signal.p8').write_bytes(source)
        lines = run(binary, work, 'signal.p8', 20)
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


def compare(rgb, native):
    count = SIZE * SIZE * DRAWS
    if len(rgb) != count * 3 or len(native) != count * 2:
        raise ValueError('expected 120 complete 128x128 frames on both sides')
    pixels = array('H', native)
    if sys.byteorder != 'little':
        pixels.byteswap()
    errors = {}
    for i, actual in enumerate(pixels):
        r, g, b = rgb[3*i:3*i+3]
        expected = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)
        if actual != expected:
            draw, pos = divmod(i, SIZE * SIZE)
            y, x = divmod(pos, SIZE)
            key = region(x, y)
            record = errors.setdefault(key, {'pixels': 0, 'first': (draw+1, x, y, expected, actual)})
            record['pixels'] += 1
    return errors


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
    native = subprocess.check_output(['cargo', 'run', '--release', '--locked', '--example',
                                      'signal_run'], cwd=ROOT, timeout=600)
    errors = compare(rgb, native)
    print(f'{DRAWS} draws, {len(errors)} regions differ (official -> native RGB565)')
    for key, record in errors.items():
        draw, x, y, expected, actual = record['first']
        print(f"{key:8} {record['pixels']:7} pixels; first draw {draw} at ({x},{y}): "
              f'{expected:04x} -> {actual:04x}')
    return int(bool(errors))


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, OSError, KeyError, subprocess.SubprocessError) as error:
        print(f'comparison failed: {error}', file=sys.stderr)
        sys.exit(2)
