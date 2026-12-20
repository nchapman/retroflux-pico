#[path = "../examples/support/mod.rs"]
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;
use std::{env, fs, path::Path, process::Command};

// Yield after the first write so a restored guest must read the slot again,
// not just present the color already in the checkpoint's framebuffer.
const CART: &[u8] = br#"
    cartdata("shared")
    cls(dget(0)) flip()
    dset(0,8) flip()
    cls(dget(0)) flip()
    dset(0,1) flip()
    cls(dget(0)) flip()
"#;
const EMPTY: u16 = if cfg!(feature = "pico8-027") {
    0
} else {
    0x0021
};
const FIRST: u16 = 0xf809;
const SECOND: u16 = 0x194a;

fn load(source: &[u8]) -> TestHost<Core> {
    TestHost::load(Content::Bytes(&support::cart(source))).unwrap()
}

#[track_caller]
fn expect_color(host: &mut TestHost<Core>, frames: usize, color: u16) {
    host.run_frames(frames).unwrap();
    let frame = host.video.last_frame().unwrap();
    assert_eq!(&frame.data[..2], &color.to_ne_bytes());
}

fn first_write() -> TestHost<Core> {
    let mut host = load(CART);
    expect_color(&mut host, 2, EMPTY);
    let blank = host.save_ram().unwrap();
    host.run_frames(1).unwrap();
    assert_ne!(host.save_ram().unwrap(), blank);
    host
}

#[test]
fn state_only_restore_preserves_live_cartdata() {
    let mut host = first_write();
    let state = host.capture_state().unwrap();
    expect_color(&mut host, 1, FIRST);
    expect_color(&mut host, 2, SECOND);
    let live = host.save_ram().unwrap();

    host.restore_state(&state).unwrap();
    assert_eq!(host.save_ram().unwrap(), live);
    expect_color(&mut host, 1, SECOND);
    assert_eq!(host.save_ram().unwrap(), live);
}

#[test]
fn full_context_branch_recovers_saved_cartdata() {
    let mut host = first_write();
    let state = host.capture_state().unwrap();
    let saved = host.save_ram().unwrap();
    expect_color(&mut host, 3, SECOND);
    let live = host.save_ram().unwrap();
    assert_ne!(live, saved);

    let mut branch = load(CART);
    branch.restore_save_ram(&saved).unwrap();
    branch.restore_state(&state).unwrap();
    expect_color(&mut branch, 1, FIRST);
    assert_eq!(branch.save_ram().unwrap(), saved);
    assert_eq!(host.save_ram().unwrap(), live);
    expect_color(&mut branch, 2, SECOND);
    assert_eq!(branch.save_ram().unwrap(), live);
}

// TestHost exposes save RAM as bytes; the frontend owns the file boundary.
fn boot_from(dir: &Path, source: &[u8], color: u16) -> TestHost<Core> {
    let mut host = load(source);
    match fs::read(dir.join("cart.srm")) {
        Ok(bytes) => host.restore_save_ram(&bytes).unwrap(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("reading save RAM: {e}"),
    }
    expect_color(&mut host, 2, color);
    host
}

struct SaveDir(std::path::PathBuf);

impl Drop for SaveDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cartdata_survives_process_restart_and_is_isolated() {
    const READER: &str = "RETROFLUX_PICO_TEST_READER_DIR";
    if let Some(dir) = env::var_os(READER) {
        let dir = Path::new(&dir);
        let mut host = boot_from(dir, CART, FIRST);
        expect_color(&mut host, 4, SECOND);
        fs::write(dir.join("cart.srm"), host.save_ram().unwrap()).unwrap();
        return;
    }

    let dir = env::temp_dir().join(format!("retroflux-pico-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let saves = SaveDir(dir);
    let dir = &saves.0;
    fs::write(dir.join("cart.srm"), first_write().save_ram().unwrap()).unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "cartdata_survives_process_restart_and_is_isolated",
        ])
        .env(READER, dir)
        .status()
        .unwrap();
    assert!(status.success());
    // The second value also proves the child test actually ran.
    boot_from(dir, CART, SECOND);
    // Deliberately supply the same file and cartdata name to a different title.
    let other = [b"local other=1\n".as_slice(), CART].concat();
    boot_from(dir, &other, EMPTY);
    let fresh = dir.join("fresh");
    fs::create_dir(&fresh).unwrap();
    boot_from(&fresh, CART, EMPTY);
}
