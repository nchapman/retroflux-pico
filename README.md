# retroflux-pico

Work in progress: a Rust port of [FAKE-08](NOTICE-FAKE-08). The core loads
`.p8.png` cartridges and compiles guest code for a resumable Rust VM with
16.16 arithmetic, tables, closures and coroutines. It runs 30/60 Hz callbacks,
reads digital P1 input, draws into memory-mapped video RAM and synthesizes
music and sound effects. `src/machine.rs` owns the VM and devices;
`src/lib.rs` adapts them to the
[Retroflux SDK](https://github.com/nchapman/retroflux/blob/b7f3b5d229bfaa876a7c912f379677645ccb850d/CORE_SDK.md),
and `libretro/` exports the same machine.

The dialect and console API are incomplete. Unsupported calls can stop a
cartridge; `menuitem` and `serial` are no-ops. The default font differs from
the reference. Gameplay, video and audio parity remain to be verified against
the [acceptance contract](ROADMAP.md).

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

Run `mise run lab -- suite list` to see gameplay suites. The first Lab run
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
cartridge content; `libretro/core-info.toml` still has starter declarations.
See [quality checks](docs/quality.md) for the opt-in SDK/export comparison.
`mise run doctor:public` checks public suite plans and pins without local
files. Neither CI nor `check` proves parity.

For acceptance, copy `retroflux.local.example.toml` to `retroflux.local.toml`
and review every path before authorizing it. After `build:export`, run
`mise run doctor` to check local readiness without loading cores.
`mise run verify` rebuilds the candidate and runs all frozen acceptance suites.
Keep binaries, firmware, content, saves, recordings and credentials private.
Loading a core runs native code; use only trusted libraries.
See [gameplay verification](suites/gameplay/README.md) for project commands.

`NOTICE-Retroflux` covers the Retroflux starter material, not your emulator.
Choose and document a license for your work separately. Review dependencies,
reference provenance and redistribution rights before copying or publishing
anything. Both packages start with publishing disabled.
