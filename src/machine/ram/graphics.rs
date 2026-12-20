//! Numeric drawing API following FAKE-08 814991a (graphics.cpp, picoluaapi.cpp,
//! PicoRam.h). See NOTICE-FAKE-08. All writable state lives on the bus.
use super::{Bus, Ram};

mod shapes;
mod sprites;
#[cfg(test)]
mod tests;

const PEN: usize = 0x5f25;
const DRAW: usize = 0x5f00;
const DISPLAY: usize = 0x5f10;

fn fixed(n: i32) -> i32 {
    n << 16
}

fn one(n: u8) -> Vec<i32> {
    vec![fixed(n.into())]
}

struct Args<'a>(&'a [i32]);

impl Args<'_> {
    // FAKE-08's implicit fix32 conversions truncate via double. PICO-8
    // takes the signed high word, as do FAKE-08's explicit integer casts.
    fn convert(&self, index: usize) -> i32 {
        self.convert_or(index, 0)
    }
    fn convert_or(&self, index: usize, default: i32) -> i32 {
        if crate::machine::PICO8 {
            self.or(index, default)
        } else {
            self.0.get(index).map_or(default, |v| v / 65536)
        }
    }

    fn int(&self, index: usize) -> i32 {
        self.or(index, 0)
    }

    fn or(&self, index: usize, default: i32) -> i32 {
        self.0.get(index).map_or(default, |v| v >> 16)
    }

    fn byte(&self, index: usize) -> u8 {
        self.int(index) as u8
    }

    fn flag(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(|&v| v != 0)
    }
}

impl Ram {
    fn camera_xy(&self) -> [i32; 2] {
        [self.word(0x5f28).into(), self.word(0x5f2a).into()]
    }

    fn bounds(&self) -> [i32; 4] {
        std::array::from_fn(|i| self.0[0x5f20 + i].min(128).into())
    }

    fn nibble(&self, base: usize, x: i32, y: i32) -> Option<u8> {
        if !(0..128).contains(&x) || !(0..128).contains(&y) {
            return None;
        }
        let packed = self.0[base + (y * 64 + x / 2) as usize];
        Some((packed >> ((x & 1) * 4)) & 15)
    }
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    /// Arguments and results are raw signed 16.16; boolean slots use zero/nonzero.
    pub(crate) fn graphics(&mut self, name: &str, args: &[i32]) -> Option<Vec<i32>> {
        let a = Args(args);
        let (x, y) = (a.int(0), a.int(1));
        let pen = self.ram.0[PEN];
        match name {
            "cls" => self.clear(a.byte(0)),
            "color" => {
                self.write(PEN, a.or(0, 6) as u8);
                return Some(one(pen));
            }
            // In FAKE-08 pset receives implicitly converted integers, unlike pget's
            // explicit fix32 casts, which use the signed high word.
            "pset" => self.pixel(
                a.convert(0) as i16,
                a.convert(1) as i16,
                a.convert_or(2, pen.into()) as u8,
            ),
            "pget" => {
                let [cx, cy] = self.ram.camera_xy();
                return Some(one(self
                    .ram
                    .nibble(self.ram.screen(), x - cx, y - cy)
                    .unwrap_or(0)));
            }
            "camera" => {
                let prev = self.ram.camera_xy();
                self.write_pair(0x5f28, x, y);
                return Some(prev.map(fixed).to_vec());
            }
            "cursor" => {
                let prev = [self.ram.0[0x5f26], self.ram.0[0x5f27]];
                if args.len() >= 3 {
                    self.write(PEN, a.byte(2));
                }
                self.write(0x5f26, x as u8);
                self.write(0x5f27, y as u8);
                return Some(prev.map(|v| fixed(v.into())).to_vec());
            }
            "clip" => {
                let new = if args.len() >= 4 {
                    let (x, y) = (a.convert(0), a.convert(1));
                    [x, y, x + a.convert(2), y + a.convert(3)]
                } else {
                    [0, 0, 128, 128]
                };
                // The return tuple is grouped by axis, unlike the register layout.
                let prev = [0, 2, 1, 3].map(|i| fixed(self.ram.0[0x5f20 + i].into()));
                for (i, v) in new.into_iter().enumerate() {
                    self.write(0x5f20 + i, v.clamp(0, 128) as u8);
                }
                return Some(prev.to_vec());
            }
            "fillp" => {
                // FAKE-08 reads transparency from bit 15 but returns it at bit 8.
                let prev =
                    fixed(self.ram.word(0x5f31).into()) | (i32::from(self.ram.0[0x5f33]) << 8);
                self.write(0x5f31, x as u8);
                self.write(0x5f32, (x >> 8) as u8);
                self.write(
                    0x5f33,
                    ((args.first().copied().unwrap_or(0) >> 15) & 1) as u8,
                );
                return Some(vec![prev]);
            }
            "pal" => return Some(self.palette(&a)),
            "palt" => {
                if args.len() >= 2 {
                    return Some(one(self.transparent(a.byte(0) & 15, a.flag(1)).into()));
                }
                let mask = a.or(0, 0x8000);
                let mut prev = 0;
                for i in 0..16 {
                    let bit = 0x8000 >> i;
                    if self.transparent(i, mask & bit != 0) {
                        prev |= bit;
                    }
                }
                return Some(vec![fixed(prev)]);
            }
            "line" => self.line(&a),
            "tline" => self.texture_line(&a),
            "rect" | "rectfill" => self.rectangle(&a, name == "rectfill"),
            "circ" | "circfill" => self.circle(&a, name == "circfill"),
            "spr" | "sspr" | "map" | "mapdraw" | "sget" | "sset" | "mget" | "mset" | "fget"
            | "fset" => return Some(self.sprites(name, &a)),
            _ => return None,
        }
        Some(Vec::new())
    }

    fn write_pair(&mut self, addr: usize, x: i32, y: i32) {
        for (offset, value) in [(0, x), (2, y)] {
            let [lo, hi] = (value as i16).to_le_bytes();
            self.write(addr + offset, lo);
            self.write(addr + offset + 1, hi);
        }
    }

    fn transparent(&mut self, index: u8, enabled: bool) -> bool {
        let addr = DRAW + usize::from(index);
        let prev = self.ram.0[addr];
        self.write(addr, (prev & !16) | (u8::from(enabled) << 4));
        prev & 0xf0 != 0
    }

    fn palette(&mut self, a: &Args<'_>) -> Vec<i32> {
        if a.0.len() < 2 {
            for i in 0..16 {
                if a.byte(0) == 0 {
                    let alpha = if i == 0 {
                        16
                    } else if a.0.is_empty() {
                        0
                    } else {
                        self.ram.0[DRAW + i] & 16
                    };
                    self.write(DRAW + i, i as u8 | alpha);
                }
                if a.0.is_empty() || a.byte(0) == 1 {
                    self.write(DISPLAY + i, i as u8);
                }
            }
            return Vec::new();
        }
        let i = usize::from(a.byte(0) & 15);
        let (addr, value) = match a.byte(2) {
            0 => (DRAW + i, (self.ram.0[DRAW + i] & 16) | (a.byte(1) & 15)),
            1 => (DISPLAY + i, a.byte(1) & 0x8f),
            _ => return one(0),
        };
        let prev = self.ram.0[addr] & 15;
        self.write(addr, value);
        one(prev)
    }
}
