use super::super::Ram;
use super::{ACTIVE, CUSTOM, FONT, PEN, X, Y};

fn print(r: &mut Ram, s: &[u8], args: &[i32]) -> i32 {
    let raw: Vec<_> = args.iter().map(|v| v << 16).collect();
    let result = r.bus(|_, _, _| {}).print_text(s, &raw);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0] & 65535, 0);
    result[0] >> 16
}

#[test]
fn ascii_and_cursor_overloads() {
    let mut r = Ram::new(&[]);
    assert_eq!(print(&mut r, b"A9!", &[3]), 12);
    assert_eq!(&r.0[PEN..=Y], &[3, 0, 6]);
    #[cfg(not(console_font))]
    assert_eq!(&r.0[0x6000..0x6006], &[0x30, 0, 0x30, 0, 0x30, 0]);
    for (i, &code) in b"A9!".iter().enumerate() {
        for (y, row) in super::tiny::rows(code)[..5].iter().enumerate() {
            for x in 0..4 {
                let byte = r.0[0x6000 + 64 * y + 2 * i + x / 2];
                let pixel = (byte >> (4 * (x % 2))) & 15;
                assert_eq!(pixel, if row & (1 << x) != 0 { 3 } else { 0 });
            }
        }
    }
    assert_eq!(print(&mut r, b"abc\x0ca.\0!", &[5, 3, 7]), 21);
    assert_eq!(&r.0[PEN..=Y], &[10, 21, 3]);
    assert_eq!(print(&mut r, b"?", &[]), 25);
    assert_eq!(&r.0[PEN..=Y], &[10, 21, 9]);
    assert_eq!(print(&mut r, b"\x80", &[-5, -2]), 3);
    assert_eq!(&r.0[X..=Y], &[251, 4]);
}

#[test]
fn custom_bitmap_uses_all_columns_and_signed_spacing() {
    let mut r = Ram::new(&[]);
    r.0[FONT..FONT + 6].copy_from_slice(&[3, 6, 10, 0, 0, 1]);
    r.0[FONT + 8 + (0x40 - 16) / 2] = 0x27; // @ -1, A +2
    r.0[FONT + 8 * 0x40] = 0x81;
    r.0[FONT + 8 * 0x41] = 3;
    assert_eq!(print(&mut r, b"\x0e@A\x80\x0f!", &[0, 0]), 17);
    assert_eq!(&r.0[0x6000..0x6004], &[6, 0x66, 0, 0x60]);
    assert_eq!(r.0[Y], 10);
    assert_eq!(r.0[0x6200], 0); // Height is spacing, not a ninth row.
    r.0[0x5f58] = ACTIVE | CUSTOM;
    assert_eq!(print(&mut r, b"\x06x2@", &[0, 10]), 1);
    assert_eq!(&r.0[0x6280..0x6284], &[6, 0, 0, 0]);
}

#[test]
fn clip_camera_palette_and_trace_use_mapped_page() {
    let mut r = Ram::new(&[]);
    r.0[0x5f55] = 0x80;
    r.0[0x5f28] = 3;
    r.0[0x5f2a] = 2;
    r.0[0x5f20..0x5f24].copy_from_slice(&[1, 0, 3, 1]);
    r.0[0x5f06] = 0x1b;
    r.0[0x5f5e] = 0;
    r.0[0x8000] = 0x45;
    let mut writes = vec![];
    r.bus(|a, b, c| {
        if a >= 0x8000 {
            writes.push((a, b, c));
        }
    })
    .print_text(b"\x06:ff00000000000000", &[(3 << 16) + 1, 2 << 16]);
    assert_eq!(writes, [(0x8000, 0x45, 0xb5), (0x8001, 0, 11)]);
}

#[test]
fn layout_wrap_and_line_heights() {
    let mut r = Ram::new(&[]);
    assert_eq!(print(&mut r, b"\x06r3\x06tAB\x06-tC\0", &[4, 1]), 8);
    assert_eq!(&r.0[X..=Y], &[8, 13]);
    assert_eq!(print(&mut r, b"\x013A\t\x08\x05hi\0", &[1, 1]), 13);
    assert_eq!(r.0[Y], 3);
    assert_eq!(print(&mut r, b"\x06j23\x06hA\x06gB\nC\rD", &[]), 12);
    assert_eq!(r.0[Y], 24);
}

#[test]
fn inline_glyph_scaling_outline_and_background() {
    let mut r = Ram::new(&[]);
    assert_eq!(print(&mut r, b"\x06p\x06:0300000000000000", &[0, 0]), 16);
    let pair = if crate::machine::PICO8 { 0x60 } else { 6 };
    assert_eq!(&r.0[0x6000..0x6002], &[pair, pair]);
    assert_eq!(r.0[0x6040], 0);
    assert_eq!(r.0[Y], 16);
    r.0[FONT..FONT + 3].copy_from_slice(&[4, 8, 6]);
    r.0[FONT + 8 * usize::from(b'!')] = 2;
    print(&mut r, b"\x0e\x06o810\x06u!", &[0, 2]);
    assert_eq!(&r.0[0x6080..0x6082], &[0x60, 8]);
    assert_eq!(r.0[0x6200], 0x66);
    print(&mut r, b"\x0e\x022\x06i!", &[0, 10]);
    assert_eq!(&r.0[0x6280..0x6282], &[0x26, 0x66]);
    assert_eq!(r.0[PEN], 6);
}

#[test]
fn live_writes_and_truncated_commands_stay_bounded() {
    let mut r = Ram::new(&[]);
    print(
        &mut r,
        b"\x06@56000003\x03\x04\x01\x06@58080001\x01\x0eA",
        &[],
    );
    assert_eq!(r.0[0x6000], 6);
    assert_eq!(r.0[Y], 1);
    print(&mut r, b"\x06!ffffxy", &[]);
    assert_eq!(r.0[65535], b'x');
    assert_eq!(r.0[Y], 1);
    for text in [
        b"\x06s0\tA\x01".as_slice(),
        b"A\x06.\0",
        b"A\x06@ffff0002x",
        b"A\x06:xx",
    ] {
        assert_eq!(print(&mut r, text, &[1, 1]), 5);
    }
}

#[test]
fn implicit_print_scrolls_but_explicit_print_does_not() {
    let mut r = Ram::new(&[]);
    r.0[0x6000 + 5 * 64] = 0x11;
    print(&mut r, b"", &[0, 121]);
    assert_eq!(r.0[Y], 127);
    assert_eq!(r.0[0x6000], 0);
    print(&mut r, b"\x06:0200000000000000\0", &[]);
    assert_eq!(r.0[Y], 121);
    assert_eq!(r.0[0x6000 + 121 * 64], 0x60);
    print(&mut r, b"", &[]);
    assert_eq!(r.0[Y], 122);
    assert_eq!(r.0[0x6000 + 116 * 64], 0x60);
    assert_eq!(r.0[0x6000 + 122 * 64], 0);
}

#[test]
fn clear_resets_clip_and_binary_rows_can_contain_nuls() {
    let mut r = Ram::new(&[]);
    r.0[0x5f22] = 0;
    assert_eq!(
        print(&mut r, b"\x06c4\x06.\x01\0\x80\0\0\0\0\0", &[2, 0, 5]),
        10
    );
    assert_eq!(r.0[0x6001], 0x45);
    assert_eq!(r.0[0x6084], 0x54);
    assert_eq!(&r.0[X..=Y], &[0, 8]);
    print(&mut r, b"\x022!", &[32767, 0]);
    assert_eq!(r.0[0x6001], 0x45);
}

#[test]
fn underline_selects_the_text_ink_after_a_pen_write() {
    let mut r = Ram::new(&[]);
    // A memory escape changes the hardware pen, not the print call's ink.
    print(&mut r, b"\x06@5f250001\x03\x022A", &[1, 1, 7]);
    assert_eq!(r.0[PEN], 3); // The solid backdrop restores the pen.
    print(&mut r, b"\x06@5f250001\x03\x022\x06uA", &[1, 1, 7]);
    assert_eq!(r.0[0x6000 + 7 * 64], 0x77);
    assert_eq!(r.0[PEN], 7); // The underline leaves its color selected.
}

#[test]
fn negative_fractional_arguments_convert_before_layout_and_palette_lookup() {
    let mut r = Ram::new(&[]);
    let result = r
        .bus(|_, _, _| {})
        .print_text(b"\x06:0100000000000000", &[-32768, -1, -98304]);
    if crate::machine::PICO8 {
        assert_eq!(r.0[0x6000], 0);
        assert_eq!(result, [7 << 16]);
        assert_eq!(&r.0[PEN..=Y], &[254, 255, 7]);
    } else {
        assert_eq!(r.0[0x6000], 15);
        assert_eq!(result, [8 << 16]);
        assert_eq!(&r.0[PEN..=Y], &[255, 0, 8]);
    }
}
