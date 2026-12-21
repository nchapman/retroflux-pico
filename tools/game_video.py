"""Compare saved model observations offline or cross-check fresh official screens.

Exit 0 for exact observable video, 1 for differences, 2 for blocked evidence.
No audio, native controller polling or export parity is inferred.
"""
import argparse
from array import array
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

from PIL import Image

from game_audio import trial_route
from game_inputs import routes
from gif_probe import verify_gif
from official_playtest import TRIAL_PLAYERS, mask, screen_sequence
import pico8_capture as pico

SIZE = 128
FRAME_BYTES = SIZE * SIZE * 2


def load_trial(folder):
    report = json.loads((folder / 'trial.json').read_text())
    if not isinstance(report, dict) or report.get('model') not in TRIAL_PLAYERS or report.get('player_sha256') != pico.PLAYER:
        raise ValueError('unexpected trial model or PICO-8 revision')
    case_id = report['case']
    case = routes().get(case_id)
    if not case:
        raise ValueError('unknown gameplay case')
    stride, hold = report['steps_per_update'], report['hold']
    choices, moves = report['choices'], report['moves']
    if type(stride) is not int or stride not in (1, 2):
        raise ValueError('invalid steps per update')
    if (type(hold) is not int or not 2 <= hold <= 60 or hold % 2
            or not isinstance(moves, list) or not 1 <= len(moves) <= 128
            or hold * len(moves) > 3600 or not isinstance(choices, list)
            or not 2 <= len(choices) <= 8 or not all(isinstance(c, str) for c in choices)
            or len({mask(c) for c in choices}) != len(choices) or any(m not in choices for m in moves)):
        raise ValueError('invalid trial choices, moves or hold')
    steps = len(moves) * hold
    # None asks pico.read_inputs for the whole Lab recording, not a prefix.
    path, _, inputs, checksum = trial_route(folder, case_id, case, None)
    masks = bytes.fromhex(inputs.decode())
    if len(masks) != steps:
        raise ValueError(f'trial covers {steps} steps but recording has {len(masks)}')
    if masks != b''.join(bytes([mask(m)]) * hold for m in moves):
        raise ValueError('recording does not match trial moves')
    if report.get('compact') is not None:
        if (type(report['compact']) is not int or report['compact'] != stride
                or report.get('shrink_revision') != pico.SHRINK_REVISION):
            raise ValueError('inconsistent compact trial')
        print('Compact diagnostic: default repeats, explicit flip boundaries')
    mode = report.get('capture', 'gif')
    if mode not in ('screens', 'gif'):
        raise ValueError('unknown capture mode')
    gif = folder / ('review.tiff' if mode == 'screens' else 'review.gif')
    if pico.frame_hashes(gif, steps // stride) != report['rgb_sha256']:
        raise ValueError('official RGB frame hashes differ from trial')
    print(f'{case_id}: {steps} input steps at 60 Hz, recording {checksum}')
    print(f"{report['model']}, PICO-8 0.2.7 {pico.PLAYER}")
    return path, masks, stride, gif


def compare(gif, native, steps, stride):
    if stride not in (1, 2) or steps < 1 or steps % stride:
        raise ValueError('expected complete callback intervals')
    if len(native) != steps * FRAME_BYTES:
        raise ValueError(f'expected {steps} complete SDK frames, got {len(native)} bytes')
    frames = steps // stride
    different = pixels = 0
    first = None
    with Image.open(gif) as image:
        if image.format not in ('GIF', 'TIFF') or image.size != (SIZE, SIZE) or image.n_frames != frames:
            raise ValueError(f'expected {frames} full 128x128 GIF frames or TIFF pages')
        for i in range(frames):
            image.seek(i)
            rgb = image.convert('RGB').tobytes()
            reference = array('H', ((r >> 3) << 11 | (g >> 2) << 5 | (b >> 3)
                                    for r, g, b in zip(rgb[::3], rgb[1::3], rgb[2::3])))
            # _update yields before the callback. Observe the end of each
            # stride, with the wrapper's first input mask held throughout.
            step = (i + 1) * stride
            end = step * FRAME_BYTES
            actual = array('H', native[end-FRAME_BYTES:end])
            if sys.byteorder != 'little':
                actual.byteswap()
            if reference == actual:
                continue
            different += 1
            for pos, (a, b) in enumerate(zip(reference, actual, strict=True)):
                if a != b:
                    pixels += 1
                    if first is None:
                        y, x = divmod(pos, SIZE)
                        first = (i + 1, step, x, y, a, b)
    return frames - different, different, pixels, first


def verify_steps(reviewed, boundaries, host, stride=2, *, gif_stack=None):
    if len(boundaries) != stride * len(reviewed) or boundaries != host:
        raise ValueError('incomplete or inconsistent official host steps')
    if gif_stack is not None:
        verify_gif(reviewed, gif_stack, stride)
    elif host[stride - 1::stride] != reviewed:
        raise ValueError('official host steps disagree with reviewed observations')


def compare_steps(path, masks, gif, native, stride, compact=None):
    if hashlib.sha256(pico.DEFAULT.read_bytes()).hexdigest() != pico.PLAYER:
        raise ValueError('unexpected PICO-8 player revision')
    steps = len(masks)
    reviewed = pico.frame_hashes(gif, steps // stride)
    captures = []
    with tempfile.TemporaryDirectory(dir=pico.PRIVATE) as tmp:
        if compact and gif.suffix != '.tiff':
            raise ValueError('checked compact replay requires reviewed screens')
        # Compact 30 Hz trials need a guarded native run to verify every
        # saved draw, plus two independent captures of the full host clock.
        schedules = (None, False, True) if compact == 2 else (False, True)
        for index, deferred in enumerate(schedules):
            work = Path(tmp) / str(index)
            work.mkdir()
            if compact:
                options = dict(compact=compact, screens=True, checked=True,
                               host_steps=deferred if stride == 2 else None)
            else:
                options = {'host_steps': deferred} if stride == 2 else {'screens': True}
            if pico.capture(pico.DEFAULT, work, path.read_bytes(), masks.hex().encode(),
                            **options) != stride:
                raise ValueError('unexpected official cadence')
            if compact == 2 and deferred is None:
                draws, _ = screen_sequence(work / 'out', steps // stride)
                if draws != reviewed:
                    raise ValueError('guarded native capture differs from reviewed screens')
                continue
            stack = work / 'steps.tiff'
            hashes, _ = screen_sequence(work / 'out', steps, stack)
            captures.append(hashes)
        verify_steps(reviewed, *captures, stride, gif_stack=stack if gif.suffix == '.gif' else None)
        print(f'Independent official screens agree: {steps}/{steps}, reviewed recording verified')
        return compare(stack, native, steps, 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--trial', type=Path, required=True, help='private official playtest directory')
    parser.add_argument('--host-steps', action='store_true',
                        help='cross-check every host step with independent official screenshots')
    args = parser.parse_args()
    os.umask(0o077)
    print('Replay:', shlex.join([sys.executable, '-B', *sys.argv]), flush=True)
    path, masks, stride, gif = load_trial(args.trial.resolve())
    font = os.environ.get('PICO_FONT')
    print('SDK font:', hashlib.sha256(Path(font).read_bytes()).hexdigest() if font else 'public fallback')
    steps = len(masks)
    print(f'After BIOS: input every {stride} step(s) from 1; observe {stride}..{steps} by {stride}')
    print('Missing saved video coverage:', f'{steps // 2} odd host steps' if stride == 2 else 'none', flush=True)
    command = ['cargo', 'run', '--quiet', '--locked', '--release', '--example', 'game_video', '--', path]
    # Even-length holds were checked against the recording, so at 30 Hz
    # each mask pair already duplicates the first step as in game_audio.
    native = subprocess.check_output(command, input=masks, cwd=pico.ROOT, timeout=600)
    if args.host_steps:
        compact = json.loads((args.trial / 'trial.json').read_text()).get('compact')
        matched, different, pixels, first = compare_steps(path, masks, gif, native, stride, compact)
    else:
        matched, different, pixels, first = compare(gif, native, steps, stride)
    print(f'Observable RGB565 frames: {matched} matched, {different} differing, 0 blocked; '
          f'{pixels} differing pixels')
    if first:
        frame, step, x, y, a, b = first
        print(f'First mismatch: observation {frame}, SDK step {step}, ({x},{y}): {a:04x} -> {b:04x}')
    else:
        print('First mismatch: none')
    return int(bool(different))


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, KeyError, TypeError, OSError, EOFError, subprocess.SubprocessError) as error:
        print(f'Game video blocked: {error}', file=sys.stderr)
        sys.exit(2)
