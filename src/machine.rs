//! One console instance. The compiled cartridge is immutable; only guest
//! execution, devices and phase participate in a checkpoint.
mod checkpoint;
mod devices;
mod ram;
mod timing;
use crate::{
    audio::Audio,
    cart::Cart,
    runtime::{Program, Vm},
};
use devices::{Command, Console, Input};
use ram::Ram;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

const PLAYERS: usize = 8;
pub(crate) const SIZE: usize = 128;
pub(crate) const STATE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const SAVE_SIZE: usize = 32 + 256;
const VERSION: &[u8] = b"P8T2";
const COMPRESSED: &[u8] = b"P8Z2";
const RAM_END: usize = 36 + 65536;

// Legacy checkpoints always counted one step on the next update.
#[derive(Clone, Copy, Serialize, Deserialize, Default)]
enum PacedSteps {
    Waiting = 0,
    #[default]
    Single = 1,
    Pair = 2,
}

#[derive(Serialize, Deserialize, Default)]
struct State {
    frames: u64,
    // Keep the host audio phase independent of a guest run() restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<(u64, Vec<u8>)>,
    // The next update earns both steps after a 30 Hz yield or missed 60 Hz draw.
    #[serde(default)]
    paced_steps: PacedSteps,
    vm: Option<Vm>,
    input: Input,
    timing: timing::Timing,
    audio: Audio,
    key: Option<[u8; 32]>,
}

pub(crate) struct Machine {
    cart: Cart,
    program: OnceCell<Result<Program, String>>,
    ram: Ram,
    state: State,
    rebind_storage: bool,
    pub paced: bool,
}
#[cfg(test)]
#[path = "../examples/support/mod.rs"]
mod support;

#[test]
fn rejected_vm_leaves_cold_machine_uninitialized_and_restorable() {
    let cart = support::cart(b"cls(8) flip() cls(1) flip()");
    let mut cold = Machine::new(&cart).unwrap();
    let mut before = vec![0; STATE_BYTES];
    cold.save(&mut before).unwrap();

    let mut running = Machine::new(&cart).unwrap();
    let mut storage = [0; SAVE_SIZE];
    for _ in 0..2 {
        running
            .step([0; PLAYERS], |_, _, _| {}, &mut storage)
            .unwrap();
    }
    let mut good = vec![0; STATE_BYTES];
    running.save(&mut good).unwrap();
    // Use the real writer so the bad PC reaches validation past the checksum.
    let mut vm = serde_json::to_value(&running.state.vm).unwrap();
    vm["frames"][0]["pc"] = serde_json::json!(usize::MAX);
    running.state.vm = serde_json::from_value(vm).unwrap();
    let mut scratch = vec![0; STATE_BYTES];
    running.save(&mut scratch).unwrap();
    assert_eq!(cold.restore(&scratch), Err("invalid suspended instruction"));
    assert!(cold.program.get().is_none());
    assert!(!cold.rebind_storage);
    cold.save(&mut scratch).unwrap();
    assert!(scratch == before);

    cold.restore(&good).unwrap();
    cold.step([0; PLAYERS], |_, _, _| {}, &mut storage).unwrap();
    assert_eq!(cold.pixels()[0][0], 0x194a);
}

impl Machine {
    pub fn new(bytes: &[u8]) -> Result<Self, &'static str> {
        let cart = Cart::load(bytes)?;
        let ram = Ram::new(&cart.rom);
        Ok(Self {
            cart,
            program: OnceCell::new(),
            ram,
            state: State::default(),
            rebind_storage: false,
            paced: false,
        })
    }
    pub fn reset(&mut self) {
        self.ram = Ram::new(&self.cart.rom);
        self.state = State::default();
        self.rebind_storage = false;
    }
    pub fn paced_audio(&mut self) -> Option<[[i16; 2]; 2196]> {
        // One 2196-sample callback per twelve 183-sample ticks. Accumulate
        // half samples at 60 Hz, excluding the pre-cart BIOS step.
        let elapsed = self.state.frames.saturating_sub(1);
        let earned = self.state.paced_steps as u64 * 735;
        if (elapsed % 4392) * 735 % 4392 >= earned || elapsed == 0 {
            return None;
        }
        let mut buffer = [[0; 2]; 2196];
        self.state.audio.render_into(&self.ram.0, &mut buffer);
        Some(buffer)
    }
    pub fn audio_due(&self) -> bool {
        self.state.frames.is_multiple_of(2)
    }
    pub fn audio(&mut self) -> [[i16; 2]; 735] {
        self.state.audio.render(&self.ram.0)
    }
    pub fn pixels(&self) -> [[u16; SIZE]; SIZE] {
        self.ram.pixels()
    }
    pub fn step(
        &mut self,
        buttons: [u8; PLAYERS],
        store: impl FnMut(usize, u8, u8),
        storage: &mut [u8; SAVE_SIZE],
    ) -> Result<bool, String> {
        let state = &mut self.state;
        // A state-only restore must not roll back a live, host-owned save.
        if std::mem::take(&mut self.rebind_storage)
            && let Some(key) = state.key
        {
            let data = &mut self.ram.0[0x5e00..0x5f00];
            if storage[..32] == key {
                data.copy_from_slice(&storage[32..]);
            } else {
                data.fill(0);
            }
        }
        state.input.latch(buttons, state.frames == 0);
        if state.frames == 0 {
            state.audio.desktop_start();
            state.frames = 1;
            #[cfg(feature = "profile")]
            crate::profile::step(false);
            return Ok(false);
        }
        let program = self
            .program
            .get_or_init(|| Program::compile(&self.cart.source))
            .as_ref()
            .map_err(Clone::clone)?;
        if state.vm.is_none() {
            let mut vm = Vm::new();
            vm.install()?;
            state.vm = Some(vm);
        }
        state.audio.advance_fade(&self.ram.0);
        let (epoch, parameter) = state
            .launch
            .as_ref()
            .map_or((0, &[][..]), |(start, p)| (*start, p.as_slice()));
        let mut console = Console {
            command: None,
            parameter,
            bus: self.ram.bus(store),
            audio: &mut state.audio,
            rom: &self.cart.rom,
            cart_id: self.cart.id.as_bytes(),
            key: &mut state.key,
            storage,
            dirty: false,
            input: &mut state.input,
            timing: &mut state.timing,
            frame: state.frames.wrapping_sub(epoch),
            sampled: false,
            skipped_draw: false,
        };
        console.bus.cycles = console.timing.pending;
        state
            .vm
            .as_mut()
            .ok_or("missing VM")?
            .run(program, &mut console)?;
        console.timing.pending = console.bus.cycles;
        #[cfg(feature = "profile")]
        crate::profile::step(console.sampled);
        if self.paced {
            state.paced_steps = if !console.sampled {
                PacedSteps::Waiting
            } else if matches!(state.paced_steps, PacedSteps::Waiting) {
                PacedSteps::Pair
            } else if console.skipped_draw {
                // A missed 60 Hz draw runs the catch-up update before
                // the desktop mixer consumes the next callback.
                PacedSteps::Waiting
            } else {
                PacedSteps::Single
            };
        }
        state.frames = state.frames.wrapping_add(1);
        let dirty = console.dirty;
        if let Some(command) = console.command {
            // Defer re-entry until the next step so even unconditional run()
            // cannot restart indefinitely within a single host call.
            let (vm, launch) = match command {
                Command::Stop => (Vm::stopped(), None),
                Command::Run(parameter) => {
                    let mut vm = Vm::new();
                    vm.install()?;
                    (vm, Some((state.frames.wrapping_sub(1), parameter)))
                }
            };
            *state = State {
                frames: state.frames,
                vm: Some(vm),
                launch,
                ..State::default()
            };
        }
        Ok(dirty)
    }
    pub fn save(&self, bytes: &mut [u8]) -> Result<(), &'static str> {
        if bytes.len() != STATE_BYTES {
            return Err("wrong state length");
        }
        let (payload, checksum) = bytes.split_at_mut(STATE_BYTES - 32);
        let mut version = VERSION;
        payload[4..36].copy_from_slice(self.cart.id.as_bytes());
        payload[36..RAM_END].copy_from_slice(&self.ram.0);
        let mut dst = &mut payload[RAM_END + 4..];
        if serde_json::to_writer(&mut dst, &self.state).is_err() {
            // Keep existing snapshots and the frontend's fixed buffer size. Only
            // pay for compression when the expanded guest heap won't fit.
            dst = &mut payload[RAM_END + 4..];
            let used = checkpoint::compress(&self.state, dst)?;
            dst = &mut dst[used..];
            version = COMPRESSED;
        }
        let unused = dst.len();
        dst.fill(0);
        payload[..4].copy_from_slice(version);
        let used = (payload.len() - RAM_END - 4 - unused) as u32;
        payload[RAM_END..RAM_END + 4].copy_from_slice(&used.to_le_bytes());
        checksum.copy_from_slice(blake3::hash(payload).as_bytes());
        Ok(())
    }
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() != STATE_BYTES {
            return Err("wrong state length");
        }
        let (payload, checksum) = bytes.split_at(STATE_BYTES - 32);
        let compressed = &payload[..4] == COMPRESSED;
        if (!compressed && &payload[..4] != VERSION)
            || &payload[4..36] != self.cart.id.as_bytes()
            || checksum != blake3::hash(payload).as_bytes()
        {
            return Err("wrong cartridge, version or damaged state");
        }
        let size = u32::from_le_bytes(
            payload[RAM_END..RAM_END + 4]
                .try_into()
                .map_err(|_| "bad header")?,
        ) as usize;
        let data = payload[RAM_END + 4..]
            .get(..size)
            .ok_or("invalid state size")?;
        let decoded;
        let data = if compressed {
            decoded =
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, checkpoint::MAX_JSON)
                    .map_err(|_| "invalid compressed state")?;
            &decoded
        } else {
            data
        };
        let mut state: State = serde_json::from_slice(data).map_err(|_| "invalid state data")?;
        if state.vm.is_some() != (state.frames > 1) {
            return Err("invalid frame phase");
        }
        if let Some(vm) = &mut state.vm {
            if let Some(program) = self.program.get() {
                vm.validate(program.as_ref().map_err(|_| "invalid guest program")?)?;
            } else {
                // Reject a bad snapshot without even populating the cold program cache.
                let program =
                    Program::compile(&self.cart.source).map_err(|_| "invalid guest program")?;
                vm.validate(&program)?;
                self.program = OnceCell::from(Ok(program));
            }
        }
        self.ram.0.copy_from_slice(&payload[36..RAM_END]);
        self.state = state;
        self.rebind_storage = true;
        Ok(())
    }
}
