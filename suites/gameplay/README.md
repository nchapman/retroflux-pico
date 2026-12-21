# Historical gameplay recording provenance

Use the recordings as input for [official comparisons](../../docs/official-capture.md).
This page documents how the original Lab data was produced. Do not use its
reference output as a correctness gate.

## Reference identity

The [source pins](../../PLAN.md#source-map) are FAKE-08 `814991a` with its
z8lua submodule `e692857`. The libretro adapter declares `fake-08` version
`0.0.2.20a`. The historical recording build was **FAKE-08 + seed1**, an instrumented
macOS ARM64 build, not a stock release. The original binary (SHA-256
`550277c8db1082bcb79d7720db22c7441630684b8b21cce82764c066155f05cb`)
diverged from the selected power-on preview at step 17 in Pico Frogger.

### Reconstruct seed1

In a clean external checkout with the pinned submodule, change **only**
`source/vm.cpp`. At the three implicit seed sites in the constructor,
`loadCart` and `vm_run`, replace the two lines that read the high-resolution
clock and seed the VM with these two lines, preserving indentation:

```cpp
    // Retroflux replay reference: deterministic implicit seed (16.16 value 1).
    api_srand(fix32::frombits(0x00010000));
```

Check `git hash-object source/vm.cpp`: the stock Git blob is
`63a6a63eb14310217f69ad9efdbece9f5877ee10` and the modified blob is
`35111b8bcaaf77267017ab664d57f4d79007a748`. Build from upstream's root
with Apple clang 21.0.0 (`clang-2100.5.3.3`) using
`make -C platform/libretro platform=osx arch=arm -j4`. Keep the original
library separately. Verify the new binary against `retroflux.toml`; a
rebuild is not guaranteed byte-identical. Neither the library version string
nor the upstream revision alone identifies this build. Keep binaries, games,
logs, screenshots, recordings, credentials and saves private.

Obtain approval before executing a native build or sending game screens to
the model. Only then configure `retroflux.local.toml` from the example.
`paths.content` is the parent of `PICO/`. Use an isolated writable working and
save directory, never the shared cartridge folder for saves. No external BIOS
is expected. Check effective options, controls and output before freezing.

## Reviewed pilot

Pico Frogger ran for 64 model decisions of 30 steps each. At frame 1,020 the
frog has been hit in the bottom traffic lane: green splatter between blue
cars, SPLAT! on screen and one heart left. Fresh seed1 replay matched all
1,920 steps on video, audio and AV. Changing only the comparison scale to 2×
differed at load (frame 0). On the same frozen input with the same five
options, the stock binary first differed in video at frame 73 on two runs.
These are reference checks, not Rust candidate parity.

## Recording a fresh pilot

`presets/standard.json` is the original Pico Frogger generation preset.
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

Seed1 leaves explicit cartridge seeds, calendar reads, z8lua and process RNG
for audio noise unchanged. Require fresh-worker reproducibility. If a cart diverges, retain the
evidence separately and select another or obtain approval for a separately
pinned deterministic reference. Don't silently change the build or channels.

After review, freeze with `mise run lab -- --local retroflux.local.toml suite freeze --trial frogger-01`.
Check independent reference self-replay and a scale-change negative control
before expanding to 25 distinct games. Reference success is not candidate parity.

## Offline handoff

Use the [project workflow](https://github.com/nchapman/retroflux/blob/035e22445964b0643255b467cb9c48778d8dc908/docs/projects.md)
to install approved plans and SHA-256 manifests under `acceptance/` and
private locks, recordings and cartridge links in `.retroflux/gameplay/standard/`.
The installed `standard` suite contains 25 distinct games and 23,728 steps.
All 25 passed inspection, freeze and independent reference self-replay. Use
the original files, including the exact lock and unmodified PNGs. Keep the
Lab lock intact for input provenance. Official results are measured separately.

```sh
mise run check
mise run build:export
mise run doctor:public
mise run lab -- suite list
```
