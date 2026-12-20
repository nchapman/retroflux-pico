//! FAKE-08 cart.cpp: each PNG pixel carries one byte, including alpha bits.
mod code;

use std::io::Cursor;

pub(crate) struct Cart {
    pub rom: Box<[u8]>,
    pub source: Vec<u8>,
    pub id: blake3::Hash,
}

impl Cart {
    pub fn load(bytes: &[u8]) -> Result<Self, &'static str> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_limits(png::Limits { bytes: 1 << 20 });
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().map_err(|_| "invalid PNG header")?;
        let info = reader.info();
        if (info.width, info.height) != (160, 205) || info.animation_control.is_some() {
            return Err("expected a static 160x205 cartridge PNG");
        }
        let mut rgba = vec![0; 160 * 205 * 4];
        let frame = reader
            .next_frame(&mut rgba)
            .map_err(|_| "invalid PNG pixels")?;
        if frame.color_type != png::ColorType::Rgba {
            return Err("expected RGBA cartridge pixels");
        }
        reader.finish().map_err(|_| "incomplete PNG")?;
        let mut data: Vec<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (p[3] << 6) | ((p[0] & 3) << 4) | ((p[1] & 3) << 2) | (p[2] & 3))
            .collect();
        let id = blake3::hash(&data);
        let source = code::decode(&data[0x4300..0x8000])?;
        if source.is_empty() {
            return Err("empty cartridge program");
        }
        data.truncate(0x4300);
        Ok(Self {
            rom: data.into_boxed_slice(),
            source,
            id,
        })
    }
}
