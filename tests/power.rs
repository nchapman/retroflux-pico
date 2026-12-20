#[path = "../examples/support/mod.rs"]
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;

#[test]
fn cartridge_load_then_init_then_first_thirty_hz_draw() {
    let png = support::cart(b"function _init() cls(8) end function _draw() pset(1,0,7) end");
    let mut host = TestHost::<Core>::load(Content::Bytes(&png)).unwrap();
    assert_eq!(host.session().av_info().geometry.aspect_ratio, Some(1.0));
    let black = if cfg!(feature = "pico8-027") {
        0
    } else {
        0x21u16
    };
    for (left, right, audio) in [
        (black, black, 735),
        (0xf809, 0xf809, 735),
        (0xf809, 0xff9d, 1470),
    ] {
        host.run_frames(1).unwrap();
        let frame = host.video.last_frame().unwrap();
        assert_eq!((frame.width, frame.height), (128, 128));
        assert_eq!(&frame.data[..2], &left.to_ne_bytes());
        assert_eq!(&frame.data[2..4], &right.to_ne_bytes());
        assert_eq!(host.audio.samples().len(), audio);
    }
}
