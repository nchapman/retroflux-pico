# Frozen gameplay inputs

[inputs.json](inputs.json) lists the 25 standard routes. Each entry pins a
cartridge filename and a recording checksum, not expected emulator output.
Keep these files private under `.retroflux/gameplay/standard/`:

- `roms/<cart>` — the original unmodified `.p8.png` named in the entry
- `recordings/<id>.rfr` — the corresponding frozen digital P1 input recording

The replay tools use Retroflux Lab to read recordings and verify that each
recording belongs to the supplied cart. `tools/game_audio.py` also checks the
recording checksum against the selected route. No reference core or Lab
project configuration is required.

See [official capture](../../docs/official-capture.md) for setup, commands
and measurement limits. A valid input is not evidence of a matching replay.

## Collect a new visual trial

Use `tools/official_playtest.py` for new routes. This is a separate adapter
for the desktop player, not Lab's libretro `playtest` command. It uses the
same digital P1 choices and hold semantics. Each turn starts independent
PICO-8 0.2.7 processes with the chosen input prefix plus each possible hold.
It sends the goal, the last three selected moves and their screens, and the
labeled preview screenshots to `muse-glimmer-1.5-30b`. It does not send
cartridges, audio, paths, or saves. Only use approved games and a trusted
OpenAI-compatible vision service. Use HTTPS except for loopback or a
trusted encrypted overlay (literal 100.64.0.0/10 address). Set
`PLAYTEST_BASE_URL` (including `/v1`) and, if needed, `PLAYTEST_API_KEY`
privately. The server must list the exact model and support multimodal
chat completions. An unavailable model or invalid answer stops the trial.

From the repository root with the official capture environment activated:

```sh
python -B tools/official_playtest.py --case pico-frogger --decisions 12 --hold 30 \
  --goal 'Play Pico Frogger. X (a) starts the game after the title settles. Release before a new press. O (b) toggles graphics. Hop up across traffic, wait for gaps and use left or right to line up safe landings. Try to reach the far bank. After a loss resume playing.' \
  --choice idle --choice b --choice a --choice up --choice left --choice right --choice down
```

Hold lengths are even numbers of 60 Hz steps so 30 Hz updates never straddle
decisions. Each preview must reproduce the selected visual prefix. The
final selection must match an independent visual replay. Lab converts the
chosen inputs to `route.rfr` and reads them back. Watch `review.gif` in the
new private trial directory and label a gameplay event and frame before
batching. `trial.json` records the choices and frame hashes. These are
**visual trials only**: no automatic promotion, audio verification, SDK
comparison or replacement of the 25 pinned inputs.

To check two seconds of audio separately, pass the private directory printed
by the playtester to `python -B tools/game_audio.py --case pico-frogger
--steps 360 --trial "$TRIAL"`. This requires no model. Set the case and step
count to match the trial; `--steps` controls replay length, not the two-second
comparison window.
