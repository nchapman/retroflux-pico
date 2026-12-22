use super::Audio;

mod mixer_bench;

const ONE: i32 = 1 << 16;
const SOUND: usize = 0x3200;
const SONG: usize = 0x3100;

fn square() -> Vec<u8> {
    let mut ram = vec![0; 65536];
    ram[SOUND..SOUND + 2].copy_from_slice(&[33 | (3 << 6), 14]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[8, 0, 1]);
    ram
}

fn stat(audio: &mut Audio, ram: &[u8], code: i32) -> i32 {
    let read = |audio: &mut Audio, id| audio.call(ram, "stat", &[id * ONE]).unwrap()[0];
    let result = read(audio, code);
    assert_eq!(read(audio, code + 30), result);
    result / ONE
}

#[test]
fn desktop_sfx_starts_with_channel_zero_phase_until_used() {
    for (channel, wave, key, expected) in [
        (0, 0, 33, [168, 377, -3683, -4352, 4906, 10440, -12523]),
        (0, 0, 0, [151, 309, 5583, 5884, 10513, 3446, 11396]),
        (0, 0, 63, [241, 255, -821, 2101, 8623, -2559, 3252]),
        (0, 7, 33, [168, 377, -3647, -4314, 5137, 10076, -12273]),
        (1, 0, 33, [-231, -423, 6264, 6065, 1701, -15206, 5916]),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[key | (wave << 6), 14 | (wave >> 2)]);
        let mut audio = Audio::default();
        audio.desktop_start();
        for _ in 0..4 {
            audio.render(&ram);
        }
        audio.call(&ram, "sfx", &[0, channel * ONE]);
        let mut pcm = [[0; 2]; 736];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(pcm[0], [0, 0]);
        assert_eq!(
            [0, 1, 24, 25, 63, 100, 734].map(|i| pcm[i + 1][0]),
            expected
        );
    }
}

#[test]
fn restoring_before_the_first_render_preserves_desktop_startup() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[33, 14]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, 0]);
    let mut restored: Audio = serde_json::from_slice(&serde_json::to_vec(&audio).unwrap()).unwrap();
    let mut paced = [[0; 2]; 2196];
    restored.clone().render_into(&ram, &mut paced);
    assert_eq!(paced[1], [-231; 2]);
    assert_eq!(restored.render(&ram)[1], [168; 2]);
}

#[test]
fn paced_sfx_starts_at_zero_even_after_idle_callbacks() {
    // With the paced disk driver, attacks on updates 1 and 61 matched.
    for idle in [0, 10] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[33, 14]);
        ram[SOUND + 67] = 0;
        let mut audio = Audio::default();
        audio.desktop_start();
        let mut pcm = [[0; 2]; 2196];
        for _ in 0..idle {
            audio.render_into(&ram, &mut pcm);
        }
        audio.call(&ram, "sfx", &[0, 0]);
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 2, 5, 25, 64, 100, 734, 1464].map(|i| pcm[i][0]),
            [-231, -423, -757, 6264, 1701, -15761, 7203, -3425]
        );
    }
}

#[test]
fn desktop_music_starts_both_channel_zero_oscillators_at_zero() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[0, 65, 194, 67]);
    ram[SOUND..SOUND + 2].copy_from_slice(&[33 | 192, 15]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 736];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(pcm[0], [0, 0]);
    assert_eq!(
        [0, 1, 24, 25, 63, 100, 734].map(|i| pcm[i + 1][0]),
        [-231, -423, 6228, 6104, 1470, -15456, 8569]
    );
}

#[test]
fn official_completed_sfx_retains_phase_through_idle() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[33, 14]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 0]);
    let mut audio = Audio::default();
    audio.call(&ram, "sfx", &[0, ONE]);
    audio.render(&ram);
    audio.render(&ram);
    audio.call(&ram, "sfx", &[0, ONE]);
    let pcm = audio.render(&ram);
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 6].map(|i| pcm[i][0]),
        [-197, -435, -713, -984, -1130, -1235, -1301]
    );
}

#[test]
fn desktop_phaser_after_a_finished_noise_burst() {
    // Signal Run's hiss and bounce on channel 1, without the fading organ.
    let mut ram = vec![0; 65536];
    for i in 0..4 {
        let note = SOUND + i * 2;
        ram[note] = 128 + 30 - 6 * i as u8;
        ram[note + 1] = 0x50 | (13 - 2 * i as u8);
        ram[note + 68] = 192 + 36 + 12 * (i % 2) as u8;
        ram[note + 69] = 0x30 | (13 - 2 * i as u8);
    }
    ram[SOUND + 65] = 5;
    ram[SOUND + 68 + 65] = 4;
    let mut audio = Audio::default();
    audio.desktop_start();
    let mut pcm = [[0; 2]; 2196];
    audio.call(&ram, "sfx", &[0, ONE]);
    for _ in 0..4 {
        audio.render_into(&ram, &mut pcm);
    }
    audio.call(&ram, "sfx", &[ONE, ONE]);
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1, 2, 20, 64, 81, 183, 366, 731].map(|i| pcm[i][0]),
        [55, 97, -1379, -3453, 5178, -5769, -1124, 4705]
    );
}

#[test]
fn desktop_phaser_immediately_after_noise_uses_the_last_tick() {
    let mut ram = vec![0; 65536];
    // Same channel, no idle release: noise at key 33, then a phaser drop.
    ram[SOUND..SOUND + 4].copy_from_slice(&[128 + 33, 13, 192 + 36, 0x3d]);
    ram[SOUND + 65] = 4;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, ONE]);
    let mut pcm = [[0; 2]; 2196];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1, 2, 20, 64, 81, 183, 366, 731].map(|i| pcm[4 * 183 + i][0]),
        [-8495, -13710, 2210, -1184, 6603, -6888, 2004, 7972]
    );
}

#[test]
fn desktop_restarted_phaser_keeps_both_release_phases() {
    let mut ram = square();
    ram[SOUND + 1] = 15;
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[2, 0, 0]);
    let mut audio = Audio::default();
    audio.desktop_start();
    let mut pcm = [[0; 2]; 2196];
    for _ in 0..2 {
        audio.call(&ram, "sfx", &[0, ONE]);
        audio.render_into(&ram, &mut pcm);
    }
    assert_eq!(
        [0, 1, 2, 3, 63, 64, 182, 365, 429].map(|i| pcm[i][0]),
        [0, 180, 319, 419, -3456, -4794, -5095, -3895, -159]
    );
}

#[test]
fn official_low_header_bit_preserves_unfiltered_instruments() {
    // Two otherwise identical instrument-probe recordings matched in full.
    let render = |header| {
        let mut ram = square();
        ram[SOUND + 64] = header;
        ram[SOUND + 67] = 0;
        for i in 0..32 {
            let wave = (i / 4) as u8;
            ram[SOUND + i * 2] = 33 | (wave << 6);
            ram[SOUND + i * 2 + 1] = (wave >> 2) | if i % 4 == 3 { 0 } else { 14 };
        }
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        (0..64)
            .flat_map(|_| audio.render(&ram))
            .take(46848)
            .collect::<Vec<_>>()
    };
    let plain = render(0);
    let flagged = render(1);
    assert_eq!(plain.iter().zip(flagged).position(|(&a, b)| a != b), None);
}

#[test]
fn official_plain_notes_match_attack_pitch_and_release() {
    // Fresh channel, key 33, speed 8, three notes then a rest. Samples
    // relative to the first nonzero sample of a 0.2.7 audio_rec WAV.
    for (instrument, expected) in [
        (
            6,
            [
                41, -193, -3937, -3839, -5145, -5145, -10080, 27, -16485, -9922, -157, 0,
            ],
        ),
        (
            7,
            [
                -231, -423, 6228, 6104, 1470, 2752, -15456, 8569, 4625, 3288, -115, 0,
            ],
        ),
        (
            0,
            [
                -231, -423, 6264, 6065, 1701, 2987, -15206, 5916, 10276, 8847, -97, 0,
            ],
        ),
        (
            1,
            [
                -240, -457, 878, 1212, -5938, -5203, -15600, 8135, 5646, 6281, 235, 0,
            ],
        ),
        (
            5,
            [
                -141, -228, -4151, -3936, 8484, 6768, -9524, -1675, -5551, -4338, -31, 0,
            ],
        ),
        (
            2,
            [
                -161, -309, -11, 161, -4809, -4379, -10444, 3402, 1950, 2340, 116, 0,
            ],
        ),
        (
            3,
            [
                -125, -251, -3149, 3275, -8062, -8062, -8062, 8062, 8062, 7936, 125, 0,
            ],
        ),
        (
            4,
            [
                -125, -251, -3149, -3275, -8062, -8062, -8062, -8062, -8062, -7936, 125, 0,
            ],
        ),
    ] {
        let mut ram = square();
        ram[SOUND + 67] = 0;
        for i in 0..3 {
            ram[SOUND + 2 * i] = 33 | (instrument << 6);
            ram[SOUND + 2 * i + 1] = 14 | (instrument >> 2);
        }
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        let pcm: Vec<_> = (0..7).flat_map(|_| audio.render(&ram)).collect();
        let actual = [0, 1, 24, 25, 63, 64, 100, 734, 4391, 4392, 4454, 4455].map(|i| pcm[i][0]);
        assert_eq!(actual, expected, "instrument {instrument}");
    }
}

#[test]
fn official_square_restarts_after_a_rest_at_lower_pitch_or_volume() {
    // Alternate a triangle and square with a one-note rest between them.
    for (key, volume, expected) in [
        (21, 7, [-125, -3149, -3275, -6298, 6424, 8062, -8062, -8062]),
        (33, 4, [-71, -1799, 1871, 3599, -3671, -4607, -4607, 4607]),
    ] {
        let mut ram = square();
        ram[SOUND + 67] = 0;
        for i in [0, 1, 2, 4, 5, 6] {
            ram[SOUND + 2 * i] = key | if i < 4 { 0 } else { 3 << 6 };
            ram[SOUND + 2 * i + 1] = volume << 1;
        }
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        let pcm: Vec<_> = (0..9).flat_map(|_| audio.render(&ram)).collect();
        let actual = [0, 24, 25, 49, 50, 63, 100, 734].map(|i| pcm[5856 + i][0]);
        assert_eq!(actual, expected, "key {key}, volume {volume}");
    }
}

#[test]
fn official_phaser_keeps_secondary_phase_across_rests() {
    for (first, speed, expected) in [
        (0, 8, [-107, -201, 2790, -1152, -6654, -5052]),
        (7, 8, [-196, -378, 4998, -1680, -12306, -10625]),
        (6, 8, [-225, -437, 5733, 203, -14189, -12508]),
        (6, 1, [-131, -222, 3809, 5115, -9137, -11319]),
    ] {
        let mut ram = square();
        ram[SOUND + 65..SOUND + 68].copy_from_slice(&[speed, 0, 0]);
        for i in [0, 1, 2, 4, 5, 6] {
            let w = if i < 4 { first } else { 7 };
            ram[SOUND + 2 * i] = 33 | (w << 6);
            ram[SOUND + 2 * i + 1] = 14 | (w >> 2);
        }
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        let pcm: Vec<_> = (0..9).flat_map(|_| audio.render(&ram)).collect();
        let offset = 4 * 183 * usize::from(speed);
        assert_eq!(
            [0, 1, 24, 63, 100, 500].map(|i| pcm[offset + i][0]),
            expected,
            "first {first}, speed {speed}"
        );
    }
}

#[test]
fn official_saw_uses_integer_octave_steps() {
    for (key, expected) in [
        (23, [-164, 4599, -8029, -6486, -3661]),
        (36, [-160, 378, -2258, -1538, 4614]),
        (45, [-154, 1155, -10104, -3702, -1803]),
        (59, [-138, 4536, -10481, 1861, 2961]),
        (63, [-130, -6048, -2320, 8662, -7980]),
    ] {
        let mut ram = square();
        ram[SOUND] = key | 128;
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        let pcm: Vec<_> = (0..2).flat_map(|_| audio.render(&ram)).collect();
        assert_eq!(
            [0, 63, 100, 734, 1463].map(|i| pcm[i][0]),
            expected,
            "key {key}"
        );
    }
}

#[test]
fn official_music_switches_after_the_last_sample_of_the_pattern() {
    let mut ram = square();
    ram[SONG..SONG + 8].copy_from_slice(&[64, 0, 66, 67, 64, 1, 194, 67]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[4, 0, 0]);
    ram[SOUND + 68..SOUND + 70].copy_from_slice(&[21, 8]);
    ram[SOUND + 68 + 65] = 4;
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0]);
    let pcm: Vec<_> = (0..32).flat_map(|_| audio.render(&ram)).collect();
    assert_eq!(
        [23423, 23424, 23425, 23426].map(|i| pcm[i][0]),
        [0, -138, -265, -380]
    );
}

#[test]
fn official_effects_use_discrete_ticks_and_crossfade_changes() {
    let mut ram = square();
    ram[SOUND + 67] = 0;
    for i in 0..32 {
        let note = i % 4;
        ram[SOUND + 2 * i] = 192 + 33 + note as u8 * 3;
        ram[SOUND + 2 * i + 1] = ((i / 4) as u8) << 4 | if note == 3 { 0 } else { 8 };
    }
    let mut audio = Audio::default();
    audio.call(&ram, "sfx", &[0, ONE]);
    let pcm: Vec<_> = (0..64).flat_map(|_| audio.render(&ram)).collect();
    // Fractional steps in the downward slide affect the phase at the
    // transition to vibrato, even though both notes are square waves.
    assert_eq!(pcm[5856 + 357][0], 575);
    assert_eq!(pcm[2 * 5856 + 24][0], 2150);
    for (fx, expected) in [
        (
            1,
            [0, 0, -8, -17, 233, 917, -1745, -4040, 4607, -4607, -4607],
        ),
        (
            2,
            [
                -953, -3554, 4607, 4607, -4607, -4607, 4607, -4607, -4607, -4535, -71,
            ],
        ),
        (
            3,
            [
                -431, -3671, 4607, 4607, -4607, -863, 4607, -4607, -4607, -4535, -71,
            ],
        ),
        (4, [0, 0, -8, -17, 233, -917, 1745, 3968, 0, -3968, 62]),
        (
            5,
            [
                -431, -3671, 4598, 4589, -4373, -3689, 2861, -638, -4607, -566, 8,
            ],
        ),
        (
            6,
            [
                -431, -3671, 4607, 4607, -4607, -4607, -4607, 4607, -4607, 4535, 71,
            ],
        ),
        (
            7,
            [
                -431, -3671, 4607, 4607, -4607, -4607, 4607, 4607, -4607, -4535, 71,
            ],
        ),
    ] {
        assert_eq!(
            [5, 50, 183, 184, 208, 403, 733, 1464, 1540, 4392, 4454].map(|i| pcm[5856 * fx + i][0]),
            expected,
            "fx {fx}"
        );
    }
}

#[test]
fn desktop_music_and_sfx_use_separate_peak_limiters() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[64, 1, 66, 67]);
    for ch in [1, 3] {
        let start = SOUND + 68 * ch;
        ram[start..start + 2].copy_from_slice(&[33, 14]);
        ram[start + 65] = 8;
    }
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0]);
    audio.call(&ram, "sfx", &[3 * ONE, 3 * ONE]);
    let pcm = audio.render(&ram);
    assert_eq!(
        [49, 72, 74, 99, 100].map(|i| pcm[i][0]),
        [-24643, 24972, 26001, -25965, -25743]
    );
}

#[test]
fn official_loud_mix_limits_channel_pairs_before_summing() {
    // In-phase triangles, key 33, full volume. The pair boundaries matter
    // even when the sum of the individual samples is identical.
    for (mask, expected) in [
        (0b0011, [-24578, 24591, 24633, -24631, -24622]),
        (0b0110, [-24589, 24655, 24861, -24853, -24809]),
        (0b1010, [-24589, 24655, 24861, -24853, -24809]),
        (0b1100, [-24578, 24591, 24633, -24631, -24622]),
        (0b1110, [-25076, 25123, 25267, -25262, -25230]),
        (0b1111, [-25564, 25590, 25673, -25670, -25652]),
    ] {
        let mut ram = square();
        let mut audio = Audio::default();
        for ch in 0..4 {
            if mask & (1 << ch) != 0 {
                let base = SOUND + ch * 68;
                ram[base..base + 2].copy_from_slice(&[33, 14]);
                ram[base + 65] = 8;
                audio.call(&ram, "sfx", &[ch as i32 * ONE, ch as i32 * ONE]);
            }
        }
        let pcm = audio.render(&ram);
        assert_eq!(
            [49, 72, 74, 99, 100].map(|i| pcm[i][0]),
            expected,
            "mask {mask:04b}"
        );
    }
}

#[test]
fn desktop_square_filters_feed_damped_pcm_back_into_echo() {
    // Key 17, square, volume 1, speed 20. Compare both damping depths,
    // the two echo periods, and octave detune on a custom parent.
    for (header, custom, expected) in [
        (
            72,
            false,
            [-8, -287, 18, 0, 1150, 1150, 1150, 1150, 1150, 1149, -1150],
        ),
        (
            144,
            false,
            [
                -4, -251, -521, 573, 1148, 1148, 1148, 1148, 1148, 1052, -1148,
            ],
        ),
        (
            24,
            false,
            [
                -17, -305, 1151, -1151, 1151, 1142, 1726, 1722, 2009, 2157, -1187,
            ],
        ),
        (
            208,
            false,
            [-5, -313, -216, 957, 1430, 1432, 719, 898, 1188, 1252, -832],
        ),
        (
            208,
            true,
            [-5, -313, -216, 957, 1430, 1432, 719, 898, 1188, 1252, -832],
        ),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[209, 2]);
        ram[SOUND + 65..SOUND + 68].copy_from_slice(&[20, 0, 0]);
        let id = usize::from(custom);
        if custom {
            ram[SOUND + 68..SOUND + 70].copy_from_slice(&[24, 142]);
            ram[SOUND + 68 + 65] = 20;
        }
        ram[SOUND + 68 * id + 64] = header;
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[id as i32 * ONE, ONE]);
        let mut pcm = [[0; 2]; 2196];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 17, 64, 127, 366, 367, 732, 733, 1100, 1465, 2195].map(|i| pcm[i][0]),
            expected,
            "header {header}, custom {custom}"
        );
    }
}

#[test]
fn echo_keeps_silent_notes_active_and_clocks_their_pitch_until_retrigger() {
    // Channel 1, one triangle note, then a muted note at a different pitch.
    // Desktop stat(47/51) and PCM after three 2196-sample callbacks.
    for header in [0, 24, 48] {
        let mut ram = square();
        ram[SOUND..SOUND + 4].copy_from_slice(&[17, 10, 29, 0]);
        ram[SOUND + 64..SOUND + 68].copy_from_slice(&[header, 4, 0, 0]);
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[0, ONE]);
        for note in [3, 6, 9] {
            audio.render_into(&ram, &mut [[0; 2]; 2196]);
            let expected = if header == 0 { (-1, -1) } else { (0, note) };
            assert_eq!(
                (stat(&mut audio, &ram, 17), stat(&mut audio, &ram, 21)),
                expected
            );
        }
        ram[SOUND + 64] = 0;
        audio.call(&ram, "sfx", &[0, ONE]);
        let mut pcm = [[0; 2]; 213];
        audio.render_into(&ram, &mut pcm);
        let expected = if header == 0 {
            [35, 82, 1179, -1794, -2188, -2551, -3369, -2728, -10012]
        } else {
            [147, 284, 1024, -9772, -9565, -9200, 7916, -9025, -1740]
        };
        assert_eq!(
            [1, 2, 12, 63, 64, 65, 112, 192, 212].map(|i| pcm[i][0]),
            expected
        );
    }
}

#[test]
fn child_fade_in_uses_the_parents_echo_send() {
    // The custom instrument has the opposite echo setting from its parent.
    for (parent, expected) in [(24, [36, 76, 118]), (0, [-43, -84, -122])] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[17, 74]);
        ram[SOUND + 64..SOUND + 70].copy_from_slice(&[24 - parent, 4, 0, 0, 24, 142]);
        ram[SOUND + 132..SOUND + 134].copy_from_slice(&[parent, 16]);
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[ONE, ONE]);
        let mut pcm = [[0; 2]; 187];
        audio.render_into(&ram, &mut pcm);
        assert_eq!([184, 185, 186].map(|i| pcm[i][0]), expected);
    }
}

#[test]
fn echo_clocks_the_silent_first_tick_of_a_fade_in() {
    // Two independent desktop takes per header, triangle at key 17.
    for (header, expected) in [
        (
            0,
            [-43, -84, -122, -245, -353, 2678, 2811, 2812, 2171, 2262],
        ),
        (
            24,
            [36, 76, 118, 312, 517, -2080, -2204, -2330, -1554, -1645],
        ),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 68].fill(0);
        ram[SOUND..SOUND + 2].copy_from_slice(&[17, 74]);
        ram[SOUND + 64..SOUND + 66].copy_from_slice(&[header, 4]);
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[0, ONE]);
        let mut pcm = [[0; 2]; 367];
        audio.render_into(&ram, &mut pcm);
        assert!(pcm[..184].iter().all(|s| *s == [0; 2]));
        assert_eq!(
            [184, 185, 186, 190, 200, 245, 246, 247, 365, 366].map(|i| pcm[i][0]),
            expected,
            "header {header}"
        );
    }
}

#[test]
fn echo_feedback_continues_through_rests_and_after_the_last_note() {
    // Independent desktop captures, channel 1, square at key 17. The
    // oscillator releases at sample 732 but the wet signal keeps decaying.
    for (header, expected) in [
        (24, [1726, 1704, -875, -287, -863, 863, -512, 431, 107]),
        (48, [1151, 1124, -583, 575, -575, 575, -575, 575, 287]),
    ] {
        for later_note in [false, true] {
            let mut ram = square();
            ram[SOUND..SOUND + 68].fill(0);
            ram[SOUND..SOUND + 2].copy_from_slice(&[209, 2]);
            ram[SOUND + 64..SOUND + 66].copy_from_slice(&[header, 4]);
            if later_note {
                ram[SOUND + 8..SOUND + 10].copy_from_slice(&[209, 2]);
            }
            let mut audio = Audio::default();
            audio.desktop_start();
            audio.call(&ram, "sfx", &[0, ONE]);
            let mut pcm = [[0; 2]; 2196];
            audio.render_into(&ram, &mut pcm);
            assert_eq!(
                [732, 733, 795, 796, 910, 1098, 1150, 1464, 2195].map(|i| pcm[i][0]),
                expected,
                "header {header}, later note {later_note}"
            );
        }
    }
}

#[test]
fn custom_echo_clocks_the_muted_attack_and_precedes_the_crossfade() {
    let mut ram = square();
    ram[SOUND..SOUND + 10].copy_from_slice(&[209, 2, 209, 2, 81, 11, 81, 11, 81, 9]);
    ram[SOUND + 64..SOUND + 70].copy_from_slice(&[204, 2, 0, 0, 24, 194]);
    ram[SOUND + 132..SOUND + 134].copy_from_slice(&[192, 24]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[ONE, ONE]);
    let mut pcm = [[0; 2]; 1689];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [
            64, 183, 367, 731, 733, 767, 800, 915, 940, 1100, 1300, 1465, 1529, 1688
        ]
        .map(|i| pcm[i][0]),
        [0, 0, 0, 17, 17, -57, 54, 69, -68, 17, 143, -173, -73, -11]
    );
}

#[test]
fn desktop_organ_buzz_uses_the_secondary_pitch() {
    for (header, expected) in [
        (4, [-115, 112, 4312, -5225, -105, 4145, -2061, 2760]),
        (12, [-143, 141, 5391, -6531, -132, 5182, -2576, 3450]),
        (20, [-143, -1589, 8748, -9889, -3490, 5182, -5934, 92]),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[97, 15]);
        ram[SOUND + 64..SOUND + 68].copy_from_slice(&[header, 20, 0, 0]);
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[0, ONE]);
        let mut pcm = [[0; 2]; 2196];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 33, 64, 76, 183, 365, 732, 2195].map(|i| pcm[i][0]),
            expected
        );
    }
}

#[test]
fn square_wave_attack_detune_and_filter_history() {
    let mut ram = square();
    let mut audio = Audio::default();
    assert_eq!(audio.call(&ram, "sfx", &[]), Some(vec![0]));
    let mut filtered = audio.clone();
    let block = audio.render(&ram);
    assert!(block.iter().all(|[left, right]| left == right));
    assert_eq!(
        [1, 24, 25, 100, 170, 366, 455, 734].map(|i| block[i][0]),
        [-251, -3149, 3275, -8062, -8062, -8062, -8062, 8062]
    );
    ram[SOUND + 64] = 144 + 24 + 16 + 4;
    ram[0x5f43] = 16;
    // Official paced samples, accounting for the missing one-sample delay here.
    let processed = filtered.render(&ram);
    assert_eq!(
        [0, 63, 127, 182, 183, 365, 511, 733].map(|i| processed[i][0]),
        [-39, -9343, -7395, -1459, -254, -9828, -5781, -4768]
    );
    let mut restored: Audio =
        serde_json::from_slice(&serde_json::to_vec(&filtered).unwrap()).unwrap();
    assert_eq!(restored.render(&ram), filtered.render(&ram));
}

#[test]
fn official_noise_pitch_impulses_and_tick_crossfades() {
    for (key, expected) in [
        (
            0,
            [
                13, 36, -147, -2490, -7560, -10920, -4305, -3141, -287, -6318, 4410, -5161,
            ],
        ),
        (
            33,
            [
                41, -193, 374, 1570, -5145, -13440, 6510, 7133, 2659, 1873, 24576, 27,
            ],
        ),
        (
            45,
            [
                -177, -285, 196, 216, 23520, 24595, -2625, 13799, 24358, -7871, 3885, -9282,
            ],
        ),
        (
            63,
            [
                -188, 308, 1221, -1531, 24588, -21941, -9198, 24633, -8574, 8893, -19929, 4148,
            ],
        ),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[key | 128, 15]);
        let mut audio = Audio::default();
        audio.call(&ram, "sfx", &[0, ONE]);
        let pcm = audio.render(&ram);
        assert_eq!(
            [0, 1, 5, 32, 63, 93, 182, 183, 245, 366, 513, 734].map(|i| pcm[i][0]),
            expected,
            "key {key}"
        );
        let mut restored: Audio =
            serde_json::from_slice(&serde_json::to_vec(&audio).unwrap()).unwrap();
        assert_eq!(restored.render(&ram), audio.render(&ram));
    }
}

#[test]
fn desktop_music_noise_waits_for_the_new_callbacks_sfx_draws() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[64, 65, 2, 67]);
    ram[SOUND + 136..SOUND + 138].copy_from_slice(&[132, 7]);
    ram[SOUND + 136 + 65] = 80;
    ram[SOUND..SOUND + 2].copy_from_slice(&[164, 71]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[6, 0, 0]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 2196];
    audio.render_into(&ram, &mut pcm);
    assert_eq!([pcm[1][0], pcm[2195][0]], [-14, -1845]);
    // Save at the boundary, before the next noise tick consumes any draws.
    let mut restored: Audio = serde_json::from_slice(&serde_json::to_vec(&audio).unwrap()).unwrap();
    // Launch the effect on update 7 of the paced official probe.
    audio.call(&ram, "sfx", &[0, 3 * ONE]);
    audio.render_into(&ram, &mut pcm);
    restored.call(&ram, "sfx", &[0, 3 * ONE]);
    let mut replay = [[0; 2]; 2196];
    restored.render_into(&ram, &mut replay);
    assert_eq!(replay, pcm);
    assert_eq!(
        [0, 1, 4, 104, 204, 366, 554, 854, 1098, 1164, 2195].map(|i| pcm[i][0]),
        [
            -1620, -1609, 75, 4320, 104, -1177, 4720, 1275, -3405, -2250, 3195
        ]
    );
}

#[test]
fn desktop_noise_fade_preserves_subunit_volume_for_impulses_and_output() {
    // Official paced capture: poke(0x3200,132,67) poke(0x3241,130) sfx(0,1)
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[132, 67]);
    ram[SOUND + 65] = 130;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, ONE]);
    let mut pcm = vec![[0; 2]; 10001];
    audio.render_into(&ram, &mut pcm);
    assert!(pcm[..207].iter().all(|&sample| sample == [0; 2]));
    assert_eq!(
        [207, 230, 366, 999, 1597, 2907, 4941, 8784, 8785, 10000].map(|i| pcm[i][0]),
        [1, 1, 2, -35, 11, 73, -187, -296, -335, 55]
    );
}

#[test]
fn desktop_noise_drop_crosses_both_low_pitch_thresholds() {
    // Key zero advances by 194 phase units. At speed 194 the drop
    // sweeps every integer step down to one, one per tick.
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    let start = SOUND + 8 * 68;
    ram[start..start + 2].copy_from_slice(&[128, 0x35]);
    ram[start + 65] = 194;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = vec![[0; 2]; 194 * 183];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [79, 78, 72, 60, 52, 51, 50, 49, 30, 2].map(|step| pcm[(194 - step) * 183 + 88][0]),
        [660, 570, -30, 900, -1290, -90, 210, 120, 150, -1830]
    );
}

#[test]
fn desktop_finished_noise_effect_resumes_after_the_release() {
    // Unlike a rest inside a sound, ending the effect commits the outgoing
    // walk. Retrigger on update 7, after the first paced callback.
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[140, 9]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 0]);
    let mut audio = Audio::default();
    audio.desktop_start();
    let mut pcm = [[0; 2]; 2196];
    for _ in 0..2 {
        audio.call(&ram, "sfx", &[0, ONE]);
        audio.render_into(&ram, &mut pcm);
    }
    assert_eq!(
        [0, 1, 2, 3, 4, 10, 20, 50, 64, 120, 182, 184].map(|i| pcm[i][0]),
        [
            0, -52, -105, -154, -206, -759, -1800, -4500, -5040, -300, -7560, -4843
        ]
    );
}

#[test]
fn desktop_noise_keeps_the_half_rate_clock_across_a_rest() {
    // One 183-sample tick leaves the next noise attack on the held half.
    let mut ram = square();
    ram[SOUND..SOUND + 6].copy_from_slice(&[140, 9, 0, 0, 140, 9]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 0]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, ONE]);
    let mut pcm = [[0; 2]; 549];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [366, 367, 368, 369, 399, 430, 431, 432, 500, 548].map(|i| pcm[i][0]),
        [0, 30, 43, 2, -3898, -4320, -5040, -5040, 1200, -5760]
    );
}

#[test]
fn desktop_noise_rests_retain_the_walk_before_the_release() {
    // Two noise notes separated by two rests. The tail still consumes
    // random draws, but must not change the next attack's initial level.
    for (key, speed, effect, expected) in [
        (
            33,
            4,
            0,
            [-30, -82, -123, -183, -315, -375, -405, -825, -1920, 150],
        ),
        (
            36,
            16,
            3,
            [44, 74, 111, 144, 301, 461, 400, 855, -1050, 3210],
        ),
    ] {
        let mut ram = square();
        ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
        let start = SOUND + 8 * 68;
        ram[start..start + 2].copy_from_slice(&[128 | key, 5 | (effect << 4)]);
        ram[start + 6..start + 8].copy_from_slice(&[128 | 12, 5 | (effect << 4)]);
        ram[start + 65] = speed;
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "music", &[0]);
        let attack = 3 * usize::from(speed) * 183;
        let mut pcm = vec![[0; 2]; attack + 681];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 2, 3, 4, 7, 8, 9, 32, 64, 680].map(|i| pcm[attack + i][0]),
            expected
        );
    }
}

#[test]
fn desktop_custom_retrigger_at_an_offset_keeps_the_child_cursor() {
    // Twelve ticks per callback leave the eight-tick child in its quiet
    // half. Retriggering at zero starts over; seeking to the same key does not.
    let mut ram = square();
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 8]);
    for i in 0..8 {
        ram[SOUND + 2 * i..SOUND + 2 * i + 2].copy_from_slice(&[152, if i < 4 { 14 } else { 6 }]);
    }
    let parent = SOUND + 8 * 68;
    ram[parent + 65] = 8;
    for i in 0..4 {
        ram[parent + 2 * i..parent + 2 * i + 2].copy_from_slice(&[24, 142]);
    }
    for (offset, expected) in [
        (0, [-9723, 6337, -888, 4614, 3431, -2646]),
        (2, [-9636, 2716, -380, 1977, 8007, -1134]),
    ] {
        let mut audio = Audio::default();
        audio.desktop_start();
        let mut pcm = [[0; 2]; 2196];
        for _ in 0..2 {
            audio.render_into(&ram, &mut pcm);
        }
        for _ in 0..2 {
            for _ in 0..6 {
                audio.call(&ram, "sfx", &[8 * ONE, 0, offset * ONE, 2 * ONE]);
            }
            audio.render_into(&ram, &mut pcm);
        }
        assert_eq!(
            [1, 64, 120, 732, 914, 1800].map(|i| pcm[i][0]),
            expected,
            "offset {offset}"
        );
    }
}

#[test]
fn desktop_custom_notes_transpose_before_quantizing_pitch() {
    // Single custom note over a looping saw. The transposed key can
    // fall outside the six-bit range of either note in sound RAM.
    for (parent, child, volume, child_volume, expected) in [
        (
            5,
            0,
            7,
            7,
            [-167, -831, -9408, -8652, -6909, 4662, -1512, -2],
        ),
        (20, 26, 4, 3, [-40, -183, 923, -2334, 2272, 1315, -218, -30]),
        (
            33,
            33,
            5,
            5,
            [-79, -284, -3866, -1585, -3943, 1411, -4133, -45],
        ),
        (
            62,
            44,
            7,
            7,
            [-54, 320, 3024, 6741, 8142, -6646, -10122, -56],
        ),
    ] {
        let mut ram = square();
        ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
        ram[SOUND..SOUND + 2].copy_from_slice(&[128 | child, 2 * child_volume]);
        let start = SOUND + 8 * 68;
        ram[start..start + 2].copy_from_slice(&[parent, 128 | (2 * volume)]);
        ram[start + 65] = 8;
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "music", &[0]);
        let mut pcm = [[0; 2]; 2196];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 5, 64, 100, 183, 734, 1464, 1527].map(|i| pcm[i][0]),
            expected,
            "parent {parent}, child {child}"
        );
    }
}

#[test]
fn desktop_custom_slide_clocks_the_parent_through_child_rests() {
    // Switch from a looping saw to a delayed single saw while sliding
    // the parent level. Neither child's silence should play the parent.
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    ram[SOUND..SOUND + 2].copy_from_slice(&[128 | 33, 14]);
    ram[SOUND + 65] = 2;
    ram[SOUND + 68 + 4..SOUND + 68 + 6].copy_from_slice(&[128 | 33, 14]);
    ram[SOUND + 68 + 65] = 2;
    let start = SOUND + 8 * 68;
    ram[start..start + 4].copy_from_slice(&[33, 0x8a, 64 | 33, 0x98]);
    ram[start + 65] = 8;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 3000];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1465, 1527, 1528, 2197, 2260, 2443, 2563, 2626].map(|i| pcm[i][0]),
        [-5189, -63, 0, -100, -4873, -2850, -2455, 0]
    );
    assert!(pcm[1528..2197].iter().all(|&x| x == [0; 2]));
}

#[test]
fn desktop_custom_parent_slides_in_semitones_on_tick_boundaries() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    ram[SOUND..SOUND + 2].copy_from_slice(&[128 | 33, 14]);
    ram[SOUND + 65] = 2;
    let start = SOUND + 8 * 68;
    ram[start..start + 4].copy_from_slice(&[33, 0x8a, 31, 0x98]);
    ram[start + 65] = 8;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 3000];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [8, 9, 10, 11, 12, 13, 14, 15].map(|tick| pcm[tick * 183 + 64][0]),
        [-3523, -1784, -1409, -2307, -4352, 6023, 1700, -3403]
    );
}

#[test]
fn filtered_child_starts_a_parent_slide_at_the_previous_pitch() {
    let render = |target| {
        let mut ram = square();
        ram[SOUND + 64] = 2;
        let start = SOUND + 8 * 68;
        ram[start..start + 4].copy_from_slice(&[33, 0x8e, target, 0x9e]);
        ram[start + 65] = 8;
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[8 * ONE]);
        let mut pcm = [[0; 2]; 10 * 183];
        audio.render_into(&ram, &mut pcm);
        pcm
    };
    let up = render(45);
    let down = render(21);
    assert!(up[8 * 183..9 * 183] == down[8 * 183..9 * 183]);
    assert_ne!(up[9 * 183..], down[9 * 183..]);
}

#[test]
fn desktop_silent_custom_parent_advances_the_child_cursor() {
    // A new key restarts the child; a level change alone lets it continue
    // through the initial saw and three rests to the square wave.
    for (key, expected) in [
        (33, [-89, -5668, -5758, -5758, -1101, 1053]),
        (31, [-111, -5836, -5415, -3773, 0, 0]),
    ] {
        let mut ram = square();
        ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
        ram[SOUND..SOUND + 2].copy_from_slice(&[128 | 33, 14]);
        ram[SOUND + 8..SOUND + 10].copy_from_slice(&[192 | 33, 14]);
        ram[SOUND + 65..SOUND + 68].copy_from_slice(&[2, 0, 5]);
        let start = SOUND + 8 * 68;
        ram[start..start + 4].copy_from_slice(&[key, 128, 33, 0x8a]);
        ram[start + 65] = 8;
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "music", &[0]);
        let mut pcm = [[0; 2]; 2196];
        audio.render_into(&ram, &mut pcm);
        assert!(pcm[..1465].iter().all(|&x| x == [0; 2]));
        assert_eq!(
            [1465, 1527, 1528, 1710, 1894, 2077].map(|i| pcm[i][0]),
            expected
        );
    }
}

#[test]
fn desktop_fractional_custom_gain_preserves_exact_integer_products() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    ram[SOUND..SOUND + 2].copy_from_slice(&[64 | 24, 13]);
    ram[SOUND + 65] = 4;
    let start = SOUND + 8 * 68;
    ram[start..start + 2].copy_from_slice(&[31, 0xd6]);
    ram[start + 65] = 32;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 3644];
    audio.render_into(&ram, &mut pcm);
    // The organ's sample is 3456 and the quantized gain is 400/3072.
    assert_eq!(pcm[3643], [450; 2]);
}

#[test]
fn desktop_one_note_loop_slides_only_on_the_first_pass() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    let start = SOUND + 8 * 68;
    ram[start..start + 4].copy_from_slice(&[152, 10, 152, 0x18]);
    ram[start + 65..start + 68].copy_from_slice(&[4, 1, 2]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 2196];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [4, 5, 6, 7, 8, 9, 10, 11].map(|tick| pcm[tick * 183 + 64][0]),
        [-960, 1562, 3825, 5828, -4717, -2632, -547, 1536]
    );
}

#[test]
fn desktop_child_slide_reaches_target_on_its_last_tick() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[8, 65, 66, 67]);
    ram[SOUND..SOUND + 6].copy_from_slice(&[152, 14, 156, 0x18, 156, 8]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[4, 0, 0]);
    let start = SOUND + 8 * 68;
    ram[start..start + 2].copy_from_slice(&[24, 0x8e]);
    ram[start + 65] = 28;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "music", &[0]);
    let mut pcm = [[0; 2]; 1600];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [4, 5, 6, 7, 8].map(|tick| pcm[tick * 183 + 64][0]),
        [-1344, 2917, 8413, 459, -2811]
    );
}

#[test]
fn custom_noise_fade_survives_a_split_after_the_first_sample() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[24 | 64, 0x8e]);
    let child = SOUND + 68;
    ram[child..child + 2].copy_from_slice(&[33 | 128, 0x4f]);
    ram[child + 65..child + 68].copy_from_slice(&[2, 0, 1]);
    let mut a = Audio::default();
    a.call(&ram, "sfx", &[]);
    // Check the audible result across a split during the initial fade.
    let mut split = a.clone();
    let pcm = a.render(&ram);
    let mut output = [[0; 2]; 735];
    split.render_into(&ram, &mut output[..1]);
    split.render_into(&ram, &mut output[1..]);
    assert_eq!(output, pcm);
    // SDK regression samples, not an official accuracy measurement.
    assert_eq!(
        [0, 63, 127, 182, 183, 365, 511, 733].map(|i| pcm[i][0]),
        [0, 16, -1263, -1372, 782, 3587, -1671, -1886]
    );
}

#[test]
fn selection_repetition_stop_and_unhandled_calls() {
    let mut a = Audio::default();
    let ram = square();
    assert_eq!(a.call(&ram, "stat", &[27 * ONE]), None);
    assert_eq!(a.call(&ram, "other", &[]), None);
    for code in 16..=26 {
        assert_eq!(stat(&mut a, &ram, code), -1);
    }
    assert_eq!(a.render(&ram), [[0; 2]; 735]);
    for id in 0..4 {
        assert_eq!(a.call(&ram, "sfx", &[id * ONE]), Some(vec![id * ONE]));
    }
    assert_eq!(a.call(&ram, "sfx", &[2 * ONE + 1]), Some(vec![2 * ONE]));
    assert_eq!(a.call(&ram, "sfx", &[4 * ONE]), Some(vec![3 * ONE]));
    a.call(&ram, "sfx", &[4 * ONE, -2 * ONE]);
    assert_eq!(stat(&mut a, &ram, 19), -1);
    a.call(&ram, "sfx", &[-ONE]);
    for code in 16..=23 {
        assert_eq!(stat(&mut a, &ram, code), -1);
    }
    for args in [[64 * ONE, 0, 0], [ONE, 4 * ONE, 0], [ONE, 0, 32 * ONE]] {
        assert_eq!(a.call(&ram, "sfx", &args), Some(vec![0]));
        assert_eq!(stat(&mut a, &ram, 16), -1);
    }
}

#[test]
fn pause_release_half_rate_and_length_use_live_ram() {
    let mut ram = square();
    ram[SOUND + 65] = 1;
    ram[0x5f40] = 1;
    let mut a = Audio::default();
    a.call(&ram, "sfx", &[0, 0, 0, 6 * ONE]);
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 20), 0);
    a.call(&ram, "sfx", &[-2 * ONE]);
    ram[0x5f2f] = 1;
    let paused = a.render(&ram);
    assert_eq!(paused[734], [0; 2]);
    assert_eq!(stat(&mut a, &ram, 20), 0);
    ram[0x5f2f] = 0;
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 20), 2);
    ram[0x5f40] = 0;
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 20), -1);
}

#[test]
fn desktop_fade_quantizes_non_binary_tick_fractions() {
    let mut ram = square();
    ram[SOUND + 1] = 10 | 0x50;
    ram[SOUND + 65] = 7;
    let mut audio = Audio::default();
    audio.call(&ram, "sfx", &[0, ONE]);
    let mut tone = [[0; 2]; 1281];
    audio.render_into(&ram, &mut tone);
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 6].map(|i| tone[i * 183 + 75][0].abs()),
        [5758, 4933, 4112, 3287, 2465, 1640, 818]
    );
}

#[test]
fn desktop_sfx_at_callback_end_masks_the_music_release_but_not_its_phase() {
    // Paced audio_rec: key 33 music, then music(-1) and a key 21 SFX
    // on the same channel. Exactly twelve ticks fit in one callback.
    for (notes, attack, restart) in [
        (
            12,
            [-2925, -4283, -5590, 4236, 4140],
            [-4826, -5270, -5664, 5100, 6327],
        ),
        (
            13,
            [0, -138, -265, 4435, 4140],
            [-4826, -5352, -5838, 13857, 14856],
        ),
    ] {
        let mut ram = square();
        ram[SONG..SONG + 4].copy_from_slice(&[64, 0, 66, 67]);
        ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 0]);
        ram[SOUND + 68 + 65] = 1;
        for i in 0..32 {
            ram[SOUND + 2 * i..SOUND + 2 * i + 2].copy_from_slice(&[33, 14]);
            if i < notes {
                ram[SOUND + 68 + 2 * i..SOUND + 70 + 2 * i].copy_from_slice(&[21, 8]);
            }
        }
        let mut audio = Audio::default();
        audio.desktop_start();
        let mut pcm = [[0; 2]; 2196];
        audio.call(&ram, "music", &[0]);
        audio.render_into(&ram, &mut pcm);
        audio.call(&ram, "music", &[-ONE]);
        audio.call(&ram, "sfx", &[ONE, ONE]);
        audio.render_into(&ram, &mut pcm);
        assert_eq!([0, 1, 2, 63, 64].map(|i| pcm[i][0]), attack);
        let mut restored: Audio =
            serde_json::from_slice(&serde_json::to_vec(&audio).unwrap()).unwrap();
        audio.call(&ram, "music", &[0]);
        audio.render_into(&ram, &mut pcm);
        assert_eq!([0, 1, 2, 63, 64].map(|i| pcm[i][0]), restart);
        let mut replay = [[0; 2]; 2196];
        restored.call(&ram, "music", &[0]);
        restored.render_into(&ram, &mut replay);
        assert_eq!(pcm, replay);
    }
}

#[test]
fn legacy_shared_channels_restore_music_on_the_music_bus() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[64, 0, 66, 67]);
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0]);
    audio.render(&ram);
    let mut old = serde_json::to_value(&audio).unwrap();
    old["channels"][1] = old["tracks"][1].take();
    old.as_object_mut().unwrap().remove("tracks");
    old.as_object_mut().unwrap().remove("startup");
    let mut restored: Audio = serde_json::from_value(old).unwrap();
    restored.call(&ram, "music", &[-ONE]);
    audio.call(&ram, "music", &[-ONE]);
    assert_eq!(restored.render(&ram), audio.render(&ram));
}

#[test]
fn slide_at_an_offset_is_not_an_opening_slide() {
    let mut ram = square();
    ram[SOUND..SOUND + 4].copy_from_slice(&[12, 0, 33, 24]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[4, 0, 0]);
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, ONE, ONE]);
    let mut pcm = [[0; 2]; 916];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1, 64, 183, 184, 366, 733, 800].map(|i| pcm[i][0]),
        [0, 0, 0, -35, -1142, 5215, 0]
    );
}

#[test]
fn custom_slide_on_loop_back_to_note_zero() {
    let mut ram = square();
    ram[SOUND..SOUND + 4].copy_from_slice(&[33, 24, 12, 12]);
    ram[SOUND + 65..SOUND + 70].copy_from_slice(&[4, 0, 2, 24, 142]);
    ram[SOUND + 133] = 20;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[ONE, ONE]);
    let mut pcm = [[0; 2]; 2301];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1, 549, 700, 1465, 1700, 2014, 2077, 2195, 2300].map(|i| pcm[i][0]),
        [-137, 7578, -5504, -13698, -4250, 7961, 6574, 4104, 1211]
    );
}

#[test]
fn opening_slide_on_a_retriggered_custom_instrument() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[33, 24]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[4, 0, 0]);
    ram[SOUND + 68..SOUND + 72].copy_from_slice(&[24, 142, 25, 142]);
    ram[SOUND + 133] = 4;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[ONE, ONE]);
    let mut pcm = [[0; 2]; 917];
    audio.render_into(&ram, &mut pcm);
    assert_eq!(
        [1, 2, 16, 64, 183, 184, 366, 733, 800, 916].map(|i| pcm[i][0]),
        [
            -137, -260, -555, -324, -2961, -2523, 4021, 2628, 8656, -8180
        ]
    );
}

#[test]
fn opening_slide_starts_at_full_note_volume_unlike_a_slide_after_a_rest() {
    for (rest, expected) in [
        (
            0,
            [
                -137, -260, -555, 110, -324, -1936, -3398, -2961, -2523, -5515, 4021, 7578, -5504,
            ],
        ),
        (1, [0, 0, 0, 0, 0, 0, 0, 0, -34, 1515, 2016, 3762, 2001]),
    ] {
        let mut ram = square();
        ram[SOUND..SOUND + 2].copy_from_slice(&[12, 0]);
        let start = SOUND + 2 * rest;
        ram[start..start + 2].copy_from_slice(&[33, 24]);
        ram[SOUND + 65..SOUND + 68].copy_from_slice(&[4, 0, 0]);
        let mut audio = Audio::default();
        audio.desktop_start();
        audio.call(&ram, "sfx", &[0, ONE]);
        let mut pcm = [[0; 2]; 1464];
        audio.render_into(&ram, &mut pcm);
        assert_eq!(
            [1, 2, 16, 63, 64, 101, 182, 183, 184, 238, 366, 549, 700]
                .map(|i| pcm[732 * rest + i][0]),
            expected
        );
    }
}

#[test]
fn simultaneous_noise_effects_share_draws_in_callback_channel_order() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[138, 7]);
    ram[SOUND + 65..SOUND + 70].copy_from_slice(&[24, 0, 0, 156, 9]);
    ram[SOUND + 133] = 24;
    let mut audio = Audio::default();
    audio.desktop_start();
    audio.call(&ram, "sfx", &[0, 0]);
    audio.call(&ram, "sfx", &[ONE, ONE]);
    let mut pcm = [[0; 2]; 4392];
    for block in pcm.chunks_mut(2196) {
        audio.render_into(&ram, block);
    }
    assert_eq!(
        [
            0, 1, 2, 10, 63, 64, 183, 366, 1200, 2195, 2196, 2197, 2260, 3660, 4391
        ]
        .map(|i| pcm[i][0]),
        [
            0, -15, -39, -370, 1137, 1440, 8370, 7275, -1830, -9105, -9330, -8190, -3180, 2055,
            3765
        ]
    );
}

#[test]
fn desktop_noise_replacement_crossfades_at_the_callback_boundary() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[161, 7]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[12, 0, 0]);
    ram[SOUND + 68..SOUND + 70].copy_from_slice(&[151, 11]);
    ram[SOUND + 68 + 65] = 12;
    let mut audio = Audio::default();
    audio.desktop_start();
    let mut pcm = [[0; 2]; 6588];
    audio.call(&ram, "sfx", &[0, ONE]);
    audio.render_into(&ram, &mut pcm[..2196]);
    audio.call(&ram, "sfx", &[ONE, ONE]);
    audio.render_into(&ram, &mut pcm[2196..4392]);
    audio.render_into(&ram, &mut pcm[4392..]);
    assert_eq!(
        [
            1, 2195, 2196, 2197, 2211, 2259, 2260, 2379, 4391, 4392, 4455
        ]
        .map(|i| pcm[i][0]),
        [
            17, -4320, -1530, -1618, -473, 6240, 5475, -2925, -5325, -3900, -29
        ]
    );
}

#[test]
fn fade_out_before_the_first_fade_in_step_releases_the_pattern() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[0, 65, 66, 67]);
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0, 5000 * ONE, 3 * ONE]);
    audio.call(&ram, "music", &[-ONE, 10 * ONE]);
    assert_eq!(stat(&mut audio, &ram, 24), -1);
    assert_eq!(stat(&mut audio, &ram, 16), -1);
    assert_eq!(audio.call(&ram, "sfx", &[ONE]), Some(vec![0]));
}

#[test]
fn immediate_music_stop_frees_reserved_channels_before_the_next_sample() {
    for (ms, pattern, track, channel) in [(0, -1, -1, 0), (100, 0, 0, 2)] {
        let mut ram = square();
        ram[SONG..SONG + 4].copy_from_slice(&[0, 1, 66, 67]);
        for i in 0..3 {
            let start = SOUND + i * 68;
            ram[start..start + 2].copy_from_slice(&[225, 14]);
            ram[start + 65] = 8;
        }
        let mut audio = Audio::default();
        audio.call(&ram, "music", &[0, 0, 3 * ONE]);
        audio.call(&ram, "music", &[-ONE, ms * ONE]);
        assert_eq!(stat(&mut audio, &ram, 24), pattern);
        assert_eq!(stat(&mut audio, &ram, 16), track);
        assert_eq!(
            audio.call(&ram, "sfx", &[2 * ONE]),
            Some(vec![channel * ONE])
        );
    }
}

#[test]
fn stopped_music_cannot_resume_after_an_interrupting_effect() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[0, 65, 194, 67]);
    ram[SOUND + 68..SOUND + 70].copy_from_slice(&[225, 14]);
    ram[SOUND + 68 + 65] = 1;
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0]);
    audio.render(&ram);
    audio.call(&ram, "music", &[-ONE]);
    audio.call(&ram, "sfx", &[ONE, 0]);
    let block = audio.render(&ram);
    assert!(block[300..].iter().all(|sample| *sample == [0, 0]));
}

#[test]
fn immediate_music_stop_releases_the_square_voice() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[0, 65, 194, 67]);
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[0]);
    audio.render(&ram);
    audio.call(&ram, "music", &[-ONE]);
    let pcm = audio.render(&ram);
    // Compare the release envelope independent of square-wave polarity.
    assert_eq!(
        [0, 1, 15, 31, 47, 61, 62, 63, 64].map(|i| pcm[i][0].abs()),
        [7936, 7810, 6046, 4031, 2015, 251, 125, 0, 0]
    );
    assert_eq!(stat(&mut audio, &ram, 24), -1);
}

#[test]
fn music_reservation_interruption_and_fade_out() {
    let mut ram = square();
    ram[SONG..SONG + 4].copy_from_slice(&[0, 64, 64, 64]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 0, 0]);
    let mut a = Audio::default();
    assert_eq!(a.call(&ram, "music", &[0, 0, ONE]), Some(vec![]));
    assert_eq!(a.call(&ram, "sfx", &[ONE]), Some(vec![ONE]));
    a.call(&ram, "sfx", &[2 * ONE, 0]);
    assert_eq!(stat(&mut a, &ram, 16), 2);
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 16), 0);
    assert_eq!(stat(&mut a, &ram, 20), 4);
    assert_eq!(stat(&mut a, &ram, 26), 4);
    a.call(&ram, "music", &[-ONE, 40 * ONE]);
    // The host steps twice per 735-sample render.
    a.advance_fade(&ram);
    a.advance_fade(&ram);
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 24), 0);
    a.advance_fade(&ram);
    a.advance_fade(&ram);
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 24), -1);
}

#[test]
fn pattern_flags_loop_to_start_then_stop() {
    let mut ram = square();
    ram[SONG + 4..SONG + 12].copy_from_slice(&[128, 64, 64, 64, 0, 192, 64, 64]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 4, 0]);
    let mut a = Audio::default();
    a.call(&ram, "music", &[ONE]);
    for (count, id) in [(1, 2), (2, 1), (3, 2)] {
        a.render(&ram);
        assert_eq!(stat(&mut a, &ram, 24), id);
        assert_eq!(stat(&mut a, &ram, 25), count);
    }
    ram[SONG + 10] |= 128;
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 24), -1);
    assert_eq!(stat(&mut a, &ram, 25), -1);
}

// Keep the scalar mixer as an oracle for both PCM and serialized device state.
fn check_block(audio: &mut Audio, ram: &[u8]) {
    let mut reference = audio.clone();
    let paused = ram[0x5f2f] == 1;
    let controls = std::array::from_fn::<_, 4, _>(|i| super::channel::Controls::read(ram, i));
    let sfx: [i32; 735] = std::array::from_fn(|_| {
        super::bus(std::array::from_fn(|i| {
            reference.channels[i].sample(
                ram,
                &controls[i],
                &reference.music,
                &mut reference.noise,
                paused,
            )
        }))
    });
    let expected: [[i16; 2]; 735] = std::array::from_fn(|sample| {
        if !paused && (0..64).contains(&reference.music.pattern) {
            reference.advance_music(ram, controls[0].dt);
        }
        let tracks = std::array::from_fn(|i| {
            let pcm = reference.tracks[i].sample(
                ram,
                &controls[i],
                &reference.music,
                &mut reference.noise,
                paused,
            );
            if reference.channels[i].main.id.is_some() {
                0
            } else {
                pcm
            }
        });
        [super::compress(sfx[sample] + super::bus(tracks)) as i16; 2]
    });
    assert_eq!(audio.render(ram), expected);
    let actual = serde_json::to_string(audio).unwrap();
    let expected = serde_json::to_string(&reference).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn pair_limiters_match_scalar_mixer_for_every_active_channel_mask() {
    let mut ram = square();
    for i in 1..4 {
        ram.copy_within(SOUND..SOUND + 68, SOUND + 68 * i);
    }
    for mask in 0..16 {
        let mut audio = Audio::default();
        for i in 0..4 {
            if mask & (1 << i) != 0 {
                audio.call(&ram, "sfx", &[i * ONE, i * ONE]);
            }
        }
        check_block(&mut audio, &ram);
    }
}

#[test]
fn idle_blocks_preserve_delay_phase_noise_and_filter_tails() {
    let mut ram = square();
    let mut audio = Audio::default();
    check_block(&mut audio, &ram);
    ram[SOUND..SOUND + 2].copy_from_slice(&[33 | 128, 15]);
    audio.call(&ram, "sfx", &[]);
    check_block(&mut audio, &ram);
    ram[0x5f2f] = 1;
    ram[0x5f41] = 0x10;
    ram[0x5f43] = 0xff;
    check_block(&mut audio, &ram);
    ram[0x5f41] = 0;
    for _ in 0..5 {
        check_block(&mut audio, &ram);
    }
    audio = serde_json::from_slice(&serde_json::to_vec(&audio).unwrap()).unwrap();
    check_block(&mut audio, &ram);
    ram[0x5f2f] = 0;
    check_block(&mut audio, &ram);
}

#[test]
fn pattern_change_wakes_idle_channel_mid_block() {
    let mut ram = square();
    ram[SONG..SONG + 8].copy_from_slice(&[0, 64, 64, 64, 64, 0, 64, 64]);
    ram[SOUND + 65..SOUND + 68].copy_from_slice(&[1, 3, 0]);
    let mut audio = Audio::default();
    audio.call(&ram, "music", &[]);
    check_block(&mut audio, &ram);
    assert_eq!(audio.stat(17), Some(0));
    check_block(&mut audio, &ram);
}

#[test]
fn pause_preserves_unplayed_note_and_stop_clears_it_on_idle() {
    let mut ram = square();
    let mut audio = Audio::default();
    audio.call(&ram, "sfx", &[]);
    ram[0x5f2f] = 1;
    check_block(&mut audio, &ram);
    audio.call(&ram, "sfx", &[-ONE]);
    check_block(&mut audio, &ram);
    ram[0x5f2f] = 0;
    check_block(&mut audio, &ram);
}
