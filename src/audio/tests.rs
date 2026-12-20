use super::Audio;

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

// Checkpoints from running the tiny RAM inputs below through FAKE-08
// 814991a's stereo path (Darwin arm64, initial libc rand state).
fn checkpoints(ram: &[u8]) -> [i16; 8] {
    let mut audio = Audio::default();
    assert_eq!(audio.call(ram, "sfx", &[]), Some(vec![0]));
    let block = audio.render(ram);
    assert!(block.iter().all(|[left, right]| left == right));
    [1, 24, 25, 100, 170, 366, 455, 734].map(|i| block[i][0])
}

#[test]
fn square_wave_attack_detune_and_filter_history() {
    let mut ram = square();
    assert_eq!(
        checkpoints(&ram),
        [24, 579, -603, 2414, 4095, 4095, 4095, -4095]
    );
    ram[SOUND + 64] = 144 + 24 + 16 + 4;
    ram[0x5f43] = 16;
    assert_eq!(
        checkpoints(&ram),
        [21, -473, -429, -780, 1224, 3407, 129, -2238]
    );
}

#[test]
fn custom_noise_clocks_even_at_start_of_fade_in() {
    let mut ram = square();
    ram[SOUND..SOUND + 2].copy_from_slice(&[24 | 64, 0x8e]);
    let child = SOUND + 68;
    ram[child..child + 2].copy_from_slice(&[33 | 128, 0x4f]);
    ram[child + 65..child + 68].copy_from_slice(&[2, 0, 1]);
    let mut a = Audio::default();
    a.call(&ram, "sfx", &[]);
    a.render(&ram);
    let mut b = a.clone();
    let next = a.render(&ram);
    assert_eq!(b.render(&ram), next);
    assert_eq!(
        checkpoints(&ram),
        [0, 33, 32, 347, -2270, 7295, -4361, -3248]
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
    a.render(&ram);
    assert_eq!(stat(&mut a, &ram, 24), 0);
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
