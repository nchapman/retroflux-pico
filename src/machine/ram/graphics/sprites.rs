use super::{Args, Bus, DRAW, Ram, one};

// No framebuffer bank overlaps the draw registers. Snapshot them once per
// operation (including a whole map), but always sample sheet and map RAM live.
struct BlitState {
    camera: [i32; 2],
    clip: [i32; 4],
    sheet: usize,
    screen: usize,
    palette: [u8; 16],
    mask: u8,
}

impl Ram {
    fn blit_state(&self) -> BlitState {
        BlitState {
            camera: self.camera_xy(),
            clip: self.bounds(),
            sheet: self.sheet(),
            screen: self.screen(),
            palette: std::array::from_fn(|i| self.0[DRAW + i]),
            mask: self.0[0x5f5e],
        }
    }

    fn sheet(&self) -> usize {
        match self.0[0x5f54] {
            page @ (0x60 | 0x80..=0xe0) => usize::from(page) << 8,
            _ => 0,
        }
    }

    fn map_size(&self) -> [i32; 2] {
        let page = i32::from(self.0[0x5f56]);
        let size = if page >= 128 {
            (256 - page) * 256
        } else {
            8192
        };
        let width = match self.0[0x5f57] {
            0 => 256,
            w => w.into(),
        };
        [width, size / width]
    }

    pub(crate) fn sample_graphics(&self, name: &str, a: i32, b: i32) -> i32 {
        let args = Args(&[a, b]);
        let n = match name {
            "mget" => self
                .cell(args.convert(0), args.convert(1))
                .map_or(0, |addr| self.0[addr]),
            "sget" => self
                .nibble(self.sheet(), args.convert(0) & 255, args.convert(1) & 255)
                .unwrap_or(0),
            "pget" => {
                let [cx, cy] = self.camera_xy();
                self.nibble(self.screen(), (a >> 16) - cx, (b >> 16) - cy)
                    .unwrap_or(0)
            }
            _ => unreachable!("non-sampling graphics call"),
        };
        i32::from(n) << 16
    }

    fn cell(&self, x: i32, y: i32) -> Option<usize> {
        let [w, h] = self.map_size();
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return None;
        }
        let offset = (y * w + x) as usize;
        Some(self.map_address(offset))
    }

    fn map_address(&self, offset: usize) -> usize {
        match self.0[0x5f56] {
            page @ 0x80.. => (usize::from(page) << 8) + offset,
            _ if offset < 4096 => 0x2000 + offset,
            _ => offset, // shared with the bottom half of the sheet
        }
    }
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    pub(super) fn sprites(&mut self, name: &str, a: &Args<'_>) -> Vec<i32> {
        let (x, y) = (a.convert(0), a.convert(1));
        let argc = a.0.len();
        match name {
            "fget" | "fset" => {
                let addr = 0x3000 + usize::from(a.byte(0));
                let old = self.ram.0[addr];
                let bit = 1u8.checked_shl(a.byte(1).into()).unwrap_or(0);
                if name == "fget" {
                    return one(if argc == 1 {
                        old
                    } else {
                        u8::from(old & bit != 0)
                    });
                }
                self.write(
                    addr,
                    if argc < 3 {
                        a.byte(1)
                    } else if a.flag(2) {
                        old | bit
                    } else {
                        old & !bit
                    },
                );
            }
            "sget" | "sset" => {
                let (x, y) = (x & 255, y & 255);
                let base = self.ram.sheet();
                if name == "sget" {
                    return one(self.ram.nibble(base, x, y).unwrap_or(0));
                }
                if x < 128 && y < 128 {
                    let addr = base + (y * 64 + x / 2) as usize;
                    let shift = (x & 1) * 4;
                    self.write(
                        addr,
                        (self.ram.0[addr] & !(15 << shift)) | ((a.convert(2) as u8 & 15) << shift),
                    );
                }
            }
            "mget" | "mset" => {
                let cell = self.ram.cell(x, y);
                if name == "mget" {
                    return one(cell.map_or(0, |addr| self.ram.0[addr]));
                }
                if let Some(addr) = cell {
                    self.write(addr, a.convert(2) as u8);
                }
            }
            "map" | "mapdraw" => self.draw_map(a),
            "spr" if argc >= 3 => {
                let size = |i| (a.0.get(i).copied().unwrap_or(1 << 16) << 3) >> 16;
                let (w, h) = (size(3), size(4));
                if w > 0 && h > 0 {
                    let src = [x % 16 * 8, x / 16 * 8, w, h];
                    if a.flag(5) && !crate::machine::PICO8 {
                        self.flipped_spr(src, [y, a.convert(2)], a.flag(6));
                    } else {
                        self.blit(
                            &self.ram.blit_state(),
                            src,
                            [y, a.convert(2), w, h],
                            [a.flag(5), a.flag(6)],
                        );
                    }
                }
            }
            "sspr" if argc >= 6 => {
                let (w, h) = (a.convert(2), a.convert(3));
                self.blit(
                    &self.ram.blit_state(),
                    [x, y, w, h],
                    [
                        a.convert(4),
                        a.convert(5),
                        a.convert_or(6, w),
                        a.convert_or(7, h),
                    ],
                    [a.flag(8), a.flag(9)],
                );
            }
            _ => {}
        }
        Vec::new()
    }

    fn draw_map(&mut self, a: &Args<'_>) {
        let state = self.ram.blit_state();
        let [cx, cy] = state.camera;
        let [l, t, r, b] = state.clip;
        let [w, h] = self.ram.map_size();
        let (mx, my) = (a.convert(0), a.convert(1));
        let (sx, sy) = (a.convert(2), a.convert(3));
        let layer = a.convert(6) as u8;
        // Restrict to intersecting tiles before iterating even if the caller
        // asks for a 32767 x 32767 tile map.
        let cols = ((l + cx - sx) >> 3).max(0)..((r + cx - sx + 7) >> 3).min(a.convert_or(4, w));
        let rows = ((t + cy - sy) >> 3).max(0)..((b + cy - sy + 7) >> 3).min(a.convert_or(5, h));
        let cols = cols.start.max(-mx)..cols.end.min(w - mx);
        let rows = rows.start.max(-my)..rows.end.min(h - my);
        for j in rows {
            for i in cols.clone() {
                // Fetch each cell live: the destination can overlap map RAM.
                let addr = self.ram.map_address(((my + j) * w + mx + i) as usize);
                let tile = self.ram.0[addr];
                if tile == 0 || (layer != 0 && self.ram.0[0x3000 + usize::from(tile)] & layer == 0)
                {
                    continue;
                }
                let n = i32::from(tile);
                self.blit(
                    &state,
                    [n % 16 * 8, n / 16 * 8, 8, 8],
                    [sx + i * 8, sy + j * 8, 8, 8],
                    [false; 2],
                );
            }
        }
    }

    // FAKE-08's copySpriteToScreen reverses packed pairs, not individual
    // pixels. spr starts on a byte boundary even after a flipped left clip.
    fn flipped_spr(&mut self, src: [i32; 4], dst: [i32; 2], flip_y: bool) {
        let [sx, sy, w, h] = src;
        let state = self.ram.blit_state();
        let [cx, cy] = state.camera;
        let [l, t, r, b] = state.clip;
        let (dx, dy) = (dst[0] - cx, dst[1] - cy);
        let end = r.min(dx + w);
        let sheet = state.sheet;
        for y in t.max(dy)..b.min(dy + h) {
            let v = sy + if flip_y { h - 1 - (y - dy) } else { y - dy };
            if !(0..128).contains(&v) {
                continue;
            }
            let mut x = l.max(dx);
            while x < end {
                let u = sx + w - 1 - (x - dx);
                if !(0..128).contains(&u) {
                    x += 1;
                    continue;
                }
                let pair = self.ram.0[sheet + (v * 64 + u / 2) as usize];
                // An odd final pair still writes its low nibble past the clip.
                self.sprite_pixel(&state, x + 1, y, pair & 15);
                if x + 1 < end {
                    self.sprite_pixel(&state, x, y, pair >> 4);
                }
                x += 2;
            }
        }
    }

    fn blit(&mut self, state: &BlitState, src: [i32; 4], dst: [i32; 4], flip: [bool; 2]) {
        let [cx, cy] = state.camera;
        let [l, t, r, b] = state.clip;
        let [sx, sy, sw, sh] = src;
        let [dx, dy, dw, dh] = dst;
        if dw == 0 || dh == 0 {
            return;
        }
        let x0 = dx - cx + dw.min(0);
        let y0 = dy - cy + dh.min(0);
        let left = l.max(x0);
        let right = r.min(x0 + dw.abs());
        let top = t.max(y0);
        let bottom = b.min(y0 + dh.abs());
        if left >= right || top >= bottom {
            return;
        }
        if crate::machine::PICO8 {
            self.cycles = self
                .cycles
                .saturating_add((2 * (right - left) * (bottom - top)) as u32);
        }
        let sheet = state.sheet;
        let screen = state.screen;
        // A packed read must not hide a write to the next source pixel.
        if !flip[0] && sw == dw && dw > 0 && sh == dh && dh > 0 && sheet.abs_diff(screen) >= 8192 {
            let u = sx - x0;
            let start = left.max(-u);
            let end = right.min(128 - u);
            if start >= end {
                return;
            }
            for y in top..bottom {
                let v = sy + if flip[1] { dh - 1 - (y - y0) } else { y - y0 };
                if (0..128).contains(&v) {
                    self.blit_row(
                        state,
                        sheet + v as usize * 64,
                        screen + y as usize * 64,
                        (start + u) as usize,
                        start as usize,
                        (end - start) as usize,
                    );
                }
            }
            return;
        }
        let sample_x = sampler(sx, sw, dw, flip[0]);
        let sample_y = sampler(sy, sh, dh, flip[1]);
        for y in top..bottom {
            let v = sample_y(y - y0);
            for x in left..right {
                if let Some(color) = self.ram.nibble(sheet, sample_x(x - x0), v) {
                    self.sprite_pixel(state, x, y, color);
                }
            }
        }
    }

    // Align destination pairs. Odd source alignment joins adjacent bytes.
    fn blit_row(
        &mut self,
        state: &BlitState,
        src: usize,
        dst: usize,
        mut u: usize,
        x: usize,
        width: usize,
    ) {
        let mut addr = dst + x / 2;
        let end = u + width;
        if x & 1 != 0 {
            let color = (self.ram.0[src + u / 2] >> (4 * (u & 1))) & 15;
            self.sprite_nibble(state, addr, 4, color);
            addr += 1;
            u += 1;
        }
        while u + 1 < end {
            let i = src + u / 2;
            let mut pair = self.ram.0[i];
            if u & 1 != 0 {
                pair = (pair >> 4) | (self.ram.0[i + 1] << 4);
            }
            self.sprite_nibble(state, addr, 0, pair & 15);
            self.sprite_nibble(state, addr, 4, pair >> 4);
            addr += 1;
            u += 2;
        }
        if u < end {
            let color = (self.ram.0[src + u / 2] >> (4 * (u & 1))) & 15;
            self.sprite_nibble(state, addr, 0, color);
        }
    }

    // Unlike pen primitives, sprites observe transparency and ignore fillp.
    fn sprite_pixel(&mut self, state: &BlitState, x: i32, y: i32, color: u8) {
        // COMBINED_IDX uses OR, which matters for a trailing write at x=128.
        let addr = state.screen + ((y << 6) | (x >> 1)) as usize;
        let shift = (x & 1) * 4;
        self.sprite_nibble(state, addr, shift, color);
    }

    #[inline]
    fn sprite_nibble(&mut self, state: &BlitState, addr: usize, shift: i32, color: u8) {
        let mask = state.mask;
        let mapped = state.palette[usize::from(color)];
        if mapped > 15 {
            return;
        }
        let keep = self.ram.0[addr] & !((mask & 15) << shift);
        self.write(addr, keep | ((mapped & mask & (mask >> 4)) << shift));
    }
}

// A signed destination extent mirrors the image around its anchor. Keep
// the truncated 16.16 sampling stride, including for nonintegral scales.
fn sampler(origin: i32, extent: i32, dest: i32, flip: bool) -> impl Fn(i32) -> i32 {
    let size = i64::from(extent) << 16;
    let stride = size / i64::from(dest.abs());
    let reverse = flip ^ (dest < 0);
    move |n| {
        // 0.2.7 samples the center of the destination pixel, using the
        // same truncated stride for the half-step and the full steps.
        if crate::machine::PICO8 {
            let sample = ((i64::from(n) * stride + stride / 2) >> 16) as i32;
            return origin + if reverse { extent - 1 - sample } else { sample };
        }
        let pos = if reverse {
            size - i64::from(n + 1) * stride
        } else {
            i64::from(n) * stride
        };
        origin + (pos >> 16) as i32
    }
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    // FAKE-08's Zepto-8-derived tline samples the original sheet, not the
    // selected sprite bank. Texture units are map cells, not sheet pixels.
    pub(super) fn texture_line(&mut self, a: &Args<'_>) {
        let state = self.ram.blit_state();
        let [l, t, r, b] = state.clip;
        if a.0.len() < 6 || l >= r || t >= b {
            return;
        }
        let [cx, cy] = state.camera;
        let (x0, y0) = (a.int(0) - cx, a.int(1) - cy);
        let (dx, dy) = (a.int(2) - a.int(0), a.int(3) - a.int(1));
        let steep = dy.abs() > dx.abs();
        let (start, major, minor, change, lo, hi) = if steep {
            (y0, dy, x0, dx, t, b - 1)
        } else {
            (x0, dx, y0, dy, l, r - 1)
        };
        let first = start.clamp(lo, hi);
        let last = (start + major).clamp(lo, hi);
        let mut uv = [a.0[4], a.0[5]];
        let step = if a.0.len() >= 8 {
            [a.0[6], a.0[7]]
        } else {
            [0x2000, 0]
        };
        let masks = [0x5f38, 0x5f39].map(|i| match self.ram.0[i] {
            0 => 0xffffff,
            n => (i32::from(n) << 16) - 1,
        });
        let mut advance = (first - start).abs();
        for n in 0..=(last - first).abs() {
            for i in 0..2 {
                let next = uv[i].wrapping_add(step[i].wrapping_mul(advance));
                uv[i] = (uv[i] & !masks[i]) | (next & masks[i]);
            }
            advance = 1;
            let u = first + n * major.signum();
            let v = if n == 0 || dx == 0 {
                if steep {
                    minor.clamp(l, r - 1)
                } else {
                    minor.clamp(t, b - 1)
                }
            } else {
                (minor as f32 + (u - start) as f32 / major as f32 * change as f32) as i32
            };
            let (x, y) = if steep { (v, u) } else { (u, v) };
            if !(l..r).contains(&x) || !(t..b).contains(&y) {
                continue;
            }
            let mx = i32::from(self.ram.0[0x5f3a]) + ((uv[0] & masks[0]) >> 16);
            let my = i32::from(self.ram.0[0x5f3b]) + ((uv[1] & masks[1]) >> 16);
            let Some(cell) = self.ram.cell(mx, my) else {
                continue;
            };
            let index = i32::from(self.ram.0[cell]);
            if index == 0 {
                continue;
            }
            let sx = index % 16 * 8 + ((uv[0] >> 13) & 7);
            let sy = index / 16 * 8 + ((uv[1] >> 13) & 7);
            if let Some(color) = self.ram.nibble(0, sx, sy) {
                self.sprite_pixel(&state, x, y, color);
            }
        }
    }
}
