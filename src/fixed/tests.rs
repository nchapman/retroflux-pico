use super::*;

#[test]
fn literals_truncate_and_wrap() {
    assert_eq!(parse(b" \t-1.1\r"), Some(-72089));
    assert_eq!(parse(b"+1e-2"), Some(655));
    assert_eq!(parse(b"65537.5"), Some(0x18000));
    assert_eq!(parse(b"-0X.8"), Some(-32768));
    assert_eq!(parse(b"0x18000.0001a"), Some(i32::MIN + 1));
    assert_eq!(parse(b"0B11.01"), Some(0x34000));
    assert_eq!(parse(b"0b.11111111111111112"), Some(65535));
    for text in [
        "", "NaN", "inf", "+-1", "0x.", "0b2", "0b.2", "0x1.23.4", "2e", "1\0",
    ] {
        assert_eq!(parse(text.as_bytes()), None, "{text}");
    }
    assert_eq!(parse(&[0xff]), None);
}

#[test]
fn display_rounds_to_four_places_then_trims() {
    assert_eq!(format(10 * ONE), "10");
    assert_eq!(format(-1), "-0");
    assert_eq!(format(ONE / 3), "0.3333");
    assert_eq!(format(ONE / 32), "0.0312");
    assert_eq!(format(i32::MAX), "32768");
    assert_eq!(format(i32::MIN), "-32768");
}

#[test]
fn arithmetic_keeps_distinct_rounding_and_overflow_rules() {
    assert_eq!(binary("+", i32::MAX, 1), Some(i32::MIN));
    assert_eq!(binary("-", i32::MIN, 1), Some(i32::MAX));
    assert_eq!(binary("*", -1, ONE / 2), Some(-1));
    assert_eq!(binary("/", -1, 2 * ONE), Some(0));
    assert_eq!(binary("/", i32::MIN, ONE), Some(i32::MIN));
    assert_eq!(binary("/", i32::MIN / 2, ONE / 2), Some(-i32::MAX));
    assert_eq!(binary("/", -1, 0), Some(-i32::MAX));
    assert_eq!(binary("/", 0, 0), Some(i32::MAX));
    assert_eq!(binary("\\", -ONE, 2 * ONE), Some(-ONE));
    assert_eq!(binary("%", -7, -3), Some(2));
    assert_eq!(binary("%", 7, 0), Some(0));
    assert_eq!(binary("%", i32::MIN, i32::MIN), Some(i32::MAX - 1));
    assert_eq!(binary("//", 0, 1), None); // starts a comment
}

#[test]
fn power_rounds_after_each_integer_step() {
    assert_eq!(binary("^", 72089, 7 * ONE), Some(127699));
    assert_eq!(binary("^", 72089, -7 * ONE), Some(33630));
    assert_eq!(binary("^", 0, 0), Some(ONE));
    assert_eq!(binary("^", 2 * ONE, ONE / 2), Some(92681));
    assert_eq!(binary("^", -ONE, ONE / 2), Some(0));
}

#[test]
fn bitwise_builtins_and_source_operators_agree() {
    for (name, op, a, b, expected) in [
        ("band", "&", 3, 6, 2),
        ("bor", "|", 3, 6, 7),
        ("bxor", "^^", 3, 6, 5),
        ("bxor", "~", 3, 6, 5),
        ("shl", "<<", -1, -1, i32::MAX),
        ("shl", "<<", 1, 32 * ONE, 0),
        ("shr", ">>", -1, 32 * ONE, -1),
        ("shr", ">>", 3, -ONE, 6),
        ("lshr", ">>>", -1, 32 * ONE, 0),
        ("lshr", ">>>", -1, ONE, i32::MAX),
        ("rotl", "<<>", 1, -ONE, i32::MIN),
        ("rotr", ">><", 1, 33 * ONE, i32::MIN),
    ] {
        assert_eq!(binary(op, a, b), Some(expected), "{op}");
        assert_eq!(math(name, &[a, b]), Some(expected), "{name}");
    }
    assert_eq!(math("bnot", &[0]), Some(-1));
}

#[test]
fn numeric_library_handles_missing_arguments_and_extremes() {
    assert_eq!(math("sgn", &[]), Some(ONE));
    assert_eq!(math("abs", &[i32::MIN]), Some(i32::MAX));
    assert_eq!(math("ceil", &[i32::MAX]), Some(i32::MIN));
    assert_eq!(math("flr", &[-1]), Some(-ONE));
    assert_eq!(math("mid", &[9, 2, 5]), Some(5));
    assert_eq!(math("min", &[1]), Some(0));
    assert_eq!(math("max", &[1, 2, 3]), Some(2));
    assert_eq!(math("sqrt", &[-ONE]), Some(0));
    assert_eq!(math("sqrt", &[2 * ONE]), Some(92681));
    assert_eq!(math("tonum", &[42]), Some(42));
    assert_eq!(math("unknown", &[]), None);
}

#[test]
fn turns_use_screen_coordinates_and_quantized_slopes() {
    assert_eq!(math("cos", &[0]), Some(ONE));
    assert_eq!(math("sin", &[QUARTER]), Some(-ONE));
    assert_eq!(math("sin", &[ONE / 8]), Some(-46341));
    assert_eq!(math("sin", &[2]), Some(-25));
    assert_eq!(math("sin", &[-2]), Some(0));
    assert_eq!(math("atan2", &[0, 0]), Some(QUARTER));
    assert_eq!(math("atan2", &[2, 3]), Some(55284));
    assert_eq!(math("atan2", &[i32::MIN, i32::MIN + 1]), Some(24579));
    assert_eq!(math("atan2", &[ONE, i32::MIN]), Some(49152));
}

#[test]
fn rounded_samples_match_pinned_trig_table_checksums() {
    // z8lua e692857: full quarter-wave magnitudes (after restoring the linear
    // component) and first-octant angles. No reference files needed at runtime.
    fn checksum(samples: impl Iterator<Item = i32>) -> u64 {
        samples.fold(0_u64, |sum, n| sum.wrapping_mul(31).wrapping_add(n as u64))
    }
    assert_eq!(
        checksum((0..4096).map(|i| -sine(i * 4))),
        0x848643fd35380e1a
    );
    assert_eq!(
        checksum((0..=2048).map(|i| atan_sample(i * 32))),
        0xf74bf7317f4e005e
    );
}
