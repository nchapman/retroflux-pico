//! Replay one byte of digital P1 input per host step and emit mono s16le PCM.
use native_retroflux_pico::{BUTTONS, Core};
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;
use std::io::{self, Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cart = std::env::args_os().nth(1).ok_or("expected a PNG cart")?;
    let png = std::fs::read(cart)?;
    let mut masks = Vec::new();
    io::stdin().take(3601).read_to_end(&mut masks)?;
    if !(1..=3600).contains(&masks.len()) || masks.iter().any(|&mask| mask >= 64) {
        return Err("expected 1-3600 six-bit P1 masks".into());
    }
    let options = match std::env::args_os().nth(2) {
        Some(arg) if arg == "--paced" => &[("pico_audio_clock", "paced")][..],
        None => &[],
        _ => return Err("expected --paced or no clock flag".into()),
    };
    let mut host = TestHost::<Core>::load_with_options(Content::Bytes(&png), options)?;
    // The capture wrapper consumes mask 1 on the first callback, not
    // during the SDK's initial BIOS step.
    if !options.is_empty() {
        host.run_frames(1)?;
    }
    for mask in masks {
        host.input.push(
            BUTTONS
                .into_iter()
                .enumerate()
                .map(|(bit, button)| ((0, button), i16::from((mask >> bit) & 1)))
                .collect(),
        );
        host.run_frames(1)?;
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    for sample in host.audio.samples() {
        assert_eq!(sample.left, sample.right);
        out.write_all(&sample.left.to_le_bytes())?;
    }
    Ok(out.flush()?)
}
