use super::{BRANCHES, Core, Frame, STEPS, Witness, input};
use retroflux_compare::{Channel, capture::Capture, difference, parity::Parity};
use retroflux_core::SaveState;
use retroflux_libretro::{Directories, LibretroCore, LibretroSession};
use retroflux_sdk::{Content, CoreError, NativeSession};
use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::Path,
    process::Command,
};

type Pair = Parity<Core, LibretroSession>;

fn check_state(pair: &mut Pair, witness: &Witness, step: usize) -> Result<(), CoreError> {
    let actual = pair.checkpoint()?;
    let expected = &witness.states[step];
    if actual != *expected {
        let offset = actual
            .iter()
            .zip(expected)
            .take_while(|(a, b)| a == b)
            .count();
        panic!("step {step}: state differs from uninterrupted SDK at byte {offset:#x}");
    }
    Ok(())
}

fn replay(pair: &mut Pair, witness: &Witness, start: usize) -> Result<(), CoreError> {
    check_state(pair, witness, start)?;
    for step in start + 1..=STEPS {
        let output = pair.step(input(step))?;
        let expected = &witness.frames[step - 1];
        for (channel, left, right) in [
            (Channel::Video, expected.video.as_slice(), output.video),
            (Channel::Audio, &expected.audio, output.audio),
            (Channel::Av, &expected.av, output.av.unwrap()),
        ] {
            if let Some(diff) = difference(channel, left, right) {
                panic!("from {start}, step {step}, {channel:?}: {}", diff.detail);
            }
        }
        check_state(pair, witness, step)?;
    }
    Ok(())
}

fn exercise(core: LibretroCore, root: &Path, witness: &Witness) -> Result<(), CoreError> {
    let path = root.join("probe.p8.png");
    fs::write(&path, &witness.png)?;
    let dirs = Directories {
        system: root.join("system"),
        save: root.join("save"),
    };
    let native =
        NativeSession::<Core>::load_with_options(Content::Bytes(&witness.png), witness.options)?;
    let options = witness
        .options
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let mut pair = Parity::start(native, |host| {
        core.start_with_options(host, Some(&path), dirs, options)
    })?;
    replay(&mut pair, witness, 0)?;
    for _ in 0..2 {
        pair.reset(LibretroSession::reset)?;
        replay(&mut pair, witness, 0)?;
    }
    for start in BRANCHES {
        // Restore SDK bytes through the ABI, then take an actual retro_serialize
        // image back to the SDK. Both continuations begin from the same point.
        pair.restore(&witness.states[start])?;
        let export = pair
            .export
            .capture_state(&mut Capture::default().host(&mut Frame::default()))?;
        replay(&mut pair, witness, start)?;
        pair.restore(&export)?;
        replay(&mut pair, witness, start)?;
    }
    pair.close(LibretroSession::close)?;
    Ok(())
}

#[test]
#[ignore = "builds and executes the trusted workspace libretro export"]
fn real_export_matches_sdk_across_branches_resets_and_reloads() -> Result<(), CoreError> {
    // A private target directory rules out loading a stale or unrelated binary.
    let directory = tempfile::tempdir()?;
    let target = directory.path().join("target");
    let status = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "build",
            "--release",
            "--locked",
            "--no-default-features",
            "-p",
            "retroflux-pico-libretro",
            "--target-dir",
        ])
        .arg(&target)
        .args(cfg!(feature = "pico8-027").then_some("--features=pico8-027"))
        .status()?;
    assert!(status.success(), "failed to build workspace export");
    let library = target
        .join("release")
        .join(format!("{DLL_PREFIX}retroflux_pico_libretro{DLL_SUFFIX}"));
    let a = Witness::record(1);
    let b = Witness::record(8);
    assert!(a.frames[1].video != b.frames[1].video);
    let paced = cfg!(feature = "pico8-027")
        .then(|| Witness::configured(1, &[("pico_audio_clock", "paced")]));
    for title in [&a, &a, &b, &a].into_iter().chain(paced.as_ref()) {
        #[expect(
            unsafe_code,
            reason = "the pinned loader requires an explicit trust decision"
        )]
        // SAFETY: Only this workspace's SDK export is loaded. Its ABI shim
        // uses synchronous callbacks and clears its session on deinit. Each
        // session closes on this thread before the next initialization.
        let core = unsafe { LibretroCore::open_reusable(&library) }?;
        exercise(core, directory.path(), title)?;
    }
    Ok(())
}
