//! Run alone: the allocation counters cover the whole test process.
use super::{Audio, ONE, SOUND, square};
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::{alloc::System, hint::black_box, time::Instant};

#[global_allocator]
static ALLOC: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[test]
#[ignore = "run separately in release mode with --test-threads=1"]
fn mixer_blocks() {
    let mut ram = square();
    for i in 1..4 {
        let addr = SOUND + 68 * i;
        ram.copy_within(SOUND..SOUND + 68, addr);
        ram[addr] += i as u8;
    }
    // Warm-up PCM captured before the DSP integration (ee9dfb9).
    for (size, voices, expected) in [
        (
            735,
            1,
            "148b3d4f0d9c0b9d183e8cbdcd7299038ab393eafa4e178ae9469df06b00ff1b",
        ),
        (
            735,
            4,
            "42f560175bab2d7784971ce70b99e12e950be6db1f2b383c9e1002d2cf904b67",
        ),
        (
            2196,
            1,
            "7f7d77dbdaac3f33e0182ebe7a7ae3dd7aefe9501ae31dfbe4f6608acaf8a06e",
        ),
        (
            2196,
            4,
            "c6d7645b6dead923a84803331bf365ff640f35337aaf9f5de7956aeb291a6a8a",
        ),
    ] {
        let mut audio = Audio::default();
        for i in 0..voices {
            audio.call(&ram, "sfx", &[i * ONE, i * ONE]);
        }
        let mut block = vec![[0; 2]; size];
        let mut hash = blake3::Hasher::new();
        let region = Region::new(ALLOC);
        for _ in 0..8 {
            audio.render_into(&ram, &mut block);
            for pair in &block {
                assert_eq!(pair[0], pair[1]);
                hash.update(&pair[0].to_le_bytes());
            }
        }
        assert!(block.iter().any(|p| p[0] != 0));
        let start = Instant::now();
        for _ in 0..128 {
            audio.render_into(&ram, black_box(&mut block));
            black_box(&block);
        }
        let ns = start.elapsed().as_nanos() / 128;
        let stats = region.change();
        let calls = stats.allocations + stats.reallocations + stats.deallocations;
        assert_eq!(calls, 0, "{size} samples, {voices} voices");
        assert_eq!(hash.finalize().to_hex().as_str(), expected);
        println!(
            "{size} {voices} {ns} ns/block {calls} allocator calls {}",
            hash.finalize()
        );
    }
}
