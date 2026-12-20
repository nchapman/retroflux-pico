use super::super::fixed;
use super::Ram;

#[test]
fn spans_crossing_zero_width_clip_clamp_to_lower_edge() {
    let mut ram = Ram::new(&[]);
    let mut bus = ram.bus(|_, _, _| {});
    bus.graphics("clip", &[fixed(3), 0, 0, fixed(4)]).unwrap();
    bus.graphics("circfill", &[-fixed(4), fixed(4), fixed(7), fixed(13)])
        .unwrap();
    bus.graphics("pset", &[fixed(3), fixed(2), fixed(7)])
        .unwrap();
    assert_eq!(ram.nibble(ram.screen(), 3, 2), Some(13));
    assert_eq!(ram.nibble(ram.screen(), 3, 4), Some(0));
}

#[test]
fn fractional_endpoints_truncate_before_line_clipping_and_continuation() {
    let mut ram = Ram::new(&[]);
    ram.bus(|_, _, _| {})
        .graphics("line", &[-0x4000, fixed(8), -0x18000, fixed(9), fixed(6)])
        .unwrap();
    assert_eq!(ram.nibble(ram.screen(), 0, 8), Some(6));
    assert_eq!(ram.word(0x5f3c), -1);
}

#[test]
fn fractional_shape_arguments_truncate_toward_zero() {
    for name in ["rect", "rectfill", "circ", "circfill"] {
        let mut ram = Ram::new(&[]);
        let mut bus = ram.bus(|_, _, _| {});
        // A negative fractional color also converts to zero. Draw over white.
        bus.graphics("cls", &[fixed(7)]).unwrap();
        let argc = if name.starts_with("rect") { 5 } else { 4 };
        bus.graphics(name, &[-0x8000; 5][..argc]).unwrap();
        assert_eq!(ram.nibble(ram.screen(), 0, 0), Some(0), "{name}");
    }
}

#[test]
fn axis_spans_touching_exclusive_end_clamp_to_last_pixel() {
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
            Some(6),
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
