"""Profile a generated draw callback or one pinned standard gameplay route."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys

from game_inputs import ROOT, routes


def workload(case_id):
    if case_id is None:
        return 'synthetic/draw', None, b'', '0' * 64, None
    case = routes().get(case_id)
    if case is None:
        raise ValueError('unknown gameplay case')
    # Keep the generated fixture independent of private capture dependencies.
    from game_audio import route
    from blake3 import blake3
    path, cart, inputs, checksum = route(case_id, case, None)
    masks = bytes.fromhex(inputs.decode('ascii'))
    return f'standard/{case_id}', path, masks, checksum, blake3(b'\x01' + cart).hexdigest()


def window(first, frames, length):
    if frames is None:
        frames = length - first + 1 if length is not None else 120
    limit = 3600 if length is None else min(length, 3600)
    if first < 1 or frames < 1 or first + frames - 1 > limit:
        raise ValueError('window must fit the route and steps 1-3600')
    return frames


def add_pass(case, row, frames, instrumented):
    if not isinstance(row, dict):
        raise ValueError('expected a profile object')
    for key in ('content_id', 'digest'):
        value = row[key]
        if (not isinstance(value, str) or not re.fullmatch('[0-9a-f]{64}', value)
                or case.setdefault(key, value) != value):
            raise ValueError(f'{key} changed between passes or differs from the verified route')
    if row['first'] != case['first']:
        raise ValueError('window changed between passes')
    series = row['counters'] if instrumented else {'ns': row['ns']}
    if not isinstance(series, dict) or not all(isinstance(v, list) for v in series.values()):
        raise ValueError('expected profile series arrays')
    minimum = 0 if instrumented else 1
    for name, values in series.items():
        if len(values) != frames or any(type(v) is not int or not minimum <= v < 2**53 for v in values):
            raise ValueError(f'invalid or incomplete series: {name}')
    if not instrumented:
        case['trials'].append(row['ns'])
        return
    for counter, group in [('cpu.dispatch', 'cpu.op'), ('api.calls', 'api')]:
        buckets = [v for k, v in series.items() if k.startswith(f'dist.{group}.')]
        if not buckets or [sum(column) for column in zip(*buckets)] != series.get(counter):
            raise ValueError(f'{group} buckets must partition {counter} on every step')
    case['counters'] = series


def capture(args):
    name, cart, masks, checksum, expected_id = workload(args.case)
    frames = window(args.first, args.frames, len(masks) if cart else None)
    case = dict(name=name, first=args.first, recording_checksum=checksum, trials=[])
    if expected_id:
        case['content_id'] = expected_id
    revision = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    if subprocess.check_output(['git', 'status', '--porcelain'], cwd=ROOT):
        revision += '-dirty'
    toolchain = subprocess.check_output(['rustc', '-V'], cwd=ROOT, text=True).strip()
    args.output.mkdir(parents=True)
    for trial in range(args.trials + 1):
        instrumented = trial == args.trials
        cmd = ['cargo', 'run', '--quiet', '--locked', '--release', '--example', 'profile']
        if instrumented:
            cmd += ['--features', 'profile']
        cmd += ['--', str(args.first), str(frames)]
        if cart:
            cmd.append(cart)
        row = json.loads(subprocess.check_output(cmd, cwd=ROOT, input=masks, timeout=600))
        add_pass(case, row, frames, instrumented)
    data = dict(schema='retroflux.profile.v1', project='retroflux-pico', revision=revision,
                toolchain=toolchain, cases=[case],
                drilldowns=[dict(counter='cpu.dispatch', groups=['cpu.op']),
                            dict(counter='api.calls', groups=['api'])])
    path = args.output / 'capture.json'
    html = args.output / 'index.html'
    with path.open('x') as stream:
        json.dump(data, stream, separators=(',', ':'))
    subprocess.run(['sh', 'tools/lab.sh', 'profile', 'report', '--input', path,
                    '--output', args.output / 'report.json', '--html', html],
                   cwd=ROOT, check=True, timeout=600)
    print(f'{name}: {frames} steps from {args.first}, digest {case["digest"]}\n{html}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--case', help='frozen standard case ID (default: generated fixture)')
    parser.add_argument('--first', type=int, default=1, help='one-based SDK step')
    parser.add_argument('--frames', type=int, help='steps to measure (default: 120 or rest of recording)')
    parser.add_argument('--trials', type=int, default=3, help='timing trials (1-20, default: 3)')
    parser.add_argument('--output', type=Path, required=True, help='new private report directory')
    args = parser.parse_args()
    if not 1 <= args.trials <= 20:
        parser.error('expected 1-20 timing trials')
    args.output = args.output.absolute()
    os.umask(0o077)
    try:
        capture(args)
    except (OSError, ValueError, KeyError, ImportError, subprocess.SubprocessError) as error:
        sys.exit(f'profile: {error}')


if __name__ == '__main__':
    main()
