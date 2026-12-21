use super::{ACTIVE, Bus, CUSTOM, FONT, INVERT, Layout, PEN, SOLID, STRIPE, TALL, WIDE, tiny};

struct Glyph {
    rows: [u8; 8],
    width: i32,
    height: i32,
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    pub(super) fn print_letter(&mut self, p: &mut Layout, code: u8) {
        p.line = p.line.max(p.height);
        p.previous = (p.x, p.y);
        if p.mode & SOLID != 0 {
            // Only the background fill preserves the hardware pen. An
            // underline selects the ink even after an embedded RAM write.
            let saved = self.ram.0[PEN];
            self.text_box(p, p.y - 1, p.y + p.line - 1, p.paper.unwrap_or(255));
            self.write(PEN, saved);
        }
        if p.outline != 0 {
            let mut mask = p.neighbors;
            while mask != 0 {
                let bit = mask.trailing_zeros() as i32;
                let cell = bit + i32::from(bit >= 4); // Skip the center in a 3x3 grid.
                let at = (p.x + cell % 3 - 1, p.y + cell / 3 - 1);
                self.letter(p, code, at, p.outline);
                mask &= mask - 1;
            }
        }
        if p.underline {
            self.text_box(p, p.y + p.line, p.y + p.line, p.ink);
        }
        let extra = self.letter(p, code, p.previous, p.ink);
        let mut advance = p.width + extra;
        if p.mode & CUSTOM != 0 && self.ram.0[FONT + 5] & 1 != 0 {
            // Two signed three-bit advances per byte, starting with code 16.
            let index = usize::from(code - 16);
            let packed = self.ram.0[FONT + 8 + index / 2];
            let bits = (packed >> (4 * (index % 2))) & 7;
            advance += i32::from(bits ^ 4) - 4;
        }
        p.x += advance;
    }

    fn text_box(&mut self, p: &Layout, top: i32, bottom: i32, color: u8) {
        // Clip before packing 16.16 arguments so a distant string cannot wrap
        // its background onto the screen or span both signed endpoints.
        let left = (p.x - 1).max(i32::from(i16::MIN));
        let right = (p.x + p.width - 1).min(i32::from(i16::MAX));
        let top = top.max(i32::from(i16::MIN));
        let bottom = bottom.min(i32::from(i16::MAX));
        if left > right || top > bottom {
            self.write(PEN, color);
            return;
        }
        let args = [left, top, right, bottom, color.into()];
        let _ = self.graphics("rectfill", &args.map(|n| n << 16));
    }

    pub(super) fn inline_letter(&mut self, p: &mut Layout, rows: [u8; 8]) {
        let height = p.force_height.filter(|&h| h > 0).unwrap_or(8);
        self.stamp(
            p,
            (p.x, p.y),
            p.ink,
            Glyph {
                rows,
                width: 8,
                height,
            },
        );
        p.x += if p.mode & WIDE != 0 { 16 } else { 8 };
        p.height = if p.mode & TALL != 0 {
            2 * height
        } else {
            height
        };
        p.line = p.line.max(p.height);
    }

    pub(super) fn letter(&mut self, p: &Layout, code: u8, at: (i32, i32), ink: u8) -> i32 {
        if code < 16 {
            return 0;
        }
        let wide = code >= 128;
        let ram = &self.ram.0;
        let (rows, width, height, extra) = if p.mode & CUSTOM != 0 {
            let base = FONT + usize::from(code) * 8;
            let rows = std::array::from_fn(|i| ram[base + i]);
            // Custom font widths affect spacing only, not the bitmap extent.
            let delta = i32::from(ram[FONT + 1]) - i32::from(ram[FONT]);
            (rows, 8, i32::from(ram[FONT + 2]), delta)
        } else {
            let extra = if ram[0x5f59] & 15 != 0 {
                8 - p.width
            } else {
                4
            };
            (tiny::rows(code), if wide { 8 } else { 4 }, 5, extra)
        };
        let glyph = Glyph {
            rows,
            width: p
                .force_width
                .filter(|_| !wide || ram[0x5f59] & 15 == 0)
                .filter(|&w| w < 4)
                .map_or(width, |w| w + 4 * i32::from(wide)),
            height: p.force_height.filter(|&h| h < 5).unwrap_or(height),
        };
        self.stamp(p, at, ink, glyph);
        if wide && p.mode & ACTIVE == 0 {
            extra
        } else {
            0
        }
    }

    fn stamp(&mut self, p: &Layout, (x, y): (i32, i32), ink: u8, glyph: Glyph) {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Glyphs.add(1);
        let ram = &self.ram;
        let x = x - i32::from(ram.word(0x5f28));
        let y = y - i32::from(ram.word(0x5f2a));
        let [left, top, right, bottom] =
            std::array::from_fn(|i| i32::from(ram.0[0x5f20 + i].min(128)));
        let sx = 1 + i32::from(p.mode & WIDE != 0);
        let sy = 1 + i32::from(p.mode & TALL != 0);
        // Striped wide glyphs light the right column of each pair on 0.2.7.
        let stripe_x = sx - 1;
        let end_x = right.min(x + glyph.width * sx);
        let end_y = bottom.min(y + glyph.height.min(8) * sy);
        let hidden = end_x <= left.max(x) || end_y <= top.max(y);
        // stat(1) deltas after parsing: ~34 cycles for an ordinary
        // glyph, 140 at double width and height, 2 fully offscreen.
        let units = if hidden {
            2
        } else {
            ((glyph.width + 1) * (glyph.height + 2) * sx * sy) & !1
        };
        #[cfg(feature = "profile")]
        crate::profile::Counter::Cycles.add(units as u64);
        self.cycles = self.cycles.saturating_add(units as u32);
        if hidden {
            return;
        }
        // Glyphs bypass fill patterns, transparency and the shape bitmask.
        let mapped = |c: u8| ram.0[0x5f00 + usize::from(c & 15)] & 15;
        let fg = mapped(ink);
        let bg = p.paper.map_or(0, mapped);
        let base = ram.screen();
        for py in top.max(y)..end_y {
            let dy = py - y;
            let row = glyph.rows[(dy / sy) as usize];
            for px in left.max(x)..end_x {
                let dx = px - x;
                let stripe = p.mode & STRIPE != 0 && (dx % sx != stripe_x || dy % sy != 0);
                let mark = !stripe && row & (1 << (dx / sx)) != 0;
                let color = if mark != (p.mode & INVERT != 0) {
                    fg
                } else if p.mode & SOLID != 0 {
                    bg
                } else {
                    continue;
                };
                let addr = base + py as usize * 64 + px as usize / 2;
                let shift = (px & 1) * 4;
                let keep = self.ram.0[addr] & !(15 << shift);
                self.write(addr, keep | (color << shift));
            }
        }
    }
}
