//! Emit 120 consecutive guest draws as little-endian RGB565 for the
//! optional official comparison. The first host step installs the cart.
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
    host.run_frames(1)?;
    for _ in 0..120 {
        host.run_frames(1)?;
        let frame = host.video.last_frame().ok_or("missing frame")?;
        for pair in frame.data.as_chunks::<2>().0 {
            out.write_all(&u16::from_ne_bytes(*pair).to_le_bytes())?;
        }
    }
    Ok(out.flush()?)
}
