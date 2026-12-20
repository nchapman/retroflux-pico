//! z8lua signed 16.16 numbers. All public inputs and results are raw bits.

use std::f64::consts::TAU;

const ONE: i32 = 1 << 16;
const QUARTER: i32 = ONE / 4;

fn from_double(value: f64) -> i32 {
    // Truncate through a wide integer before wrapping to the guest word.
    (value * f64::from(ONE)) as i64 as i32
}

fn to_double(bits: i32) -> f64 {
    f64::from(bits) / f64::from(ONE)
}

pub(crate) fn parse(bytes: &[u8]) -> Option<i32> {
    let text = std::str::from_utf8(bytes)
        .ok()?
        .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'));
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let width = match unsigned.as_bytes() {
        [b'0', b'x' | b'X', ..] => 4,
        [b'0', b'b' | b'B', ..] => 1,
        _ => {
            if text.contains(['n', 'N']) {
                return None; // strtod's infinity and NaN spellings aren't numbers here.
            }
            return Some(from_double(text.parse().ok()?));
        }
    };

    let digits = &unsigned[2..];
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let radix = 1 << width;
    let mut bits = 0;
    for digit in whole.chars() {
        bits = (bits << width) | (digit.to_digit(radix)? as i32) << 16;
    }
    // The runtime consumes extra hex digits but only reads 16 fractional bits.
    let mut shift = 16;
    for digit in fraction.chars() {
        if shift > 0 {
            shift -= width;
            bits |= (digit.to_digit(radix)? as i32) << shift;
        } else if !digit.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(if text.starts_with('-') {
        bits.wrapping_neg()
    } else {
        bits
    })
}

pub(crate) fn format(bits: i32) -> String {
    let mut text = format!("{:.4}", to_double(bits));
    text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    text
}

pub(crate) fn multiply(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 16) as i32
}

pub(crate) fn divide(a: i32, b: i32) -> i32 {
    // Only division by one preserves MIN; negative overflow saturates one bit above it.
    if b == ONE {
        return a;
    }
    if b == 0 {
        return if a < 0 { -i32::MAX } else { i32::MAX };
    }
    let limit = i64::from(i32::MAX);
    ((i64::from(a) << 16) / i64::from(b)).clamp(-limit, limit) as i32
}

fn power(base: i32, exponent: i32) -> i32 {
    if exponent & 0xffff != 0 {
        return from_double(to_double(base).powf(to_double(exponent)));
    }
    // Reassociation changes rounding and overflow at intermediate steps.
    let step = if exponent < 0 { divide } else { multiply };
    let mut value = ONE;
    for _ in 0..(exponent >> 16).unsigned_abs() {
        let next = step(value, base);
        if next == value {
            break;
        }
        value = next;
    }
    value
}

fn shift_left(value: i32, count: i32) -> i32 {
    if count < 0 {
        (value as u32)
            .checked_shr(count.unsigned_abs())
            .unwrap_or(0) as i32
    } else {
        value.checked_shl(count as u32).unwrap_or(0)
    }
}

#[inline]
pub(crate) fn floor_divide(a: i32, b: i32) -> i32 {
    divide(a, b) & !0xffff
}
#[inline]
pub(crate) fn modulo(a: i32, b: i32) -> i32 {
    a.checked_rem_euclid(b.saturating_abs()).unwrap_or(0)
}

#[inline]
pub(crate) fn binary(op: &str, a: i32, b: i32) -> Option<i32> {
    let count = b >> 16;
    Some(match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => multiply(a, b),
        "/" => divide(a, b),
        "\\" => floor_divide(a, b),
        "%" => modulo(a, b),
        "^" => power(a, b),
        "&" => a & b,
        "|" => a | b,
        "^^" | "~" => a ^ b,
        "<<" => shift_left(a, count),
        ">>" if count >= 0 => a >> count.min(31),
        ">>" | ">>>" => shift_left(a, -count),
        "<<>" => a.rotate_left(count as u32),
        ">><" => a.rotate_right(count as u32),
        _ => return None,
    })
}

// Compute the rounded samples directly rather than embedding the trig tables.
fn sine(angle: i32) -> i32 {
    // Mirrored quadrants reflect about a half-bit boundary, not an exact quarter turn.
    let reflected = if angle & QUARTER == 0 { angle } else { !angle };
    let phase = ((reflected & (QUARTER - 1)) + 2) & !3;
    let magnitude = ((to_double(phase) * TAU).sin() * f64::from(ONE)).round() as i32;
    if angle & (ONE / 2) == 0 {
        -magnitude
    } else {
        magnitude
    }
}

fn atan_sample(slope: i64) -> i32 {
    (to_double((slope as i32) & !31).atan() * (f64::from(ONE) / TAU)).round() as i32
}

fn atan2(x: i32, y: i32) -> i32 {
    let mut angle = if x == 0 {
        QUARTER
    } else {
        let slope = (i64::from(y).abs() << 16) / i64::from(x).abs();
        if slope > i64::from(ONE) {
            QUARTER - atan_sample((1_i64 << 32) / slope)
        } else {
            atan_sample(slope)
        }
    };
    if x < 0 {
        angle = ONE / 2 - angle;
    }
    // At MIN the reference flips quadrants unless the vector is vertical.
    if y > 0 || (x != 0 && y == i32::MIN) {
        angle = -angle & 0xffff;
    }
    angle
}

pub(crate) fn math(name: &str, args: &[i32]) -> Option<i32> {
    // lua_tonumber returns zero for absent arguments.
    let arg = |i| args.get(i).copied().unwrap_or(0);
    let (a, b) = (arg(0), arg(1));
    Some(match name {
        "max" => a.max(b),
        "min" => a.min(b),
        "mid" => arg(2).clamp(a.min(b), a.max(b)),
        "ceil" => a.wrapping_add(0xffff) & !0xffff,
        "flr" => a & !0xffff,
        "cos" => sine(a.wrapping_sub(QUARTER)),
        "sin" => sine(a),
        "atan2" => atan2(a, b),
        "sqrt" => (i64::from(a.max(0)) << 16).isqrt() as i32,
        "abs" => a.saturating_abs(),
        "sgn" if a < 0 => -ONE,
        "sgn" => ONE,
        "band" => a & b,
        "bor" => a | b,
        "bxor" => a ^ b,
        "bnot" => !a,
        "shl" => return binary("<<", a, b),
        "shr" => return binary(">>", a, b),
        "lshr" => return binary(">>>", a, b),
        "rotl" => return binary("<<>", a, b),
        "rotr" => return binary(">><", a, b),
        "tonum" => return args.first().copied(),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "fixed/tests.rs"]
mod tests;
