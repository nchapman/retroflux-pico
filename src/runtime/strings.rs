//! Byte-oriented z8lua string operations and PICO-8 conversions.

use super::{Devices, Value, Vm};
use crate::fixed;
use std::borrow::Cow;

const MAX_BYTES: usize = 1 << 20;
// Larger positive array indices cannot be represented in signed 16.16.
const MAX_VALUES: usize = i16::MAX as usize;

impl Vm {
    pub(super) fn string_call(
        &mut self,
        name: &str,
        args: &[Value],
        devices: &mut impl Devices,
    ) -> Result<Option<Vec<Value>>, String> {
        let first = args.first();
        let value = match name {
            "sub" | "string.sub" | "string.byte" => {
                let bytes = string(first)?;
                let byte = name == "string.byte";
                let start = if byte {
                    optional_int(args.get(1), 1)?
                } else {
                    integer(args.get(1))?
                };
                let end = optional_int(args.get(2), if byte { start } else { -1 })?;
                let slice = substring(&bytes, start, end);
                if byte {
                    return Ok(Some(byte_values(slice)?));
                }
                devices.charge_cpu(slice.len() as u32);
                Value::string(slice.to_vec())
            }
            "chr" => {
                check_size(args.len())?;
                self.spend(args.len())?;
                devices.charge_cpu(2 * args.len() as u32);
                Value::string(args.iter().map(|v| (v.number() >> 16) as u8).collect())
            }
            "ord" => {
                let values = ord(args)?;
                self.spend(values.len().saturating_sub(1))?;
                devices.charge_cpu(2 * values.len() as u32);
                return Ok(Some(values));
            }
            "split" => {
                if matches!(first, None | Some(Value::Nil)) {
                    return Ok(Some(Vec::new()));
                }
                let bytes = string(first)?;
                let table = self.table()?;
                split(
                    &bytes,
                    args.get(1),
                    args.get(2).is_none_or(Value::truth),
                    |i, v| self.set(&table, Value::int(i), v),
                )?;
                table
            }
            "tostr" => tostr(first, args.get(1))?,
            "tonum" => return Ok(Some(tonum(first, args.get(1)).into_iter().collect())),
            "type" => match first {
                Some(v) => Value::string(kind(v).into()),
                None => return Ok(Some(Vec::new())),
            },
            "select" => return Ok(Some(select(args)?)),
            "tostring" => lua_string(first.ok_or("value expected")?)?,
            "string.char" => {
                check_size(args.len())?;
                let mut out = Vec::with_capacity(args.len());
                for arg in args {
                    out.push(u8::try_from(integer(Some(arg))?).map_err(|_| "byte out of range")?);
                }
                Value::string(out)
            }
            "string.len" => Value::int(string(first)?.len() as i32),
            "string.lower" => Value::string(string(first)?.to_ascii_lowercase()),
            "string.upper" => Value::string(string(first)?.to_ascii_uppercase()),
            "string.reverse" => Value::string(string(first)?.iter().rev().copied().collect()),
            "string.rep" => {
                let sep = match args.get(2) {
                    None | Some(Value::Nil) => Cow::Borrowed(&[][..]),
                    v => string(v)?,
                };
                repeat(&string(first)?, integer(args.get(1))?, &sep)?
            }
            _ => return Ok(None),
        };
        Ok(Some(vec![value]))
    }
}

// The console charges for the entire result even when we reuse the
// accumulator. stat(1) rises one cycle at lengths 33, 65, ...
pub(super) fn concat_cycles(len: usize) -> u32 {
    len.div_ceil(32) as u32
}

pub(super) fn check_size(len: usize) -> Result<(), String> {
    if len > MAX_BYTES {
        Err("string too large".into())
    } else {
        Ok(())
    }
}

fn string(value: Option<&Value>) -> Result<Cow<'_, [u8]>, String> {
    match value {
        Some(Value::Bytes(bytes)) => {
            check_size(bytes.len())?;
            Ok(Cow::Borrowed(bytes))
        }
        Some(Value::Num(n)) => Ok(Cow::Owned(fixed::format(*n).into_bytes())),
        _ => Err("string expected".into()),
    }
}

fn whole(value: &Value) -> Option<i32> {
    match value {
        Value::Num(n) => Some(*n >> 16),
        Value::Bytes(bytes) => fixed::parse(bytes).map(|n| n >> 16),
        _ => None,
    }
}

fn integer(value: Option<&Value>) -> Result<i32, String> {
    value
        .and_then(whole)
        .ok_or_else(|| "number expected".into())
}

fn optional_int(value: Option<&Value>, default: i32) -> Result<i32, String> {
    match value {
        None | Some(Value::Nil) => Ok(default),
        _ => integer(value),
    }
}

fn substring(bytes: &[u8], start: i32, end: i32) -> &[u8] {
    let len = bytes.len() as i32;
    let position = |i: i32| if i < 0 { len + 1 + i } else { i };
    let lo = (position(start) - 1).clamp(0, len) as usize;
    let hi = position(end).clamp(0, len) as usize;
    bytes.get(lo..hi).unwrap_or_default()
}

fn byte_values(bytes: &[u8]) -> Result<Vec<Value>, String> {
    if bytes.len() > MAX_VALUES {
        return Err("too many string results".into());
    }
    Ok(bytes.iter().map(|&b| Value::int(b.into())).collect())
}

fn ord(args: &[Value]) -> Result<Vec<Value>, String> {
    if !matches!(args.first(), Some(Value::Bytes(_) | Value::Num(_))) {
        return Ok(vec![Value::Nil]);
    }
    let bytes = string(args.first())?;
    let start = args.get(1).map_or(Some(1), whole).unwrap_or(0);
    let count = args.get(2).map_or(Some(1), whole).unwrap_or(0);
    if start <= 0 || count <= 0 {
        return Ok(Vec::new());
    }
    let lo = (start as usize - 1).min(bytes.len());
    byte_values(&bytes[lo..bytes.len().min(lo + count as usize)])
}

fn split(
    bytes: &[u8],
    separator: Option<&Value>,
    convert: bool,
    mut store: impl FnMut(i32, Value) -> Result<(), String>,
) -> Result<(), String> {
    let mut index = 0;
    let emit = |part: &[u8]| {
        index += 1;
        if index > MAX_VALUES as i32 {
            return Err("too many split fields".into());
        }
        let number = if convert { fixed::parse(part) } else { None };
        store(
            index,
            number.map_or_else(|| Value::string(part.to_vec()), Value::Num),
        )
    };
    // Numeric strings are widths too; otherwise only the first byte matters.
    if let Some(width) = separator.and_then(whole) {
        return bytes.chunks(width.max(1) as usize).try_for_each(emit);
    }
    let delimiter = match separator {
        Some(Value::Bytes(s)) => s.first().copied().unwrap_or(0),
        _ => b',',
    };
    if delimiter == 0 {
        bytes.chunks(1).try_for_each(emit)
    } else {
        bytes.split(|&b| b == delimiter).try_for_each(emit)
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Nil => "nil",
        Value::Bool(_) => "boolean",
        Value::Num(_) => "number",
        Value::Bytes(_) => "string",
        Value::Table(_) => "table",
        Value::Function(_) | Value::Native(_) => "function",
        Value::Thread(_) => "thread",
    }
}

fn lua_string(value: &Value) -> Result<Value, String> {
    // Use deterministic VM handles rather than exposing host pointers.
    let bytes = match value {
        Value::Table(id) | Value::Function(id) | Value::Thread(id) => {
            format!("{}: 0x{id:x}", kind(value)).into_bytes()
        }
        Value::Native(name) => format!("function: {name}").into_bytes(),
        Value::Nil => b"nil".to_vec(),
        Value::Bytes(s) => {
            check_size(s.len())?;
            return Ok(value.clone());
        }
        _ => value.bytes(),
    };
    Ok(Value::string(bytes))
}

fn tostr(value: Option<&Value>, flags: Option<&Value>) -> Result<Value, String> {
    let flags = match flags {
        Some(Value::Bool(b)) => i32::from(*b),
        _ => flags.and_then(whole).unwrap_or(0),
    };
    let text = match value {
        None => String::new(),
        Some(Value::Num(n)) => match flags {
            0 => fixed::format(*n),
            f if f & 3 == 3 => format!("0x{n:08x}"),
            f if f & 2 != 0 => n.to_string(),
            _ => format!("0x{:04x}.{:04x}", (*n as u32) >> 16, n & 0xffff),
        },
        Some(v @ (Value::Bytes(_) | Value::Bool(_))) => return lua_string(v),
        Some(v @ (Value::Table(_) | Value::Function(_) | Value::Native(_))) if flags != 0 => {
            return lua_string(v);
        }
        Some(v) => format!("[{}]", kind(v)),
    };
    Ok(Value::string(text.into_bytes()))
}

fn tonum(value: Option<&Value>, flags: Option<&Value>) -> Option<Value> {
    let bytes = match value? {
        Value::Bool(b) => return Some(Value::int(i32::from(*b))),
        Value::Num(n) => return Some(Value::Num(*n)),
        Value::Bytes(s) => s.split(|&b| b == 0).next()?,
        _ => return None,
    };
    let flags = flags.and_then(whole).unwrap_or(0);
    // Flag 2 interprets the parsed integer as raw 16.16 bits, including
    // the low word used by packed memory writes.
    let bits = if flags & 1 != 0 {
        bytes.iter().fold(0u32, |n, &b| {
            (n << 4) | char::from(b).to_digit(16).unwrap_or(0)
        })
    } else if flags & 2 != 0 {
        let bytes = bytes.trim_ascii_start();
        let (negative, digits) = match bytes {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            _ => (false, bytes),
        };
        let n = digits
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .fold(0i64, |n, &b| {
                let digit = i64::from(b - b'0');
                n.saturating_mul(10)
                    .saturating_add(if negative { -digit } else { digit })
            });
        n as u32
    } else {
        return fixed::parse(bytes).map(Value::Num);
    };
    Some(if flags & 2 != 0 {
        Value::Num(bits as i32)
    } else {
        Value::int(bits as i32)
    })
}

fn select(args: &[Value]) -> Result<Vec<Value>, String> {
    if matches!(args.first(), Some(Value::Bytes(s)) if s.starts_with(b"#")) {
        return Ok(vec![Value::int((args.len() - 1) as i32)]);
    }
    let index = integer(args.first())?;
    let start = if index < 0 {
        args.len().saturating_sub(index.unsigned_abs() as usize)
    } else {
        index as usize
    };
    if start == 0 {
        return Err("select index out of range".into());
    }
    let selected = args.get(start..).unwrap_or_default();
    if selected.len() > MAX_VALUES {
        return Err("too many select results".into());
    }
    let mut total = 0usize;
    for value in selected {
        if let Value::Bytes(bytes) = value {
            total = total.saturating_add(bytes.len());
            check_size(total)?;
        }
    }
    Ok(selected.to_vec())
}

fn repeat(bytes: &[u8], count: i32, sep: &[u8]) -> Result<Value, String> {
    let n = count.max(0) as usize;
    let len = bytes
        .len()
        .saturating_mul(n)
        .saturating_add(sep.len().saturating_mul(n.saturating_sub(1)));
    check_size(len)?;
    let mut out = Vec::with_capacity(len);
    for i in 0..n {
        if i > 0 {
            out.extend_from_slice(sep);
        }
        out.extend_from_slice(bytes);
    }
    Ok(Value::string(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(s: &[u8]) -> Value {
        Value::string(s.to_vec())
    }

    #[test]
    fn inclusive_substrings_and_ord_count_bytes() {
        let s = b"a\0\xffb";
        assert_eq!(substring(s, -3, -2), b"\0\xff");
        assert_eq!(substring(s, 0, 10), s);
        assert_eq!(substring(s, 3, 1), b"");
        assert_eq!(
            ord(&[bytes(s), Value::int(3), Value::int(5)]).unwrap(),
            [Value::int(255), Value::int(98)]
        );
        assert_eq!(ord(&[Value::int(123)]).unwrap(), [Value::int(49)]);
        assert_eq!(ord(&[Value::Nil]).unwrap(), [Value::Nil]);
        assert!(ord(&[bytes(s), Value::int(-1)]).unwrap().is_empty());
        assert!(ord(&[bytes(s), Value::Nil]).unwrap().is_empty());
    }

    #[test]
    fn split_keeps_empty_fields_and_supports_numeric_widths() {
        let fields = |s: &[u8], sep: Option<&Value>, convert| {
            let mut out = Vec::new();
            split(s, sep, convert, |i, v| {
                assert_eq!(i as usize, out.len() + 1);
                out.push(v);
                Ok(())
            })
            .unwrap();
            out
        };
        assert_eq!(
            fields(b",0x10,,a,", None, true),
            [
                bytes(b""),
                Value::int(16),
                bytes(b""),
                bytes(b"a"),
                bytes(b"")
            ]
        );
        assert_eq!(
            fields(b"123", Some(&bytes(b"2")), false),
            [bytes(b"12"), bytes(b"3")]
        );
        assert_eq!(
            fields(b"\0\xff", Some(&bytes(b"")), true),
            [bytes(b"\0"), bytes(b"\xff")]
        );
        assert_eq!(fields(b"", None, false), [bytes(b"")]);
        assert!(fields(b"", Some(&Value::int(1)), false).is_empty());
    }

    #[test]
    fn conversions_preserve_z8lua_flag_semantics() {
        let x = Value::Num(-32768);
        for (flag, expected) in [
            (0, "-0.5"),
            (1, "0xffff.8000"),
            (2, "-32768"),
            (3, "0xffff8000"),
        ] {
            assert_eq!(
                tostr(Some(&x), Some(&Value::int(flag))).unwrap(),
                bytes(expected.as_bytes())
            );
        }
        assert_eq!(tostr(None, None).unwrap(), bytes(b""));
        assert_eq!(tostr(Some(&Value::Nil), None).unwrap(), bytes(b"[nil]"));
        assert_eq!(tonum(Some(&Value::Bool(true)), None), Some(Value::int(1)));
        assert_eq!(tonum(Some(&bytes(b"12\0x")), None), Some(Value::int(12)));
        assert_eq!(tonum(Some(&bytes(b"bad")), None), None);
        assert_eq!(
            tonum(Some(&bytes(b"f?")), Some(&Value::int(1))),
            Some(Value::int(240))
        );
    }

    #[test]
    fn raw_numeric_strings_preserve_all_four_bytes() {
        for (flag, input, expected) in [
            (2, " -32768x", -32768),
            (2, "12345678", 12345678),
            (3, "1234abcd", 0x1234abcd),
            (3, "dddddddd", 0xdddd_ddddu32 as i32),
        ] {
            assert_eq!(
                tonum(Some(&bytes(input.as_bytes())), Some(&Value::int(flag))),
                Some(Value::Num(expected))
            );
        }
    }

    #[test]
    fn select_counts_nil_and_bounds_negative_offsets() {
        assert_eq!(
            select(&[bytes(b"#"), Value::Nil, Value::Nil]).unwrap(),
            [Value::int(2)]
        );
        assert_eq!(
            select(&[Value::int(-1), Value::int(5), Value::Nil]).unwrap(),
            [Value::Nil]
        );
        assert!(select(&[Value::int(-2), Value::Nil]).is_err());
        assert!(select(&[Value::int(0)]).is_err());
        assert!(select(&[Value::int(3), Value::Nil]).unwrap().is_empty());
    }

    #[test]
    fn expansion_limits_are_checked_before_large_allocations() {
        assert_eq!(repeat(b"a", 2, b"\0").unwrap(), bytes(b"a\0a"));
        assert!(repeat(&[0; 1024], 32767, b"").is_err());
        assert!(split(&vec![b','; MAX_VALUES], None, false, |_, _| Ok(())).is_err());
    }
}
