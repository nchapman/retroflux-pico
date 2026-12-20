# PICO-8 acceptance contract

**Candidate still synthetic.** All 25 reviewed games (23,728 steps) passed
independent FAKE-08 seed1 self-replay. The [pilot](suites/gameplay/README.md#reviewed-pilot)
also detected a deliberate geometry change. Use the frozen inputs for the
[port](PLAN.md); no model session is needed.

## Scope

25 distinct single-cartridge `.p8.png` games, cold load, clean storage,
standard digital P1, 1× video and no crop. Include 30 and 60 Hz programs,
platforming, action, puzzles and music where repeatable. Defer multi-cart
loads, external files, networking, mouse and alternate display modes. Never
count a title screen, demo, second route or synthetic fixture as another game.

## Evidence for completion

- The same Rust machine runs real cartridge code in both adapters. Replace
  the synthetic content declaration, controls, benchmark and metadata. Check
  decode → first guest callback → first visible frame on an original fixture
  and the pilot. Exercise cartridge reload, reset and alternating titles.
- Every accepted recording has a watched gameplay event and frame, pinned
  inputs and exact independent reference self-replay. Prove the harness can
  catch an intentionally different scale on a disposable comparison.
- Match `video,audio,av` from load through the last step of every frozen
  route. Upstream's libretro memory callbacks return no regions. Test memory
  and persistent data directly; don't infer correctness from absent channels.
- Prove native/export parity and cross-restore. Repeatedly branch from the
  same state at load, on both frame phases, during sound and after a yield.
  Require identical observable output and subsequent state to uninterrupted
  execution. Reject malformed and wrong-cart snapshots without mutation.
- Verify a real `cartdata` write survives a fresh process, state-only restore
  preserves live data and full-context branches recover saved data. Check
  that another title or fresh isolated directory cannot see that write.

Run `mise run check`, `mise run build:export`, `mise run doctor:public`,
`mise run doctor` and `mise run verify` with the installed suites. Lifecycle
checks are additional gates. Report revisions, lock digests, passing,
differing and blocked counts, first differing frame/channel and a replay
command. Missing coverage blocks completion. Never change pins, omit audio,
patch a title or replace gameplay with scripted input to get a pass.
