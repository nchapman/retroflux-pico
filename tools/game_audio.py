"""Compare two licensed PICO-8 runs and SDK audio on a frozen standard route.

Diagnostic only: align once at first sound, then compare two seconds exactly.
Exit 0 for both matches, 1 for differences, 2 for capture/input errors.
"""
import argparse
import json
from array import array
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

from audio_clock import record_paced
from game_inputs import routes
from audio_probe import read_pcm, record
import pico8_capture as pico

STANDARD = pico.PRIVATE / 'gameplay/standard'
LENGTH = 2 * 22050


def route(case_id, case, steps):
    path = STANDARD / 'roms' / case['cart']
    cart = path.read_bytes()
    recording = STANDARD / 'recordings' / f'{case_id}.rfr'
    inputs, checksum = pico.read_inputs(cart, recording, steps)
    if checksum != case['checksum']:
        raise ValueError('recording differs from frozen route')
    return path, cart, inputs, checksum


def trial_route(folder, case_id, case, steps):
    report = json.loads((folder / 'trial.json').read_text())
    if not isinstance(report, dict) or report.get('case') != case_id:
        raise ValueError('trial does not match selected case')
    path = STANDARD / 'roms' / case['cart']
    cart = path.read_bytes()
    inputs, checksum = pico.read_inputs(cart, folder / 'route.rfr', steps)
    if checksum != report.get('recording_checksum'):
        raise ValueError('recording differs from trial')
    return path, cart, inputs, checksum


def source(binary, work, cart, inputs):
    (work / 'home').mkdir()
    (work / 'out').mkdir()
    (work / 'game.p8.png').write_bytes(cart)
    (work / 'convert.p8').write_bytes(pico.CONVERT)
    if b'retroflux:converted' not in pico.run(binary, work, 'convert.p8', 15):
        raise ValueError('PICO-8 could not convert the PNG cartridge')
    code = pico.instrument((work / 'game.p8').read_bytes(), inputs)
    # Retain the visual diagnostic's input timing and completion marker.
    for old, new in [(b"extcmd('rec_frames')", b"extcmd('audio_rec')"),
                     (b"extcmd('screen',1)", b"extcmd('audio_end',1)"),
                     (b"extcmd('video',1)", b'')]:
        if code.count(old) != 1:
            raise ValueError('ambiguous or changed capture wrapper')
        code = code.replace(old, new)
    return code


def capture(binary, work, code, steps, paced):
    if paced:
        stride = record_paced(binary, work, code, steps)
        return read_pcm(work / 'probe_0.wav'), stride
    output = record(binary, work, code, 8 + steps / 60)
    if not any(f'retroflux:complete:{s}'.encode() in output.splitlines() for s in (1, 2)):
        raise ValueError('official replay did not finish; check cart limits and callbacks')
    return read_pcm(work / 'probe_0.wav'), 1


def aligned(label, raw):
    samples = array('h', raw)
    if sys.byteorder != 'little':
        samples.byteswap()
    start = next((i for i, v in enumerate(samples) if v), None)
    if start is None or len(samples) < start + LENGTH:
        raise ValueError(f'{label}: silent or less than two seconds from onset; increase --steps')
    print(f'{label}: {len(samples)} samples, onset {start}')
    return samples[start:start + LENGTH]


def compare(label, reference, other):
    errors = [abs(a - b) for a, b in zip(reference, other, strict=True)]
    first = next((i for i, error in enumerate(errors) if error), None)
    print(f'{label}: {errors.count(0)}/{len(errors)} exact, peak error {max(errors)}, '
          f'first diff {first}')
    if first is not None:
        print(f'  aligned sample {first}: {reference[first]} vs {other[first]}')
    return first is None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--case', default='pico-frogger')
    parser.add_argument('--trial', type=Path, help='private visual trial instead of the frozen route')
    parser.add_argument('--steps', type=int, default=300, help='60 Hz input steps from boot')
    parser.add_argument('--binary', type=Path, default=pico.DEFAULT, help='trusted PICO-8 executable')
    parser.add_argument('--unpaced', action='store_true', help='use the original asynchronous dummy device')
    args = parser.parse_args()
    paced = not args.unpaced
    print('Audio clock:', 'paced (2196 samples)' if paced else 'unpaced')
    os.umask(0o077)
    binary = args.binary.resolve(strict=True)
    case = routes().get(args.case)
    if not case:
        parser.error('unknown gameplay case')
    if args.trial:
        path, cart, inputs, checksum = trial_route(args.trial.resolve(), args.case, case, args.steps)
    else:
        path, cart, inputs, checksum = route(args.case, case, args.steps)
    print(f'{args.case}: {args.steps} steps, {checksum}')
    root = pico.PRIVATE / 'captures'
    root.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        code = source(binary, work, cart, inputs)
        first, stride = capture(binary, work / 'a', code, args.steps, paced)
        second, repeat_stride = capture(binary, work / 'b', code, args.steps, paced)
        if stride != repeat_stride:
            raise ValueError('unstable callback rate')
        a = aligned('official A', first)
        b = aligned('official B', second)
    stable = compare('official A vs B', a, b)
    if not stable:
        print('Unstable reference: SDK comparison is inconclusive')
    command = ['cargo', 'run', '--quiet', '--locked', '--release',
               '--example', 'game_audio', '--', path]
    if paced:
        command.append('--paced')
    # Like the callback wrapper, sample the first mask of each 30 Hz pair.
    masks = bytes.fromhex(inputs.decode())
    if stride == 2:
        masks = b''.join(bytes([mask, mask]) for mask in masks[::2])
    raw = subprocess.check_output(command, input=masks, cwd=pico.ROOT)
    matches = compare('official A vs SDK', a, aligned('SDK', raw))
    return 0 if stable and matches else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, OSError, EOFError, wave.Error, subprocess.SubprocessError) as error:
        print(f'Game audio failed: {error}', file=sys.stderr)
        sys.exit(2)
