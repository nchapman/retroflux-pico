//! Generate a tiny original cart for the release packager's libretro smoke test.
mod support;

fn main() -> std::io::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .expect("usage: conformance OUTPUT.p8.png");
    std::fs::write(path, support::cart(b"function _draw() cls(8) end"))
}
