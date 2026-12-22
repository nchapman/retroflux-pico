# PICO-8 acceptance contract

The [port](PLAN.md) now runs cartridge programs on a resumable Rust VM.
Official PICO-8 0.2.7 is the only correctness oracle. Target **pixel-exact
video, perceptually faithful audio and deterministic execution**. Use
[official observations](docs/official-capture.md) to measure both streams
separately. Exact PCM is a regression standard, not a requirement that every
game produce identical audio on different runs of the desktop player.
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

## Gameplay acceptance

- **Video:** Every reviewed, playable route must match two independent official
  screen sequences at every host step, from power-on through the final input.
  No missing steps or differing pixels. Report any unavailable pin separately
  with the official failure; it is not a match.
- **Exact audio:** Require a strict majority of the full suite (at least 13 of
  25) to match raw PCM from sample zero through the last complete callback.
  Keep the exact probes and every established exact route as regression gates.
  The majority is a floor, not permission to lose an existing match. If two
  official captures disagree, mark exact audio **blocked**, not an SDK failure
  or a pass. Never select a favorable take, trim silence or add a tolerance.
- **Perceptual audio:** For each playable route without an exact match, do a
  bounded listening review before release. Compare the same recorded gameplay
  on the SDK and both official takes. Check note timing, pitch, instruments,
  effects, levels and transitions, especially around the first difference and
  the labeled event. Record the route, step or timestamp, audible differences
  and verdict. If the evidence is inconclusive, say so. Listening never
  upgrades a raw mismatch to an exact match.
- **Functional audio:** Missing or stuck sounds, clicks, dropouts, unintended
  clipping, accumulating drift and broken audio after reset or restore are
  release blockers. Check longer sessions for drift. Require deterministic
  SDK/export replay and restoration even when official captures vary.

Once the exact gates pass, prioritize audible defects and regressions. If the
listening review finds no audible issue, record the remaining numerical gap
and move on. Reopen it for a player-visible problem, a regression or new
repeatable evidence, not just to raise the match percentage.

### Measured baseline (`0b6a0c7`)

All 24 reviewed routes matched over 10,508 host steps. Nineteen matched
exact audio (3,102,948 samples). The other six pins were:

| Pins | Audio result |
| --- | --- |
| Pullfrog | SDK differed at raw sample 21,961 |
| Islander, Omega Enforcer X, Pat Shooter, Pico Tennis | Independent official captures disagreed |
| Birds with Guns | [Original PNG exceeded the capture token limit](docs/official-capture.md#check-a-token-limit-failure-before-adding-a-probe); no reviewed route for either stream |

The five playable audio exceptions still need listening review. This snapshot
establishes visual coverage and majority exact audio, not a listening verdict.

## Evidence for completion

- Check the shared machine through both adapters. Verify that the
  [export metadata](libretro/core-info.toml) requires content and advertises
  save states. Check
  decode → first guest callback → first visible frame on an original fixture
  and the pilot. Exercise cartridge reload, reset and alternating titles.
- Every accepted recording has a watched gameplay event and frame, pinned
  inputs and exact independent visual reference self-replay. Prove the harness can
  catch an intentionally different scale on a disposable comparison.
- Compare all observable frames and PCM samples through the final step of
  each route. Declare capture windows, RGB565 conversion, input phase, clock
  and any diagnostic onset alignment. Report unobserved intervals as missing.
  Test memory, persistence and adapter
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
full gameplay acceptance. Lifecycle checks are additional gates. Report the
revision, recording checksums, separate video and audio counts (matched,
differing and blocked), first differing frame or sample and a replay command.
Never change pins, omit audio, patch a title or replace gameplay with scripted
input to get a pass.
