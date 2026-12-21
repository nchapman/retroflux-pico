//! Text API derived from FAKE-08 814991a, printHelper.cpp, picoluaapi.cpp
//! and graphics.cpp (jtothebell and contributors, MIT; see NOTICE-FAKE-08).
//! The built-in lettering is original; guest bitmaps are read live from RAM.
use super::Bus;

mod raster;
#[cfg(test)]
mod tests;
#[cfg(not(console_font))]
mod tiny;
#[cfg(console_font)]
mod tiny {
    const FONT: &[u8; 2048] = include_bytes!(env!("PICO_FONT"));
    pub(super) fn rows(code: u8) -> [u8; 8] {
        std::array::from_fn(|i| FONT[usize::from(code) * 8 + i])
    }
}

const PEN: usize = 0x5f25;
const X: usize = 0x5f26;
const Y: usize = 0x5f27;
const FONT: usize = 0x5600;
const ACTIVE: u8 = 1;
const WIDE: u8 = 4;
const TALL: u8 = 8;
const SOLID: u8 = 16;
const INVERT: u8 = 32;
const STRIPE: u8 = 64;
const CUSTOM: u8 = 128;

#[derive(Default)]
struct Layout {
    x: i32,
    y: i32,
    home: (i32, i32),
    previous: (i32, i32),
    tab: i32,
    wrap: i32,
    width: i32,
    height: i32,
    line: i32,
    force_width: Option<i32>,
    force_height: Option<i32>,
    mode: u8,
    ink: u8,
    paper: Option<u8>,
    outline: u8,
    neighbors: u8,
    underline: bool,
    suppress_feed: bool,
}

impl Layout {
    fn newline(&mut self) {
        self.x = self.home.0;
        self.y += if self.line == 0 { 6 } else { self.line };
        self.line = 0;
    }

    fn font(&mut self, custom: bool, ram: &[u8]) {
        if custom {
            self.mode |= CUSTOM;
            self.width = ram[FONT].into();
            self.height = ram[FONT + 2].into();
        } else {
            self.mode &= !CUSTOM;
            self.width = 4;
            self.height = 6;
        }
    }

    fn effect(&mut self, code: u8, on: bool) {
        if !on && self.mode == 0 {
            return;
        }
        let bits = match code {
            b'w' => WIDE,
            b't' => TALL,
            b'=' => STRIPE,
            b'p' => WIDE | TALL | STRIPE,
            b'i' => INVERT,
            b'b' => 2, // Padding is latched but not rendered by this revision.
            b'#' => SOLID,
            _ => return,
        };
        if bits & WIDE != 0 {
            self.width = if on { 8 } else { 4 };
        }
        if bits & TALL != 0 {
            self.height = if on { 12 } else { 6 };
        }
        if on {
            self.mode |= ACTIVE | bits;
        } else {
            self.mode &= !bits;
        }
    }
}

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn number(&mut self) -> Option<i32> {
        Some(match self.byte()? {
            n @ b'0'..=b'9' => i32::from(n - b'0'),
            n @ b'a'.. => i32::from(n - b'a') + 10,
            _ => 0,
        })
    }

    fn hex(&mut self, digits: usize) -> Option<usize> {
        let (bytes, rest) = self.0.split_at_checked(digits)?;
        self.0 = rest;
        usize::from_str_radix(std::str::from_utf8(bytes).ok()?, 16).ok()
    }
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    /// `args` excludes the string. Both coordinates and result use raw 16.16.
    pub(crate) fn print_text(&mut self, text: &[u8], args: &[i32]) -> Vec<i32> {
        let implicit = args.len() < 2;
        if implicit {
            self.scroll_text(121);
        }
        let integer = |v: i32| v >> 16;
        let (x, y) = if implicit {
            (self.ram.0[X].into(), self.ram.0[Y].into())
        } else {
            (integer(args[0]), integer(args[1]))
        };
        let ink = args
            .get(if implicit { 0 } else { 2 })
            .map_or(self.ram.0[PEN], |v| integer(*v) as u8);
        self.write(PEN, ink);
        self.write(X, x as u8);
        self.write(Y, y as u8);
        let attributes = self.ram.0[0x5f58];
        let mut p = Layout {
            x,
            y,
            home: (x, y),
            previous: (x, y),
            ink,
            tab: 16,
            mode: if attributes & ACTIVE != 0 {
                attributes
            } else {
                0
            },
            ..Layout::default()
        };
        p.font(p.mode & CUSTOM != 0, &self.ram.0);
        let size = self.ram.0[0x5f59];
        if size & 15 != 0 {
            p.width = i32::from(size & 15);
            p.force_width = Some(p.width);
        }
        if size >> 4 != 0 {
            p.height = i32::from(size >> 4);
            p.force_height = Some(p.height);
        }
        let mut input = Input(text);
        while let Some(ch) = input.byte() {
            if ch == 0 {
                // A NUL commits the actual position instead of feeding a line.
                self.write(X, p.x as u8);
                p.suppress_feed = true;
                p.line = 0;
                break;
            }
            if self.text_step(&mut p, ch, &mut input).is_none() {
                break; // Incomplete escape: retain the successfully printed prefix.
            }
            if p.wrap > 0 && p.x >= p.wrap {
                p.newline();
            }
        }
        let feed = if p.line == 0 && !p.suppress_feed {
            6
        } else {
            p.line
        };
        self.write(Y, (p.y + feed) as u8);
        if implicit {
            self.scroll_text(122);
        }
        vec![p.x << 16]
    }

    fn scroll_text(&mut self, rows: usize) {
        let y = usize::from(self.ram.0[Y]);
        if y < 127 {
            return;
        }
        // The implicit cursor scrolls the physical screen, not the drawing page.
        // Clamp poked cursors so neither the shift nor the erase crosses RAM pages.
        let shift = (y - rows).min(128);
        let copied = rows.min(128 - shift) * 64;
        for i in 0..copied {
            self.write(0x6000 + i, self.ram.0[0x6000 + shift * 64 + i]);
        }
        for i in copied..y.min(128) * 64 {
            self.write(0x6000 + i, 0);
        }
        self.write(Y, rows as u8);
    }

    fn text_step(&mut self, p: &mut Layout, ch: u8, input: &mut Input<'_>) -> Option<()> {
        match ch {
            1 => {
                let count = input.number()?;
                let code = input.byte()?;
                // Repeats can amplify a bounded guest string beyond i32. Leave
                // coordinate headroom for camera and subsequent layout offsets.
                for _ in 0..count {
                    let extra = self.letter(p, code, (p.x, p.y), p.ink);
                    p.x = (p.x + p.width + extra).clamp(-0x4000_0000, 0x4000_0000);
                }
            }
            2 => {
                p.paper = Some(input.number()? as u8);
                p.effect(b'#', true);
            }
            3 => p.x += input.number()? - 16,
            4 => p.y += input.number()? - 16,
            5 => {
                let offset = (input.number()? - 16, input.number()? - 16);
                p.x += offset.0;
                p.y += offset.1;
            }
            6 => self.text_command(p, input)?,
            7 => {
                // Consume audio strings without playback.
                while input.byte()? != b' ' {}
            }
            8 => p.x -= p.width,
            9 => {
                if p.tab > 0 && p.x % p.tab > 0 {
                    p.x += p.tab - p.x % p.tab;
                }
            }
            10 => p.newline(),
            11 => {
                let offset = input.number()?;
                let at = (p.previous.0 + offset % 4 - 2, p.previous.1 + offset / 4 - 8);
                self.letter(p, input.byte()?, at, p.ink);
            }
            12 => {
                p.ink = input.number()? as u8;
                self.write(PEN, p.ink);
            }
            13 => p.x = p.home.0,
            14 | 15 => p.font(ch == 14, &self.ram.0),
            _ => self.print_letter(p, ch),
        }
        Some(())
    }

    fn text_command(&mut self, p: &mut Layout, input: &mut Input<'_>) -> Option<()> {
        match input.byte()? {
            b'd' => {
                input.byte()?;
            } // Timing commands do not yield upstream.
            b'c' => {
                self.clear(input.number()? as u8);
            }
            b'g' => (p.x, p.y) = p.home,
            b'h' => p.home = (p.x, p.y),
            b'j' => (p.x, p.y) = (input.number()? * 4, input.number()? * 4),
            b'r' => p.wrap = input.number()? * 4,
            b's' => p.tab = input.number()? * 4,
            b'x' => {
                p.width = input.number()?;
                p.force_width = Some(p.width);
            }
            b'y' => {
                p.height = input.number()?;
                p.force_height = Some(p.height);
            }
            b'-' => p.effect(input.byte()?, false),
            b'u' => p.underline = true,
            b'o' => {
                p.outline = input.number()? as u8;
                p.neighbors = input.hex(2)? as u8;
            }
            cmd @ (b':' | b';' | b'.' | b',') => {
                let mut rows = [0; 8];
                for row in &mut rows {
                    *row = if matches!(cmd, b':' | b';') {
                        input.hex(2)? as u8
                    } else {
                        input.byte()?
                    };
                }
                self.inline_letter(p, rows);
            }
            cmd @ (b'!' | b'@') => {
                let address = input.hex(4)?;
                let count = if cmd == b'!' {
                    p.suppress_feed = true;
                    input.0.len()
                } else {
                    input.hex(4)?
                };
                let (data, rest) = input.0.split_at_checked(count)?;
                input.0 = rest;
                for (i, &byte) in data.iter().take(65536 - address).enumerate() {
                    self.write(address + i, byte);
                }
                // The unsized form includes the string terminator.
                if cmd == b'!' && count < 65536 - address {
                    self.write(address + count, 0);
                }
            }
            effect => p.effect(effect, true),
        }
        Some(())
    }
}
