//! ROM-free SDK witness and opt-in ABI parity test. Run the latter with:
//! cargo test --locked --release --test adapter -- --ignored
#[path = "adapter/export.rs"]
mod export;
#[path = "../examples/support/mod.rs"]
mod support;

use native_retroflux_pico::Core;
use retroflux_compare::{
    capture::{Capture, Output},
    parity::{Frame, buttons},
};
use retroflux_core::{Button, SaveState, Session, Step};
use retroflux_sdk::{Content, NativeSession};

// Cold load, queued VM, then both audio phases with a suspended guest and
// a looping square wave. Leave a nonempty continuation after every branch.
const BRANCHES: [usize; 4] = [0, 1, 3, 4];
const STEPS: usize = 8;

fn cartridge(background: u8) -> Vec<u8> {
    let code = format!(
        "
        poke(0x3200,225,14)
        poke(0x3241,8,0,1)
        sfx(0)
        local x=8
        while true do
            cls({background})
            pset(x,0,7)
            flip()
            if btn(1) then x+=1 end
            if btn(0) then x-=1 end
            if btnp(4) then x+=4 end
            if btnp(1,1) then x+=2 end
            if btn(0,3) then x-=1 end
        end"
    );
    support::cart(code.as_bytes())
}

fn input(step: usize) -> Frame {
    use Button::{B, Left, Right};
    match step {
        2 | 3 => buttons(&[(0, Right), (1, Right)]),
        4 | 5 => buttons(&[(0, Left), (0, B), (3, Left)]),
        7 => buttons(&[(0, B)]),
        _ => Frame::default(),
    }
}

struct Observation {
    video: Vec<u8>,
    audio: Vec<u8>,
    av: Vec<u8>,
}

impl From<Output<'_>> for Observation {
    fn from(output: Output<'_>) -> Self {
        Self {
            video: output.video.to_vec(),
            audio: output.audio.to_vec(),
            av: output.av.unwrap().to_vec(),
        }
    }
}

struct Witness {
    options: &'static [(&'static str, &'static str)],
    png: Vec<u8>,
    frames: Vec<Observation>,
    states: Vec<Vec<u8>>,
}

impl Witness {
    // This session never resets or restores. A shared bug in both adapters'
    // rewind paths must not make a divergent continuation look correct.
    fn record(background: u8) -> Self {
        Self::configured(background, &[])
    }

    fn configured(background: u8, options: &'static [(&str, &str)]) -> Self {
        let png = cartridge(background);
        let mut session =
            NativeSession::<Core>::load_with_options(Content::Bytes(&png), options).unwrap();
        let mut capture = Capture::default();
        let mut states = vec![];
        let mut frames = vec![];
        for step in 0..=STEPS {
            capture.begin();
            let mut pad = input(step);
            let mut host = capture.host(&mut pad);
            if step > 0 {
                assert_eq!(session.step(&mut host).unwrap(), Step::Continue);
                frames.push(capture.finish().unwrap().into());
            }
            states.push(session.capture_state(&mut capture.host(&mut pad)).unwrap());
        }
        Self {
            options,
            png,
            frames,
            states,
        }
    }
}

#[test]
fn guest_moves_on_held_directions_and_action_edges_with_active_sound() {
    let witness = Witness::record(1);
    // flip samples all ports for the following resume. P2 moves on the
    // initial edge only; P4 moves on both held frames.
    let positions = [
        None,
        Some(8),
        Some(11),
        Some(12),
        Some(14),
        Some(12),
        Some(12),
        Some(16),
    ];
    for (index, (frame, x)) in witness.frames.iter().zip(positions).enumerate() {
        let step = index + 1;
        assert_eq!(frame.video.len(), 12 + 128 * 128 * 4);
        assert_eq!(&frame.video[8..12], &1u32.to_le_bytes());
        let row = &frame.video[12..12 + 128 * 4];
        let marker = row
            .as_chunks::<4>()
            .0
            .iter()
            .position(|color| color != &row[..4]);
        assert_eq!(marker, x, "step {step}: player position");
        assert_eq!(frame.audio.len(), if index % 2 == 0 { 735 * 4 } else { 0 });
        assert_eq!(
            frame.audio.iter().any(|&b| b != 0),
            index >= 2 && index % 2 == 0,
            "step {step}: sound"
        );
    }
}
