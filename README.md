# Retroflux P8

Retroflux P8 is a Rust libretro core for playing PICO-8 cartridges.

<a id="downloads"></a>

## Quick start

1. Download the core ZIP for your frontend from [Releases](https://github.com/nchapman/retroflux-p8/releases).
   Verify it against `SHA256SUMS` and extract it.
2. Load `retroflux_p8_libretro` in your frontend. Releases through v0.1.1
   use the old name, `retroflux_pico_libretro`. In RetroArch, put the
   library in **Cores** and its matching `.info` file in **Core Info**.
3. Open your own `.p8.png` cartridge, not a text `.p8` file or a screenshot.
   No BIOS or official player is required. Games and the official font are
   not included; the built-in font looks different.

v0.1.1 includes Linux and Windows x86-64, macOS ARM64, Android ARM64
(`arm64-v8a`, API 24+, not an APK) and `linux-armv7`. The latter is for
32-bit ARMv7 hard-float Linux frontends such as those on the Miyoo Mini,
not x86 or Android. The release workflow checks the Android and Linux ARM
builds statically only.

**Compatibility:** The core targets the official PICO-8 0.2.7 desktop app.
It runs 30 and 60 Hz callbacks and synthesizes music and sound effects. The
language and console API are incomplete. Unsupported calls can stop a cart.
`menuitem` does nothing, and serial PCM tracks queue status without playing
samples. `run()` restarts the current cart on the next host step. `stop()`
holds the last screen until reset or restore rather than opening a shell.

## Controls, settings and saves

- **Joypads:** Use the D-pad to move, B for O and A for X. Up to eight
  digital joypads are supported, depending on the frontend and cartridge.
- **Audio callback clock** (`pico_audio_clock`): Leave it on `standard`
  for normal play. `paced` is for [desktop audio comparisons](docs/official-capture.md#frozen-gameplay-audio-pilot).
  The setting takes effect at startup. Reload the cart after changing it
  and restore states with the same clock.
- **Saves:** A 2 MiB save state does not rewind the frontend's separate
  288-byte save RAM (`cartdata`). Restore both together to reproduce a
  branch with its original save data.

## Upgrading

Remove `--features pico8-027` from old commands. There is now only one
behavior, including with `--no-default-features`. Existing P8T2 checkpoints
still work; states from the retired compatibility build are incompatible.
Start a fresh session rather than loading those states.

## Build and test

For a ROM-free build from a checkout, install mise, Python 3 and a C
compiler/linker. On Debian or Ubuntu also install `pkg-config`,
`libasound2-dev` and `libudev-dev`. Leave `PICO_FONT` unset, review
[mise.toml](mise.toml) and run from the repository root:

```sh
mise trust
mise install
mise run check
mise run build:export
```

`build:export` builds the locked release workspace in `target/release/`
(e.g. `libretroflux_p8_libretro.so` on Linux). `main` includes mixer and
pitch lookup changes since v0.1.1. To rebuild a release offline, use its
vendored source archive and follow `REBUILD.txt`.

For a private build, set `PICO_FONT` to the absolute path of a legally
obtained 2,048-byte font (256 glyphs in byte order, eight rows each, low
bit on the left) before building. The compiler embeds the font. Keep the
file, path and resulting artifacts private. Unset `PICO_FONT` and rebuild
to return to the default.

## Verification

**Public:** `mise run check` checks formatting, lints, builds documentation
and runs tests with generated cartridges. The [Retroflux SDK](https://github.com/nchapman/retroflux/blob/b6e28c7e5c8a34e2c0f70a4aa0071c7bad9da032/CORE_SDK.md)
and libretro export share [one machine](PLAN.md#architecture). Their
[comparison is opt-in](docs/quality.md#cartridge-and-lifecycle-checks);
neither CI nor `check` proves parity with the official player.

**Private:** Follow [official capture](docs/official-capture.md) on macOS
with the [frozen inputs](suites/gameplay/README.md). Run `mise run doctor`,
then `mise run verify` for Signal Run, six PCM probes and two seconds of
Pico Frogger audio. This does not repeat the [25-game acceptance work](ROADMAP.md),
which records earlier results and outstanding listening reviews. Keep
binaries, firmware, content, saves, recordings and credentials private.

## License

Retroflux P8’s original code is available under the [MIT License](LICENSE),
matching [FAKE-08](https://github.com/jtothebell/fake-08/blob/814991a2571ad3970e386cef48f3b148aa1c27b9/LICENSE.MD).
Keep [the upstream credits and component terms](NOTICE-FAKE-08) and
[the Retroflux starter notice](NOTICE-Retroflux) with redistributed copies.
This does not cover the official PICO-8 player, fonts or third-party games.
