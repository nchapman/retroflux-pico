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
  Agreement between adapters does not establish FAKE-08 compatibility. Use
  [frozen replay](../ROADMAP.md) for that, recording whether the build used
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

## Profiling without release overhead

The [synthetic profile example](../examples/profile.rs) uses separate
release builds to time steps and count work. Generate a capture with no ROM:

```sh
mise run lock
umask 077
mkdir -p target
cargo run --release --locked --example profile > target/timing.json
cargo run --release --locked --example profile --features profile -- target/timing.json > target/capture.json
```

Render the capture with the pinned Lab:

```sh
mise run lab -- profile report --input target/capture.json --output target/report.json --html target/profile.html
```

Open the HTML locally. This single synthetic trial demonstrates the format,
not a performance claim. For a real core, keep a small set of counters at
actual CPU, video, audio and scheduling events. Count zeroes and drain once
per host step; keep the hooks and storage behind `#[cfg(feature = "profile")]`.
Normal exports must not enable `profile`. Use frozen routes for performance
comparisons, keep captures private, and treat work counts as leads, not time.

## Extending the fixtures

- Validate a checkpoint before committing it and replay after restore as in
  the headless tests. Keep host-owned save storage separate from guest RAM.
- `mise run test` also enables `diagnostics`. The RAM watch records
  committed guest stores, including packed framebuffer updates. Resolve
  aliases at access time and leave unknown instruction PCs absent. Keep
  `retroflux-trace` optional; never ship a diagnostic build as the export.
- The native benchmark uses a generated draw callback. For gameplay, add
  `--workload` to the probe with the [bounded reader](https://github.com/nchapman/retroflux/blob/035e22445964b0643255b467cb9c48778d8dc908/docs/native-workloads.md).
  Supply a bounded ZIP resolver matching Lab. Use `bench:suite` on frozen,
  verified routes for gameplay timing. Never commit workload JSON.

## Profile-guided release build

For a workload-tuned export, install the pinned Rust toolchain's `llvm-tools-preview`
component. Configure the trusted paths and `PICO_FONT` as for ordinary replay.
Use a fresh private directory under `target` for each build. The first pass
collects compiler counters from the entire standard suite, not timings. The
second build uses those counters; keep `RUSTFLAGS` exported for subsequent
release builds, including adapter tests and `bench:suite`.

```sh
set -eu
unset RETROFLUX_LAB
mise run lab -- suite list
mkdir -p target
profile=$(mktemp -d "$PWD/target/pgo.XXXXXXXX")
host=$(rustc -vV | awk '/^host:/ { print $2 }')
profdata="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata"
RUSTFLAGS="-Cprofile-generate=$profile -Cllvm-args=-vp-counters-per-site=16" \
  mise run bench:suite -- --suite standard --trials 1 --json >/dev/null
"$profdata" merge -o "$profile.profdata" "$profile"
export RUSTFLAGS="-Cprofile-use=$profile.profdata"
mise run build:export
mise run bench:suite -- --suite standard --paired --verify-first \
  --trials 6 --per-frame --json > "$profile/bench.json"
```

Report these as **in-suite PGO** results, not as default release performance
or a prediction for unseen cartridges. The reference is unchanged. Keep the
profiles and results local. Unset `RUSTFLAGS` and rebuild for a normal export.
