# PICO-8: match the official 0.2.7 desktop app

Use [observations of official PICO-8](docs/official-capture.md) to decide
correctness. Never inspect the app's internals. This Rust port originated
from [FAKE-08 and z8lua](NOTICE-FAKE-08). Retain attribution and component
licenses. Do not copy code, fonts, built-in carts or game assets into the
repository. See [acceptance](ROADMAP.md).

## Architecture

PICO-8 is a programmable fantasy console. Its central execution boundary is
**a resumable program coupled to memory-mapped devices**, not a physical CPU
clock. One per-instance Rust machine drives both the SDK and libretro export.
Keep host input, storage, pixel conversion and logging outside the VM. No
process-global machine, ambient file access or wall-clock driven frame loop.

- **Cartridge.** Decode the 160×205 RGBA PNG as data, not artwork. Preserve
  low channel bits; reject bad dimensions, malformed lengths and invalid
  backreferences. Handle raw, legacy and PXA code streams. Keep immutable
  cart bytes for reload separate from mutable RAM. Test with original small
  programs and generated images, not extracted game code.
- **Runtime.** Isolate parsing, values, call frames, closures, coroutines and
  the host API. Preserve signed 16.16 arithmetic, bit operations, shorthand,
  PICO-8 character encoding, table iteration and callback yield/resume rules.
  Make suspended execution serializable by design; do not leave continuations
  on the native stack between frontend calls. Restrict guest capabilities to
  the console API. Bound untrusted decoding, recursion and runaway execution.
- **Memory.** Use one authoritative 64 KiB address space with
  explicit endian and nibble accessors. Sprite/map overlap, framebuffer,
  palette, draw state, sound data and `peek`/`poke` must agree immediately.
  A typed view must never become a divergent shadow copy. Test aliasing and
  overlapping copies through both the API and direct memory operations.
- **Graphics.** Render indexed
  pixels with clipping, camera, fill patterns and draw palette. Apply the
  screen palette and output mode at presentation. A late palette write can
  change visible colors without changing framebuffer bytes.
- **Input.** `btn` and `btnp` accept player indices 0–7. With no arguments
  they pack P1 and P2 into the low and high bytes respectively. The
  [joypad tests](tests/headless.rs) also exercise the last port.
- **Scheduling.** Separate host calls, guest updates, input sampling, drawing
  and audio drain. Measure callback cadence at both 30 and 60 Hz.
  Test taps and held-button repeat across skipped updates.
  Keep the phase in state. Never turn a repeated image into a second update.
- **Audio.** Keep voice,
  sequencer, oscillator, noise and filter history per machine. Check exact PCM at 22,050 Hz
  with a declared callback clock. Distinguish host buffer delivery from
  audible differences and measure command timing with original probes.

## Determinism is a design constraint

Use the same declared initial seed on both sides of controlled replays.
The existing wrapper calls `srand(1)` before the cart runs. Preserve
explicit guest `srand()` semantics. Calendar reads and audio noise
are separate dependencies; do not reset them with the guest RNG. Never hide
randomness with a game-specific seed or silently patch a reference build.

Use a versioned checkpoint bound to cartridge, configuration and runtime
version. Preserve object identity, shared upvalues, suspended calls, RNG,
RAM, input history, audio phase and retained output. Decode and validate off
to the side before committing. Rebuild only derived caches. Distinguish live
host-owned `cartdata` from a branch's captured persistence context.

Keep opt-in traces of guest callback, instruction offset, API call, committed
RAM write, input edges and sample index. Inspection must not advance the VM.
Optimize only against measured workloads and compare optimized execution to
simple stepping across frame boundaries, restores and independent instances.
