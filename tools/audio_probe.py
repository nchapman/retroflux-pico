"""Compare a single eight-instrument SFX against the licensed 0.2.7 mixer."""
import argparse
from array import array
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

from pico8_capture import DEFAULT, PRIVATE, ROOT

CART = ROOT / 'examples/audio-probe.p8'
INSTRUMENTS = 'triangle tilted saw square pulse organ noise phaser'.split()
SPAN = 4 * 8 * 183  # four notes at speed 8, including a rest
LENGTH = len(INSTRUMENTS) * SPAN


def aligned(raw):
    samples = array('h', raw)
    if sys.byteorder != 'little':
        samples.byteswap()
    start = next((i for i, v in enumerate(samples) if v), None)
    if start is None or len(samples) < start + LENGTH:
        raise ValueError('silent or incomplete probe')
    if any(samples[start + LENGTH:]):
        raise ValueError('unexpected audio after the probe')
    return start, samples[start:start + LENGTH]


def read_wav(path):
    with wave.open(str(path), 'rb') as wav:
        if wav.getparams()[:3] != (1, 2, 22050):
            raise ValueError('expected mono 16-bit 22050 Hz PCM')
        raw = wav.readframes(wav.getnframes())
        if len(raw) != 2 * wav.getnframes():
            raise ValueError('truncated WAV')
        return aligned(raw)


def capture(binary, source):
    binary = binary.resolve(strict=True)
    root = PRIVATE / 'captures'
    root.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        work = Path(tmp)
        home = work / 'home'
        home.mkdir()
        (work / 'probe.p8').write_bytes(source)
        # -x does not open the mixer. Use a private regular player with a
        # dummy audio device; the recording comes from PICO-8, not the OS.
        command = [binary, '-home', home, '-root_path', work, '-desktop', work,
                   '-volume', '256', '-windowed', '1', '-width', '256', '-height', '256',
                   '-run', 'probe.p8']
        env = {'HOME': str(home), 'PATH': '/usr/bin:/bin', 'SDL_AUDIODRIVER': 'dummy'}
        with subprocess.Popen(command, cwd=work, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as proc:
            try:
                output, _ = proc.communicate(timeout=12)
            except subprocess.TimeoutExpired:
                # The desktop player remains open after the cart finishes.
                proc.kill()
                output, _ = proc.communicate()
        wav = work / 'probe_0.wav'
        if b'retroflux:audio' not in output.splitlines() or not wav.is_file():
            raise ValueError('official recording did not complete')
        read_wav(wav)
        dest = Path(tempfile.mkdtemp(prefix='audio-', dir=root))
        wav.rename(dest / wav.name)
        meta = {'binary': hashlib.sha256(binary.read_bytes()).hexdigest(),
                'source': hashlib.sha256(source).hexdigest(),
                'wav': hashlib.sha256((dest / wav.name).read_bytes()).hexdigest()}
        (dest / 'summary.json').write_text(json.dumps(meta, indent=2) + '\n')
        print('Reference:', dest.relative_to(ROOT))
        return dest


def compare(reference, candidate):
    exact = 0
    for i, name in enumerate(INSTRUMENTS):
        start = i * SPAN
        errors = [abs(reference[k] - candidate[k]) for k in range(start, start + SPAN)]
        matches = errors.count(0)
        exact += matches
        first = next((k for k, e in enumerate(errors) if e), None)
        print(f'{name:9} {matches:4}/{SPAN} exact, peak error {max(errors)}, first diff {first}')
    print(f'{exact}/{LENGTH} samples exact')
    return exact == LENGTH


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument('--binary', type=Path, default=DEFAULT, help='trusted PICO-8 executable')
    source.add_argument('--reference', type=Path, help='existing private capture directory')
    args = parser.parse_args()
    code = CART.read_bytes().replace(b'__lua__\n', b'__lua__\nrecording=true\n', 1)
    dest = args.reference or capture(args.binary, code)
    meta = json.loads((dest / 'summary.json').read_text())
    wav = dest / 'probe_0.wav'
    if (meta.get('source') != hashlib.sha256(code).hexdigest() or
            meta.get('wav') != hashlib.sha256(wav.read_bytes()).hexdigest()):
        raise ValueError('probe source or recording changed')
    start, reference = read_wav(wav)
    raw = subprocess.check_output(['cargo', 'run', '--locked', '--release', '--features',
                                   'pico8-027', '--example', 'audio_probe'], cwd=ROOT)
    offset, candidate = aligned(raw)
    print(f'Leading silence: official {start}, SDK {offset} samples')
    return 0 if compare(reference, candidate) else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, OSError, EOFError, wave.Error, subprocess.CalledProcessError) as error:
        print(f'Audio probe failed: {error}', file=sys.stderr)
        sys.exit(2)
