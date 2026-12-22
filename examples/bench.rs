//! Measure generated draw and four-channel SFX callbacks, not gameplay.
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
    bench::run::<Core>("draw", Content::Bytes(&cart), inputs)?.print()?;
    let sound = support::cart(
        b"for i=0,3 do
            local a=0x3200+i*68
            poke(a,225+i,14)
            poke(a+65,8,0,1)
            sfx(i,i)
          end
          function _draw() cls(1) pset(64,64,8) end",
    );
    bench::run::<Core>("draw-sfx", Content::Bytes(&sound), inputs)?.print()
}
