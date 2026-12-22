# Video and audio diagnostics with official PICO-8

The licensed PICO-8 0.2.7 desktop app is the only correctness oracle.
Observe its output, not its internals. Instrumented replay is not native
input recording. Keep the existing input pins and report coverage limits.

## Run the official baseline

On macOS, follow [private setup](#replay-an-existing-recording), set
[`PICO_FONT`](../README.md#build-and-test) and install the frozen
[standard inputs](../suites/gameplay/README.md).
Run `mise run doctor` and `mise run verify` from the repository root.
For a different install path append `-- --binary PATH` to each command.
The runner checks the pinned executable digest, reports the font digest
and verifies all 25 recording checksums and cart IDs before starting fresh captures. It stops
on the first error or mismatch. The baseline covers Signal Run, all six
PCM probes and the paced gameplay audio pilot, not the full 25-game goal.

## Start with Signal Run

Load [Signal Run](../examples/signal-run.p8) in PICO-8 and type `run`.
It boots into 25 two-second panels, then flies the course on autopilot.
Use left/right to change panels, O to hold or resume the sequence, or X to
skip to flight. Hold stops page progression, not the console clock or audio.
On the input panel O enables a six-button test; press O+X together to leave it.
In flight, use up/down to steer, O to change the instrument, X to resume
autopilot or left to revisit the tests. Catch pulses to build a streak.

| Pages | What to inspect |
| --- | --- |
| 1–4 | Screen edges, checkerboard, single-pixel stripes, indexed color banks 0–15 and 128–143, draw/display remaps and transparency |
| 5–7 | Outlined/filled shapes, rotating clipped lines with fractional endpoints, opaque and transparent fill masks |
| 8–10 | Flipped and scaled sprites, scrolling map and layer masks, glyphs 32–159 |
| 11–14 | Fixed-point arithmetic, seeded random sequences, RAM and register reads, closures, tables, strings and coroutine results |
| 15–17 | Held buttons and repeats, all eight instruments in sequence, two-channel music loop and fade |
| 18 | Guest clock and update count; moving markers at full and half cadence inside a 60 Hz callback, not a separate 30 Hz callback test |
| 19 | Rounded rectangles and ovals, outlined and filled at several radii |
| 20 | Cursor, pen, outlined and underlined text, padded inline glyphs, map alias and textured lines |
| 21 | Bitwise operations, shifts, rotation, sign and clamping |
| 22 | Metatables, raw table access, packed arguments and iteration |
| 23 | Fixed-point RAM and reload, save slot round trip, string conversion, clock aliases, pixel readback, SFX channel and camera reset |
| 24 | Sweeps: rising triangle, falling saw, alternating phaser siren and pulse zaps, half a second each |
| 25 | Arcade: fading organ under a noise burst, a bouncing phaser and a custom vibrato bell struck twice |

To jump straight to the sound lab, press X to fly, then left to reach
**arcade** and left again for **sweeps**. Move away and back to replay a
panel. The sweep traces show programmed keys, not measured pitch. The arcade
playhead marks scheduled cues: listen for the effects staying clear while the
organ changes level and for a clean stop before flight. These are original
sounds, not extracts from the gameplay cartridges.

Signal Run uses its own `retroflux_signal_run_v1` save namespace. Panel 23
temporarily writes slot 63 and restores its previous value. The pause-menu
entry restarts the tests in the desktop player. The SDK currently accepts
`menuitem` and `printh` without providing the player menu or log output.

Numeric panels show measured values in hexadecimal. The two thin strips at
y=114–115 encode up to eight raw 16.16 results, four per row, low bit first,
using inks 5 and 10. This lets the comparator report numeric differences
independently of glyph rendering. During flight, pink dots should sit directly
under their white partners if `rnd(0)` leaves the seeded stream untouched.

With the Python environment below and the [matching font](../README.md#build-and-test),
run from the repository root:

```sh
python -B tools/signal_run.py
# Reuse the printed directory after changing Rust, without launching PICO-8:
python -B tools/signal_run.py --reference .retroflux/captures/signal-XXXXXXXX
```

The first command runs the trusted default player (or `--binary PATH`) on a
private copy of the original example. It samples the first draw of every
15-draw interval during startup, then all 120 initial gameplay draws: 320 PNGs
across 3,120 draws. The SDK example skips its installation step and runs the
same Lua with no input. Comparison truncates official RGB to RGB565 but does
not normalize black or skip mismatches. Counts are pixel occurrences over
sampled draws only; absolute draw numbers start at 1 and coordinates at 0.
Regions locate differences, not necessarily their cause. Exit codes: 0 exact, 1 differences, 2 capture or
replay error. Refresh the
baseline for a different player version or after editing the cart or hook.

The shared SDK and export implementation targets the app
for black, fractional drawing and map coordinates, clipping, line rounding,
flipped and stretched sprite sampling, text placement, table lookups,
`rnd(0)`, `rnd(table)` and the `-x` callback clock. The virtual workload
estimate accounts for startup time
and skipped draws separately from the VM safety limit. `stat(1)` reports
estimated total work and `stat(2)` the modeled device work as fractions of
the current frame budget. In 0.2.7 `-x` probes, 5,000 arithmetic iterations
raised only the first appreciably; 40 clears raised both by about 0.293 at
30 Hz or 0.586 at 60 Hz. These are estimates, not host timings or cycle-exact
readings. Unpriced API work can still underreport usage.

In separate 0.2.7 `-x` probes, `stat(5)` returned 43. `stat(7)` and `stat(8)`
started at 30 and followed the callback rate. After 180 clears on the second
update, updates 3–6 reported half rate for `stat(7)` only. `stat(0)` remains
a placeholder, not a measurement of the guest heap.

Button-register probes verified that writing 0x5f4c–0x5f53 changes `btn()`
but not the sampled `btnp()` edges. This does not test physical controllers.
The frozen routes cover P1; SDK tests also exercise P2 and P8, and the
SDK/export parity fixture exercises P2 and P4.
With a matching private font the comparison requires all 320 samples
to match at RGB565. This does not establish full game parity.

### API coverage

A fresh `tools/signal_run.py` run (including `mise run verify`) also checks
a separate, instrumented copy before collecting screenshots. It enumerates
the public function names in the official cart environment before loading
the fixture, then traces direct calls while entering every panel. It fails
if the inventory changes or any of the 107 gameplay functions is not called.
The [two explicit lists](../tools/signal_run.py) account for 137 functions
on 0.2.7. The remaining 30 cover host commands, file and peripheral access,
and operations that interrupt the frame loop. In particular, `flip` has
separate headless tests; the screenshot harness itself uses `extcmd` and
`stop`. Signal Run never writes a cartridge, accesses serial devices, or
starts another cart. Underscore-prefixed internals are not probed.

This is function coverage, not exhaustive argument or register coverage.
For example, it checks the returned SFX channel but not every `stat` code.
The SDK uses a deterministic seed on guest `reset()`; official reseeding
can vary with the cart. The cart tests camera reset without comparing that
seed. Reusing a saved reference does not re-run the live API inventory.

This compares video only. `cargo test --test signal_run` exercises reset,
input and sound on the SDK without PICO-8. `python -B tools/test_signal_run.py`
tests the comparator. Neither replaces frozen gameplay acceptance.

## Compare the audio mixer (0.2.7)

With the same Python environment and trusted installation described below:

```sh
python -B tools/test_audio_probe.py
python -B tools/audio_probe.py
python -B tools/audio_probe.py --reference .retroflux/captures/audio-XXXXXXXX
python -B tools/audio_probe.py --case effects
python -B tools/audio_probe.py --case music
python -B tools/audio_probe.py --case mix
python -B tools/audio_probe.py --case levels
python -B tools/audio_probe.py --case startup
```

The first live run opens a small desktop player window for up to 12 seconds.
The headless player produced empty WAVs, so this tool uses `-run` with SDL's
`dummy` audio driver and volume 256. The original [probe](../examples/audio-probe.p8)
records the mix internally via `audio_rec` and `audio_end`. The tool closes
its player and keeps the WAV and digests in a new private directory. Replaying
that directory runs only the SDK example. Exit codes: 0 exact, 1 sample
differences, 2 capture or comparison error.

The probe plays one SFX on channel 1, key 33, speed 8, volume 7, without
filters. Each instrument gets three notes and a rest. The comparator reports
leading silence, then aligns **once** on the first nonzero sample and compares
46,848 signed mono samples at 22,050 Hz. It does not align individual notes,
normalize amplitudes or remove internal silences. Silence, truncated data and
sound beyond the comparison window are errors.

Two official runs agreed on all 46,848 samples after alignment. The SDK
matched every sample for triangle, tilted triangle, saw,
square, pulse, organ, noise and phaser.
The [sequence probe](../examples/audio-sequence.p8) tests three more cases,
each with the same window length. Pass the matching `--case` on replay:

- `effects`: a square-wave control and all seven note effects, including
  slides into and out of rests and both arpeggio rates.
- `music`: two successive patterns at speed 4, square then triangle.
- `mix`: simultaneous square and triangle SFX on channels 1 and 2.

All three matched exactly in local testing. The [levels probe](../examples/audio-levels.p8)
adds full-volume voices in unison, then changes one channel's pitch or waveform.
It also matched all 46,848 samples. Moving the same two voices from channels
1+2 to 2+3 changed the peaks. The observed transfer curve compresses the
part beyond ±24,576 by 5:1 for each channel pair (0+1 and 2+3), then by
5:1 for each bus sum and again by 5:1 for the final mix. Integer division
truncates toward zero. Two in-phase key-33 triangles on channels 1 and 3
measured 24,861 on the same bus but 26,001 with one music and one SFX
voice at sample 74.
These probes do not establish startup latency, custom instruments or filters.

#### Desktop startup and release

The [startup probe](../examples/audio-startup.p8) starts on the first free
channel with phaser, then plays the other seven instruments. It matched
all 46,848 samples after alignment. Triangle sweeps on channel 0 at keys
0, 33 and 63 place the initial phase at 26,056/65,536 turns. A phaser
recording places its second oscillator there too. Delaying the first SFX
from update 2 to update 60 did not change the aligned attack. Music on
channel 0 instead started at zero. A second SFX after an idle gap started
where the first voice's 64-sample release ended, unlike a rest within an SFX.

Setting only the low bit of the SFX header's first byte left the entire
channel-1 instrument recording unchanged. Treating that bit as a filter
had sent otherwise plain voices through the fallback synthesizer. Separate
square-wave probes showed that `music(-1)` without a fade still plays the
normal release envelope. These observations do not establish when host
commands reach the mixer.

#### Noise observations

For a sustained test, use a private copy of the instrument probe. Set `w=6`
and the high note byte to `1+2*volume` for all 32 notes, leaving the speed
at 8. Read the first 46,848 samples from onset directly from the WAV: the
release extends past the normal comparison window. Do not discard internal
silence or realign at note boundaries.

At key 33 and volume 7, a repeat and a run with `srand(123)` before `sfx`
both matched the baseline sample for sample. Within each 183-sample tick,
offsets 64–182 fell on multiples of 105 except for 12 compressed peaks in
the recording. At volume 1 all 30,464 such samples were multiples of 15.
Even and odd samples behaved differently: at volume 7, 14,133 of 15,104
even indices with tick offset ≥65 matched the preceding sample clamped to
[−10,080, 9,975], versus only 83 odd indices. Indices start at zero at onset.
The [noise model](../src/audio/noise.rs) was fitted to these WAVs. At low
volume, ordinary steps at multiple pitches constrain the same random draw
modulo eight times the pitch step plus 1,120. The inferred sequence follows
the guest generator's rotate-and-add recurrence, with its own initial state.
The walk clamps **before** adding a step every other sample. The exceptions
repeat at fixed oscillator phases: plotting their positions modulo 2,048
samples across pitches revealed a quadratic phase test for an additional,
volume-dependent draw. High keys attenuate before narrowing to signed 16-bit
PCM. Loud bursts can wrap before reaching the pair compressor.

The first draw occurs at zero gain. Each subsequent tick consumes the new
voice's 183 samples before the outgoing voice's 64-sample crossfade, even
for identical notes. Rendering these as two interleaved streams diverges at
the first boundary. An initial rest didn't change the aligned attack, and
extending an internal rest by eight ticks didn't change the resumed passage.

Scope: single unfiltered noise on channel 1. Channels 2 and 3 reproduced the
same sustained key-33 recording; channel 0 differed at aligned sample 3
(the startup phase also affects periodic waves). Simultaneous noise voices,
custom instruments, pitch changes and arbitrary interruptions aren't verified
by the instrument probe.

### Noise into phaser

To isolate Signal Run's arcade bounce, run the cart's sound setup without
`music(1,700,1)`. Trigger `sfx(9,1)` on update 1 and `sfx(10,1)` on
update 25. Two 54-update paced 0.2.7 captures matched across 19,764 samples.
The bounce alone matched the SDK, but after the hiss it first differed at
sample 8,785 (zero-based). The phaser's secondary oscillator inherited the
start of the last noise tick instead of the start of its release. Retaining
the release position fixed the entire recording. A direct noise-to-phaser
note change without a release still needs the last tick's start. Both
transitions have PCM checks in `src/audio/tests.rs`. The organ fade varied
between official captures, so the full mix isn't an exact reference.

### Filter and custom instrument probes

On the paced 0.2.7 player, a key-17 square at volume 1 and speed 20 on
SFX channel 1 distinguishes damping headers 72 and 144. For each sample,
add half the output from 366 (header 24) or 732 (header 48) samples ago
to the dry voice and truncate toward zero. During a transition, do this
for each voice **before** crossfading. Truncate the blend to PCM, then
move halfway or one quarter of the way from the previous output toward
that sample, truncating the result toward zero. Store the damped output
in the delay line. Changing the truncation order can produce one-unit
errors long after the transition.

The square and organ probes also distinguish detune settings 8 and 16:
the companion advances by `floor(step * 255 / 256)` phase units or twice
that truncated value. With buzz (bit 2), the organ's companion is a quiet
square. See `src/audio/tests.rs` for note bytes, custom parent fades and
sample offsets. These probes don't establish all filtered waves or every
combination of effects.

### Frozen gameplay audio pilot

Run `python -B tools/game_audio.py --case pico-frogger --steps 300` with the
private standard suite installed. This reuses the verified digital inputs and
callback wrapper below, records two isolated desktop runs, then compares the
first two seconds (44,100 samples) from first sound with the unmodified cart
in the SDK. It prints each onset, the recording checksum and first difference.
The temporary game copies and WAVs are deleted. Use only with trusted carts.

On macOS the gameplay diagnostic uses a controlled callback clock. With
the asynchronous dummy driver a pulse every six updates produced gaps of
11–17 ticks. Instead, the wrapper prints the input step after each update.
Before processing input steps, the host drains one silent 4 KiB page from
SDL's disk output FIFO. This primes a fourth callback during boot. Without
that prime, the first buffer sometimes advanced music by only 11 ticks
instead of 12 (`stat(26)` at step 7), shifting onset by 183 samples.
The host counts the prime when rounding subsequent drains to whole pages.
The comparison still uses the player's own WAV, not the FIFO. Page
size and initial buffering are empirical for this desktop build. Use
`--unpaced` for the original dummy-driver comparison.

The SDK and export expose the startup option
`pico_audio_clock=paced` for this experiment. Both sides budget 22,050
samples per second and release a 2,196-sample buffer (12 ticks) when due.
The SDK runs the BIOS step before submitting the first frozen mask. At
30 Hz the wrapper samples the first of each pair of masks. Standard mode
retains 735 samples every other step. Restore checkpoints with the same
startup clock option; the host selects the clock, not the save state.

With the primed clock, 16 consecutive 300-step Pico Frogger captures each
matched the SDK for all 44,100 samples, including music changes and SFX. This does
not establish unpaced playback latency or whole-game parity. Treat differing
official repeats as inconclusive and missing captures as blocked. The compact
wrapper's input and timing limitations still apply.

## Standard gameplay diagnostic (0.2.7)

With a matching private font, all 25 standard routes exceeded
99% matching RGB565 pixels. Across 17,372 observations, 16,294 were identical;
23 routes matched throughout. These are **video diagnostics**, not audio or
frame-exact acceptance. Two routes still differed:

| Route | Matching pixels | First differing observation (1-based) |
| --- | ---: | ---: |
| Birds with Guns | 99.89439% | 1 |
| To a Starling | 99.39621% | 175 |

The private run used the standard recordings, fresh saves, seed 1, and PNGs rather than the GIF workflow below.
The compact hook supplied recorded P1 masks and precomputed default `btnp`
edges at each update (every other input step at 30 Hz), counting explicit
`flip()` calls as frame boundaries. For carts near the token limit, private
instrumented copies used Shrinko8 `c5e9977500f611742b933345b8224fb7be2ac382`
with `--minify-safe-only --no-minify-rename --focus-tokens`. The SDK ran the
original PNGs. Each observation compared all 128×128 pixels after RGB565
conversion, with no black remapping. The input hook tests how a game responds
to those inputs, not the licensed player's physical controller polling.

### Checking the remaining differences

These checks used separate output directories, not replacement baselines:

- **To a Starling** disables repeats with `poke(0x5f5c,255)`. The compact
  hook injected a repeat at observation 175 anyway. Replaying with only
  new presses when the register was 255 matched the SDK on all 960
  observations. The GIF wrapper below already reads the repeat registers.
- **Birds with Guns** differed from the SDK on observation 1 and 313–603.
  An unchanged official replay also differed from the original capture on
  313–603. Across fresh launches, `pairs()` enumerated the weapon table in
  different orders despite `srand(1)`, changing which weapon was drawn.
  First-update mouse coordinates after enabling mouse input also varied;
  the recording contains no mouse samples. Neither the table order nor a
  specific offscreen mouse position is guaranteed by the recorded inputs.

### Check a token-limit failure before adding a probe

The earlier Birds with Guns observations above are not a repeatable baseline
for the current pin. With the frozen recording verified, two fresh `-x`
launches of its original PNG in 0.2.7 reported `program too large` and
`8209 / 8192 tokens` **before any instrumentation**. The converted `.p8`
reported the same limit. `-run` did not print that diagnostic, so this result
is specific to the capture path. A timeout alone is not evidence of a token
overflow. Do not remove guest code or substitute a different PNG to get a
recording.

After `mise run doctor`, reproduce the check from the repository root with
the private environment configured. `route` verifies the recording checksum
and cartridge identity. `run` distinguishes the player's explicit size error
from an ordinary timeout; the probe below prints only that diagnostic.

```sh
PYTHONPATH=tools .retroflux/oracle-env/bin/python -B - <<'PY'
from pathlib import Path
import tempfile
import game_audio as audio
import pico8_capture as pico

case = 'birds-with-guns'
path, cart, _, checksum = audio.route(case, audio.routes()[case], None)
print(case, checksum)
for attempt in range(2):
    with tempfile.TemporaryDirectory(dir=pico.PRIVATE) as directory:
        work = Path(directory)
        (work / 'home').mkdir()
        (work / 'out').mkdir()
        (work / path.name).write_bytes(cart)
        try:
            pico.run(pico.DEFAULT, work, path.name, 5)
        except ValueError as error:
            output = getattr(error.__cause__, 'stdout', None) or b''
            if b'program too large' not in output:
                raise
            print(attempt + 1, 'program too large',
                  output.split(b'program too large', 1)[1].strip().splitlines()[0])
        else:
            raise SystemExit('size error not reproduced')
PY
```

## Replay an existing recording

Use your licensed PICO-8 installation and a trusted single-file `.p8.png`
cartridge you have permission to instrument. Tested with 0.2.7 on macOS
ARM64. Keep all binaries, extracted cartridge code and captures private.
The default executable is `.retroflux/reference/pico-8/PICO-8.app/Contents/MacOS/pico8`;
use `--binary` to select another trusted installation. The supplied binary
runs native code. Temporary home, cart and output directories isolate normal
writes, not malicious software. No model or network service is needed for
replay once Lab and the Python dependencies are installed.

```sh
python3 -m venv .retroflux/oracle-env
. retroflux/oracle-env/bin/activate
python -m pip install blake3 Pillow
python tools/pico8_capture.py \
  '.retroflux/gameplay/standard/roms/Pico Frogger.p8.png' \
  .retroflux/gameplay/standard/recordings/pico-frogger.rfr --steps 180
```

Each successful run prints a new private `.retroflux/captures/` subdirectory:

- `capture.gif`: one 128×128 image per captured flip. Step through frames;
  GIF playback speed is not guest timing.
- `last.png`: a final screen snapshot.
- `summary.json`: executable and cart digests, Lab recording checksum, input
  length, steps per guest update, and SHA-256 of each decoded RGB image in order.
  Compare two summaries before interpreting output. A hash mismatch between
  different implementations can reflect palette conversion, not guest logic.

## What it measures

The tool verifies the recording and its content ID with the pinned Lab and
BLAKE3. It uses official `-x` headless scripts to load and save a temporary
text copy, then adds [a small Lua wrapper](../tools/pico8_capture.lua).
The original cartridge, recording and installed PICO-8 are unchanged.
The wrapper seeds `srand(1)` before cartridge code, maps B/A to O/X, writes
P1 button state and approximates `btnp()` repeats. It uses `rec_frames`
and `video` instead of a screen grab. The wrapper uses the frozen input phase: 60 Hz consumes every input step, 30 Hz consumes
steps 1, 3, 5, … . No attempt is made to synchronize startup costs, CPU
budgets, RNG algorithms, saves, time or audio between implementations.

Use 1–3,600 input steps, no longer than the recording. Only digital P1
D-pad and O/X are supported. This needs `_draw` and a stable `_update`
or `_update60` after initialization. Custom flip loops, callback replacement,
includes, near-limit carts and programs that read input outside normal update
boundaries may fail, time out or behave differently. A missing completion
marker or wrong frame count is a failure. Headless `audio_end` produced a
header-only WAV in testing, so the harness does not claim audio coverage.

For an unmodified interactive session, use the official player's Ctrl-6
screenshot and Ctrl-8 / Ctrl-9 GIF controls. These aren't frame-locked and
do not create Lab recordings. See the bundled 0.2.7 manual under command-line
parameters, screenshots and GIFs, `EXTCMD`, `BTN` and `BTNP`.

## Test the tool

```sh
python -B tools/test_pico8_capture.py
# Also exercise the licensed default binary with an original diagnostic cart:
TEST_PICO8=1 python -B tools/test_pico8_capture.py
```
