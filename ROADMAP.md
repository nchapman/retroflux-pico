# PICO-8 acceptance contract

The [port](PLAN.md) now runs cartridge programs on a resumable Rust VM.
Official PICO-8 0.2.7 is the only correctness oracle. The next milestone
is exact video and audio across 25 games using [official observations](docs/official-capture.md).
Reuse the [frozen gameplay inputs](suites/gameplay/README.md). No model
session is needed. A reference self-match is not candidate parity.

Record the font configuration with each comparison. The public fallback
can change text pixels; use the [private build option](README.md#build-and-test)
when authorized. Keep comparisons exact even when a difference is expected.
Track missing language and console calls, rendering and audio differences
with small original regression fixtures before rerunning affected routes.

## Scope

25 distinct single-cartridge `.p8.png` games, cold load, clean storage,
standard digital P1, 1× video and no crop. Include 30 and 60 Hz programs,
platforming, action, puzzles and music where repeatable. Defer multi-cart
loads, external files, networking, mouse and alternate display modes. Never
count a title screen, demo, second route or synthetic fixture as another game.

## Evidence for completion

- Check the shared machine through both adapters. Align the starter export
  metadata with cartridge and save-state requirements. Check
  decode → first guest callback → first visible frame on an original fixture
  and the pilot. Exercise cartridge reload, reset and alternating titles.
- Every accepted recording has a watched gameplay event and frame, pinned
  inputs and exact independent reference self-replay. Prove the harness can
  catch an intentionally different scale on a disposable comparison.
- Compare all observable frames and PCM samples through the final step of
  each route. Declare capture windows, RGB565 conversion, input phase, clock
  and any single onset alignment. Report unobserved intervals as missing.
  Require repeatable official output. Test memory, persistence and adapter
  AV metadata independently; do not infer them from video or sound.
- Prove native/export parity and cross-restore. Repeatedly branch from the
  same state at load, on both frame phases, during sound and after a yield.
  Require identical observable output and subsequent state to uninterrupted
  execution. Reject malformed and wrong-cart snapshots without mutation.
- Verify a real `cartdata` write survives a fresh process, state-only restore
  preserves live data and full-context branches recover saved data. Check
  that another title or fresh isolated directory cannot see that write.

Run `mise run check`, `mise run build:export`, `mise run doctor` and
`mise run verify`. The automated official baseline covers Signal Run,
six PCM probes and two seconds of Pico Frogger audio. Passing it is not
full gameplay acceptance. Lifecycle checks are additional gates. Report revisions, recording checksums, passing,
differing and blocked counts, first differing frame/channel and a replay
command. Missing coverage blocks completion. Never change pins, omit audio,
patch a title or replace gameplay with scripted input to get a pass.
