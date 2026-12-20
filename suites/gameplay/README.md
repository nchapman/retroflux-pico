# FAKE-08 gameplay verification

## Reference identity

The [source pins](../../PLAN.md#source-map) are FAKE-08 `814991a` with its
z8lua submodule `e692857`. The libretro adapter declares `fake-08` version
`0.0.2.20a`. The macOS ARM64 reference is an unmodified local build, not a
Libretro nightly. Built with Apple clang 21.0.0 (`clang-2100.5.3.3`) using
`make -C platform/libretro platform=osx arch=arm -j4` from upstream's root.
Keep the checkout external. Verify the extracted `fake08_libretro.dylib`
against `retroflux.toml`; a rebuild is not guaranteed byte-identical. Keep
binaries, games, logs, screenshots, recordings, credentials and saves private.

Obtain approval before executing a native build or sending game screens to
the model. Only then configure `retroflux.local.toml` from the example.
`paths.content` is the parent of `PICO/`. Use an isolated writable working and
save directory, never the shared cartridge folder for saves. No external BIOS
is expected. Check effective options, controls and output before freezing.

## Pilot before batch generation

`presets/standard.json` proposes Pico Frogger. It is not a reviewed route.
The PNG container is 160×205; expect 128×128 RGB565 output, square aspect,
60 host steps/s and 22,050 Hz stereo audio. Libretro B maps to O, A to X,
Start to pause. Use a fresh trial name and the approved decision service:

```sh
mise run lab -- --local retroflux.local.toml suite generate --mode standard \
  --trial frogger-01 --case pico-frogger --player model --endpoint "$DECISION_URL"
mise run lab -- --local retroflux.local.toml suite inspect --trial frogger-01
```

Watch the actual replay. Confirm player-controlled movement into traffic or
across a lane, not an attract loop. Record the observed event and frame in
the private trial plan and inspect again. If reference state previews drift,
retry from power-on with standalone `playtest --preview replay --player model`
using the same settings. Never substitute scripted or offline play.

FAKE-08 seeds from host time, reads calendar time and uses process RNG for
noise. Require fresh-worker reproducibility. If a cart diverges, retain the
evidence separately and select another or obtain approval for a separately
pinned deterministic reference. Don't silently change the build or channels.

After review, freeze with `mise run lab -- --local retroflux.local.toml suite freeze --trial frogger-01`.
Check independent reference self-replay and a scale-change negative control
before expanding to 25 distinct games. Reference success is not candidate parity.

## Offline handoff

Use the [project workflow](https://github.com/nchapman/retroflux/blob/b7f3b5d229bfaa876a7c912f379677645ccb850d/docs/projects.md)
to install approved plans and SHA-256 manifests under `acceptance/` and
private locks, recordings and cartridge links in `.retroflux/gameplay/standard/`.
Enable the suite table only after promotion. Until then `suite list` is empty
and `doctor:public` has no acceptance suite to validate.

```sh
mise run check
mise run build:export
mise run doctor:public
mise run doctor
mise run verify
```
