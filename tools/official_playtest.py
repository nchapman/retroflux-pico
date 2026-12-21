"""Collect private Lab inputs from model-selected official PICO-8 visual previews."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import shlex
import socket
import subprocess
import tempfile
import urllib.request as http
from urllib.parse import urlsplit

from blake3 import blake3
from PIL import Image

import pico8_capture as pico
from game_inputs import routes
from official import PLAYER

MODEL = 'retroflux-decision'
TRIAL_PLAYERS = (MODEL, 'muse-glimmer-1.5-30b')
# PICO-8 button order -> libretro joypad ID (O=B, X=A).
IDS = (6, 7, 4, 5, 0, 8)


class NoRedirect(http.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def decision_url(env_file):
    keys = ('RETROFLUX_DECISION_URL', 'DECISION_URL')
    values = os.environ
    if env_file is not None:
        values = {}
        for line in env_file.read_text().splitlines():
            key, sep, raw = line.strip().removeprefix('export ').partition('=')
            key = key.strip()
            if key not in keys:
                continue
            fields = shlex.split(raw, comments=True)
            if key in values or not sep or '$' in raw or len(fields) != 1:
                raise ValueError('expected one literal decision URL per key')
            values[key] = fields[0]
    url = values.get(keys[0], values.get(keys[1], ''))
    parsed = urlsplit(url)
    if (parsed.scheme not in ('http', 'https') or not parsed.hostname or parsed.username is not None
            or parsed.query or parsed.fragment or not parsed.path.endswith('/v1/decisions')
            or any(c.isspace() for c in url)):
        raise ValueError('set RETROFLUX_DECISION_URL to the trusted full /v1/decisions URL')
    if parsed.scheme == 'http' and parsed.hostname not in ('localhost', '127.0.0.1', '::1'):
        # Pin the validated overlay IP, retaining the lane's original Host header.
        address = socket.gethostbyname(parsed.hostname)
        if ipaddress.ip_address(address) not in ipaddress.ip_network('100.64.0.0/10'):
            raise ValueError('use HTTPS or a trusted private overlay')
        port = f':{parsed.port}' if parsed.port is not None else ''
        url = parsed._replace(netloc=address + port).geturl()
    return url, parsed.netloc


class Player:
    def __init__(self, env_file=None):
        self.url, self.host = decision_url(env_file)
        self.client = http.build_opener(http.ProxyHandler({}), NoRedirect())

    def choose(self, goal, history, previews, hold):
        images = {}

        def label(png):
            return f'image {images.setdefault(png, len(images) + 1)}'

        current = 'no image'
        if len(history) > 3:
            current = label(history[-4][1])
        past = []
        for action, png in history[-3:]:
            past.append(f'{current} --{action} ({hold})--> ')
            current = label(png)
        state = f"Played: {''.join(past)}{current}\n" if past else ''
        state += f'Now: {current}. Choices preview {hold} frames.'
        options = []
        for i, (action, png) in enumerate(previews):
            held = history and action != 'idle' and action == history[-1][0]
            description = f'{"hold " if held else ""}{action} → {label(png)}'
            options.append(dict(key=chr(65 + i), description=description))
        body = dict(state=state, order_passes=2,
                    images=['data:image/png;base64,' + base64.b64encode(png).decode() for png in images],
                    decisions=[dict(id='move', type='choice', instructions=goal.strip(), options=options)])
        request = http.Request(self.url, json.dumps(body).encode(),
                               {'Content-Type': 'application/json', 'Host': self.host})
        with self.client.open(request, timeout=60) as response:
            if response.status != 200:
                raise ValueError('decision request failed')
            data = response.read(65537)
        if len(data) > 65536:
            raise ValueError('oversized decision response')
        return parse_choice(json.loads(data), len(previews))


def parse_choice(response, count):
    match response:
        case {'decisions': [{'id': 'move', 'type': 'choice', 'choice': str(key)}]}:
            if len(key) == 1 and key in 'ABCDEFGH'[:count]:
                return ord(key) - ord('A')
    raise ValueError('decision service did not select exactly one offered move')


def mask(chord):
    if chord == 'idle':
        return 0
    buttons = chord.split('+')
    if len(set(buttons)) != len(buttons):
        raise ValueError('duplicate button')
    return sum(1 << pico.BUTTONS.index(button) for button in buttons)


def save_inputs(work, cart, inputs):
    recording = work / 'route.rfr'
    legacy = work / 'route.rfm'
    body = bytearray(b'RFXINPT\x01' + blake3(b'\x01' + cart).digest())
    for pad in inputs:
        buttons = sum(1 << key for bit, key in enumerate(IDS) if pad & (1 << bit))
        body.extend(buttons.to_bytes(2, 'little') + bytes(38))
    legacy.write_bytes(body + blake3(body).digest())
    try:
        subprocess.run(['sh', 'tools/lab.sh', 'recording', 'convert', legacy, '--output', recording],
                       cwd=pico.ROOT, stdout=subprocess.DEVNULL, check=True, timeout=120)
    finally:
        legacy.unlink()
    replay, checksum = pico.read_inputs(cart, recording, len(inputs))
    if replay != inputs.hex().encode():
        raise ValueError('Lab input round trip failed')
    return checksum


def screen_sequence(folder, expected, dest=None):
    if len(list(folder.glob('probe_*.png'))) != expected:
        raise ValueError(f'expected {expected} official screens')
    hashes, pages = [], []
    for i in range(expected):
        path = folder / f'probe_{i}.png'
        with Image.open(path) as image:
            if image.size != (128, 128):
                raise ValueError('unexpected screen size')
            rgb = image.convert('RGB')
            hashes.append(hashlib.sha256(rgb.tobytes()).hexdigest())
            if dest:
                pages.append(rgb)
    if dest:
        pages[0].save(dest, save_all=True, append_images=pages[1:], compression='tiff_deflate')
        if pico.frame_hashes(dest, expected) != hashes:
            raise ValueError('stored screen sequence changed')
    return hashes, path.read_bytes()


def preview(work, cart, inputs, keep=False, *, screens=False, compact=None):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        folder = Path(tmp)
        stride = pico.capture(pico.DEFAULT, folder, cart, inputs.hex().encode(), screens=screens, compact=compact)
        if screens:
            hashes, last = screen_sequence(folder / 'out', len(inputs) // stride,
                                           work / 'review.tiff' if keep else None)
            return stride, hashes, last
        gif = folder / 'out/probe_0.gif'
        frames = pico.frame_hashes(gif, len(inputs) // stride)
        if keep:
            gif.rename(work / 'review.gif')
        return stride, frames, (folder / 'out/probe_0.png').read_bytes()


def prefix(args, cart, work):
    folder = args.prefix.resolve()
    report = json.loads((folder / 'trial.json').read_text())
    capture = 'screens' if args.screens else 'gif'
    if (report['model'] not in TRIAL_PLAYERS or report['player_sha256'] != PLAYER or report['case'] != args.case
            or report['hold'] != args.hold or report['choices'] != args.choice
            or report.get('capture', 'gif') != capture or report.get('compact') != args.compact):
        raise ValueError('incompatible prefix trial')
    moves = report['moves']
    if (not isinstance(moves, list) or not moves or len(moves) + args.decisions > 128
            or (len(moves) + args.decisions) * args.hold > 3600 or any(m not in args.choice for m in moves)):
        raise ValueError('invalid prefix moves or combined length')
    encoded, checksum = pico.read_inputs(cart, folder / 'route.rfr', None)
    inputs = bytes.fromhex(encoded.decode())
    if (checksum != report['recording_checksum']
            or inputs != b''.join(bytes([mask(m)]) * args.hold for m in moves)):
        raise ValueError('prefix input mismatch')
    view = preview(work, cart, inputs, screens=args.screens, compact=args.compact)
    if view[:2] != (report['steps_per_update'], report['rgb_sha256']):
        raise ValueError('official prefix replay changed')
    return inputs, moves, view, checksum


def play(args, player, cart, work):
    inputs = b''
    history = []
    log = []
    previous = None
    parent = None
    if args.prefix:
        inputs, log, previous, parent = prefix(args, cart, work)
        history.append((log[-1], previous[2]))
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for turn in range(args.decisions):
            alternatives = [inputs + bytes([mask(c)]) * args.hold for c in args.choice]
            views = list(pool.map(lambda pads: preview(work, cart, pads, screens=args.screens, compact=args.compact), alternatives))
            images = []
            for i, (stride, frames, png) in enumerate(views):
                if previous and (stride != previous[0] or frames[:len(previous[1])] != previous[1]):
                    raise ValueError(f'official visual prefix diverged at decision {turn + 1}')
                images.append((args.choice[i], png))
            index = player.choose(args.goal, history[-4:], images, args.hold)
            inputs = alternatives[index]
            previous = views[index]
            action = args.choice[index]
            history.append((action, previous[2]))
            log.append(action)
            print(f'{turn + 1}: {action} -> {len(inputs)}', flush=True)
    if preview(work, cart, inputs, keep=True, screens=args.screens, compact=args.compact) != previous:
        raise ValueError('independent official visual replay differed')
    checksum = save_inputs(work, cart, inputs)
    report = dict(capture='screens' if args.screens else 'gif', model=MODEL, player_sha256=PLAYER,
                  case=args.case, goal=args.goal, prefix_checksum=parent, compact=args.compact,
                  shrink_revision=pico.SHRINK_REVISION if args.compact else None,
                  choices=args.choice, hold=args.hold, moves=log, recording_checksum=checksum,
                  steps_per_update=previous[0], rgb_sha256=previous[1])
    (work / 'trial.json').write_text(json.dumps(report, indent=2) + '\n')
    print(f'{checksum} — visual trial only; review gameplay and verify audio before acceptance')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--env-file', type=Path, help='trusted file containing RETROFLUX_DECISION_URL')
    parser.add_argument('--case', required=True)
    parser.add_argument('--goal', required=True)
    parser.add_argument('--choice', action='append', required=True)
    parser.add_argument('--hold', type=int, default=30)
    parser.add_argument('--decisions', type=int, default=8)
    parser.add_argument('--prefix', type=Path, help='extend a verified trial with new decisions')
    parser.add_argument('--compact', type=int, choices=(1, 2), help='compact diagnostic hook: steps per update')
    parser.add_argument('--screens', action='store_true', help='observe each update instead of GIF flips')
    parser.add_argument('--jobs', type=int, default=2)
    args = parser.parse_args()
    if len(args.goal) > 1024:
        parser.error('goal exceeds 1024 characters')
    if not (2 <= len(args.choice) <= 8 and len({mask(c) for c in args.choice}) == len(args.choice)
            and 1 <= args.jobs <= 8 and 1 <= args.decisions <= 128 and 2 <= args.hold <= 60
            and args.hold % 2 == 0 and args.hold * args.decisions <= 3600 and args.goal.strip()):
        parser.error('need 2-8 distinct choices, even holds of 2-60 steps, up to 3600 total steps')
    os.umask(0o077)
    if hashlib.sha256(pico.DEFAULT.read_bytes()).hexdigest() != PLAYER:
        raise ValueError('unexpected PICO-8 revision')
    case = routes()[args.case]
    cart = (pico.PRIVATE / 'gameplay/standard/roms' / case['cart']).read_bytes()
    player = Player(args.env_file)
    root = pico.PRIVATE / 'trials'
    root.mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix=args.case + '-', dir=root))
    print(work.relative_to(pico.ROOT), flush=True)
    play(args, player, cart, work)


if __name__ == '__main__':
    try:
        main()
    except (KeyError, IndexError, TypeError, OSError, subprocess.SubprocessError) as error:
        raise SystemExit(f'playtest unavailable ({type(error).__name__})') from None
    except ValueError as error:
        raise SystemExit(f'playtest failed: {error}') from None
