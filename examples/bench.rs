//! Measure a generated draw callback, not a gameplay workload.
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::{Content, CoreError};
use retroflux_test_host::bench::{self, Inputs};

fn main() -> Result<(), CoreError> {
    if std::env::args_os().len() != 1 {
        return Err("the generated cartridge benchmark takes no arguments".into());
    }
    let inputs = Inputs::Synthetic {
        warmup: 30,
        frames: 600,
    };
    let cart = support::cart(b"function _draw() cls(1) pset(64,64,8) end");
    bench::run::<Core>("draw", Content::Bytes(&cart), inputs)?.print()
}
