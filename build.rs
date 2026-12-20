// The default build has an original tiny font. A private build can supply
// console font firmware without giving the guest filesystem capabilities.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(console_font)");
    println!("cargo:rerun-if-env-changed=PICO_FONT");
    if let Some(path) = std::env::var_os("PICO_FONT") {
        assert!(
            std::path::Path::new(&path).is_absolute(),
            "PICO_FONT requires an absolute path"
        );
        println!("cargo:rustc-cfg=console_font");
    }
}
