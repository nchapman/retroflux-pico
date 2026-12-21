//! Signal Run must also work without a licensed player or font.
#[path = "../examples/support/signal_run.rs"]
mod fixture;
#[path = "../examples/support/mod.rs"]
mod support;

use native_retroflux_pico::{BUTTONS, Core};
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;

fn press(host: &mut TestHost<Core>, button: usize) {
    host.input.push([((0, BUTTONS[button]), 1)].into());
    host.run_frames(1).unwrap();
    host.input.push(Default::default());
    host.run_frames(1).unwrap();
}

#[test]
fn attract_mode_repeats_video_and_plays_the_pickup_sound() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(fixture::BOOT_DRAWS + 121).unwrap();
    let last = host.video.last_frame().unwrap().data.to_vec();
    let sound = host.audio.samples().to_vec();
    let active = |page: usize| {
        let begin = page * 60 * 735;
        sound[begin..begin + 60 * 735]
            .iter()
            .any(|pair| pair.left != 0)
    };
    assert!(!active(0));
    assert!(active(15), "instrument demonstration");
    assert!(active(16), "two-channel sequence");
    assert!(
        active(fixture::BOOT_DRAWS / 120),
        "autopilot picked up a pulse"
    );
    host.reset().unwrap();
    host.run_frames(fixture::BOOT_DRAWS + 121).unwrap();
    assert_eq!(host.video.last_frame().unwrap().data, last);
    assert_eq!(&host.audio.samples()[sound.len()..], sound);
}

#[test]
fn sweeps_change_pitch_and_arcade_mix_stops_before_flight() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(fixture::BOOT_DRAWS + 16).unwrap();
    let audio = host.audio.samples();
    // Skip the attack and tail; count positive crossings within each half-second cue.
    const RATE: usize = 22_050;
    const PANEL: usize = 2 * RATE;
    let sweep = (fixture::BOOT_DRAWS / 120 - 2) * PANEL;
    let crossings = |cue: usize, offset: usize| {
        let start = sweep + cue * (RATE / 2) + offset;
        audio[start..start + 600]
            .windows(2)
            .filter(|p| p[0].left <= 0 && p[1].left > 0)
            .count()
    };
    assert!(crossings(0, 7200) > crossings(0, 1000) * 2, "rise");
    assert!(crossings(1, 1000) > crossings(1, 7200) * 2, "fall");
    assert!(crossings(2, 3000) > crossings(2, 1200), "siren up");
    assert!(crossings(2, 3000) > crossings(2, 4200), "siren down");
    assert!(crossings(3, 1200) > crossings(3, 9000) * 2, "zap decay");

    let arcade = &audio[sweep + PANEL..];
    let peak = |age: usize| {
        let start = age * RATE / 60;
        arcade[start..start + 1470]
            .iter()
            .map(|p| p.left.unsigned_abs())
            .max()
            .unwrap()
    };
    assert!(peak(20) > peak(12), "noise burst");
    assert!(peak(46) > peak(38), "bounce");
    assert!(
        peak(68) > peak(64) && peak(80) > peak(76),
        "two bell strikes"
    );
    assert!(peak(96) > peak(112), "fade");
    assert!(arcade[PANEL + 735..].iter().all(|p| p.left == 0));
}

#[test]
fn leaving_arcade_during_the_noise_burst_cuts_both_channels() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    press(&mut host, 5); // skip to flight
    press(&mut host, 0); // back to arcade
    host.run_frames(20).unwrap();
    let before = host.audio.samples();
    assert!(before[before.len() - 735..].iter().any(|p| p.left != 0));
    press(&mut host, 5);
    host.run_frames(6).unwrap();
    let after = host.audio.samples();
    assert!(after[after.len() - 1470..].iter().all(|p| p.left == 0));
}

#[test]
fn page_hold_and_navigation_show_both_color_banks() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    press(&mut host, 4);
    press(&mut host, 1);
    let base = host.video.last_frame().unwrap().data.to_vec();
    host.run_frames(125).unwrap();
    assert_eq!(host.video.last_frame().unwrap().data, base);
    press(&mut host, 1);
    let hidden = host.video.last_frame().unwrap();
    for i in 0..16 {
        let offset = ((14 + 25 * (i / 4)) * 128 + 3 + 31 * (i % 4)) * 2;
        assert_ne!(hidden.data[offset..offset + 2], base[offset..offset + 2]);
    }
    press(&mut host, 0);
    assert_eq!(host.video.last_frame().unwrap().data, base);
}

#[test]
fn math_panel_encodes_the_fractional_bits_of_one_third() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    for _ in 0..10 {
        host.input.push([((0, BUTTONS[1]), 1)].into());
        host.input.push(Default::default());
        host.run_frames(2).unwrap();
    }
    let frame = host.video.last_frame().unwrap();
    let bits = frame.data[114 * 256..][..64]
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .fold(0u32, |n, (i, p)| {
            n | (u32::from(u16::from_ne_bytes(*p) == 0xff64) << i)
        });
    assert_eq!(bits, 0x5555);
}

#[test]
fn input_hold_shows_button_edges_until_the_exit_chord() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    for _ in 0..14 {
        host.input.push([((0, BUTTONS[1]), 1)].into());
        host.input.push(Default::default());
        host.run_frames(2).unwrap();
    }
    host.input.push([((0, BUTTONS[4]), 1)].into());
    host.input.push([((0, BUTTONS[0]), 1)].into());
    host.run_frames(2).unwrap();
    let pixel = |host: &TestHost<Core>, x: usize, y: usize| {
        let i = 2 * (y * 128 + x);
        let data = &host.video.last_frame().unwrap().data;
        u16::from_ne_bytes([data[i], data[i + 1]])
    };
    assert_eq!(pixel(&host, 15, 56), 0x0726); // held
    assert_eq!(pixel(&host, 15, 75), 0xff64); // edge
    host.input
        .push([((0, BUTTONS[4]), 1), ((0, BUTTONS[5]), 1)].into());
    host.run_frames(1).unwrap();
    assert_eq!(pixel(&host, 114, 19), 0xff64); // first instrument
}

#[test]
fn up_moves_the_highlight_from_the_middle_to_the_top_lane() {
    let mut host = TestHost::<Core>::load(Content::Bytes(&fixture::signal_run())).unwrap();
    host.run_frames(2).unwrap();
    host.input.push([((0, BUTTONS[5]), 1)].into());
    host.run_frames(1).unwrap();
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
