use super::super::fixed;
use super::Ram;
use crate::machine::PICO8;

#[test]
fn zero_width_clip_respects_profile_span_rules() {
    let mut ram = Ram::new(&[]);
    let mut bus = ram.bus(|_, _, _| {});
    bus.graphics("clip", &[fixed(3), 0, 0, fixed(4)]).unwrap();
    bus.graphics("circfill", &[-fixed(4), fixed(4), fixed(7), fixed(13)])
        .unwrap();
    bus.graphics("pset", &[fixed(3), fixed(2), fixed(7)])
        .unwrap();
    assert_eq!(
        ram.nibble(ram.screen(), 3, 2),
        Some(if PICO8 { 0 } else { 13 })
    );
    assert_eq!(ram.nibble(ram.screen(), 3, 4), Some(0));
}

#[test]
fn fractional_endpoints_convert_before_line_clipping_and_continuation() {
    let mut ram = Ram::new(&[]);
    ram.bus(|_, _, _| {})
        .graphics("line", &[-0x4000, fixed(8), -0x18000, fixed(9), fixed(6)])
        .unwrap();
    assert_eq!(
        ram.nibble(ram.screen(), 0, 8),
        Some(if PICO8 { 0 } else { 6 })
    );
    assert_eq!(ram.word(0x5f3c), if PICO8 { -2 } else { -1 });
}

#[test]
fn fractional_shape_coordinates_floor_only_on_pico8() {
    for name in ["rect", "rectfill", "circ", "circfill"] {
        let mut ram = Ram::new(&[]);
        let mut bus = ram.bus(|_, _, _| {});
        // The FAKE-08 conversion puts the shape at (0,0); 0.2.7 keeps it offscreen.
        bus.graphics("cls", &[fixed(7)]).unwrap();
        let argc = if name.starts_with("rect") { 5 } else { 4 };
        bus.graphics(name, &[-0x8000; 5][..argc]).unwrap();
        assert_eq!(
            ram.nibble(ram.screen(), 0, 0),
            Some(if PICO8 { 7 } else { 0 }),
            "{name}"
        );
    }
}

#[test]
fn axis_spans_at_the_exclusive_end_clamp_only_on_fake08() {
    for (name, args, pixel) in [
        ("line", [10, 3, 8, 3], (7, 3)),
        ("line", [4, 8, 4, 10], (4, 7)),
        ("rect", [2, 8, 5, 9], (2, 7)),
        ("rectfill", [8, 3, 9, 4], (7, 4)),
        ("circfill", [10, 4, 2, 6], (7, 4)),
    ] {
        let mut ram = Ram::new(&[]);
        let mut bus = ram.bus(|_, _, _| {});
        bus.graphics("clip", &[0, 0, fixed(8), fixed(8)]).unwrap();
        bus.graphics(name, &args.map(fixed)).unwrap();
        assert_eq!(
            ram.nibble(ram.screen(), pixel.0, pixel.1),
            Some(if PICO8 { 0 } else { 6 }),
            "{name}"
        );
    }
}

#[test]
fn filled_circle_keeps_gaps_between_diagonal_edges() {
    let mut ram = Ram::new(&[]);
    ram.bus(|_, _, _| {})
        .graphics("circfill", &[fixed(16), fixed(16), fixed(13) + 0x9999])
        .unwrap();
    for (row, width) in [(8, 10), (9, 9), (10, 8), (13, 3)] {
        assert_eq!(ram.nibble(ram.screen(), 16 + width, 16 + row), Some(6));
        assert_eq!(ram.nibble(ram.screen(), 17 + width, 16 + row), Some(0));
    }
}

#[test]
fn points_diagonals_and_spans_beyond_the_clip_do_not_bleed() {
    let mut ram = Ram::new(&[]);
    let mut bus = ram.bus(|_, _, _| {});
    bus.graphics("clip", &[0, 0, fixed(8), fixed(8)]).unwrap();
    bus.graphics("line", &[8, 2, 10, 4].map(fixed)).unwrap();
    bus.graphics("rectfill", &[9, 1, 11, 7].map(fixed)).unwrap();
    bus.graphics("circfill", &[8, 4, 0].map(fixed)).unwrap();
    bus.graphics("circfill", &[8, 6, 1].map(fixed)).unwrap();
    for y in 0..8 {
        assert_eq!(
            ram.nibble(ram.screen(), 7, y),
            Some(if y == 6 { 6 } else { 0 })
        );
    }
}

#[test]
fn filled_rows_match_point_paint_and_nibble_store_order() {
    for (pattern, mask) in [(0, 255), (0, 0x67), (0x5a3c, 255)] {
        let mut ram = Ram::new(&[]);
        ram.0[0x5f55] = 0x80;
        ram.0[0x8000..0xa000].fill(0xcd);
        ram.0[0x5f05] = 0x1c;
        ram.0[0x5f5e] = mask;
        let mut bus = ram.bus(|_, _, _| {});
        bus.graphics("camera", &[fixed(-3), fixed(2)]).unwrap();
        bus.graphics("fillp", &[fixed(pattern) | 0x8000]).unwrap();
        let mut expected = Ram(ram.0.clone());
        let mut writes = Vec::new();
        let mut points = Vec::new();
        for (start, end) in [(0, 8), (1, 7), (0, 7), (1, 8), (0, 0), (1, 1)] {
            ram.bus(|a, b, c| writes.push((a, b, c)))
                .graphics("rectfill", &[start, 2, end, 5, 0x35].map(fixed))
                .unwrap();
            let mut bus = expected.bus(|a, b, c| points.push((a, b, c)));
            bus.write(super::PEN, 0x35);
            for y in 0..4 {
                for x in start..=end {
                    bus.paint(x + 3, y, 0x35);
                }
            }
            assert_eq!(writes, points);
            assert_eq!(ram.0, expected.0);
        }
    }
}

#[test]
fn tiny_filled_circles_and_their_inverse_cover_complementary_rows() {
    for radius in [0, 1] {
        for inverted in [false, true] {
            let mut ram = Ram::new(&[]);
            ram.0[0x5f34] = if inverted { 2 } else { 0 };
            let mut bus = ram.bus(|_, _, _| {});
            bus.graphics("clip", &[0, 0, 7, 7].map(fixed)).unwrap();
            bus.graphics("circfill", &[3, 3, radius, 7].map(fixed))
                .unwrap();
            for y in 0i32..7 {
                for x in 0i32..7 {
                    let inside = (x - 3).abs() + (y - 3).abs() <= radius;
                    let ink = if inside != inverted { 7 } else { 0 };
                    assert_eq!(ram.nibble(ram.screen(), x, y), Some(ink));
                }
            }
        }
    }
}

#[test]
fn inverted_circle_excludes_only_pixels_inside_each_scan_width() {
    let widths = super::scan_widths(5, 7);
    for center in [-7, 1, 9, 18] {
        let mut ram = Ram::new(&[]);
        ram.0[0x5f34] = 2;
        let mut bus = ram.bus(|_, _, _| {});
        bus.graphics("clip", &[1, 0, 14, 16].map(fixed)).unwrap();
        bus.graphics("circfill", &[center, 7, 5, 7].map(fixed))
            .unwrap();
        for y in 0..16 {
            for x in 0..16 {
                let outside = (x - center).abs() > widths[y as usize];
                let ink = if (1..15).contains(&x) && outside {
                    7
                } else {
                    0
                };
                assert_eq!(ram.nibble(ram.screen(), x, y), Some(ink));
            }
        }
    }
}
