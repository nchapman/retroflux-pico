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
fn reset_restores_draw_registers_but_keeps_cursor_and_pixels() {
    let mut r = Ram::new(&[]);
    call(&mut r, "pset", &[2, 3, 9]);
    call(&mut r, "cursor", &[12, 45, 9]);
    call(&mut r, "camera", &[7, 8]);
    call(&mut r, "clip", &[2, 3, 4, 5]);
    call(&mut r, "pal", &[3, 7]);
    r.0[0x5f24] = 3;
    r.0[0x5f60] = 44;
    call(&mut r, "reset", &[]);
    assert_eq!(&r.0[0x5f20..0x5f28], &[0, 0, 128, 128, 3, 6, 12, 45]);
    assert_eq!(r.0[0x5f03], 3);
    assert_eq!(r.0[0x5f60], 0);
    assert_eq!(call(&mut r, "pget", &[2, 3]), [9]);
}

#[test]
fn oval_uses_inclusive_reversed_corners_and_bridges_the_outline() {
    let mut ram = Ram::new(&[]);
    call(&mut ram, "oval", &[10, 6, 0, 0, 7]);
    let row = |r: &Ram, y| {
        (0..11)
            .map(|x| {
                if r.nibble(r.screen(), x, y) == Some(7) {
                    '#'
                } else {
                    '.'
                }
            })
            .collect::<String>()
    };
    assert_eq!(row(&ram, 0), "...#####...");
    assert_eq!(row(&ram, 1), ".##.....##.");
    assert_eq!(row(&ram, 2), "#.........#");
    call(&mut ram, "ovalfill", &[0, 0, 10, 7]);
    assert_eq!(row(&ram, 1), ".#########.");
    assert_eq!(row(&ram, 7), "...#####...");
    call(&mut ram, "ovalfill", &[0, 0, 10, 0]);
    assert_eq!(row(&ram, 0), "###########");
}

mod official {
    use super::*;

    #[test]
    fn fractional_positions_and_colors_use_signed_high_words() {
        let mut r = Ram::new(&[]);
        let mut bus = r.bus(|_, _, _| {});
        bus.graphics("pset", &[-32768, 0, fixed(7)]).unwrap();
        bus.graphics("pset", &[fixed(1), 0, -32768]).unwrap();
        bus.graphics("line", &[fixed(2), 0, fixed(3), 0, -32768])
            .unwrap();
        bus.graphics("sset", &[fixed(8), 0, -32768]).unwrap();
        bus.graphics("mset", &[0, 0, -32768]).unwrap();
        assert_eq!(call(&mut r, "pget", &[0, 0]), [0]);
        assert_eq!(call(&mut r, "pget", &[1, 0]), [15]);
        assert_eq!(call(&mut r, "pget", &[2, 0]), [15]);
        assert_eq!(call(&mut r, "sget", &[8, 0]), [15]);
        assert_eq!(call(&mut r, "mget", &[0, 0]), [255]);
    }

    #[test]
    fn flipped_sprites_clip_individual_pixels_at_both_edges() {
        let mut r = Ram::new(&[]);
        for i in 0..8 {
            call(&mut r, "sset", &[i, 0, i + 1]);
        }
        call(&mut r, "spr", &[0, -1, 0, 1, 1, 1]);
        call(&mut r, "spr", &[0, 127, 1, 1, 1, 1]);
        assert_eq!(&r.0[0x6000..0x6004], &[0x67, 0x45, 0x23, 0x01]);
        assert_eq!(call(&mut r, "pget", &[127, 1]), [8]);
        assert_eq!(call(&mut r, "pget", &[0, 1]), [0]);
    }

    #[test]
    fn optimized_reads_floor_negative_sheet_and_map_positions() {
        let mut r = Ram::new(&[]);
        call(&mut r, "sset", &[0, 0, 7]);
        call(&mut r, "mset", &[0, 0, 9]);
        assert_eq!(r.sample_graphics("sget", -32768, 0), 0);
        assert_eq!(r.sample_graphics("mget", 0, -32768), 0);
    }

    #[test]
    fn map_offset_floors_before_clipping() {
        let mut r = Ram::new(&[]);
        call(&mut r, "mset", &[0, 0, 1]);
        call(&mut r, "sset", &[8, 0, 7]);
        call(&mut r, "sset", &[9, 0, 6]);
        r.bus(|_, _, _| {})
            .graphics("map", &[0, 0, -32768, 0, fixed(1), fixed(1)])
            .unwrap();
        assert_eq!(call(&mut r, "pget", &[0, 0]), [6]);
    }

    #[test]
    fn display_zero_is_black_including_remapped_inks() {
        let mut r = Ram::new(&[]);
        call(&mut r, "pset", &[1, 0, 8]);
        call(&mut r, "pal", &[8, 0, 1]);
        assert_eq!(&r.pixels()[0][..2], &[0, 0]);
    }

    #[test]
    fn line_floors_fractional_endpoints_and_rejects_the_far_edge() {
        let mut r = Ram::new(&[]);
        call(&mut r, "camera", &[-10, -10]);
        r.bus(|_, _, _| {})
            .graphics("line", &[-49152, 32768, fixed(4), fixed(2), fixed(7)])
            .unwrap();
        assert_eq!(call(&mut r, "pget", &[-1, 0]), [7]);
        call(&mut r, "camera", &[]);
        call(&mut r, "line", &[128, 20, 132, 20, 5]);
        assert_eq!(call(&mut r, "pget", &[127, 20]), [0]);
    }

    #[test]
    fn line_excludes_half_pixel_ties_outside_the_near_clip_edge() {
        let mut r = Ram::new(&[]);
        call(&mut r, "clip", &[4, 4, 8, 8]);
        call(&mut r, "line", &[3, 4, 4, 6, 7]);
        call(&mut r, "line", &[4, 3, 6, 4, 7]);
        assert_eq!(r.nibble(r.screen(), 4, 5), Some(0));
        assert_eq!(r.nibble(r.screen(), 5, 4), Some(0));
        assert_eq!(r.nibble(r.screen(), 6, 4), Some(7));
    }

    #[test]
    fn line_rounds_fixed_point_half_steps_from_the_upper_endpoint() {
        let mut r = Ram::new(&[]);
        for (n, d, mid) in [(4, 1, 11), (4, -1, 10), (6, 1, 10), (6, -1, 9)] {
            for ends in [[10, 10, 10 + n, 10 + d, 7], [10 + n, 10 + d, 10, 10, 7]] {
                call(&mut r, "cls", &[]);
                call(&mut r, "line", &ends);
                assert_eq!(call(&mut r, "pget", &[10 + n / 2, mid]), [7], "{ends:?}");
            }
        }
    }

    #[test]
    fn stretch_samples_pixel_centers_with_a_truncated_step() {
        let mut r = Ram::new(&[]);
        for i in 0..8 {
            call(&mut r, "sset", &[i, 0, i + 1]);
        }
        for (flip, expected) in [(0, [2, 4, 7]), (1, [7, 5, 2])] {
            call(&mut r, "sspr", &[0, 0, 8, 1, 0, 0, 3, 1, flip, 0]);
            let row: [i32; 3] = std::array::from_fn(|x| call(&mut r, "pget", &[x as i32, 0])[0]);
            assert_eq!(row, expected);
        }
    }
}

#[test]
fn clip_converts_negative_subpixel_origins_before_adding_extents() {
    let mut ram = Ram::new(&[]);
    ram.bus(|_, _, _| {})
        .graphics(
            "clip",
            &[-fixed(2) - 1, -fixed(17) - 1, fixed(43), fixed(21)],
        )
        .unwrap();
    assert_eq!(call(&mut ram, "clip", &[]), [0, 40, 0, 3]);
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
fn flipped_spr_preserves_pixel_alignment_after_left_clipping() {
    let mut r = Ram::new(&[]);
    r.0[16 * 64 + 40..16 * 64 + 45].copy_from_slice(&[0x43, 0x65, 0x21, 0x87, 0xa9]);
    call(&mut r, "cls", &[12]);
    call(&mut r, "camera", &[15, 0]);
    call(&mut r, "spr", &[42, 8, 112, 2, 2, 1]);
    call(&mut r, "spr", &[42, 9, 113, 2, 2, 1]);
    // Seven clipped pixels: the last high nibble retains the background.
    assert_eq!(&r.0[0x7c00..0x7c05], &[0x89, 0x27, 0x61, 0x45, 0xc3]);
    // Six clipped pixels: the last pair is complete.
    assert_eq!(&r.0[0x7c40..0x7c45], &[0x9a, 0x78, 0x12, 0x56, 0x34]);
}

#[test]
fn trailing_sprite_nibble_stays_inside_last_screen_page() {
    let mut r = Ram::new(&[]);
    r.0[0x5f55] = 0xe0;
    r.0[3] = 0x21;
    call(&mut r, "spr", &[0, 127, 127, 1, 1, 1]);
    assert_eq!(r.0[0xffc0], 0);
    assert_eq!(r.0[0xffff], 0x20);
}

#[test]
fn flipped_spr_at_right_edge_does_not_wrap() {
    let mut r = Ram::new(&[]);
    r.0[3] = 0x21;
    call(&mut r, "spr", &[0, 127, 1, 1, 1, 1]);
    assert_eq!(r.0[0x6040], 0);
    assert_eq!(r.0[0x607f], 0x20);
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
    assert_eq!(writes, [(0x6000, 0xcf), (0x6000, 0xdf)]);
    call(&mut r, "sspr", &[0, 0, 3, 1, 6, 1, -6, 1]);
    assert_eq!(&r.0[0x6040..0x6043], &[0xcc, 0xff, 0xdd]);
    assert_eq!(r.0[0x5f25], 6);
}

#[test]
fn textured_lines_do_not_project_outside_samples_onto_clip_edges() {
    let mut r = Ram::new(&[]);
    call(&mut r, "mset", &[0, 0, 1]);
    call(&mut r, "sset", &[8, 0, 7]);
    call(&mut r, "clip", &[0, 0, 8, 8]);
    for [x0, y0, x1, y1] in [[9, 3, 13, 3], [-5, 3, -2, 3], [3, -1, 6, -1], [3, 8, 6, 8]] {
        call(&mut r, "tline", &[x0, y0, x1, y1, 0, 0, 0, 0]);
    }
    assert!(r.0[0x6000..0x8000].iter().all(|&b| b == 0));
    call(&mut r, "tline", &[1, -1, 4, 2, 0, 0, 0, 0]);
    assert_eq!(call(&mut r, "pget", &[1, 0]), [0]);
    assert_eq!(call(&mut r, "pget", &[2, 0]), [7]);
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
fn sprite_positions_convert_before_camera_and_clipping() {
    let mut r = Ram::new(&[]);
    r.0[0] = 0x21;
    call(&mut r, "camera", &[-2, 0]);
    r.bus(|_, _, _| {})
        .graphics("spr", &[0, -0x18000, -0x8000])
        .unwrap();
    assert_eq!(r.0[0x6000], 0);
    call(&mut r, "camera", &[]);
    let mut stretch = [0, 0, 2, 1, 0, 1, 4, 1, 1].map(fixed);
    stretch[4] = -0x18000;
    r.bus(|_, _, _| {}).graphics("sspr", &stretch).unwrap();
    assert_eq!(r.0[0x6040], 0x11);
}

#[test]
fn map_and_sheet_coordinates_convert_negative_fractions() {
    let mut r = Ram::new(&[]);
    let mut bus = r.bus(|_, _, _| {});
    bus.graphics("sset", &[fixed(8), -1, fixed(7)]).unwrap();
    bus.graphics("mset", &[-1, 0, fixed(1)]).unwrap();
    assert_eq!(bus.graphics("sget", &[fixed(8), -1]), Some(vec![0]));
    assert_eq!(bus.graphics("mget", &[-1, 0]), Some(vec![0]));
    bus.graphics("map", &[-1, 0, -1, -1, fixed(1), fixed(1), -1])
        .unwrap();
    assert_eq!(r.0[0x6000], 0);
}

#[test]
fn unscaled_blits_match_individual_samples_and_store_order() {
    let mut initial = Ram::new(&[]);
    for (i, byte) in initial.0[..8192].iter_mut().enumerate() {
        *byte = (i.wrapping_mul(37) ^ (i >> 4)) as u8;
    }
    initial.0[0x5f03] = 0x43;
    initial.0[0x5f06] = 11;
    initial.0[0x5f55] = 0xe0;
    initial.0[0xe000..].fill(0xab);
    call(&mut initial, "camera", &[-2, 1]);
    call(&mut initial, "clip", &[1, 2, 126, 126]);
    for (sx, sy, dx, dy, flip, mask) in [
        (0, 0, -4, 0, false, 255),
        (1, 2, 0, 3, true, 255),
        (-2, -1, 1, 4, false, 0xf3),
        (122, 124, 119, 124, true, 0x57),
        (1, 0, 124, 127, false, 0),
    ] {
        let mut actual = Ram(initial.0.clone());
        actual.0[0x5f5e] = mask;
        let mut expected = Ram(actual.0.clone());
        let mut writes = Vec::new();
        let mut samples = Vec::new();
        actual
            .bus(|a, b, c| writes.push((a, b, c)))
            .graphics(
                "sspr",
                &[sx, sy, 9, 7, dx, dy, 9, 7, 0, flip as i32].map(fixed),
            )
            .unwrap();
        // A one-texel horizontal mirror forces the general sampler.
        let mut bus = expected.bus(|a, b, c| samples.push((a, b, c)));
        for y in 0..7 {
            for x in 0..9 {
                let v = sy + if flip { 6 - y } else { y };
                bus.graphics(
                    "sspr",
                    &[sx + x, v, 1, 1, dx + x, dy + y, 1, 1, 1].map(fixed),
                )
                .unwrap();
            }
        }
        assert!(!writes.is_empty());
        assert_eq!(writes, samples);
        assert_eq!(actual.0, expected.0);
    }
}

#[test]
fn sprite_and_map_reads_observe_earlier_screen_writes() {
    let mut r = Ram::new(&[]);
    r.0[0x5f55] = 0;
    r.0[..5].copy_from_slice(&[0x21, 0x43, 0x65, 0x87, 0x09]);
    call(&mut r, "spr", &[0, 1, 0]);
    assert_eq!(&r.0[..5], &[0x11, 0x11, 0x11, 0x11, 0x01]);

    // Different page registers can still select partially overlapping banks.
    r.0[0x5f54] = 0x80;
    r.0[0x5f55] = 0x81;
    r.0[0x8100] = 0x21;
    call(&mut r, "sspr", &[0, 4, 4, 1, 1, 0]);
    assert_eq!(&r.0[0x8100..0x8103], &[0x11, 0x11, 1]);

    r.0[0x5f54] = 0;
    r.0[0x5f55] = 0x80;
    r.0[0x5f56] = 0x80;
    r.0[0x8000] = 1;
    r.0[6] = 2;
    r.0[8] = 0x75;
    call(&mut r, "map", &[0, 0, -2, 0, 2, 1]);
    assert_eq!(r.0[0x8001], 2);
    assert_eq!(r.0[0x8003], 0x75);
}

#[test]
fn presentation_expands_all_pairs_from_selected_page_with_live_palette() {
    let mut r = Ram::new(&[]);
    r.0[0x5f55] = 0xe0;
    for (i, byte) in r.0[0xe000..].iter_mut().enumerate() {
        *byte = i as u8;
    }
    for bank in [0x70, 0xf0] {
        for i in 0..16 {
            r.0[0x5f10 + i] = bank | (15 - i as u8);
        }
        let frame = r.pixels();
        for (i, &pixel) in frame.as_flattened().iter().enumerate() {
            let ink = ((i / 2) >> (4 * (i & 1))) & 15;
            let rgb = super::super::COLORS[usize::from(bank >> 7) * 16 + 15 - ink];
            let expected = ((rgb >> 19) << 11) | (((rgb >> 10) & 63) << 5) | ((rgb >> 3) & 31);
            assert_eq!(pixel, expected as u16);
        }
    }
}
