# Checking retroflux-pico

The SDK adapter in `src/lib.rs` owns host callbacks; `libretro/` exports it.
`src/cart.rs` decodes PNG cartridges. `src/syntax/` parses guest code and
`src/runtime/` compiles and executes it on a resumable stack VM. `src/fixed.rs`
implements 16.16 arithmetic. `src/machine.rs` schedules the VM and checkpoints
its state alongside RAM, input and audio. See `src/machine/ram/` for graphics
and text, and `src/audio/` for synthesis and channel state.

## Public checks

Leave `PICO_FONT` unset for public checks. Start with `mise run check`.
The two lint reviews, `mise run lint:strict`
and `mise run lint:complexity`, are advisory. Inspect panic paths and large
functions in context. Explain surprising timing constants with a regression
test. For a fast path, compare against simple execution both inside its safe
window and at the first event that must stop it.

- `mise run coverage` reports native library and integration tests with
  default features. CI installs `cargo-llvm-cov` 0.9.1 and
  `mise exec -- rustup component add llvm-tools-preview`. Inline tests
  contribute to the total. Look for missed branches in image validation,
  restore and device scheduling, not a target percentage.
- `mise run audit` needs `cargo-deny` (tested with 0.22.3) and current
  RustSec data. It checks advisories, licenses, duplicate versions and
  sources, including development dependencies. Inspect warnings and review
  [the policy](../deny.toml) on lockfile changes. The license check includes
  the workspace and pinned SDK. Keep the [port notices](../NOTICE-FAKE-08)
  with the [MIT license](../LICENSE); Cargo checks only package metadata.

## Cartridge and lifecycle checks

- [Power-on](../tests/power.rs) separates load, initialization and the first
  30 Hz draw. [Headless tests](../tests/headless.rs) exercise callback timing,
  input, reset, suspended closures and rejection of corrupt or wrong-cart states.
- [Persistence tests](../tests/persistence.rs) distinguish state-only restore
  with live `cartdata` from full-context rollback and test process restart
  and storage isolation.
- The [export comparison](../tests/adapter/export.rs) is ignored by default.
  It builds and loads a fresh release library in a temporary directory.
  Run it separately from a trusted checkout:

  ```sh
  mise exec -- cargo test --locked --release --test adapter -- --ignored
  ```

  It compares output and checkpoints against uninterrupted native execution
  using generated cartridges with input, active sound and `flip()` yields.
  Agreement between adapters does not establish PICO-8 accuracy. Use
  [official capture](official-capture.md), recording whether the build used
  the [optional private font](../README.md#build-and-test).

## Comparing throughput

From the root of a trusted Git checkout with a committed lockfile:

```sh
mise run bench:native
mise run bench:compare -- HEAD --pairs 4 --json
```

This executes both revisions. Use Python 3, Git and tar on an idle machine.
The [driver](../tools/bench_compare.py) builds the same current
[probe](../examples/bench.rs) against the selected commit and worktree
in separate release directories. It alternates order and reports the median
paired change (negative is faster). Each process warms up for 30 steps and
times 600 more with counting sinks. A fresh, untimed pass digests AV
configuration, frames, audio, final machine state and persistent memory.
Case order, step counts and digests must agree across trials. Check p95,
p99 and the slowest 60-step window as well as throughput. Profile a slow
window before optimizing; compare the optimized path with a simple stepper
at boundary cases. A matching digest is not a hardware correctness test.

### Mixer regression checks

`draw` runs without sound. The other cases run the same draw callback
with [generated sound RAM](../examples/support/mixer.rs) shared with the
isolated mixer. `solo` and `sfx` loop one and four squares. `noise` shares
one stream across four changing pitches. `notes` cycles four waveforms,
volumes and all eight note effects at staggered speeds, with crossfades;
`filtered` adds detune, echo and damping to exercise nonplain synthesis.
`music` repeats four tracks including noise and a filtered voice. `masked`
adds two SFX over the first two tracks, so six voices advance, including
the hidden noise track. These are synthetic loads, not gameplay weights.

```sh
cargo test --locked --features profile --example bench
cargo test --locked --release --lib mixer_blocks -- --ignored --nocapture --test-threads=1
mise run bench:compare -- 16dd3aa --pairs 16 --json
```

The first test (also in `check`) verifies varying PCM in every measured SDK
block and exact per-bus work over 600 steps after 30 warm-up steps: 220,500
stereo pairs per active channel, even when masked. Timing runs omit profiling.
Run the second test alone: its allocator counters are process-wide. For both
735 and 2,196 pairs, it checks eight blocks against `16dd3aa` mono PCM
hashes and stereo equality, then times 128 blocks and prints the final audio
state hash outside timing. To compare directly, copy the current mixer test
and `examples/support/mixer.rs` into a temporary `git archive` of the base
and alternate the release test binaries AB/BA.

Both revisions allocated one 732-byte queue per console noise voice on first
use (four in `noise`, one in `music`, two in `masked`), with no other warm-up
allocator calls. No allocations, reallocations or frees in any timed loop.
This excludes setup, VM, frontend and restore; a new noise voice can still
allocate mid-session. Eagerly reserving all eight queues would cost 5,856
bytes even on silent carts; no change to noise storage or saved state.

The mixer reserves 17,568 bytes for pair sums at initialization, outside
serialized state. The SDK adapter renders
into the block it submits, without returning an array by value.
`retroflux-dsp` at `b6e28c7` handles signed PCM conversion after limiting.
Keep deliberate voice wrapping, shared noise order, callback clocks and
pair compression in the core. The [FAKE-08 source](https://github.com/jtothebell/fake-08/blob/814991a2571ad3970e386cef48f3b148aa1c27b9/source/Audio.cpp)
also duplicates mono to stereo, but its final clamp is not the official
player's measured multi-stage limiter.

### Six-bit pitch lookup against `16dd3aa`

Plain notes and arpeggios previously repeated octave interpolation and
phase-step truncation per sample. Cache the original result for all 64 keys
(256 bytes, initialized once). Slides and transposed children still use the
fractional path; no RAM, cursor or gain is cached. Tests compare all keys
with the original calculation and check fractional child bends and filtered
pitch. The SDK work counts above are unchanged.

Apple M4 Max, Rust 1.99.0 release. Median **paired time change (%)**, not
ratios of medians. Isolated results are 20 alternating pairs; SDK columns
are two independent builds on a shared machine. All 14 isolated PCM and
final audio state hashes and all eight full SDK digests matched. All six
public `audio_probe` modes (0–5, 401,310 mono samples total) also matched
byte for byte. Rebuild `cargo build --locked --release --example audio_probe`
on each revision and compare `target/release/examples/audio_probe MODE`
stdout. These checks do not involve the official player.

| Case | 735 | 2,196 | SDK 10 pairs | SDK 16 pairs |
| --- | ---: | ---: | ---: | ---: |
| draw | — | — | +0.56 | +0.46 |
| solo | −17.23 | −18.05 | −6.43 | −12.16 |
| sfx | −19.19 | −18.17 | −14.16 | −12.51 |
| noise | −13.07 | −11.18 | −10.51 | −8.76 |
| notes | −13.63 | −13.09 | −16.15 | −9.04 |
| filtered | −1.17 | −1.31 | +5.83 | +1.04 |
| music | −8.75 | −7.92 | −8.53 | −7.79 |
| masked | −10.33 | −10.31 | −16.26 | −11.87 |

Retain the lookup for the repeatable plain-voice savings. The first 10-pair
isolated run was noisy (MAD up to 13.5 percentage points); the repeat above
had MAD 0.55–2.20 points. No speed claim for filtered voices, which bypass
the table, or silent draw. In the SDK repeat, masked p95/p99 fell from
152/165 to 138/148 µs, but filtered p99 rose from 109 to 113 µs. Slowest
60-step windows were unstable (noise 5→62 ms, masked 129→13 ms); do not
infer tail latency gains. No allocator optimization was tried: the only
observed allocations were first-use noise queues, not per-tick work.

### Earlier mixer integration

On Apple M4 Max (Rust 1.99.0), against `ee9dfb9`, 20 alternating release
pairs in `bench:compare` gave −0.02% for draw and −0.23% for draw-sfx.
Both full digests matched. A separate build showed +3.26% for draw
(MAD 2.30 percentage points) and −0.31% with effects. The four isolated
mixer changes ranged from −1.62% to +0.80%, within twice their respective
MADs. No reliable throughput gain. Retain this for removal of the per-block
allocation/free and the extra 2,940 or 8,784 byte copy, not speed. A trial
using output lanes as scratch slowed the mixer, so was dropped.

All six public `audio_probe` modes (0–5) matched `ee9dfb9` byte for byte
over 401,310 mono samples. This is regression evidence, not a new official
capture. For the remaining [audio exceptions](../ROADMAP.md), first confirm
repeatability around Pullfrog sample 21,961. Serial PCM currently counts
bytes without reading sample data, and print control 7 consumes audio text
without synthesis. Neither is established as the cause. Measure these with
separate official probes before changing their behavior.

## Profiling without release overhead

Use a **new private directory** for each run. The first command needs no
ROM or Python packages. The second uses the [frozen gameplay setup](../suites/gameplay/README.md)
and the Python environment from [official capture](official-capture.md),
not the official player. It verifies the cart and recording against the
pinned standard route before replay. No new inputs are generated.

```sh
mise run profile -- --output target/profiles/draw
mise run profile -- --case pico-frogger --first 301 --frames 240 --trials 5 --output target/profiles/frog
```

`--first` is a one-based SDK step from power-on, not a draw callback.
The window must fit steps 1–3600 and, for `--case`, the verified recording.
`--frames` defaults to 120 generated steps or the rest of the recording.
`--trials` defaults to three timing passes (1–20). The [driver](../tools/profile_run.py)
runs the [probe](../examples/profile.rs) in two locked release builds:

- Without `profile`, measure only SDK steps with counting sinks. Loading,
  pre-roll, input decoding and verification are outside the reported times.
- With `profile`, collect dense per-step work counters, never timing samples.
  The driver checks the `cpu.dispatch` and `api.calls` totals against their
  distributions on every step. Select either counter to drill down in Lab.

Each pass independently digests a fresh replay of the full route (for the
fixture, through at least step 120). A changed content ID, window or digest
blocks the report. Open `index.html` locally, or query `capture.json` rather
than the derived `report.json`:

```sh
mise run lab -- profile explain --input target/profiles/draw/capture.json --counter cpu.dispatch
```

Keep all three files private. Compare repeated runs on an idle machine;
matching digests check repeatability, not official accuracy. Never enable
`profile` in a normal export.

### Reading the counters

The cartridge supplies source, not a fetched hardware instruction word. The
VM matches compiled Rust operations directly. `cpu.dispatch` counts those
fetches, partitioned by `dist.cpu.op.*`. A fused handler that consumes extra
slots counts once. An operation handed to the slow path isn't counted twice.
`cpu.cycles` counts estimated guest cycle charges (including device work),
not physical CPU cycles. The [CPU toolkit](https://github.com/nchapman/retroflux/tree/b6e28c7e5c8a34e2c0f70a4aa0071c7bad9da032/crates/retroflux-cpu)
provides word arithmetic for the two RNG registers. Tests replay its recorded
expression against wider arithmetic; no symbolic recording runs in production.

- `api.calls` counts explicit native calls by `dist.api.*` family, including
  fused math. Guest functions, implicit iterator advances and internal device
  work are not additional calls.
- `dist.vm.update` and `dist.vm.idle` partition host steps by input sampling.
  `vm.fuel` counts execution budget spent on successful steps, not library
  installation. A failed step aborts the capture; it isn't an idle sample.
  `vm.objects` counts heap installs (including materialized locals), and
  `vm.gc.visited` counts reachable objects marked across `vm.collections`.
  `vm.resumes` counts coroutine resume attempts; `vm.fused_math` counts
  native math calls evaluated in the global-load handler.
- `bus.writes` counts observed byte stores, including unchanged bytes.
  `video.clear_pixels`, `video.paint_pixels` and `video.blit_pixels` count
  work in the clear, point/span and clipped sprite paths before transparency,
  not unique visible pixels. `video.glyphs` counts raster stamps and
  `video.skipped` counts rejected draw gates.
- `audio.frames` counts output stereo pairs. `audio.sfx_samples` and
  `audio.music_samples` count per-channel mixer evaluations, including
  muted or masked voices but excluding idle fast-forward.

## Extending the fixtures

- Validate a checkpoint before committing it and replay after restore as in
  the headless tests. Keep host-owned save storage separate from guest RAM.
- `mise run test` also enables `diagnostics`. The RAM watch records
  committed guest stores, including packed framebuffer updates. Resolve
  aliases at access time and leave unknown instruction PCs absent. Keep
  `retroflux-trace` optional; never ship a diagnostic build as the export.
- The native benchmark uses generated draw, SFX and music callbacks. For
  recorded gameplay, use [profiling with `--case`](#profiling-without-release-overhead).
  The benchmark has no `--workload` option. If adding one, use the
  [bounded reader](https://github.com/nchapman/retroflux/blob/b6e28c7e5c8a34e2c0f70a4aa0071c7bad9da032/docs/native-workloads.md)
  and a bounded ZIP resolver matching Lab. Never commit workload JSON.
