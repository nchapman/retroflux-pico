# Visual diagnostics with official PICO-8

Use this to answer a narrow question: **what does the same cartridge draw
under PICO-8 with these recorded controls?** It's an instrumented replay,
not native input recording or an acceptance oracle. FAKE-08 seed1 remains
our [parity target](../suites/gameplay/README.md). Don't regenerate inputs
or change pins to explain a difference here.

## Start with Signal Run

Load [Signal Run](../examples/signal-run.p8) in PICO-8 and type `run`.
Catch the pulses to build a streak. Up/down takes control, O changes the
instrument and X returns to autopilot. No input is needed for the demo.

The spinning spokes test clipped lines and camera offsets. The ship panel
uses sprite RAM, map flags, copies, flips and scaling. The curves use fixed-point
trigonometry. Each pink dot should sit under its white partner if `rnd(0)`
leaves the seeded stream untouched. The bottom strip displays all 16 base inks.

With the Python environment below and the [matching font](../README.md#build-and-test),
run from the repository root:

```sh
python -B tools/signal_run.py
# Reuse the printed directory after changing Rust, without launching PICO-8:
python -B tools/signal_run.py --reference .retroflux/captures/signal-XXXXXXXX
```

The first command runs the trusted default player (or `--binary PATH`) on a
private copy of the original example. It samples 120 completed draws as PNGs
before the next update. The SDK example skips its installation step and runs
the same Lua with no input. Comparison truncates official RGB to RGB565 but
does not normalize black or skip mismatches. Counts are pixel occurrences over
all draws; draws start at 1 and coordinates at 0. Regions locate differences,
not necessarily their cause. Exit codes: 0 exact, 1 differences, 2 capture or
replay error. FAKE-08 compatibility differences are expected. Refresh the
baseline for a different player version or after editing the cart or hook.

This compares video only. `cargo test --test signal_run` exercises reset,
input and sound on the SDK without PICO-8. `python -B tools/test_signal_run.py`
tests the comparator. Neither replaces frozen gameplay acceptance.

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
and `video` instead of a screen grab. The sample phase follows FAKE-08's
zero-based frame counter: 60 Hz consumes every input step, 30 Hz consumes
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
