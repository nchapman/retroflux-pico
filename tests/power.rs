#[path = "../examples/support/mod.rs"]
mod support;
use native_retroflux_pico::Core;
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;

#[test]
fn music_fade_out_releases_on_the_next_elapsed_step() {
    for (step, ms) in [(18, 10), (13, 50)] {
        let png = support::cart(
            format!(
                "
        poke(0x3100,0,65,66,67)
        poke(0x3200,225,14)
        poke(0x3241,200)
        music(0)
        n=0
        function _update60()
            n+=1
            if n=={step} then music(-1,{ms}) end
        end
        function _draw() end"
            )
            .as_bytes(),
        );
        let mut host = TestHost::<Core>::load_with_options(
            Content::Bytes(&png),
            &[("pico_audio_clock", "paced")],
        )
        .unwrap();
        host.run_frames(1 + 30).unwrap();
        let samples = host.audio.samples();
        assert_eq!(samples.len(), 10980);
        if step == 13 {
            assert_eq!(
                [0, 1, 32, 63, 64].map(|i| samples[4392 + i].left),
                [8062, 7936, -4031, 125, 0]
            );
            assert!(samples[4392 + 64..].iter().all(|sample| sample.left == 0));
            continue;
        }
        assert_eq!(
            [0, 1, 32, 63, 64].map(|i| samples[4392 + i].left),
            [8062, 8062, -8062, 8062, 8062]
        );
        assert_eq!(
            [0, 1, 32, 63, 64].map(|i| samples[6588 + i].left),
            [-8062, -7936, -4031, 125, 0]
        );
        assert!(samples[6588 + 64..].iter().all(|sample| sample.left == 0));
    }
}

#[test]
fn music_fade_in_scales_noise_before_crossfading_ticks() {
    let png = support::cart(
        b"
        poke(0x3100,0,65,66,67)
        poke(0x3200,143,3)
        poke(0x3241,100)
        music(0,5000)
        function _update60() end
        function _draw() end",
    );
    let mut host =
        TestHost::<Core>::load_with_options(Content::Bytes(&png), &[("pico_audio_clock", "paced")])
            .unwrap();
    host.run_frames(1 + 12).unwrap();
    let samples = host.audio.samples();
    assert_eq!(
        [
            1, 10, 11, 18, 64, 183, 184, 185, 2195, 2196, 2197, 2259, 2260
        ]
        .map(|i| samples[i].left),
        [0, 0, 1, 5, 21, 13, 9, 9, -12, -18, -18, 35, 30]
    );
}

#[test]
fn music_fade_in_counts_steps_before_the_desktop_callback() {
    for (start, speed) in [(5, 200), (6, 200), (6, 2)] {
        let png = support::cart(
            format!(
                "
            poke(0x3100,0,65,66,67)
            poke(0x3200,225,14)
            poke(0x3241,{speed})
            n=0
            function _update60()
                n+=1
                if n=={start} then music(0,10) end
            end
            function _draw() end"
            )
            .as_bytes(),
        );
        let mut host = TestHost::<Core>::load_with_options(
            Content::Bytes(&png),
            &[("pico_audio_clock", "paced")],
        )
        .unwrap();
        host.run_frames(1 + 12).unwrap();
        let samples = host.audio.samples();
        assert_eq!(samples.len(), 4392);
        if speed == 2 {
            // The short note ended while the fade was still silent.
            assert!(samples.iter().all(|sample| sample.left == 0));
            continue;
        }
        let first = (start - 5) * 2196;
        assert_eq!(
            samples.iter().position(|sample| sample.left != 0),
            Some(first + 1)
        );
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|i| samples[first + i].left),
            [0, -125, -251, -377, -503, -629]
        );
    }
}

#[test]
fn paced_audio_applies_commands_before_the_next_desktop_buffer() {
    let png = support::cart(
        b"
        n=0
        function _init()
            poke(0x3200,225,14)
            poke(0x3241,2)
        end
        function _update60()
            n+=1
            if n%6==3 then sfx(0,1) end
        end
        function _draw() cls(1) end",
    );
    let mut host =
        TestHost::<Core>::load_with_options(Content::Bytes(&png), &[("pico_audio_clock", "paced")])
            .unwrap();
    host.run_frames(6).unwrap();
    assert!(host.audio.samples().is_empty());
    host.run_frames(7).unwrap();
    let samples = host.audio.samples();
    assert_eq!(samples.len(), 4392);
    let attacks: Vec<_> = samples
        .windows(2)
        .enumerate()
        .filter_map(|(i, p)| (p[0].left == 0 && p[1].left != 0).then_some(i + 1))
        .collect();
    // The official desktop capture starts each attack at zero gain.
    assert_eq!(samples[0].left, 0);
    assert_eq!(attacks, [1, 2197]);
}

#[test]
fn paced_audio_includes_the_catch_up_update_after_a_missed_sixty_hz_draw() {
    let png = support::cart(
        b"
        poke(0x3200,225,14)
        poke(0x3241,2)
        n=0
        function _update60()
            n+=1
            if n==7 then sfx(0,1) end
        end
        function _draw()
            if n==5 then for i=1,100 do cls(i) end end
        end",
    );
    let mut host =
        TestHost::<Core>::load_with_options(Content::Bytes(&png), &[("pico_audio_clock", "paced")])
            .unwrap();
    host.run_frames(1 + 12).unwrap();
    let samples = host.audio.samples();
    assert_eq!(samples.len(), 4392);
    assert_eq!(
        [0, 1, 2, 3, 4, 5].map(|i| samples[i].left),
        [0, -125, -251, -377, -503, -629]
    );
    assert!(samples[2196..].iter().all(|sample| sample.left == 0));
}

#[test]
fn paced_audio_waits_for_the_thirty_hz_update_when_due_between_steps() {
    // Buffer 41 is due after 245 host steps, halfway through update 123.
    let png = support::cart(
        b"
        n=0
        function _init()
            poke(0x3200,225,14)
            poke(0x3241,2)
        end
        function _update()
            n+=1
            if n==123 then sfx(0,1) end
        end
        function _draw() end",
    );
    let mut host =
        TestHost::<Core>::load_with_options(Content::Bytes(&png), &[("pico_audio_clock", "paced")])
            .unwrap();
    host.run_frames(1 + 245).unwrap();
    assert_eq!(host.audio.samples().len(), 87840);
    let checkpoint = host.capture_state().unwrap();
    host.run_frames(1).unwrap();
    let samples = host.audio.samples();
    assert_eq!(samples.len(), 90036);
    assert_eq!(
        [87840, 87841, 87842, 87843, 87844, 87845].map(|i| samples[i].left),
        [0, -125, -251, -377, -503, -629]
    );
    let mut branch =
        TestHost::<Core>::load_with_options(Content::Bytes(&png), &[("pico_audio_clock", "paced")])
            .unwrap();
    branch.restore_state(&checkpoint).unwrap();
    branch.run_frames(1).unwrap();
    assert_eq!(branch.audio.samples(), &samples[87840..]);
}

#[test]
fn cartridge_load_then_init_then_first_thirty_hz_draw() {
    let png = support::cart(b"function _init() cls(8) end function _draw() pset(1,0,7) end");
    let mut host = TestHost::<Core>::load(Content::Bytes(&png)).unwrap();
    assert_eq!(host.session().av_info().geometry.aspect_ratio, Some(1.0));
    let black = 0u16;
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
