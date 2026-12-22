# retroflux-pico

A Rust emulator targeting the **official PICO-8 0.2.7 desktop app**.
It began as a [FAKE-08 port](NOTICE-FAKE-08). The core loads
`.p8.png` cartridges and compiles guest code for a resumable Rust VM with
16.16 arithmetic, tables, closures and coroutines. It runs 30/60 Hz callbacks,
reads up to eight digital joypads, draws into memory-mapped video RAM and synthesizes
music and sound effects. `src/machine.rs` owns the VM and devices;
`src/lib.rs` adapts them to the
[Retroflux SDK](https://github.com/nchapman/retroflux/blob/3d0635c5e0c05da87c6223a268eb7129744eefac/CORE_SDK.md),
and `libretro/` exports the same machine.

`btn` and `btnp` accept player indices 0–7; without arguments they pack P1
and P2 into the low and high bytes. Available ports depend on the frontend.
Guest `run()` restarts the current cart on the next host step. `stop()`
holds the last screen until reset or restore rather than opening a shell.

The dialect and console API are incomplete. Unsupported calls can stop a
cartridge; `menuitem` is a no-op and serial PCM tracks queue status without
playing samples. The default font differs from
the reference. Gameplay, video and audio parity remain to be verified against
the [acceptance contract](ROADMAP.md).

## Downloads

[GitHub Releases](https://github.com/nchapman/retroflux-pico/releases) provides
standalone libretro cores for Linux and Windows x86-64, macOS ARM64 and
Android ARM64. Starting with v0.1.1, look for
`linux-armv7` for **Linux ARM 32-bit** devices such as the Miyoo Mini.
It requires an ARMv7 hard-float libretro frontend, not x86 or Android.

Extract the ZIP for your platform and load the core in a libretro
frontend, then open a `.p8.png` cartridge. No official player, font
or games are included. Each release also includes checksums and vendored
source with offline build instructions.

## Upgrading

Remove `--features pico8-027` from old commands. There is now only one
behavior, including with `--no-default-features`. Existing P8T2 checkpoints
still work; states from the retired compatibility build are incompatible.
Start a fresh session rather than loading those states.

## Build and test

Install mise and a C compiler/linker (on Linux also install `pkg-config`,
`libasound2-dev` and `libudev-dev`). Review `mise.toml`, then run:

```sh
mise trust
mise install
mise tasks
mise run check
mise run build:export
```

The [gameplay inputs](suites/gameplay/README.md) use Retroflux Lab to
read recordings. The first Lab run
builds the pinned release with Cargo and caches it across projects. No global
install or sibling checkout is needed. For a trusted development build, set
`RETROFLUX_LAB` to its executable path.

See [quality checks](docs/quality.md) for coverage, dependency audits,
advisory lints and ROM-free benchmark comparisons.

Public checks use generated cartridges and an original tiny font. No reference
core, game or firmware is required. For a private build, set `PICO_FONT` to
an absolute path to a legally obtained 2,048-byte font (256 glyphs in byte
order, eight rows each, low bit on the left) before building. The compiler
embeds the font. Keep the file, path and resulting artifacts private. Unset
`PICO_FONT` and rebuild to return to the default.

## Verification

`mise run build:export` builds the locked release workspace. The core requires
cartridge content. Save states are 2 MiB. The frontend owns the separate
288-byte save RAM (`cartdata`); loading a state does not rewind that save.
Restore both together to reproduce a branch with its original save data.
See [quality checks](docs/quality.md) for the opt-in SDK/export comparison.
Neither CI nor `check` proves parity.

Follow [official capture](docs/official-capture.md) to install the private
macOS prerequisites. Run `mise run doctor`, then `mise run verify` for the
official baseline: Signal Run, six PCM probes and Pico Frogger audio.
This is not full 25-game coverage. The SDK and export use the same machine.
Keep binaries, firmware, content, saves, recordings and credentials private.

See [NOTICE-FAKE-08](NOTICE-FAKE-08) for port credits and upstream terms.
[NOTICE-Retroflux](NOTICE-Retroflux) covers the Retroflux starter material.
No separate license has been specified for the original emulator code.
