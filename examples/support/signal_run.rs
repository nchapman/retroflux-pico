pub const BOOT_DRAWS: usize = 18 * 120;

// The standalone cart generates all graphics and audio in Lua, so the
// SDK fixture needs only the Lua section, not a text cartridge decoder.
pub fn signal_run() -> Vec<u8> {
    let source = include_str!("../signal-run.p8")
        .split_once("__lua__\n")
        .unwrap()
        .1;
    assert!(source.len() < 0x8000 - 0x4300 && !source.contains("\n__"));
    super::support::cart(source.as_bytes())
}
