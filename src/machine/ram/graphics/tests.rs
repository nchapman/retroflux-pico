use super::{Ram, fixed};

fn call(ram: &mut Ram, name: &str, args: &[i32]) -> Vec<i32> {
    let raw: Vec<_> = args.iter().copied().map(fixed).collect();
    ram.bus(|_, _, _| {})
        .graphics(name, &raw)
        .unwrap()
        .into_iter()
        .map(|n| n >> 16)
        .collect()
}

#[test]
fn clip_truncates_negative_subpixel_origins_before_adding_extents() {
    let mut ram = Ram::new(&[]);
    ram.bus(|_, _, _| {})
        .graphics(
            "clip",
            &[-fixed(2) - 1, -fixed(17) - 1, fixed(43), fixed(21)],
        )
        .unwrap();
    assert_eq!(call(&mut ram, "clip", &[]), [0, 41, 0, 4]);
}

#[test]
fn state_and_raw_results() {
    let mut r = Ram::new(&[]);
    assert_eq!(call(&mut r, "color", &[25]), [6]);
    assert_eq!(call(&mut r, "camera", &[-3, 5]), [0, 0]);
    call(&mut r, "clip", &[2, 1, 3, 5]);
    call(&mut r, "pset", &[-1, 6]);
    call(&mut r, "pset", &[-2, 6, 8]);
    assert_eq!(call(&mut r, "pget", &[-1, 6]), [9]);
    assert_eq!(call(&mut r, "pget", &[-2, 6]), [0]);
    assert_eq!(call(&mut r, "camera", &[]), [-3, 5]);
    assert_eq!(call(&mut r, "clip", &[]), [2, 5, 1, 6]);
    call(&mut r, "cursor", &[7, 8]);
    call(&mut r, "cls", &[31]);
    assert_eq!(call(&mut r, "cursor", &[]), [0, 0]);
    assert_eq!(call(&mut r, "pget", &[127, 127]), [15]);
    let mut bus = r.bus(|_, _, _| {});
    assert_eq!(bus.graphics("fillp", &[i32::MIN | 0x8000]), Some(vec![0]));
    bus.graphics("pset", &[0, 0, fixed(1)]).unwrap();
    assert_eq!(bus.graphics("pget", &[]), Some(vec![fixed(15)]));
    assert_eq!(bus.graphics("fillp", &[]), Some(vec![i32::MIN | 0x100]));
    assert_eq!(bus.graphics("missing", &[]), None);
}

#[test]
fn draw_and_display_palettes_are_distinct() {
    let mut r = Ram::new(&[]);
    assert_eq!(call(&mut r, "palt", &[0x4000]), [-32768]);
    assert_eq!(call(&mut r, "pal", &[1, 3]), [1]);
    assert_eq!(r.0[0x5f01], 19);
    call(&mut r, "pset", &[0, 0, 1]);
    let before = r.pixels()[0][0];
    call(&mut r, "pal", &[3, 132, 1]);
    assert_ne!(before, r.pixels()[0][0]);
    assert_eq!(call(&mut r, "pget", &[0, 0]), [3]);
    call(&mut r, "pal", &[0]);
    assert_eq!(r.0[0x5f01], 17);
    assert_eq!(r.0[0x5f13], 132);
    call(&mut r, "pal", &[]);
    assert_eq!(r.0[0x5f01], 1);
    assert_eq!(r.0[0x5f13], 3);
}

#[test]
fn line_continuation_and_clipped_shapes() {
    let mut r = Ram::new(&[]);
    call(&mut r, "line", &[0, 0, 4, 2, 9]);
    call(&mut r, "line", &[4, 6]);
    assert_eq!(call(&mut r, "pget", &[1, 1]), [9]);
    assert_eq!(call(&mut r, "pget", &[4, 5]), [9]);
    call(&mut r, "line", &[]);
    call(&mut r, "line", &[5, 6, 1]);
    assert_eq!(call(&mut r, "pget", &[5, 6]), [0]);
    call(&mut r, "clip", &[1, 1, 4, 4]);
    call(&mut r, "rectfill", &[32767, 32767, -32768, -32768, 7]);
    call(&mut r, "rect", &[4, 4, 1, 1, 8]);
    assert_eq!(call(&mut r, "pget", &[3, 3]), [7]);
    assert_eq!(call(&mut r, "pget", &[3, 4]), [8]);
    call(&mut r, "line", &[-32768, -32768, 32767, 32767, 10]);
    assert_eq!(call(&mut r, "pget", &[2, 2]), [10]);
}

#[test]
fn circle_scanlines_and_outline() {
    let mut r = Ram::new(&[]);
    call(&mut r, "circfill", &[4, 4, 1, 3]);
    assert_eq!(call(&mut r, "pget", &[4, 3]), [3]);
    assert_eq!(call(&mut r, "pget", &[3, 3]), [0]);
    call(&mut r, "circ", &[4, 4, 3, 8]);
    assert_eq!(call(&mut r, "pget", &[2, 2]), [8]);
    assert_eq!(call(&mut r, "pget", &[4, 4]), [3]);
    call(&mut r, "circfill", &[0, 0, 32767, 9]);
    assert_eq!(call(&mut r, "pget", &[127, 127]), [9]);
    call(&mut r, "circfill", &[127, 127, 0, 13]);
    assert_eq!(call(&mut r, "pget", &[127, 127]), [13]);
}

#[test]
fn shared_and_extended_map_and_layer_flags() {
    let mut r = Ram::new(&[]);
    call(&mut r, "sset", &[1, 64, 2]);
    assert_eq!(call(&mut r, "mget", &[0, 32]), [32]);
    call(&mut r, "mset", &[0, 32, 0x43]);
    assert_eq!(call(&mut r, "sget", &[0, 64]), [3]);
    r.0[0x5f56..=0x5f57].copy_from_slice(&[255, 0]);
    call(&mut r, "mset", &[255, 0, 1]);
    assert_eq!(r.0[65535], 1);
    call(&mut r, "sset", &[8, 0, 7]);
    call(&mut r, "fset", &[1, 2, 1]);
    assert_eq!(call(&mut r, "fget", &[1]), [4]);
    call(&mut r, "map", &[255, 0, 3, 3, 32767, 32767, 1]);
    assert_eq!(call(&mut r, "pget", &[3, 3]), [0]);
    call(&mut r, "map", &[255, 0, 3, 3, 32767, 32767, 4]);
    assert_eq!(call(&mut r, "pget", &[3, 3]), [7]);
    assert_eq!(call(&mut r, "mget", &[0, 1]), [0]);
}

#[test]
fn flipped_spr_reads_packed_pairs_after_left_clipping() {
    let mut r = Ram::new(&[]);
    r.0[16 * 64 + 40..16 * 64 + 45].copy_from_slice(&[0x43, 0x65, 0x21, 0x87, 0xa9]);
    call(&mut r, "cls", &[12]);
    call(&mut r, "camera", &[15, 0]);
    call(&mut r, "spr", &[42, 8, 112, 2, 2, 1]);
    call(&mut r, "spr", &[42, 9, 113, 2, 2, 1]);
    // Seven clipped pixels: the last low nibble lands at x=9, leaving x=8 alone.
    assert_eq!(&r.0[0x7c00..0x7c05], &[0x9a, 0x78, 0x12, 0x56, 0x3c]);
    // Six clipped pixels: the last pair is complete.
    assert_eq!(&r.0[0x7c40..0x7c45], &[0x9a, 0x78, 0x12, 0x56, 0x34]);
}

#[test]
fn trailing_sprite_nibble_stays_inside_last_screen_page() {
    let mut r = Ram::new(&[]);
    r.0[0x5f55] = 0xe0;
    r.0[3] = 0x21;
    call(&mut r, "spr", &[0, 127, 127, 1, 1, 1]);
    assert_eq!(r.0[0xffc0], 1);
    assert_eq!(r.0[0xffff], 0);
}

#[test]
fn flipped_spr_trailing_write_uses_packed_screen_address() {
    let mut r = Ram::new(&[]);
    r.0[3] = 0x21;
    call(&mut r, "spr", &[0, 127, 1, 1, 1, 1]);
    // The lone low nibble goes to (128, 1), aliasing (0, 1), not (0, 2).
    assert_eq!(r.0[0x6040], 1);
    assert_eq!(r.0[0x607f], 0);
    assert_eq!(r.0[0x6080], 0);
}

#[test]
fn fractional_sprite_mirrored_stretch_and_masked_writes() {
    let mut r = Ram::new(&[]);
    r.0[0x5f54] = 0xe0;
    r.0[0xe000] = 0x21;
    call(&mut r, "cls", &[12]);
    call(&mut r, "pal", &[2, 3]);
    r.0[0x5f5e] = 0xf3;
    let mut writes = Vec::new();
    r.bus(|addr, _, after| writes.push((addr, after)))
        .graphics("spr", &[0, 0, 0, 0x4000, 0x2000, fixed(1)])
        .unwrap();
    assert_eq!(writes, [(0x6000, 0xdc), (0x6000, 0xdf)]);
    call(&mut r, "sspr", &[0, 0, 3, 1, 6, 1, -6, 1]);
    assert_eq!(&r.0[0x6040..0x6043], &[0xcc, 0xff, 0xdd]);
    assert_eq!(r.0[0x5f25], 6);
}

#[test]
fn textured_line_advances_across_clip_and_wraps() {
    let mut r = Ram::new(&[]);
    call(&mut r, "mset", &[0, 0, 1]);
    call(&mut r, "sset", &[8, 0, 2]);
    call(&mut r, "sset", &[15, 0, 5]);
    r.0[0x5f38] = 1;
    call(&mut r, "clip", &[2, 0, 5, 1]);
    call(&mut r, "tline", &[-5, 0, 127, 0, 0, 0]);
    assert_eq!(call(&mut r, "pget", &[2, 0]), [5]);
    assert_eq!(call(&mut r, "pget", &[3, 0]), [2]);
}

#[test]
fn sprite_positions_truncate_before_camera_and_clipping() {
    let mut r = Ram::new(&[]);
    r.0[0] = 0x21;
    call(&mut r, "camera", &[-2, 0]);
    r.bus(|_, _, _| {})
        .graphics("spr", &[0, -0x18000, -0x8000])
        .unwrap();
    assert_eq!(r.0[0x6000], 0x10);
    call(&mut r, "camera", &[]);
    let mut stretch = [0, 0, 2, 1, 0, 1, 4, 1, 1].map(fixed);
    stretch[4] = -0x18000;
    r.bus(|_, _, _| {}).graphics("sspr", &stretch).unwrap();
    assert_eq!(r.0[0x6040], 0x12);
}

#[test]
fn map_and_sheet_coordinates_truncate_negative_fractions() {
    let mut r = Ram::new(&[]);
    let mut bus = r.bus(|_, _, _| {});
    bus.graphics("sset", &[fixed(8), -1, fixed(7)]).unwrap();
    bus.graphics("mset", &[-1, 0, fixed(1)]).unwrap();
    assert_eq!(bus.graphics("sget", &[fixed(8), -1]), Some(vec![fixed(7)]));
    assert_eq!(bus.graphics("mget", &[-1, 0]), Some(vec![fixed(1)]));
    bus.graphics("map", &[-1, 0, -1, -1, fixed(1), fixed(1), -1])
        .unwrap();
    assert_eq!(r.0[0x6000], 7);
}
