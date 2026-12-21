"""Audit reviewed Glimmer trials against the SDK, without contacting a model.

Pass one private trial folder per game. Count missing games and incomplete
observations as blocked. This does not test frontend lifecycle or persistence.
"""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

from game_inputs import routes
from official import doctor
from pico8_capture import DEFAULT, ROOT


def reviewed(folder):
    trial = json.loads((folder / 'trial.json').read_text())
    event = json.loads((folder / 'event.json').read_text())
    if not isinstance(trial, dict) or not isinstance(event, dict):
        raise ValueError('expected trial and event objects')
    frame = event.get('frame')
    if (type(frame) is not int or not 1 <= frame <= len(trial['rgb_sha256'])
            or not isinstance(event.get('event'), str) or not event['event'].strip()
            or event.get('recording_checksum') != trial['recording_checksum']):
        raise ValueError('expected a reviewed gameplay event bound to the trial recording')
    return trial, event


def run(tool, folder, *args):
    command = [sys.executable, '-B', 'tools/' + tool, '--trial', str(folder), *args]
    print('Replay:', shlex.join(command), flush=True)
    try:
        result = subprocess.run(command, cwd=ROOT, timeout=1200)
    except subprocess.TimeoutExpired:
        print(f'{tool} timed out', file=sys.stderr)
        return 'blocked'
    if result.returncode == 0:
        return 'matched'
    if result.returncode == 1:
        return 'differing'
    return 'blocked'


def status(video, audio, trial, *, full=None):
    if 'differing' in (video, audio, full):
        return 'differing'
    if trial['steps_per_update'] != 1 and full != 'matched':
        return 'blocked'
    if 'blocked' in (video, audio) or trial.get('compact'):
        return 'blocked'
    return 'matched'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folders', nargs='+', type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    cases = routes()
    selected = {}
    for folder in args.folders:
        trial, event = reviewed(folder)
        name = trial['case']
        if name not in cases or name in selected:
            raise ValueError('unknown or duplicate gameplay case')
        selected[name] = folder.resolve(), trial, event
    doctor(DEFAULT)
    counts = Counter()
    for name in cases:
        if name not in selected:
            print(f'{name}: blocked (no reviewed trial)')
            counts['blocked'] += 1
            continue
        folder, trial, event = selected[name]
        print(f"{name} at observation {event['frame']}: {event['event']}", flush=True)
        video = run('game_video.py', folder)
        audio = run('game_audio.py', folder, '--case', name, '--full')
        full = None
        if video == 'matched' and trial['steps_per_update'] == 2 and not trial.get('compact'):
            full = run('game_video.py', folder, '--host-steps')
            print(f'{name}: full host video {full}', flush=True)
        outcome = status(video, audio, trial, full=full)
        counts[outcome] += 1
        print(f'{name}: {outcome} (observable video {video}, paced audio {audio})', flush=True)
    print('Gameplay only:', ', '.join(f'{counts[k]} {k}' for k in ('matched', 'differing', 'blocked')))
    return 2 if counts['blocked'] else int(bool(counts['differing']))


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        print(f'Gameplay audit unavailable: {error}', file=sys.stderr)
        sys.exit(2)
