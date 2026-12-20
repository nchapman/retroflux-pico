//! Emit little-endian RGB565 samples for the official comparison. Sample
//! the start of each 15-draw interval, then every draw in gameplay.
#[path = "support/signal_run.rs"]
mod fixture;
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let png = fixture::signal_run();
    let mut host = TestHost::<Core>::load(Content::Bytes(&png))?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    // The first host step installs the cart; draw 1 follows it.
    host.run_frames(1)?;
    for i in 0..fixture::BOOT_DRAWS + 120 {
        host.run_frames(1)?;
        if i < fixture::BOOT_DRAWS && i % 15 != 0 {
            continue;
        }
        let frame = host.video.last_frame().ok_or("missing frame")?;
        for pair in frame.data.as_chunks::<2>().0 {
            out.write_all(&u16::from_ne_bytes(*pair).to_le_bytes())?;
        }
    }
    Ok(out.flush()?)
}
