//! Signal Run must also work without a licensed player or font.
#[path = "../examples/support/signal_run.rs"]
mod fixture;
#[path = "../examples/support/mod.rs"]
mod support;

use native_retroflux_pico::{BUTTONS, Core};
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;

#[test]
fn attract_mode_repeats_video_and_plays_the_pickup_sound() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(121).unwrap();
    let last = host.video.last_frame().unwrap().data.to_vec();
    let sound = host.audio.samples().to_vec();
    assert!(sound.iter().any(|pair| pair.left != 0));
    host.reset().unwrap();
    host.run_frames(121).unwrap();
    assert_eq!(host.video.last_frame().unwrap().data, last);
    assert_eq!(&host.audio.samples()[sound.len()..], sound);
}

#[test]
fn up_moves_the_highlight_from_the_middle_to_the_top_lane() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    let lanes = |host: &TestHost<Core>| {
        let frame = host.video.last_frame().unwrap();
        [16usize, 34].map(|y| frame.data[256 * y..256 * y + 2].to_vec())
    };
    let [top, middle] = lanes(&host);
    assert_ne!(top, middle);
    host.input.push([((0, BUTTONS[2]), 1)].into());
    host.run_frames(1).unwrap();
    assert_eq!(lanes(&host), [middle, top]);
}
