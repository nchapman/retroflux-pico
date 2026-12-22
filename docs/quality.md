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
  [the policy](../deny.toml) on lockfile changes. The license check excludes
  unpublished packages, including this workspace and the pinned SDK. Review
  those manually and resolve distribution rights separately.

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

`draw` runs without effects; `draw-sfx` runs the same draw callback with four
looping voices. Both measure whole SDK steps. To isolate synthesis and check
allocator activity, run the mixer probe alone (process-wide counters):

```sh
cargo test --locked --release --lib mixer_blocks -- --ignored --nocapture --test-threads=1
```

For each callback length (735 and 2,196 stereo pairs) and one or four
square-wave voices, verify eight blocks against pre-change PCM hashes,
then time 128 more. The allocation check covers both phases, not setup,
the guest VM or the frontend. The mixer reserves 17,568 bytes for pair
sums at initialization, outside serialized state. The SDK adapter renders
into the block it submits, without returning an array by value.
`retroflux-dsp` at `5f9709a` handles signed PCM conversion after limiting.
Keep deliberate voice wrapping, shared noise order, callback clocks and
pair compression in the core. The [FAKE-08 source](https://github.com/jtothebell/fake-08/blob/814991a2571ad3970e386cef48f3b148aa1c27b9/source/Audio.cpp)
also duplicates mono to stereo, but its final clamp is not the official
player's measured multi-stage limiter.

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
not physical CPU cycles. The [CPU toolkit](https://github.com/nchapman/retroflux/tree/3d0635c5e0c05da87c6223a268eb7129744eefac/crates/retroflux-cpu)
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
- The native benchmark uses generated draw and SFX callbacks. For gameplay, add
  `--workload` to the probe with the [bounded reader](https://github.com/nchapman/retroflux/blob/3d0635c5e0c05da87c6223a268eb7129744eefac/docs/native-workloads.md).
  Supply a bounded ZIP resolver matching Lab. Never commit workload JSON.
