//! Original, generated cartridge shared by the SDK probes and tests.
pub fn cart(source: &[u8]) -> Vec<u8> {
    let mut pixels = vec![0xfc; 160 * 205 * 4];
    for (pixel, &byte) in pixels[0x4300 * 4..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(source)
    {
        for (channel, shift) in pixel.iter_mut().zip([4, 2, 0, 6]) {
            *channel |= (byte >> shift) & 3;
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 160, 205);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    bytes
}
