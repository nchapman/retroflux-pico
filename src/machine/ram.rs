//! PicoRam.h layout. Drawing and presentation use the same packed pixels as poke.
use super::SIZE;
mod graphics;
mod text;

// hostVmShared.h standard and alternate palettes, converted at presentation.
const COLORS: [u32; 32] = [
    0x000000, 0x1d2b53, 0x7e2553, 0x008751, 0xab5236, 0x5f574f, 0xc2c3c7, 0xfff1e8, 0xff004d,
    0xffa300, 0xffec27, 0x00e436, 0x29adff, 0x83769c, 0xff77a8, 0xffccaa, 0x291814, 0x111d35,
    0x422136, 0x125359, 0x742f29, 0x49333b, 0xa28879, 0xf3ef7d, 0xbe1250, 0xff6c24, 0xa8e72e,
    0x00b543, 0x065ab5, 0x754665, 0xff6e59, 0xff9d81,
];

pub(super) struct Ram(pub Box<[u8]>);

impl Ram {
    pub fn new(rom: &[u8]) -> Self {
        let mut data = vec![0; 65536].into_boxed_slice();
        data[..rom.len()].copy_from_slice(rom);
        data[0x5f00..0x5f80].copy_from_slice(&Self::registers());
        Self(data)
    }

    fn registers() -> [u8; 128] {
        let mut data = [0; 128];
        for i in 0..16 {
            data[i] = i as u8;
            data[0x10 + i] = i as u8;
        }
        data[0x00] = 0x10;
        data[0x22..=0x23].fill(128);
        data[0x25] = 6;
        data[0x54..=0x57].copy_from_slice(&[0, 0x60, 0x20, 128]);
        data[0x5e] = 255;
        // Match the capture wrapper’s initial srand(1) in 16.16 format.
        let mut a = 0x10000_u32;
        let mut b = a ^ 0xbead29ba;
        for _ in 0..32 {
            b = b.rotate_left(16).wrapping_add(a);
            a = a.wrapping_add(b);
        }
        data[0x44..0x48].copy_from_slice(&b.to_le_bytes());
        data[0x48..0x4c].copy_from_slice(&a.to_le_bytes());
        data[0x60..0x70].copy_from_slice(&[
            0, 1, 18, 19, 36, 21, 214, 103, 72, 73, 154, 59, 220, 93, 142, 239,
        ]);
        data
    }

    fn screen(&self) -> usize {
        match self.0[0x5f55] {
            0 => 0,
            // A full 8 KiB framebuffer must fit in the address space.
            page @ 0x80..=0xe0 => usize::from(page) << 8,
            _ => 0x6000,
        }
    }

    fn word(&self, addr: usize) -> i16 {
        i16::from_le_bytes([self.0[addr], self.0[addr + 1]])
    }

    pub fn pixels(&self) -> [[u16; SIZE]; SIZE] {
        let base = self.screen();
        let palette: [u16; 16] = std::array::from_fn(|i| {
            let entry = self.0[0x5f10 + i];
            let rgb = COLORS[usize::from((entry & 15) | ((entry & 128) >> 3))];
            (((rgb >> 8) & 0xf800) | ((rgb >> 5) & 0x7e0) | ((rgb >> 3) & 31)) as u16
        });
        // Rebuild from the live display registers, then expand each byte once.
        let pairs: [[u16; 2]; 256] = std::array::from_fn(|i| [palette[i & 15], palette[i >> 4]]);
        let mut frame = [[0; SIZE]; SIZE];
        let (out, _) = frame.as_flattened_mut().as_chunks_mut::<2>();
        for (dst, &src) in out.iter_mut().zip(&self.0[base..base + 8192]) {
            *dst = pairs[usize::from(src)];
        }
        frame
    }

    pub fn bus<F: FnMut(usize, u8, u8)>(&mut self, store: F) -> Bus<'_, F> {
        Bus {
            ram: self,
            store,
            cycles: 0,
        }
    }
}

pub(super) struct Bus<'a, F> {
    pub(super) ram: &'a mut Ram,
    store: F,
    pub(super) cycles: u32,
}

impl<F: FnMut(usize, u8, u8)> Bus<'_, F> {
    // Guest run() reloads the cart and hardware registers, not the
    // framebuffer, persistent data or general-purpose RAM.
    pub fn restart(&mut self, rom: &[u8]) {
        for (i, &byte) in rom.iter().enumerate() {
            self.write(i, byte);
        }
        for (i, byte) in Ram::registers().into_iter().enumerate() {
            self.write(0x5f00 + i, byte);
        }
    }

    pub fn write(&mut self, addr: usize, value: u8) {
        let before = std::mem::replace(&mut self.ram.0[addr], value);
        (self.store)(addr, before, value);
    }

    fn clear(&mut self, color: u8) {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Clear.add(128 * 128);
        let base = self.ram.screen();
        let fill = (color & 15) * 17;
        for (i, byte) in self.ram.0[base..base + 8192].iter_mut().enumerate() {
            let before = std::mem::replace(byte, fill);
            (self.store)(base + i, before, fill);
        }
        for (i, value) in [0, 0, 128, 128].into_iter().enumerate() {
            self.write(0x5f20 + i, value);
        }
        self.write(0x5f26, 0);
        self.write(0x5f27, 0);
    }

    fn pixel(&mut self, x: i16, y: i16, color: u8) {
        self.write(0x5f25, color);
        let r = &self.ram;
        let x = i32::from(x) - i32::from(r.word(0x5f28));
        let y = i32::from(y) - i32::from(r.word(0x5f2a));
        let clip = &r.0[0x5f20..0x5f24];
        if !(i32::from(clip[0])..i32::from(clip[2])).contains(&x)
            || !(i32::from(clip[1])..i32::from(clip[3])).contains(&y)
        {
            return;
        }
        self.paint(x, y, color);
    }

    // Screen coordinates already clipped by a point or span operation.
    fn paint(&mut self, x: i32, y: i32, color: u8) {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Paint.add(1);
        let r = &self.ram;
        let (x, y) = (x as usize & 127, y as usize & 127);
        let pattern = r.word(0x5f31) as u16;
        let alternate = pattern & (0x8000 >> ((x & 3) + 4 * (y & 3))) != 0;
        if alternate && r.0[0x5f33] & 1 != 0 {
            return;
        }
        let pen = if alternate { color >> 4 } else { color & 15 };
        let mapped = r.0[0x5f00 + usize::from(pen)];
        let mask = r.0[0x5f5e];
        let shift = (x & 1) * 4;
        let addr = r.screen() + y * 64 + x / 2;
        let keep = r.0[addr] & !((mask & 15) << shift);
        self.write(addr, keep | ((mapped & mask & (mask >> 4)) << shift));
    }
}
