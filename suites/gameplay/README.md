# Frozen gameplay inputs

[inputs.json](inputs.json) lists the 25 standard routes. Each entry pins a
cartridge filename and a recording checksum, not expected emulator output.
Keep these files private under `.retroflux/gameplay/standard/`:

- `roms/<cart>` — the original unmodified `.p8.png` named in the entry
- `recordings/<id>.rfr` — the corresponding frozen digital P1 input recording

The replay tools use Retroflux Lab to read recordings and verify that each
recording belongs to the supplied cart. `tools/game_audio.py` also checks the
recording checksum against the selected route. No reference core or Lab
project configuration is required. On first use, [the Lab launcher](../../tools/lab.sh)
builds the pinned revision with Cargo and caches it across projects. No global
install or sibling checkout is needed. To use a trusted development build,
set `RETROFLUX_LAB` to its executable path.

See [official capture](../../docs/official-capture.md) for setup, commands
and measurement limits. A valid input is not evidence of a matching replay.

## Collect a new visual trial

Use `tools/official_playtest.py` for new routes. This is a separate adapter
for the desktop player, not Lab's libretro `playtest` command. It uses the
same digital P1 choices and hold semantics. Each turn starts independent
PICO-8 0.2.7 processes with the chosen input prefix plus each possible hold.
Each turn sends one Retroflux decision request: the goal, up to three
recent moves, their screens and labeled previews. Identical images share
a number, not an action. The service ranks choices with two order passes.
No cartridges, audio, local paths or saves are sent.

Use only approved games and the trusted decision lane. Set
`RETROFLUX_DECISION_URL` to the full URL ending in `/v1/decisions` in the
shell or pass a private `--env-file` with a literal assignment. The file
replaces shell lookup; `DECISION_URL` is the legacy fallback in either source.
Use HTTPS except for loopback or a trusted overlay resolving to 100.64.0.0/10.
The URL selects the model. An invalid answer or unavailable service stops
the trial. For Lab's libretro `playtest` use `--player model --env-file ../retroflux/.env`;
the desktop adapter always uses the decision service.

From the repository root with the official capture environment activated:

```sh
python -B tools/official_playtest.py --env-file ../retroflux/.env --case pico-frogger --decisions 12 --hold 30 \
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

## Check full model recordings

```sh
python -B tools/game_video.py --trial "$TRIAL"
python -B tools/game_audio.py --trial "$TRIAL" --case pico-frogger --full
```

`--full` reads the recording length from Lab. It checks the expected number of
complete 2,196-sample callbacks, compares two independent official recordings
from raw sample zero, then compares every SDK sample. A different onset may
also print a diagnostic after alignment but **cannot** pass the raw comparison.
An unstable reference is blocked. The video command checks the selected moves,
recording, player pin and saved RGB hashes before comparing all RGB565 pixels
through the last observed frame. A saved 30 Hz trial observes only the end of
each input pair. The offline comparison reports raw GIF differences, including
any artifacts of the recorder itself.

### Find moments to listen to

For a reviewed route, use the same private setup as `--full`. Add
`--checked-compact` for a compact trial. Omit `--save-wavs` to keep only
console output.

```sh
python -B tools/game_audio.py --trial "$TRIAL" --case "$CASE" --full --perceptual --save-wavs
```

This adds a listening guide, **not another pass criterion**. Exit status is
still 0 for exact raw PCM, 1 for an SDK difference and 2 for unstable or
unavailable evidence. Unlike the default run, it also renders SDK audio when
two complete official takes differ. `--save-wavs` writes `official-a.wav`,
`official-b.wav` and `sdk.wav` to a new private directory under
`.retroflux/captures/`. Keep them private and delete them after review.

- Compare **A:B** (official variation) with **A:SDK** and **B:SDK**. Larger
  distances mean larger spectral or level changes, not worse quality by a
  known percentage. Listen at the same playback level without normalizing.
  Start with changes that stand out against both references. Also check the
  labeled event and first raw difference per the [review policy](../../ROADMAP.md#gameplay-acceptance).
- Each distance is `100 × ‖X − Y‖₂ / √(‖X‖₂² + ‖Y‖₂²)` over the two tracks'
  Mel-band magnitudes (zero for two silent tracks). We use 1,024-sample Hann
  windows every 256 samples at 22,050 Hz, zero-padded at the ends, and 48
  triangular bands. This ignores phase, so even zero distance need not mean
  identical PCM. Nothing is time-shifted or trimmed.
- `listen` ranks up to three non-overlapping groups of roughly 250 ms per
  pair. Groups more than 40 dB below the pair's peak frame energy are omitted
  from ranking only. At the largest absolute change in each group, compare
  RMS levels and dominant bands. A band is not a pitch estimate.
- Check full-scale samples for possible clipping and one-sided silence for
  possible dropouts. `left` and `right` mean the first and second takes in
  the pair, not stereo channels. Early/late lag estimates compare attacks
  in each half within ±116 ms; positive means the second take is later.
  `?` means short, weak or ambiguous evidence. A changing lag suggests
  checking for drift. These cues can miss quiet effects or flag intentional
  silence; they do not replace listening.

### Verify host steps

For every noncompact trial the batch uses
`python -B tools/game_video.py --trial "$TRIAL" --host-steps`. At 60 Hz this
captures two independent sequences of official screenshots. At 30 Hz the
first run takes screenshots before each update and after each draw. If the player skips a draw, the probe reads the live
screen on entry to the next tick, before any input or completion check.
A second run takes the odd-step screen before input and independently reads
the preceding result on entry to the next tick, including at completion.
Both runs keep native 30 Hz callbacks: switching to a synthetic 60 Hz
callback changes the CPU budget, guest-visible load and draw scheduling.
Both runs must agree in full RGB
on every step and preserve every saved draw. Only then does it compare every
SDK step in RGB565. Missing or inconsistent screens block coverage; no frame
is duplicated to fill gaps. This does not establish physical input timing.

The official GIF recorder can change pixels even on a still screen. An
alternate palette fixture shows a grid on the first ten 60 Hz or six 30 Hz
observations. For every GIF trial checked with `--host-steps`, a private
still-image probe passes each opening screen back through the pinned player
at the same cadence. Its PNG must reproduce the input exactly, and its GIF
at the corresponding index must match the saved RGB hash. All later draws
must match the saved hashes directly. The SDK is compared to the unmodified
screens, including every pixel under the grid. Nothing is masked or aligned.

Use `--screens` when generating trials to capture numbered PNGs at update
boundaries instead of GIF flips. `review.tiff` stores one lossless page per
observation, including duplicates. A GIF can omit skipped draws and differ in
palette from PNGs. Keep conflicting evidence; never choose a capture by how
well it matches the SDK. `--prefix "$TRIAL"` extends a trial after independently
replaying its inputs. Keep the same choices, hold, case and capture settings;
`--decisions` counts additional moves. This writes a new directory.

Near the token limit, optional `--compact 1` (60 Hz) or `--compact 2` (30 Hz)
requires `SHRINKO8` pointing to `shrinko8.py` in a clean, trusted checkout of
`c5e9977500f611742b933345b8224fb7be2ac382`. This minifies the private
instrumented copy only. It assumes a stable named update, direct standalone
`flip()` calls and default button repeat settings; its audio clock runs just before a
standalone flip or on return from the update, before drawing. These are
**diagnostics**, not proof of controller parity. The same tool is needed to
recapture compact audio. The SDK always loads the original PNG.

A compact match alone stays blocked. After matching all saved observations
and two raw audio runs, the batch adds checked replays:

```sh
python -B tools/game_video.py --trial "$TRIAL" --host-steps
python -B tools/game_audio.py --trial "$TRIAL" --case "$CASE" --full --checked-compact
```

These require paired 30 Hz masks and check the live repeat delay and period
before accepting each packed input. At 60 Hz checked replay permits either
a single `flip()` as the sole statement of a `do … end` body, or standalone
`flip()` lines immediately before `until`. Each yield clocks the previous
mask and consumes the next on resume, before evaluating the loop condition.
The audio clock must report consecutive elapsed steps or count remaining
masks down to zero without gaps. Other explicit flip patterns stay blocked. Nondefault
registers prevent completion. Two fresh official screen sequences must agree
on every host step. At 30 Hz a separate guarded native run must reproduce
all reviewed draws; both full-step runs use the two native schedules above
and must preserve those draws too. Two additional guarded audio runs must
match from sample zero. This verifies response to injected masks, not the
desktop player's physical controller polling.

After visual review put `event.json` next to `trial.json` with a one-based
`frame`, a description in `event` and the same `recording_checksum`. Run
`python -B tools/gameplay.py "$TRIAL" "$OTHER_TRIAL"` with one reviewed
folder per game. This needs the licensed player, private font, installed
inputs and Lab, not a model. It reports missing games, partial observations
and compact-only matches as blocked. Any measured mismatch takes precedence
in the per-game total. Replay commands and checksums are printed per game.
Lifecycle, storage and cross-adapter checks are separate requirements.

For a repeatable regression subset, use the same folders with:

```sh
python -B tools/gameplay.py --deterministic-only "$TRIAL" "$OTHER_TRIAL"
```

This skips whole games listed in [unstable.json](unstable.json) and prints
why each was skipped. You can omit those folders. Skipped cases are not
matches. The default still audits all 25 standard routes, and the doctor
still verifies every pin. Single-game tools remain available for diagnosis.

Add a case ID with `video`, `audio` or `both` only when independent official
captures disagree on the same inputs. Remove the entry to re-enable it.
Keep repeatable SDK differences in the regression set. The list also covers
supplemental recordings for private runners using `game_inputs.unstable_cases()`;
the standard batch does not load those recordings.

The batch reports **combined exact matches**, not the separate video and
[audio acceptance results](../../ROADMAP.md#gameplay-acceptance). If audio
differs or is blocked on a compact trial, the batch skips guarded video.
Run `python -B tools/game_video.py --trial "$TRIAL" --host-steps` directly
for that trial before reporting full visual coverage. Count the guarded
video result separately; leave the raw audio result unchanged.
