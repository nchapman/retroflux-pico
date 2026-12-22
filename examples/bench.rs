//! Measure generated draw and mixer callbacks, not gameplay.
#[path = "support/mixer.rs"]
mod mixer;
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::{Content, CoreError};
use retroflux_test_host::bench::{self, Inputs};
use std::fmt::Write;

const DRAW: &str = "function _draw() cls(1) pset(64,64,8) end";

fn sound_cart(case: mixer::Case) -> Vec<u8> {
    let mut source = String::new();
    if case.music {
        source.push_str("music(0)\n");
    }
    for (channel, id) in case.effects.iter().enumerate() {
        writeln!(source, "sfx({id},{channel})").unwrap();
    }
    source.push_str(DRAW);
    support::cart_with_rom(source.as_bytes(), &mixer::ram()[..0x4300])
}

fn main() -> Result<(), CoreError> {
    if std::env::args_os().len() != 1 {
        return Err("the generated cartridge benchmark takes no arguments".into());
    }
    let inputs = Inputs::Synthetic {
        warmup: 30,
        frames: 600,
    };
    let cart = support::cart(DRAW.as_bytes());
    bench::run::<Core>("draw", Content::Bytes(&cart), inputs)?.print()?;
    for case in mixer::CASES {
        let cart = sound_cart(case);
        let name = format!("draw-{}", case.name);
        bench::run::<Core>(&name, Content::Bytes(&cart), inputs)?.print()?;
    }
    Ok(())
}

#[cfg(feature = "profile")]
#[test]
fn active_mixer_work_after_warmup() {
    use native_retroflux_pico::profile;
    use retroflux_test_host::TestHost;
    for case in mixer::CASES {
        let cart = sound_cart(case);
        let mut host = TestHost::<Core>::load(Content::Bytes(&cart)).unwrap();
        host.run_frames(30).unwrap();
        let offset = host.audio.samples().len();
        profile::take();
        host.run_frames(600).unwrap();
        let counts: std::collections::BTreeMap<_, _> = profile::take().into_iter().collect();
        let samples = &host.audio.samples()[offset..];
        assert_eq!(samples.len(), 300 * 735);
        assert!(
            samples
                .as_chunks::<735>()
                .0
                .iter()
                .all(|block| block.iter().any(|p| p.left != block[0].left)),
            "{}",
            case.name
        );
        let pairs = samples.len() as u64;
        assert_eq!(
            counts["audio.sfx_samples"],
            pairs * case.effects.len() as u64,
            "{}",
            case.name
        );
        assert_eq!(
            counts["audio.music_samples"],
            pairs * 4 * u64::from(case.music),
            "{}",
            case.name
        );
    }
}
