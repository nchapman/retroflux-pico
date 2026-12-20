//! Emit the mono PCM from the SDK running the original audio diagnostic.
mod support;

use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (_, source) = include_str!("audio-probe.p8")
        .split_once("__lua__\n")
        .unwrap();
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
