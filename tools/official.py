"""Run the measured official desktop baseline, not the historical Lab oracle."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys

from audio_probe import CASES
from pico8_capture import DEFAULT, ROOT

PLAYER = 'e7e93cf1e5da31e4fd82eff9ac0d1eb75c49d50bf8a0ed31c4c13b7f2bc92819'
PINS = ROOT / 'suites/gameplay/acceptance/standard.sha256'


def check(label, path, digest):
    actual = hashlib.sha256(path.read_bytes()).hexdigest()
    if actual != digest:
        raise ValueError(f'{label}: unexpected SHA-256 {actual}')
    print(f'{label}: {actual}', flush=True)


def doctor(binary):
    if sys.platform != 'darwin':
        raise ValueError('the paced desktop baseline requires macOS')
    check('PICO-8 0.2.7', binary, PLAYER)
    font = Path(os.environ.get('PICO_FONT', ''))
    if not font.is_absolute() or not font.is_file() or font.stat().st_size != 2048:
        raise ValueError('set PICO_FONT to the absolute path of a matching 2048-byte font')
    print('Font:', hashlib.sha256(font.read_bytes()).hexdigest(), flush=True)
    for line in PINS.read_text().splitlines():
        digest, name = line.split()
        check(name, ROOT / name, digest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--doctor', action='store_true')
    parser.add_argument('--binary', type=Path, default=DEFAULT)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    doctor(binary)
    if args.doctor:
        return 0

    def run(script, *options):
        subprocess.run([sys.executable, '-B', ROOT / 'tools' / script, '--binary', binary,
                        *options], cwd=ROOT, check=True)

    run('signal_run.py', '--pico8-027')
    for case in CASES:
        run('audio_probe.py', '--case', case)
    run('game_audio.py', '--case', 'pico-frogger', '--steps', '300')
    print('Official baseline matched: Signal Run, PCM probes and Pico Frogger audio only.')
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, ValueError) as error:
        print(f'Official baseline unavailable: {error}', file=sys.stderr)
        sys.exit(2)
