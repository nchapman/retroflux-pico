//! Emit the mono PCM from the SDK running the original audio diagnostic.
mod support;

use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "0".into())
        .parse::<u8>()?;
    let cart = match mode {
        0 => include_str!("audio-probe.p8"),
        1..=3 => include_str!("audio-sequence.p8"),
        4 => include_str!("audio-levels.p8"),
        5 => include_str!("audio-startup.p8"),
        _ => return Err("unknown audio probe".into()),
    };
    let (_, source) = cart.split_once("__lua__\n").unwrap();
    let source = if mode == 0 {
        source.to_owned()
    } else {
        format!("mode={mode}\n{source}")
    };
    let png = support::cart(source.as_bytes());
    let mut host = TestHost::<Core>::load(Content::Bytes(&png))?;
    host.run_frames(181)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for sample in host.audio.samples() {
        assert_eq!(sample.left, sample.right);
        out.write_all(&sample.left.to_le_bytes())?;
    }
    Ok(out.flush()?)
}
