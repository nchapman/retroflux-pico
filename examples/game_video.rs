//! Replay one six-bit P1 mask per 60 Hz step; emit full RGB565LE frames.
#[cfg(test)]
mod support;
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
    replay(&png, &masks, io::BufWriter::new(io::stdout().lock()))
}

fn replay(
    png: &[u8],
    masks: &[u8],
    mut out: impl Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut host = TestHost::<Core>::load(Content::Bytes(png))?;
    // BIOS installation consumes neither input nor an observation.
    host.run_frames(1)?;
    for &mask in masks {
        host.input.push(
            BUTTONS
                .into_iter()
                .enumerate()
                .map(|(bit, button)| ((0, button), i16::from((mask >> bit) & 1)))
                .collect(),
        );
        host.run_frames(1)?;
        let frame = host.video.last_frame().ok_or("missing frame")?;
        if frame.data.len() != 128 * 128 * 2 {
            return Err("expected a full 128x128 RGB565 frame".into());
        }
        for pair in frame.data.as_chunks::<2>().0 {
            out.write_all(&u16::from_ne_bytes(*pair).to_le_bytes())?;
        }
    }
    Ok(out.flush()?)
}

#[test]
fn first_input_follows_bios_and_slow_draws_end_each_pair() {
    for (callback, stride) in [("_update60", 1), ("_update", 2)] {
        let source = format!(
            "function {callback}() ink=btn(5) and 10 or 5 end\nfunction _draw() cls(ink) end\n"
        );
        let mut video = Vec::new();
        let mut input = vec![32; stride];
        input.resize(2 * stride, 0);
        replay(&support::cart(source.as_bytes()), &input, &mut video).unwrap();
        let interval = stride * 128 * 128 * 2;
        assert_eq!(video.len(), 2 * interval);
        for (pair, ink) in video.chunks_exact(interval).zip([0xff64_u16, 0x5aa9]) {
            assert_eq!(&pair[interval - 2..], &ink.to_le_bytes());
        }
    }
}
