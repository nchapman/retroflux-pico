# PICO-8: port FAKE-08 to Rust

**Read the upstream implementation. This is not a clean-room reconstruction.**
Start building a working cartridge path immediately. Use the pinned source for
semantics, and the matching libretro build to check observable behavior. Target
FAKE-08, not every revision of commercial PICO-8. See [acceptance](ROADMAP.md)
and the [recording handoff](suites/gameplay/README.md).

## Source map

- [FAKE-08 814991a](https://github.com/jtothebell/fake-08/tree/814991a2571ad3970e386cef48f3b148aa1c27b9):
  follow `platform/libretro/libretro.cpp` from `retro_load_game` to `retro_run`,
  then `source/cart.cpp`, `vm.cpp`, `p8GlobalLuaFunctions.h` and `picoluaapi.cpp`.
- [z8lua e692857](https://github.com/jtothebell/z8lua/tree/e6928578d46b61fd5ea30cfcf547e855a30a0553):
  FAKE-08's pinned language runtime. Read `fix32.h`, lexer, parser, VM and
  registered libraries. Stock Lua with floating-point numbers is not equivalent.
- [Upstream notices](https://github.com/jtothebell/fake-08/blob/814991a2571ad3970e386cef48f3b148aa1c27b9/LICENSE.MD):
  FAKE-08 is MIT, with separate component terms, including attribution for
  drawing routines. Track provenance and licensing per component. Do not copy
  reference code, fonts, built-in carts or game assets into this repository.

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
- **Memory.** Follow `PicoRam.h`: one authoritative 64 KiB address space with
  explicit endian and nibble accessors. Sprite/map overlap, framebuffer,
  palette, draw state, sound data and `peek`/`poke` must agree immediately.
  A typed view must never become a divergent shadow copy. Test aliasing and
  overlapping copies through both the API and direct memory operations.
- **Graphics.** Follow `graphics.cpp` and `printHelper.cpp`. Render indexed
  pixels with clipping, camera, fill patterns and draw palette. Apply the
  screen palette and output mode at presentation. A late palette write can
  change visible colors without changing framebuffer bytes.
- **Scheduling.** Separate host calls, guest updates, input sampling, drawing
  and audio drain. Upstream advertises 60 Hz but gates 30 Hz VM updates on
  even host frames. Test taps and held-button repeat across skipped updates.
  Keep the phase in state. Never turn a repeated image into a second update.
- **Audio.** Follow `Audio.cpp`, `synth.cpp` and `filter.cpp`. Keep voice,
  sequencer, oscillator, noise and filter history per machine. Upstream sends
  735 stereo frames on even calls and none on odd calls at 22,050 Hz. Verify
  exact counts and values per call, not just the long-run rate.

## Determinism is a design constraint

Stock `vm.cpp` seeds from host time. Match the [seed1 reference](suites/gameplay/README.md#reconstruct-seed1)
for acceptance: use raw 16.16 bits `0x00010000` at the three implicit seed
sites, with the normal upstream RNG initialization and warm-up. Preserve
explicit guest `srand()` semantics. Calendar reads and `synth.cpp` noise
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
