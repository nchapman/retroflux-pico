"""Visual diagnostics on a licensed PICO-8 installation, never a Lab oracle."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from blake3 import blake3
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
PRIVATE = ROOT / '.retroflux'
PLAYER = 'e7e93cf1e5da31e4fd82eff9ac0d1eb75c49d50bf8a0ed31c4c13b7f2bc92819'
DEFAULT = PRIVATE / 'reference/pico-8/PICO-8.app/Contents/MacOS/pico8'
BUTTONS = ('left', 'right', 'up', 'down', 'b', 'a')
CONVERT = b'''pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
load('game.p8.png')
save('game.p8')
printh('retroflux:converted')
'''


def pads(changes, steps):
    result = bytearray(steps)
    for row in changes:
        frame = row['frame']
        if not 1 <= frame <= steps:
            raise ValueError('input frame outside capture')
        if row['left'] != [0, 0] or row['right'] != [0, 0]:
            raise ValueError('analog input is unsupported')
        if row['player'] != 1:
            if row['buttons']:
                raise ValueError('only P1 is supported')
            continue
        mask = 0
        for name in row['buttons']:
            mask |= 1 << BUTTONS.index(name.lower())
        result[frame-1:] = bytes([mask]) * (steps-frame+1)
    return result.hex().encode()


def read_inputs(cart, recording, steps):
    def lab(action, *extra):
        return json.loads(subprocess.check_output([
            'sh', 'tools/lab.sh', 'recording', action, recording, '--json', *extra
        ], cwd=ROOT, timeout=120))

    info = lab('info')
    if not info['verified'] or info['content_id'] != blake3(b'\x01' + cart).hexdigest():
        raise ValueError('recording does not match the supplied cartridge')
    if steps is None:
        steps = info['frames']
    if not 1 <= steps <= min(3600, info['frames']):
        raise ValueError('steps must fit the recording and the 3600-step capture limit')
    data = lab('inspect', '--frames', f'1-{steps}')
    return pads(data['changes'], steps), info['checksum']


def instrument(cart, inputs, *, host_steps=None):
    pre, post = Path(__file__).with_suffix('.lua').read_bytes().split(b'-- @CART@')
    if host_steps is not None:
        post = Path(__file__).with_name('step_capture.lua').read_bytes()
        post = post.replace(b'@DEFER@', b'true' if host_steps else b'false')
    header, marker, rest = cart.replace(b'\r\n', b'\n').partition(b'__lua__\n')
    if not marker or b'__rf_' in rest or re.search(rb'(?mi)^\s*#include\b', rest):
        raise ValueError('expected a standalone callback cart with no reserved __rf_ names')
    section = re.search(rb'(?m)^__[a-z0-9]+__$', rest)
    end = section.start() if section else len(rest)
    return header + marker + pre.replace(b'@PADS@', inputs) + rest[:end] + post + rest[end:]


def run(binary, work, filename, timeout):
    command = [binary, '-home', work/'home', '-root_path', work, '-desktop', work/'out',
               '-gif_len', '120', '-gif_scale', '1', '-x', filename]
    try:
        result = subprocess.run(
            command, cwd=work, env={'HOME': str(work), 'PATH': '/usr/bin:/bin'},
            timeout=timeout, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, check=True)
    except subprocess.TimeoutExpired as error:
        if b'program too large' in (error.stdout or b''):
            raise ValueError('instrumented cart exceeds the PICO-8 program limit') from error
        raise ValueError(f'PICO-8 timed out running {filename}') from error
    return result.stdout.splitlines()


def screen_hook(code):
    start = b"if __rf_step==1 then extcmd('rec_frames') end"
    end = b"extcmd('video',1)"
    if code.count(start) != 1 or code.count(end) != 1:
        raise ValueError('ambiguous screen capture wrapper')
    # The last frame is captured separately by the completion branch.
    return code.replace(start, b"if __rf_step!=1 then extcmd('screen',1) end").replace(end, b'')


SHRINK_REVISION = 'c5e9977500f611742b933345b8224fb7be2ac382'


def compact_copy(work, cart, inputs, stride, *, audio=False, screens=False, checked=False, host=None):
    import compact_probe
    tool = Path(os.environ.get('SHRINKO8', ''))
    if not tool.is_absolute() or tool.name != 'shrinko8.py' or not tool.is_file():
        raise ValueError('set SHRINKO8 to the trusted shrinko8.py path')
    git = ['git', '-C', tool.parent]
    if (subprocess.check_output(git + ['rev-parse', 'HEAD']).decode().strip() != SHRINK_REVISION
            or subprocess.check_output(git + ['status', '--porcelain'])):
        raise ValueError('expected clean pinned Shrinko8 checkout')
    code = compact_probe.instrument(cart, inputs, stride, audio, screens=screens, checked=checked, host=host)
    original, result = work / 'before.p8', work / 'compact.p8'
    original.write_bytes(code)
    # Do not pass model credentials to external helpers or log private source.
    subprocess.run([sys.executable, '-B', tool, original, result, '--minify-safe-only',
                    '--no-minify-rename', '--focus-tokens'], cwd=work, check=True, timeout=30,
                   env={'PATH': '/usr/bin:/bin', 'HOME': str(work / 'home')}, capture_output=True)
    return result.read_bytes()


def capture(binary, work, cart, inputs, *, screens=False, compact=None, host_steps=None, checked=False):
    if checked and not compact:
        raise ValueError('repeat guard requires compact capture')
    (work/'home').mkdir()
    (work/'out').mkdir()
    (work/'game.p8.png').write_bytes(cart)
    (work/'convert.p8').write_bytes(CONVERT)
    if b'retroflux:converted' not in run(binary, work, 'convert.p8', 15):
        raise ValueError('PICO-8 could not convert the PNG cartridge')
    source = (work/'game.p8').read_bytes()
    if compact:
        probe = compact_copy(work, source, inputs, compact, screens=screens,
                             checked=checked or host_steps is not None, host=host_steps)
    else:
        probe = instrument(source, inputs, host_steps=host_steps)
        if screens:
            probe = screen_hook(probe)
    (work/'probe.p8').write_bytes(probe)
    lines = run(binary, work, 'probe.p8', 30 + len(inputs) / 60)
    for stride in (1, 2):
        if f'retroflux:complete:{stride}'.encode() in lines:
            return stride
    raise ValueError('capture did not finish; check callback style, token limits and cart errors')


def frame_hashes(path, expected):
    hashes = []
    with Image.open(path) as image:
        if image.size != (128, 128) or image.n_frames != expected:
            raise ValueError(f'expected {expected} frames at 128x128; got {image.n_frames} at {image.size}')
        for i in range(expected):
            image.seek(i)
            if image.size != (128, 128):
                raise ValueError(f'unexpected scale at frame {i + 1}')
            hashes.append(hashlib.sha256(image.convert('RGB').tobytes()).hexdigest())
    return hashes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('cart', type=Path, help='trusted local .p8.png')
    parser.add_argument('recording', type=Path, help='existing matching Lab recording')
    parser.add_argument('--steps', type=int, default=180, help='60 Hz input steps from boot')
    parser.add_argument('--binary', type=Path, default=DEFAULT, help='trusted PICO-8 executable')
    args = parser.parse_args()
    os.umask(0o077)
    binary = args.binary.resolve(strict=True)
    cart = args.cart.read_bytes()
    inputs, checksum = read_inputs(cart, args.recording.resolve(strict=True), args.steps)
    root = PRIVATE/'captures'
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        stride = capture(binary, work, cart, inputs)
        gif = work/'out/probe_0.gif'
        frames = frame_hashes(gif, (args.steps + stride - 1) // stride)
        result = {
            'kind': 'instrumented-pico8-visual-diagnostic',
            'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(),
            'cart_sha256': hashlib.sha256(cart).hexdigest(), 'recording_checksum': checksum,
            'input_steps': args.steps, 'steps_per_update': stride, 'rgb_sha256': frames
        }
        png = (work/'out/probe_0.png').read_bytes()
        dest = Path(tempfile.mkdtemp(prefix='pico8-', dir=root))
        (dest/'capture.gif').write_bytes(gif.read_bytes())
        (dest/'last.png').write_bytes(png)
        (dest/'summary.json').write_text(json.dumps(result, indent=2) + '\n')
        print(f'{len(frames)} frames: {dest.relative_to(ROOT)}')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        raise SystemExit(f'capture failed: {error}') from error
