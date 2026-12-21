"""Compare two licensed PICO-8 runs and SDK audio on a frozen standard route.

Default: two seconds from first sound. --full: all paced callbacks from boot.
Exit 0 for both matches, 1 for differences, 2 for capture/input errors.
"""
import argparse
import hashlib
import json
from array import array
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

from audio_clock import BUFFER, record_paced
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


def source(binary, work, cart, inputs, *, compact=None, checked=False):
    (work / 'home').mkdir()
    (work / 'out').mkdir()
    (work / 'game.p8.png').write_bytes(cart)
    (work / 'convert.p8').write_bytes(pico.CONVERT)
    if b'retroflux:converted' not in pico.run(binary, work, 'convert.p8', 15):
        raise ValueError('PICO-8 could not convert the PNG cartridge')
    original = (work / 'game.p8').read_bytes()
    if compact:
        return pico.compact_copy(work, original, inputs, compact, audio=True, checked=checked)
    code = pico.instrument(original, inputs)
    # Retain the visual diagnostic's input timing and completion marker.
    for old, new in [(b"extcmd('rec_frames')", b"extcmd('audio_rec')"),
                     (b"extcmd('screen',1)", b"extcmd('audio_end',1)"),
                     (b"extcmd('video',1)", b'')]:
        if code.count(old) != 1:
            raise ValueError('ambiguous or changed capture wrapper')
        code = code.replace(old, new)
    return code


def capture(binary, work, code, steps, paced, *, compact=False):
    if paced:
        stride = record_paced(binary, work, code, steps, compact=compact)
        return read_pcm(work / 'probe_0.wav'), stride
    output = record(binary, work, code, 8 + steps / 60)
    if not any(f'retroflux:complete:{s}'.encode() in output.splitlines() for s in (1, 2)):
        raise ValueError('official replay did not finish; check cart limits and callbacks')
    return read_pcm(work / 'probe_0.wav'), 1


def samples_from(raw):
    samples = array('h', raw)
    if sys.byteorder != 'little':
        samples.byteswap()
    return samples


def onset(samples):
    return next((i for i, v in enumerate(samples) if v), None)


def aligned(label, raw):
    samples = samples_from(raw)
    start = onset(samples)
    if start is None or len(samples) < start + LENGTH:
        raise ValueError(f'{label}: silent or less than two seconds from onset; increase --steps')
    print(f'{label}: {len(samples)} samples, onset {start}')
    return samples[start:start + LENGTH]


def compare(label, reference, other, phase='aligned'):
    errors = [abs(a - b) for a, b in zip(reference, other, strict=True)]
    first = next((i for i, error in enumerate(errors) if error), None)
    print(f'{label}: {errors.count(0)}/{len(errors)} exact, peak error {max(errors)}, '
          f'first diff {first}')
    if first is not None:
        print(f'  {phase} sample {first}: {reference[first]} vs {other[first]}')
    return first is None


def full_samples(first, second, steps):
    expected = steps * 735 // (2 * BUFFER) * BUFFER
    a, b = samples_from(first), samples_from(second)
    if not expected or len(a) != expected or len(b) != expected:
        raise ValueError(f'expected {expected} paced samples; got {len(a)} and {len(b)}')
    return a, b


def full_reference(first, second, steps):
    a, b = full_samples(first, second, steps)
    if not compare('official A vs B', a, b, 'raw'):
        raise ValueError('unstable official PCM; SDK comparison is inconclusive')
    return a


def full_match(reference, raw):
    sdk = samples_from(raw)
    if len(sdk) != len(reference):
        print(f'PCM length differs: official {len(reference)}, SDK {len(sdk)}')
        return False
    matched = compare('official A vs SDK', reference, sdk, 'raw')
    a, b = onset(reference), onset(sdk)
    print(f'Onsets: official {a}, SDK {b}')
    if a is not None and b is not None and a != b:
        # Explain start latency without letting a shorter window pass.
        n = len(reference) - max(a, b)
        compare('onset diagnostic only', reference[a:a+n], sdk[b:b+n])
    return matched


def review_match(first, second, steps, raw, *, save_root=None):
    """Print diagnostic cues, then apply the unchanged raw comparison gates."""
    import audio_review
    a, b = full_samples(first, second, steps)
    if len(raw) == len(first):
        try:
            audio_review.report(a, b, samples_from(raw))
            if save_root is not None:
                print('Private WAVs:', audio_review.save_wavs(save_root, first, second, raw))
        except (ValueError, ArithmeticError, MemoryError, OSError, wave.Error) as error:
            print(f'Listening diagnostic or WAV output unavailable: {error}')
    else:
        print('Listening diagnostic unavailable: PCM length differs')
    return full_match(full_reference(first, second, steps), raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--case', default='pico-frogger')
    parser.add_argument('--trial', type=Path, help='private visual trial instead of the frozen route')
    parser.add_argument('--checked-compact', action='store_true',
                        help='require stable callback boundaries and default repeat registers')
    window = parser.add_mutually_exclusive_group()
    window.add_argument('--steps', type=int, help='60 Hz input steps from boot (default 300)')
    window.add_argument('--full', action='store_true', help='all recording steps and raw paced PCM')
    parser.add_argument('--perceptual', action='store_true',
                        help='add listening cues to --full, retaining exact exit status')
    parser.add_argument('--save-wavs', action='store_true',
                        help='retain the three private --perceptual tracks for listening')
    parser.add_argument('--binary', type=Path, default=pico.DEFAULT, help='trusted PICO-8 executable')
    parser.add_argument('--unpaced', action='store_true', help='use the original asynchronous dummy device')
    args = parser.parse_args()
    if args.save_wavs and not args.perceptual:
        parser.error('--save-wavs requires --perceptual')
    if args.perceptual and not args.full:
        parser.error('--perceptual requires --full')
    if args.full and args.unpaced:
        parser.error('--full requires paced audio')
    if not args.full and args.steps is None:
        args.steps = 300
    paced = not args.unpaced
    print('Audio clock:', 'paced (2196 samples)' if paced else 'unpaced')
    os.umask(0o077)
    binary = args.binary.resolve(strict=True)
    if args.full and hashlib.sha256(binary.read_bytes()).hexdigest() != pico.PLAYER:
        raise ValueError('unexpected PICO-8 revision')
    case = routes().get(args.case)
    if not case:
        parser.error('unknown gameplay case')
    compact = None
    if args.trial:
        path, cart, inputs, checksum = trial_route(args.trial.resolve(), args.case, case, args.steps)
        report = json.loads((args.trial / 'trial.json').read_text())
        compact = report.get('compact')
        if compact is not None:
            if (not paced or type(compact) is not int or compact not in (1, 2)
                    or report.get('shrink_revision') != pico.SHRINK_REVISION):
                raise ValueError('invalid compact audio settings')
            print('Compact diagnostic: default repeats, clock before flip or draw')
    else:
        path, cart, inputs, checksum = route(args.case, case, args.steps)
    if args.checked_compact and not (compact and args.full):
        raise ValueError('checked replay requires a compact trial and --full')
    args.steps = len(inputs) // 2
    print(f'{args.case}: {args.steps} steps, {checksum}', flush=True)
    root = pico.PRIVATE / 'captures'
    root.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        code = source(binary, work, cart, inputs, compact=compact, checked=args.checked_compact)
        first, stride = capture(binary, work / 'a', code, args.steps, paced, compact=bool(compact))
        second, repeat_stride = capture(binary, work / 'b', code, args.steps, paced, compact=bool(compact))
        if args.trial and paced and stride != report.get('steps_per_update'):
            raise ValueError('audio callback rate differs from visual trial')
        if stride != repeat_stride:
            raise ValueError('unstable callback rate')
    if args.full:
        if args.steps % stride:
            raise ValueError('partial final callback')
        # Listening review needs SDK audio even when the official takes disagree.
        if not args.perceptual:
            a = full_reference(first, second, args.steps)
    else:
        a = aligned('official A', first)
        b = aligned('official B', second)
        if not compare('official A vs B', a, b):
            raise ValueError('unstable official PCM; SDK comparison is inconclusive')
    command = ['cargo', 'run', '--quiet', '--locked', '--release',
               '--example', 'game_audio', '--', path]
    if paced:
        command.append('--paced')
    # Like the callback wrapper, sample the first mask of each 30 Hz pair.
    masks = bytes.fromhex(inputs.decode())
    if stride == 2:
        masks = b''.join(bytes([mask, mask]) for mask in masks[::2])
    raw = subprocess.check_output(command, input=masks, cwd=pico.ROOT, timeout=600)
    if args.perceptual:
        matched = review_match(first, second, args.steps, raw,
                               save_root=root if args.save_wavs else None)
        return 0 if matched else 1
    if args.full:
        return 0 if full_match(a, raw) else 1
    return 0 if compare('official A vs SDK', a, aligned('SDK', raw)) else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, OSError, EOFError, wave.Error, subprocess.SubprocessError) as error:
        print(f'Game audio failed: {error}', file=sys.stderr)
        sys.exit(2)
