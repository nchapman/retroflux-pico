# PICO-8

Official PICO-8 0.2.7 is the sole correctness oracle. Use observable behavior
from a licensed desktop app, not its internals. Keep one Rust machine behind
the SDK and libretro export. See [PLAN.md](PLAN.md) for architecture and [ROADMAP.md](ROADMAP.md) for acceptance scope.

## Commands

- `mise run check` runs public, ROM-free checks.
- Follow [official capture](docs/official-capture.md) for private setup.
  `mise run doctor` checks the player, font configuration and input pins.
  `mise run verify` runs the measured official baseline, not every game.
- Reuse [frozen gameplay inputs](suites/gameplay/README.md). Lab reads
  recordings; replay needs no AI.

## Conventions

- Check independent official captures for repeatability. Find the first
  difference, add a failing test with an original fixture, fix the shared
  machine and replay. Never special-case a title, weaken comparisons or
  change pins to turn a difference into a pass.
- Report player revision, input digest, matched/differing/blocked counts,
  first mismatch and replay command. Missing or unstable evidence is blocked.
  Check native/export parity, reset, state and save behavior separately.
- For new gameplay recordings use the approved model playtester only. Stop
  if unavailable. Watch and label a pilot before batching; never substitute
  scripted controls or the offline default for gameplay.

## Boundaries

- Observe only: no inspection of the official executable or process memory.
  Retain upstream attribution and file-specific licenses; don't copy code.
- Keep ROMs, saves, captures, fonts, binaries, private paths, endpoints and
  credentials out of Git. Only run trusted software and authorized carts.
