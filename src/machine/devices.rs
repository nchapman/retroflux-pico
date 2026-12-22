//! Host-independent PICO-8 API. Numeric parameters arrive as raw 16.16 bits.
use super::{PLAYERS, SAVE_SIZE, ram::Bus};
use crate::{
    audio::Audio,
    runtime::{Devices, Poll, Value},
};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Input {
    // Preserve the original P1 checkpoint fields for single-player sessions.
    #[serde(flatten)]
    first: Pad,
    #[serde(default, skip_serializing_if = "unused_pads")]
    others: [Pad; PLAYERS - 1],
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Pad {
    // Last host sample is part of P8T2 checkpoints, not the guest edge detector.
    previous: u8,
    wait_for_release: bool,
    held: u8,
    pressed: u8,
    duration: [u32; 6],
}
fn unused_pads(pads: &[Pad; PLAYERS - 1]) -> bool {
    pads.iter().all(|pad| *pad == Pad::default())
}

impl Input {
    fn pads(&mut self) -> impl Iterator<Item = &mut Pad> {
        std::iter::once(&mut self.first).chain(&mut self.others)
    }

    pub fn latch(&mut self, buttons: [u8; PLAYERS], bios: bool) {
        for (pad, mask) in self.pads().zip(buttons) {
            pad.previous = mask;
            if bios {
                pad.wait_for_release = mask & 0x30 != 0;
            }
        }
    }
}

impl Pad {
    // BTNP ages once per update, with both registers in 30 Hz units.
    // Compare against the previous guest sample, not an intervening host step.
    fn update(&mut self, poll: Poll, ram: &[u8]) {
        let buttons = if self.wait_for_release {
            self.wait_for_release = self.previous & 0x30 != 0;
            0
        } else {
            self.previous
        };
        if buttons == 0 && self.held == 0 {
            self.pressed = 0;
            return;
        }
        let scale = if poll == Poll::Update60 { 2 } else { 1 };
        let delay = match ram[0x5f5c] {
            0 => 15,
            n => u32::from(n),
        } * scale;
        let rate = match ram[0x5f5d] {
            0 => 4,
            n => u32::from(n),
        } * scale;
        self.pressed = buttons & !self.held;
        self.held = buttons;
        for (i, duration) in self.duration.iter_mut().enumerate() {
            if buttons & (1 << i) == 0 {
                *duration = 0;
                continue;
            }
            let age = *duration;
            *duration = age.saturating_add(1);
            if ram[0x5f5c] != 255 && age >= delay && (age - delay).is_multiple_of(rate) {
                self.pressed |= 1 << i;
            }
        }
    }
}

pub(super) enum Command {
    Stop,
    Run(Vec<u8>),
}

pub(super) struct Console<'a, F> {
    pub command: Option<Command>,
    pub parameter: &'a [u8],
    pub bus: Bus<'a, F>,
    pub audio: &'a mut Audio,
    pub rom: &'a [u8],
    pub cart_id: &'a [u8; 32],
    pub key: &'a mut Option<[u8; 32]>,
    pub storage: &'a mut [u8; SAVE_SIZE],
    pub dirty: bool,
    pub timing: &'a mut super::timing::Timing,
    pub input: &'a mut Input,
    pub frame: u64,
    pub sampled: bool,
    pub skipped_draw: bool,
}
// The arithmetic is independent of the memory-mapped register transfers.
fn advance_rng<W: retroflux_cpu::Word<Bits = u32> + Clone>(a: W, b: W) -> (W, W) {
    let b = b.rotate_left(16).wrapping_add(a.clone());
    (a.wrapping_add(b.clone()), b)
}

#[test]
fn recorded_rng_matches_wide_register_arithmetic() {
    use retroflux_cpu::{operand_cases, record::Expr};
    let (x, y) = advance_rng(Expr::Input(0), Expr::Input(1));
    let words = [
        0,
        1,
        0xffff,
        0x10000,
        0x7fffffff,
        0x80000000,
        0xbead29ba,
        u32::MAX,
    ];
    for (a, b, ()) in operand_cases(words, [()]) {
        let swapped = (u64::from(b & 0xffff) << 16) | u64::from(b >> 16);
        let sum = swapped + u64::from(a);
        let expected = ((sum + u64::from(a)) as u32, sum as u32);
        let read = |i: usize| [a, b][i];
        assert_eq!((x.eval(read), y.eval(read)), expected);
        assert_eq!(advance_rng(a, b), expected);
    }
}

impl<F: FnMut(usize, u8, u8)> Devices for Console<'_, F> {
    fn charge_cpu(&mut self, cycles: u32) {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Cycles.add(u64::from(cycles));
        self.bus.cycles = self.bus.cycles.saturating_add(cycles);
    }
    fn draw_due(&mut self) -> bool {
        self.skipped_draw = !self.timing.draw_due();
        #[cfg(feature = "profile")]
        crate::profile::Counter::DrawSkipped.add(u64::from(self.skipped_draw));
        !self.skipped_draw
    }
    fn sample(&mut self, poll: Poll) {
        self.timing.poll(poll, &mut self.bus.cycles);
        // A manual loop needs flip() to poll, but an explicit flip in a
        // callback must not consume the same step's edge a second time.
        if poll == Poll::AfterDraw || (poll == Poll::Flip && self.sampled) {
            return;
        }
        self.sampled = true;
        for (port, pad) in self.input.pads().enumerate() {
            pad.update(poll, &self.bus.ram.0);
            let addr = 0x5f4c + port;
            if port == 0 || self.bus.ram.0[addr] != pad.held {
                self.bus.write(addr, pad.held);
            }
        }
    }
    fn random(&mut self, range: i32) -> i32 {
        if range == 0 {
            return 0;
        }
        let (a, b) = advance_rng(self.read(0x5f48, 4) as u32, self.read(0x5f44, 4) as u32);
        self.write(0x5f48, 4, a as i32);
        self.write(0x5f44, 4, b as i32);
        b.checked_rem(range as u32).unwrap_or(0) as i32
    }
    fn sample_graphics(&self, name: &str, a: i32, b: i32) -> i32 {
        self.bus.ram.sample_graphics(name, a, b)
    }
    fn call(&mut self, name: &str, args: &[Value]) -> Result<Vec<Value>, String> {
        // Include variable graphics costs charged on the bus, but not guest
        // dispatch. Both counters use the same estimates as draw scheduling.
        let before = self.bus.cycles;
        self.charge_cpu(super::timing::api_cost(name, args));
        let result = self.device_call(name, args);
        self.timing.charge_api(self.bus.cycles - before);
        result
    }
}

impl<F: FnMut(usize, u8, u8)> Console<'_, F> {
    fn device_call(&mut self, name: &str, args: &[Value]) -> Result<Vec<Value>, String> {
        let raw = |i: usize| args.get(i).map_or(0, Value::number);
        let int = |i| raw(i) >> 16;
        let address = || int(0) as u16 as usize;
        let width = match name.as_bytes().last() {
            Some(b'4') => 4,
            Some(b'2') => 2,
            _ => 1,
        };
        let result = match name {
            "btn" | "btnp" => self.buttons(name == "btnp", args),
            // PICO-8 0.2.7 -x starts at tick 2 and advances before the
            // first callback. The first update60 shares the init host step.
            "time" | "t" => {
                let ticks = if self.frame == 1 && !self.sampled {
                    2
                } else {
                    self.frame.wrapping_add(2)
                };
                let ticks = ticks.wrapping_add(u64::from(self.timing.extra_ticks(self.bus.cycles)));
                Value::Num(((u128::from(ticks) << 16) / 60) as i32)
            }
            "srand" => {
                let bits = raw(0) & i32::MAX;
                let seed = match bits {
                    0 => 0xdeadbeefu32 as i32,
                    n => n,
                };
                self.write(0x5f48, 4, seed);
                self.write(0x5f44, 4, seed ^ 0xbead29bau32 as i32);
                for _ in 0..32 {
                    // Seed warm-up must advance even when rnd(0) would not.
                    self.random(1);
                }
                return Ok(vec![]);
            }
            "peek" | "peek2" | "peek4" => {
                let addr = address();
                let count = if args.len() < 2 {
                    1
                } else {
                    // Signed 16.16 already bounds a single read to 32,767 values.
                    int(1).max(0) as usize
                };
                return Ok((0..count)
                    .map(|i| Value::Num(self.read(addr + i * width, width)))
                    .collect());
            }
            "poke" | "poke2" | "poke4" => {
                let addr = address();
                for i in 0..args.len().saturating_sub(1).clamp(1, 8192) {
                    self.write(addr + i * width, width, raw(i + 1));
                }
                return Ok(vec![]);
            }
            "memcpy" | "memset" | "reload" => {
                self.transfer(
                    name,
                    address(),
                    int(1) as u16 as usize,
                    if name == "reload" && args.len() < 3 {
                        self.rom.len()
                    } else {
                        int(2) as u16 as usize
                    },
                );
                return Ok(vec![]);
            }
            "cartdata" => Value::Bool(self.cartdata(args.first())),
            "dget" | "dset" if self.key.is_none() => {
                return Err(format!("{name} called before cartdata()"));
            }
            "dget" => Value::Num(match address() {
                addr @ 0..64 => self.read(0x5e00 + 4 * addr, 4),
                _ => 0,
            }),
            "dset" => {
                let addr = address();
                if addr < 64 {
                    self.write(0x5e00 + 4 * addr, 4, raw(1));
                }
                return Ok(vec![]);
            }
            "serial" if address() == 0x808 => {
                let count = int(2).max(0);
                self.audio.queue_pcm(count as u16);
                Value::int(count)
            }
            "run" => {
                let parameter = match args.first() {
                    None | Some(Value::Nil) => vec![],
                    Some(value) => value.bytes(),
                };
                self.bus.restart(self.rom);
                self.command = Some(Command::Run(parameter));
                return Ok(vec![]);
            }
            "stop" => {
                self.command = Some(Command::Stop);
                return Ok(vec![]);
            }
            "printh" | "menuitem" | "serial" => return Ok(vec![]),
            "print" => {
                let formatted;
                let text: &[u8] = match args.first() {
                    Some(Value::Nil) => b"[nil]",
                    Some(Value::Function(_) | Value::Native(_)) => b"[function]",
                    Some(Value::Table(_) | Value::Thread(_)) | None => &[],
                    Some(Value::Bytes(bytes)) => bytes,
                    Some(v) => {
                        formatted = v.bytes();
                        &formatted
                    }
                };
                let coords = [raw(1), raw(2), raw(3)];
                let count = args.len().saturating_sub(1).min(coords.len());
                let values = self.bus.print_text(text, &coords[..count]);
                return Ok(values.into_iter().map(Value::Num).collect());
            }
            _ => return self.numeric_call(name, args),
        };
        Ok(vec![result])
    }
}

impl<F> Console<'_, F> {
    fn buttons(&self, edges: bool, args: &[Value]) -> Value {
        // btn reads writable hardware registers. btnp reads the sampled
        // edges, which guest writes must not manufacture.
        let mask = |port: usize| {
            if !edges {
                self.bus.ram.0[0x5f4c + port] & 63
            } else if port == 0 {
                self.input.first.pressed
            } else {
                self.input.others[port - 1].pressed
            }
        };
        let Some(button) = args.first() else {
            return Value::int(u16::from_le_bytes([mask(0), mask(1)]).into());
        };
        let port = (args.get(1).map_or(0, Value::number) >> 16) as usize;
        let bit = (button.number() >> 16) as usize;
        Value::Bool(port < PLAYERS && bit < 6 && mask(port) & (1 << bit) != 0)
    }

    fn status(&self, addr: usize) -> Value {
        match addr {
            0 => Value::int(1),
            4 | 31 | 100 => Value::string(vec![]),
            28 | 30 | 120..=122 => Value::Bool(false),
            101 => Value::Nil,
            109 | 111 => Value::int(256),
            5 => Value::int(43),
            6 => Value::string(self.parameter.to_vec()),
            7 | 8 => Value::int(self.timing.frame_rate(addr == 8)),
            _ => Value::int(0),
        }
    }
}
impl<F: FnMut(usize, u8, u8)> Console<'_, F> {
    fn numeric_call(&mut self, name: &str, args: &[Value]) -> Result<Vec<Value>, String> {
        // Keep even a full sspr call on the stack, preserving arity for extra arguments.
        let mut inline = [0; 10];
        let mut extra;
        let nums = if let Some(nums) = inline.get_mut(..args.len()) {
            nums
        } else {
            extra = vec![0; args.len()];
            extra.as_mut_slice()
        };
        let flags = match name {
            "spr" => 5..7,
            "sspr" => 8..10,
            "palt" => 1..2,
            "fset" => 2..3,
            _ => 0..0,
        };
        for (i, (dest, arg)) in nums.iter_mut().zip(args).enumerate() {
            *dest = if flags.contains(&i) {
                i32::from(arg.truth()) << 16
            } else {
                arg.number()
            };
        }
        if matches!(name, "sfx" | "music" | "stat") {
            if let Some(v) = self.audio.call(&self.bus.ram.0, name, nums) {
                return Ok(v.into_iter().map(Value::Num).collect());
            }
            if name == "stat" {
                let addr = nums.first().copied().unwrap_or_default() >> 16;
                if matches!(addr, 1 | 2) {
                    return Ok(vec![self.timing.usage(self.bus.cycles, addr == 2)]);
                }
                if addr == 108 {
                    return Ok(vec![Value::int(self.audio.queued_pcm().into())]);
                }
                return Ok(vec![self.status(addr as u16 as usize)]);
            }
        }
        let values = self
            .bus
            .graphics(name, nums)
            .ok_or_else(|| format!("unsupported console API {name}"))?;
        if matches!(name, "fget" | "palt") && args.len() == 2 {
            return Ok(vec![Value::Bool(values.first().is_some_and(|n| *n != 0))]);
        }
        Ok(values.into_iter().map(Value::Num).collect())
    }
    fn transfer(&mut self, name: &str, addr: usize, from: usize, len: usize) {
        let len = len.min(65536 - addr);
        match name {
            "memset" => {
                for i in 0..len {
                    self.bus.write(addr + i, from as u8);
                }
            }
            "memcpy" => {
                let bytes = self.bus.ram.0[from..(from + len).min(65536)].to_vec();
                for (i, b) in bytes.into_iter().enumerate() {
                    self.bus.write(addr + i, b);
                }
            }
            _ => {
                for (i, &b) in self.rom.iter().skip(from).take(len).enumerate() {
                    self.bus.write(addr + i, b);
                }
            }
        }
    }
    fn read(&self, addr: usize, width: usize) -> i32 {
        let mut bytes = [0; 4];
        for (i, b) in bytes[..width].iter_mut().enumerate() {
            *b = self.bus.ram.0[(addr + i) & 65535];
        }
        let v = i32::from_le_bytes(bytes);
        if width == 4 { v } else { v << 16 }
    }
    fn write(&mut self, addr: usize, width: usize, v: i32) {
        let v = if width == 4 { v } else { v >> 16 };
        for (i, b) in v.to_le_bytes().into_iter().take(width).enumerate() {
            let at = (addr + i) & 65535;
            self.bus.write(at, b);
            if (0x5e00..0x5f00).contains(&at)
                && let Some(key) = self.key
            {
                if self.storage[..32] != *key {
                    self.storage[..32].copy_from_slice(key);
                    self.storage[32..].fill(0);
                }
                self.storage[32 + at - 0x5e00] = b;
                self.dirty = true;
            }
        }
    }
    fn cartdata(&mut self, value: Option<&Value>) -> bool {
        let Some(Value::Bytes(id)) = value else {
            return false;
        };
        if self.key.is_some()
            || !(1..=64).contains(&id.len())
            || !id
                .iter()
                .all(|c| matches!(c,b'a'..=b'z'|b'0'..=b'9'|b'-'|b'_'))
        {
            return false;
        }
        let mut bytes = self.cart_id.to_vec();
        bytes.extend_from_slice(id);
        let key = *blake3::hash(&bytes).as_bytes();
        *self.key = Some(key);
        if self.storage[..32] != key {
            return false;
        }
        for (i, &b) in self.storage[32..].iter().enumerate() {
            self.bus.write(0x5e00 + i, b);
        }
        true
    }
}
