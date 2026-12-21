use super::{Args, Bus, PEN, Ram};

#[cfg(test)]
mod tests;

// Shape endpoints are inclusive; clip bounds are half-open.
fn span(start: i32, end: i32, lo: i32, hi: i32) -> std::ops::Range<i32> {
    start.max(lo)..(end + 1).min(hi)
}

impl Ram {
    // World-space bounds for the signed coordinates accepted by Bus::pixel.
    fn viewport(&self) -> [i32; 4] {
        let [x, y] = self.camera_xy();
        let [l, t, r, b] = self.bounds();
        [x + l, y + t, (x + r).min(32768), (y + b).min(32768)]
    }
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    fn horizontal_pixel(&mut self, x: i32, y: i32, pen: u8) {
        let [cx, cy] = self.ram.camera_xy();
        let [_, top, _, bottom] = self.ram.bounds();
        if (top..bottom).contains(&(y - cy)) && (0..128).contains(&(x - cx)) {
            self.paint(x - cx, y - cy, pen);
        }
    }

    fn horizontal_span(&mut self, columns: std::ops::Range<i32>, y: i32, pen: u8) {
        let [cx, cy] = self.ram.camera_xy();
        let [_, top, _, bottom] = self.ram.bounds();
        let y = y - cy;
        let start = (columns.start - cx).max(0);
        let end = (columns.end - cx).min(128);
        if start >= end || !(top..bottom).contains(&y) {
            return;
        }
        if self.ram.word(0x5f31) != 0 || self.ram.0[0x5f5e] != 255 {
            for x in start..end {
                self.paint(x, y, pen);
            }
            return;
        }

        let ink = self.ram.0[super::DRAW + usize::from(pen & 15)] & 15;
        let row = self.ram.screen() + y as usize * 64;
        if start & 1 != 0 {
            let addr = row + start as usize / 2;
            self.write(addr, (self.ram.0[addr] & 15) | (ink << 4));
        }
        let first = row + (start as usize).div_ceil(2);
        let last = row + end as usize / 2;
        #[cfg(feature = "profile")]
        crate::profile::Counter::Paint.add((end - start) as u64);
        for (i, byte) in self.ram.0[first..last].iter_mut().enumerate() {
            // The unobserved loop reduces to a byte fill. A watch still sees
            // the low nibble change before the high one, even for equal ink.
            let low = (*byte & 0xf0) | ink;
            let before = std::mem::replace(byte, low);
            (self.store)(first + i, before, low);
            *byte = ink * 17;
            (self.store)(first + i, low, *byte);
        }
        if end & 1 != 0 {
            self.write(last, (self.ram.0[last] & 0xf0) | ink);
        }
    }

    fn choose_pen(&mut self, a: &Args<'_>, index: usize) -> u8 {
        if a.0.len() > index {
            self.write(PEN, a.byte(index));
        }
        self.ram.0[PEN]
    }

    pub(super) fn line(&mut self, a: &Args<'_>) {
        let (x0, y0, x1, y1, pen) = match a.0.len() {
            0 | 1 => {
                self.choose_pen(a, 0);
                self.write_pair(0x5f3c, 0, 0);
                self.write(0x5f35, 1);
                return;
            }
            2 | 3 if self.ram.0[0x5f35] != 0 => return,
            2 | 3 => (
                i32::from(self.ram.word(0x5f3c)),
                i32::from(self.ram.word(0x5f3e)),
                a.int(0),
                a.int(1),
                self.choose_pen(a, 2),
            ),
            _ => (
                a.int(0),
                a.int(1),
                a.int(2),
                a.int(3),
                self.choose_pen(a, 4),
            ),
        };
        self.write_pair(0x5f3c, x1, y1);
        self.write(0x5f35, 0);

        let [l, t, r, b] = self.ram.viewport();
        if x0 == x1 {
            for y in span(y0.min(y1), y0.max(y1), t, b) {
                self.pixel(x0 as i16, y as i16, pen);
            }
            return;
        }
        if y0 == y1 {
            self.horizontal_span(span(x0.min(x1), x0.max(x1), l, r), y0, pen);
            return;
        }
        // In 0.2.7 diagonal lines walk from the upper endpoint using a
        // truncated 16.16 slope. Keep that phase even when clipped.
        let (x0, y0, x1, y1) = if y1 < y0 {
            (x1, y1, x0, y0)
        } else {
            (x0, y0, x1, y1)
        };
        // Clip the major axis first to skip long off-screen segments.
        let steep = (y1 - y0).abs() > (x1 - x0).abs();
        let (start, end, minor, delta, lo, hi) = if steep {
            (y0, y1, x0, x1 - x0, t, b)
        } else {
            (x0, x1, y0, y1 - y0, l, r)
        };
        let length = i64::from((end - start).abs());
        let slope = (i64::from(delta) << 16) / length;
        for major in lo.max(start.min(end))..hi.min(start.max(end) + 1) {
            let distance = i64::from((major - start).abs());
            // Clip the unrounded coordinate: the exact outside half
            // pixel is excluded even though it would round onto the edge.
            let rounded = (i64::from(minor) << 16) + distance * slope + 0x8000;
            if rounded <= (i64::from(if steep { l } else { t }) << 16) {
                continue;
            }
            let v = (rounded >> 16) as i32;
            let (x, y) = if steep { (v, major) } else { (major, v) };
            self.pixel(x as i16, y as i16, pen);
        }
    }

    pub(super) fn rectangle(&mut self, a: &Args<'_>, filled: bool) {
        if a.0.len() < 4 {
            return;
        }
        let pen = self.choose_pen(a, 4);
        let [l, t, r, b] = self.ram.viewport();
        let x0 = a.int(0).min(a.int(2));
        let x1 = a.int(0).max(a.int(2));
        let y0 = a.int(1).min(a.int(3));
        let y1 = a.int(1).max(a.int(3));
        let columns = span(x0, x1, l, r);
        if filled {
            for y in y0.max(t)..b.min(y1 + 1) {
                self.horizontal_span(columns.clone(), y, pen);
            }
        } else {
            for x in columns {
                self.horizontal_pixel(x, y0, pen);
                self.horizontal_pixel(x, y1, pen);
            }
            for y in span(y0, y1, t, b) {
                self.pixel(x0 as i16, y as i16, pen);
                self.pixel(x1 as i16, y as i16, pen);
            }
        }
    }

    fn curved_pen(&mut self, a: &Args<'_>, color_index: usize, filled: bool) -> (u8, bool) {
        let pen = self.choose_pen(a, color_index);
        let color = a.int(color_index);
        let flags = self.ram.0[0x5f34];
        if flags & 1 != 0 && color & 0x1000 != 0 {
            let [lo, hi, _, mode] = a.0[color_index].to_le_bytes();
            self.write(0x5f31, lo);
            self.write(0x5f32, hi);
            self.write(0x5f33, mode & 7);
        }
        let inverted = filled && flags & 2 != 0 && color & 0x1800 == 0x1800;
        (pen, inverted)
    }

    // Rounded rectangles supply a corner radius and dimensions. Ovals
    // instead use two inclusive endpoints, which may arrive in either order.
    pub(super) fn curved(&mut self, a: &Args<'_>, filled: bool, corner: Option<i32>) {
        let color_index = if corner.is_some() { 5 } else { 4 };
        let (pen, inverted) = self.curved_pen(a, color_index, filled);
        let (x, y, u, v) = (a.int(0), a.int(1), a.int(2), a.int(3));
        let (x, y, w, h) = if corner.is_some() {
            (x, y, u, v)
        } else {
            (x.min(u), y.min(v), (u - x).abs() + 1, (v - y).abs() + 1)
        };
        // Unlike signed point endpoints, a size can extend past world 32767.
        let [cx, cy] = self.ram.camera_xy();
        let [l, t, r, b] = self.ram.bounds();
        let (l, t, r, b) = (l + cx, t + cy, r + cx, b + cy);
        if l >= r || t >= b {
            return;
        }
        let bottom = y + h - 1;
        let depth = |row: i32| (row - y).min(bottom - row);
        // 0.2.7 uses a filled-circle quarter one pixel larger than the
        // requested radius, clamping that enlarged radius to the half-size.
        let radius = (corner.unwrap_or(-1) + 1).min(w.min(h) / 2);
        let first = depth(t).min(depth(b - 1)).max(0);
        let widths =
            (radius > 1 && first <= radius).then(|| scan_widths(radius, radius - first + 1));
        let inset = |d: i32| match &widths {
            None if corner.is_none() => oval_inset((w - 1) / 2, (h - 1) / 2, d),
            Some(rows) if d < radius => radius - rows[(d - first + 1) as usize],
            _ => 0,
        };
        for row in t..b {
            let d = depth(row);
            if w <= 0 || d < 0 {
                if inverted {
                    self.horizontal_span(l..r, row, pen);
                }
                continue;
            }
            let offset = inset(d);
            let (left, right) = (x + offset, x + w - offset);
            if inverted {
                self.horizontal_span(l..r.min(left), row, pen);
                self.horizontal_span(l.max(right)..r, row, pen);
            } else if filled || d == 0 {
                self.horizontal_span(left.max(l)..right.min(r), row, pen);
            } else {
                // Bridge horizontal jumps in the arc, even if the previous
                // row lies outside the clip.
                let edge = inset(d - 1).max(offset + 1);
                self.horizontal_span(left.max(l)..r.min(x + edge), row, pen);
                self.horizontal_span(l.max(x + w - edge)..right.min(r), row, pen);
            }
        }
    }

    pub(super) fn circle(&mut self, a: &Args<'_>, filled: bool) {
        if a.0.len() < 2 {
            return;
        }
        let (pen, inverted) = self.curved_pen(a, 3, filled);
        let (cx, cy, radius) = (a.int(0), a.int(1), a.or(2, 4));
        let [l, t, r, b] = self.ram.viewport();
        if l > r || t >= b {
            return;
        }
        if !inverted
            && (radius < 0
                || cx + radius < l
                || cx - radius > r
                || cy + radius < t
                || cy - radius >= b)
        {
            return;
        }
        if filled {
            let rows = if inverted {
                t..b
            } else {
                t.max(cy - radius)..b.min(cy + radius + 1)
            };
            let widths = (radius > 1).then(|| scan_widths(radius, cy - t));
            for y in rows {
                let w = match &widths {
                    Some(w) => w[(y - t) as usize],
                    None => radius - (y - cy).abs(),
                };
                if inverted && w < 0 {
                    self.horizontal_span(l..r, y, pen);
                } else if inverted {
                    self.horizontal_span(l..r.min(cx - w), y, pen);
                    self.horizontal_span(l.max(cx + w + 1)..r, y, pen);
                } else if w > 0 {
                    self.horizontal_span(span(cx - w, cx + w, l, r), y, pen);
                } else if w == 0 && (l..r).contains(&cx) {
                    // Radius zero and the tips of radius one use individual
                    // pixels, not spans with the clip-end clamping rule.
                    self.pixel(cx as i16, y as i16, pen);
                }
            }
        } else {
            // The midpoint outline rounds the longer offset to nearest,
            // reflecting the result across the diagonal for the other octants.
            for (vertical, start, end, center) in [(false, l, r, cx), (true, t, b, cy)] {
                for v in start.max(center - radius)..end.min(center + radius + 1) {
                    let d = (v - center).abs();
                    let square = radius * radius - d * d;
                    let root = square.isqrt();
                    let long = root + i32::from(square - root * root > root);
                    if long < d {
                        continue;
                    }
                    for offset in [-long, long] {
                        let (x, y) = if vertical {
                            (cx + offset, v)
                        } else {
                            (v, cy + offset)
                        };
                        if (l..r).contains(&x) && (t..b).contains(&y) {
                            self.pixel(x as i16, y as i16, pen);
                        }
                    }
                }
            }
        }
    }
}

// The ellipse reaches a pixel if it crosses either of the two inner
// half-pixel edges. Work in doubled coordinates and round only at the end.
// An even pixel count duplicates the central column or row.
fn oval_inset(rx: i32, ry: i32, depth: i32) -> i32 {
    if depth == ry {
        return 0;
    }
    let (a, b) = (rx as u64, ry as u64);
    let y = 2 * (ry - depth) as u64;
    let width = |v: u64| ((4 * b * b - v * v) * a * a / (b * b)).isqrt();
    let reach = width(y - 1).max(width(y) + 1) / 2;
    rx - reach as i32
}

// Filled circles use a different edge rule from the outline. Track the
// outermost intersection per visible row so repeated visits cost no pixels.
// Rounded outlines also need the row just outside the visible span.
fn scan_widths(radius: i32, center: i32) -> [i32; 129] {
    let mut widths = [-1; 129];
    let mut half = radius;
    let mut row = 0;
    while half > 0 {
        for y in [center - row, center + row] {
            if let Some(w) = widths.get_mut(y as usize) {
                *w = (*w).max(half);
            }
        }
        let error = (half - 1).pow(2) + (row + 1).pow(2) - radius.pow(2);
        half -= i32::from(error > -half);
        row += i32::from(error <= row);
    }
    widths
}
