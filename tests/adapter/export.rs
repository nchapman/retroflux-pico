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

fn start(
    core: LibretroCore,
    root: &Path,
    png: &[u8],
    options: &[(&str, &str)],
) -> Result<Pair, CoreError> {
    let path = root.join("probe.p8.png");
    fs::write(&path, png)?;
    let dirs = Directories {
        system: root.join("system"),
        save: root.join("save"),
    };
    let native = NativeSession::<Core>::load_with_options(Content::Bytes(png), options)?;
    let options = options
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    Ok(Parity::start(native, |host| {
        core.start_with_options(host, Some(&path), dirs, options)
    })?)
}

fn exercise(core: LibretroCore, root: &Path, witness: &Witness) -> Result<(), CoreError> {
    let mut pair = start(core, root, &witness.png, witness.options)?;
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
            "-p",
            "retroflux-pico-libretro",
            "--target-dir",
        ])
        .arg(&target)
        .status()?;
    assert!(status.success(), "failed to build workspace export");
    let library = target
        .join("release")
        .join(format!("{DLL_PREFIX}retroflux_pico_libretro{DLL_SUFFIX}"));
    let a = Witness::record(1);
    let b = Witness::record(8);
    assert!(a.frames[1].video != b.frames[1].video);
    let paced = Witness::configured(1, &[("pico_audio_clock", "paced")]);
    let open = || {
        #[expect(
            unsafe_code,
            reason = "the pinned loader requires an explicit trust decision"
        )]
        // SAFETY: Only this workspace's SDK export is loaded. Its ABI shim
        // uses synchronous callbacks and clears its session on deinit. Each
        // session closes on this thread before the next initialization.
        unsafe {
            LibretroCore::open_reusable(&library)
        }
    };
    for title in [&a, &a, &b, &a, &paced] {
        exercise(open()?, directory.path(), title)?;
    }

    // The frontend owns this memory independently of the serialized machine.
    let cart = super::support::cart(
        br#"
        cartdata("counter")
        -- Force a compressed checkpoint across independently built adapters.
        local block='abcd'
        for i=1,8 do block=block..block end
        local heap={}
        for i=1,800 do heap[i]=block end
        cls(dget(0)) flip()
        dset(0,#heap[800]/128) flip()
        cls(dget(0)) flip()
        dset(0,1) flip()
        cls(dget(0)) flip()
    "#,
    );
    let mut pair = start(open()?, directory.path(), &cart, &[])?;
    assert_eq!(pair.battery()?, vec![0; 288]);
    for _ in 0..3 {
        pair.step(Frame::default())?;
    }
    let state = pair.checkpoint()?;
    let first = pair.battery()?;
    // Compare the SDK continuation after rejection with an untouched export.
    // The generic ABI loader ends its own session on any rejected restore.
    let mut damaged = state.clone();
    damaged[100] ^= 1;
    assert!(pair.native.unserialize(&damaged).is_err());
    assert!(pair.checkpoint()? == state);
    assert_eq!(pair.battery()?, first);
    let first_video = pair.step(Frame::default())?.video.to_vec();
    pair.step(Frame::default())?;
    let live_video = pair.step(Frame::default())?.video.to_vec();
    assert_ne!(first_video, live_video);
    let live = pair.battery()?;
    assert_ne!(live, first);
    pair.restore(&state)?;
    assert_eq!(pair.battery()?, live);
    assert_eq!(pair.step(Frame::default())?.video, live_video);
    pair.reset(LibretroSession::reset)?;
    assert_eq!(pair.battery()?, live);
    pair.close(LibretroSession::close)?;

    let mut fresh = start(open()?, directory.path(), &cart, &[])?;
    assert_eq!(fresh.battery()?, vec![0; 288]);
    fresh.restore_battery(&first)?;
    fresh.restore(&state)?;
    assert_eq!(fresh.step(Frame::default())?.video, first_video);
    assert_eq!(fresh.battery()?, first);
    fresh.close(LibretroSession::close)?;
    Ok(())
}
