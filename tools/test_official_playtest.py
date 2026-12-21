"""Model protocol and recording tests without private inputs or inference."""
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from blake3 import blake3

from PIL import Image

import game_audio
import official_playtest as play


class PlaytestTests(unittest.TestCase):
    def test_reject_public_plaintext_before_contacting_model(self):
        with patch.dict(play.os.environ, {'RETROFLUX_DECISION_URL': 'http://192.0.2.1/v1/decisions'}), \
                patch.object(play.http, 'build_opener') as opener:
            with self.assertRaisesRegex(ValueError, 'HTTPS'):
                play.Player()
            opener.assert_not_called()

    def test_overlay_hostname_is_pinned_without_changing_the_service_host(self):
        with patch.dict(play.os.environ, {'DECISION_URL': 'http://private:8000/lane/v1/decisions'}, clear=True), \
                patch.object(play.socket, 'gethostbyname', return_value='100.64.0.1'):
            player = play.Player()
            self.assertEqual(player.url, 'http://100.64.0.1:8000/lane/v1/decisions')
            self.assertEqual(player.host, 'private:8000')

    def test_model_must_return_one_offered_choice(self):
        move = dict(id='move', type='choice', choice='B')
        self.assertEqual(play.parse_choice({'decisions': [move]}, 2), 1)
        for bad in ([], [move, move], [None], [dict(move, choice='C')], [dict(move, choice='')],
                    [dict(move, id='other')], [dict(move, type='text')]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                play.parse_choice({'decisions': bad}, 2)

    def test_explicit_file_never_falls_back_to_shell_or_expands_variables(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(play.os.environ, {
                'RETROFLUX_DECISION_URL': 'http://localhost/v1/decisions'}):
            path = Path(tmp) / '.env'
            for value in ('', 'DECISION_URL=$RETROFLUX_DECISION_URL', 'DECISION_URL=x\nDECISION_URL=y'):
                path.write_text(value)
                with self.assertRaises(ValueError):
                    play.Player(path)

    def test_chords_use_pico_button_order(self):
        self.assertEqual(play.mask('idle'), 0)
        self.assertEqual(play.mask('up+a'), 36)
        self.assertEqual(play.mask('b+left'), 17)
        for chord in ('down+down', 'x', 'idle+up'):
            with self.subTest(chord=chord), self.assertRaises(ValueError):
                play.mask(chord)

    def test_distinct_choices_share_images_not_actions(self):
        class Service:
            def open(self, request, timeout):
                from io import BytesIO
                self.url = request.full_url
                self.payload = json.loads(request.data)
                response = BytesIO(b'{"decisions":[{"id":"move","type":"choice","choice":"B"}]}')
                response.status = 200
                return response

        service = Service()
        with tempfile.TemporaryDirectory() as tmp, patch.object(play.http, 'build_opener', return_value=service):
            path = Path(tmp) / '.env'
            path.write_text("DECISION_URL=ignored\nRETROFLUX_DECISION_URL='http://localhost/lane/v1/decisions'\n")
            choice = play.Player(path).choose('Cross the road', [('up', b'pixel')],
                                              [('idle', b'pixel'), ('up', b'pixel')], 30)
        self.assertEqual(choice, 1)
        self.assertEqual(service.url, 'http://localhost/lane/v1/decisions')
        self.assertEqual(service.payload, {
            'state': 'Played: no image --up (30)--> image 1\nNow: image 1. Choices preview 30 frames.',
            'images': ['data:image/png;base64,cGl4ZWw='], 'order_passes': 2,
            'decisions': [dict(id='move', type='choice', instructions='Cross the road', options=[
                dict(key='A', description='idle → image 1'), dict(key='B', description='hold up → image 1')])]
        })

    def test_lab_decodes_all_buttons_and_releases(self):
        cart = b'original test content'
        pads = bytes([1, 2, 4, 8, 16, 32, 0, 33, 33, 0])
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            checksum = play.save_inputs(work, cart, pads)
            replay, actual = play.pico.read_inputs(cart, work / 'route.rfr', len(pads))
            self.assertEqual(replay, pads.hex().encode())
            self.assertEqual(checksum, actual)
            self.assertEqual(len(bytes.fromhex(actual)), len(blake3().digest()))

    def test_prefix_requires_the_same_buttons_and_fresh_visual_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            checksum = play.save_inputs(work, b'original', b'\x04\x04')
            args = SimpleNamespace(case='demo', choice=['up', 'idle'], prefix=work, hold=2,
                                   decisions=1, screens=False, compact=None)
            report = dict(case='demo', choices=args.choice, moves=['up'], hold=2, model=play.MODEL,
                          player_sha256=play.PLAYER, recording_checksum=checksum, steps_per_update=2,
                          rgb_sha256=['first'])
            (work / 'trial.json').write_text(json.dumps(report))
            with patch.object(play.pico, 'capture', side_effect=AssertionError('unexpected capture')):
                args.choice = ['down', 'idle']
                with self.assertRaisesRegex(ValueError, 'incompatible'):
                    play.prefix(args, b'original', work)
            args.choice = report['choices']

            def capture(binary, folder, cart, inputs, **options):
                self.assertEqual(inputs, b'0404')
                (folder / 'out').mkdir()
                image = Image.new('RGB', (128, 128))
                for ext in ('gif', 'png'):
                    image.save(folder / 'out' / f'probe_0.{ext}')
                return 2

            with patch.object(play.pico, 'capture', capture):
                with self.assertRaisesRegex(ValueError, 'replay changed'):
                    play.prefix(args, b'original', work)

    def test_audio_replay_checks_trial_identity(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(game_audio, 'STANDARD', Path(tmp)):
            work = Path(tmp)
            (work / 'roms').mkdir()
            (work / 'roms/cart.p8.png').write_bytes(b'original')
            checksum = play.save_inputs(work, b'original', bytes([4, 0]))
            case = {'cart': 'cart.p8.png'}
            report = work / 'trial.json'
            report.write_text(json.dumps({'case': 'demo', 'recording_checksum': checksum}))
            self.assertEqual(game_audio.trial_route(work, 'demo', case, 2)[2], b'0400')
            with self.assertRaisesRegex(ValueError, 'selected case'):
                game_audio.trial_route(work, 'other', case, 2)
            report.write_text(json.dumps({'case': 'demo', 'recording_checksum': 'wrong'}))
            with self.assertRaisesRegex(ValueError, 'differs from trial'):
                game_audio.trial_route(work, 'demo', case, 2)


if __name__ == '__main__':
    unittest.main()
