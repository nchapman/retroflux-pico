//! Run alone: the allocation counters cover the whole test process.
#[path = "../../../examples/support/mixer.rs"]
mod mixer;
use super::{Audio, ONE};
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::{alloc::System, hint::black_box, time::Instant};

#[global_allocator]
static ALLOC: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[test]
#[ignore = "run separately in release mode with --test-threads=1"]
fn mixer_blocks() {
    let ram = mixer::ram();
    for size in [735, 2196] {
        for case in mixer::CASES {
            measure(&ram, size, case);
        }
    }
}

// Eight blocks of mono PCM from 16dd3aa. Noise queues grow on first use.
fn reference(size: usize, name: &str) -> (&'static str, usize) {
    match (size, name) {
        (735, "solo") => (
            "148b3d4f0d9c0b9d183e8cbdcd7299038ab393eafa4e178ae9469df06b00ff1b",
            0,
        ),
        (735, "sfx") => (
            "42f560175bab2d7784971ce70b99e12e950be6db1f2b383c9e1002d2cf904b67",
            0,
        ),
        (735, "noise") => (
            "59a14aa7145d405267f5f63b2c8c452c06a521097da963b820453a45c1e3118d",
            4,
        ),
        (735, "notes") => (
            "9c4c239c95b1cf4ad60bdf91ea8f59335fb9d41ea1d84669f579ff598d74f645",
            0,
        ),
        (735, "filtered") => (
            "8f5f1d038de19d2cf950d852d10915c73246a74135b80142e15df52fdf8d7cfd",
            0,
        ),
        (735, "music") => (
            "3b59766fce1eb36f0fb1275af8fe88c5e3ee723e48a9e839615f148a9b366037",
            1,
        ),
        (735, "masked") => (
            "5437d6f024233567424458019018e325573751a91ed3c570fab5fa25f4dfcdb8",
            2,
        ),
        (2196, "solo") => (
            "7f7d77dbdaac3f33e0182ebe7a7ae3dd7aefe9501ae31dfbe4f6608acaf8a06e",
            0,
        ),
        (2196, "sfx") => (
            "c6d7645b6dead923a84803331bf365ff640f35337aaf9f5de7956aeb291a6a8a",
            0,
        ),
        (2196, "noise") => (
            "24d7217b18fee58327edaef9b7bcd6fd985aff3a055b37004480084d8580ce5e",
            4,
        ),
        (2196, "notes") => (
            "9d68e8de6e84b499d831b91972fb47db8ee23767527d5a514a2b8842914e41c8",
            0,
        ),
        (2196, "filtered") => (
            "23eafecf45f4a3d9842853c6689893020fb1335443fa42a2028445f3b10f4001",
            0,
        ),
        (2196, "music") => (
            "25d7bfdb0d03199ace322edadcd8dc04936175e35176745fe5d01cefac1a9816",
            1,
        ),
        (2196, "masked") => (
            "f3eab0741b5736b2161fc1575863ebec24a926732b0c46246a0013606786cbbb",
            2,
        ),
        _ => panic!("missing mixer reference for {size} {name}"),
    }
}

fn measure(ram: &[u8], size: usize, case: mixer::Case) {
    let mut audio = Audio::default();
    if case.music {
        audio.call(ram, "music", &[0]);
    }
    for (channel, &id) in case.effects.iter().enumerate() {
        audio.call(ram, "sfx", &[i32::from(id) * ONE, channel as i32 * ONE]);
    }
    let mut block = vec![[0; 2]; size];
    let mut hash = blake3::Hasher::new();
    let region = Region::new(ALLOC);
    for _ in 0..8 {
        audio.render_into(ram, &mut block);
        assert!(block.iter().any(|p| p[0] != 0));
        for pair in &block {
            assert_eq!(pair[0], pair[1]);
            hash.update(&pair[0].to_le_bytes());
        }
    }
    let warm = region.change();
    let timed = Region::new(ALLOC);
    let start = Instant::now();
    for _ in 0..128 {
        audio.render_into(ram, black_box(&mut block));
        black_box(&block);
    }
    let ns = start.elapsed().as_nanos() / 128;
    let stats = timed.change();
    let calls = stats.allocations + stats.reallocations + stats.deallocations;
    let name = case.name;
    println!(
        "{size} {name} {ns} ns/block {calls} steady calls {} {} warm allocs ({} bytes) state {}",
        hash.finalize(),
        warm.allocations,
        warm.bytes_allocated,
        blake3::hash(&serde_json::to_vec(&audio).unwrap())
    );
    let (expected, allocations) = reference(size, name);
    assert_eq!(hash.finalize().to_hex().as_str(), expected);
    assert_eq!(warm.allocations, allocations, "{size} {name}");
    assert_eq!(warm.reallocations + warm.deallocations, 0, "{size} {name}");
    assert_eq!(calls, 0, "{size} {name}");
}
