//! Host-independent PICO-8 API. Numeric parameters arrive as raw 16.16 bits.
use super::{SAVE_SIZE, ram::Bus};
use crate::{
    audio::Audio,
    runtime::{Devices, Value},
};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Input {
    pub previous: u8,
    pub wait_for_release: bool,
    held: u8,
    pressed: u8,
    duration: [u32; 6],
}
pub(super) struct Console<'a, F> {
    pub bus: Bus<'a, F>,
    pub audio: &'a mut Audio,
    pub rom: &'a [u8],
    pub cart_id: &'a [u8; 32],
    pub key: &'a mut Option<[u8; 32]>,
    pub storage: &'a mut [u8; SAVE_SIZE],
    pub dirty: bool,
    pub buttons: u8,
    pub edges: u8,
    pub input: &'a mut Input,
    pub frame: u64,
    pub sampled: bool,
}
impl<F: FnMut(usize, u8, u8)> Devices for Console<'_, F> {
    fn sample(&mut self) {
        self.sampled = true;
        if self.input.wait_for_release {
            self.input.wait_for_release = self.buttons & 0x30 != 0;
            self.input.held = 0;
            self.input.pressed = 0;
            self.input.duration.fill(0);
            self.bus.write(0x5f4c, 0);
            return;
        }
        self.input.pressed = self.edges;
        self.input.held = self.buttons;
        self.bus.write(0x5f4c, self.buttons);
        let delay = match self.bus.ram.0[0x5f5c] {
            0 => 15,
            255 => return,
            n => u32::from(n),
        };
        // Input.cpp uses the delay register when a custom interval is enabled.
        let interval = if self.bus.ram.0[0x5f5d] == 0 {
            4
        } else {
            delay
        };
        for (i, n) in self.input.duration.iter_mut().enumerate() {
            *n = if self.buttons & (1 << i) == 0 {
                0
            } else {
                n.saturating_add(1)
            };
            if *n == delay || *n >= delay && n.is_multiple_of(interval) {
                self.input.pressed |= 1 << i;
            }
        }
    }
    fn random(&mut self, range: i32) -> i32 {
        let a = self.read(0x5f44, 4) as u32;
        let b = (self.read(0x5f48, 4) as u32)
            .rotate_left(16)
            .wrapping_add(a);
        self.write(0x5f44, 4, a.wrapping_add(b) as i32);
        self.write(0x5f48, 4, b as i32);
        b.checked_rem(range as u32).unwrap_or(0) as i32
    }
    fn call(&mut self, name: &str, args: &[Value]) -> Result<Vec<Value>, String> {
        let nums: Vec<i32> = args
            .iter()
            .enumerate()
            .map(|(i, v)| match (name, i) {
                ("spr", 5 | 6) | ("sspr", 8 | 9) | ("palt", 1) | ("fset", 2) => {
                    i32::from(v.truth()) << 16
                }
                _ => v.number(),
            })
            .collect();
        let raw = |i: usize| nums.get(i).copied().unwrap_or_default();
        let int = |i| raw(i) >> 16;
        let addr = int(0) as u16 as usize;
        let width = match name.as_bytes().last() {
            Some(b'4') => 4,
            Some(b'2') => 2,
            _ => 1,
        };
        let result = match name {
            "btn" | "btnp" => {
                let mask = if name == "btn" {
                    self.input.held
                } else {
                    self.input.pressed
                };
                if args.is_empty() {
                    Value::int(mask.into())
                } else {
                    Value::Bool(int(1) == 0 && addr < 6 && mask & (1 << addr) != 0)
                }
            }
            // FAKE-08 casts frameCount to fix32 *before* division. The
            // signed frame counter wrapping at 32768 is guest-visible.
            "time" | "t" => Value::Num(
                crate::fixed::binary("/", (self.frame as i32) << 16, 60 << 16).unwrap_or(0),
            ),
            "srand" => {
                let seed = if raw(0) == 0 {
                    0xdeadbeefu32 as i32
                } else {
                    raw(0)
                };
                self.write(0x5f44, 4, seed);
                self.write(0x5f48, 4, seed ^ 0xbead29bau32 as i32);
                for _ in 0..32 {
                    self.random(0);
                }
                return Ok(vec![]);
            }
            "peek" | "peek2" | "peek4" => {
                let count = if args.len() < 2 {
                    1
                } else {
                    int(1).clamp(0, 8192) as usize
                };
                return Ok((0..count)
                    .map(|i| Value::Num(self.read(addr + i * width, width)))
                    .collect());
            }
            "poke" | "poke2" | "poke4" => {
                for i in 0..args.len().saturating_sub(1).clamp(1, 8192) {
                    self.write(addr + i * width, width, raw(i + 1));
                }
                return Ok(vec![]);
            }
            "memcpy" | "memset" | "reload" => {
                self.transfer(
                    name,
                    addr,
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
            "dget" => Value::Num(if addr < 64 {
                self.read(0x5e00 + 4 * addr, 4)
            } else {
                0
            }),
            "dset" => {
                if addr < 64 {
                    self.write(0x5e00 + 4 * addr, 4, raw(1));
                }
                return Ok(vec![]);
            }
            "printh" | "menuitem" | "serial" => return Ok(vec![]),
            "print" => {
                let s = match args.first() {
                    Some(Value::Nil) => b"[nil]".to_vec(),
                    Some(Value::Function(_) | Value::Native(_)) => b"[function]".to_vec(),
                    Some(Value::Table(_) | Value::Thread(_)) | None => vec![],
                    Some(v) => v.bytes(),
                };
                let values = self.bus.print_text(&s, nums.get(1..).unwrap_or_default());
                return Ok(values.into_iter().map(Value::Num).collect());
            }
            _ => {
                if let Some(v) = self.audio.call(&self.bus.ram.0, name, &nums) {
                    return Ok(v.into_iter().map(Value::Num).collect());
                }
                if let Some(v) = self.bus.graphics(name, &nums) {
                    if matches!(name, "fget" | "palt") && args.len() == 2 {
                        return Ok(vec![Value::Bool(v.first().is_some_and(|n| *n != 0))]);
                    }
                    return Ok(v.into_iter().map(Value::Num).collect());
                }
                if name != "stat" {
                    return Err(format!("unsupported console API {name}"));
                }
                Self::status(addr)
            }
        };
        Ok(vec![result])
    }
}

impl<F> Console<'_, F> {
    fn status(addr: usize) -> Value {
        match addr {
            0 => Value::int(1),
            1 | 2 => Value::Num(32768),
            4 | 6 | 31 | 100 => Value::Bytes(vec![]),
            28 | 30 | 120..=122 => Value::Bool(false),
            101 => Value::Nil,
            108 => Value::int(32),
            5 => Value::int(22),
            7 | 8 => Value::int(60),
            _ => Value::int(0),
        }
    }
}
impl<F: FnMut(usize, u8, u8)> Console<'_, F> {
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
        bytes.extend(id);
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
