//! Generated sound RAM shared between the isolated mixer and SDK benchmark.
#[derive(Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    pub music: bool,
    pub effects: &'static [u8],
}

pub const CASES: [Case; 7] = [
    Case {
        name: "solo",
        music: false,
        effects: &[0],
    },
    Case {
        name: "sfx",
        music: false,
        effects: &[0, 1, 2, 3],
    },
    Case {
        name: "noise",
        music: false,
        effects: &[4, 5, 6, 7],
    },
    Case {
        name: "notes",
        music: false,
        effects: &[8, 9, 10, 11],
    },
    Case {
        name: "filtered",
        music: false,
        effects: &[12, 13, 14, 15],
    },
    Case {
        name: "music",
        music: true,
        effects: &[],
    },
    Case {
        name: "masked",
        music: true,
        effects: &[5, 11],
    },
];

pub fn ram() -> Vec<u8> {
    let mut ram = vec![0; 65536];
    // One repeating pattern. Mask the first two tracks in the mixed case;
    // the hidden noise track must still draw from the shared stream.
    ram[0x3100..0x3104].copy_from_slice(&[128 | 4, 128 | 8, 10, 15]);
    for id in 0..16 {
        let base = 0x3200 + id * 68;
        let sound = &mut ram[base..base + 68];
        let channel = (id % 4) as u8;
        if id < 4 {
            sound[..2].copy_from_slice(&[225 + channel, 14]);
            sound[65..].copy_from_slice(&[8, 0, 1]);
            continue;
        }
        // Stagger note boundaries. Detune, echo and damp the nonplain bank.
        sound[64..].copy_from_slice(&[if id >= 12 { 8 + 24 + 72 } else { 0 }, 2 + channel, 0, 16]);
        for (i, note) in sound[..32].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let n = i as u8 + channel;
            let wave = if id < 8 {
                6
            } else {
                [0, 2, 4, 7][usize::from(n % 4)]
            };
            let key = 18 + (n * 7) % 38;
            let volume = 7 - n % 4;
            note[0] = key | wave << 6;
            note[1] = wave >> 2 | volume << 1 | (n % 8) << 4;
        }
    }
    ram
}
