//! Console-only standard library. Guest names are never resolved through the host.
use super::{Answer, Devices, Object, Thread, Value, Vm};
use crate::fixed;

const BUILTINS: &str = "add del deli count next inext rawlen setmetatable getmetatable rawget rawset rawequal unpack pack select assert error type tostring tostr tonum sub chr ord split cocreate coresume costatus yield flip stop rnd srand min max mid ceil flr cos sin atan2 sqrt abs sgn band bor bxor bnot shl shr lshr rotl rotr cls pset pget color line tline circ circfill oval ovalfill rect rectfill rrect rrectfill print cursor spr sspr fget fset sget sset camera clip pal palt mget mset map mapdraw fillp btn btnp time t music sfx cstore memcpy memset peek poke peek2 poke2 peek4 poke4 reload reset cartdata dget dset printh stat run extcmd menuitem serial";

impl Vm {
    pub(crate) fn install(&mut self) -> Answer<()> {
        self.fuel = 1_000_000;
        let globals = Value::Table(0);
        self.set(&globals, Value::name("_ENV"), globals.clone())?;
        // Button glyphs in guest bit order, followed by fill patterns.
        for (n, key) in [0x8b, 0x91, 0x94, 0x83, 0x8e, 0x97].into_iter().enumerate() {
            self.set(&globals, Value::string(vec![key]), Value::int(n as i32))?;
        }
        for (key, pattern) in [
            (0x80, 0),
            (0x81, 0x5a5a),
            (0x82, 0x511f),
            (0x84, 0x7d7d),
            (0x85, 0xb81d),
            (0x86, 0xf99f),
            (0x87, 0x51bf),
            (0x88, 0xb5bf),
            (0x89, 0x999f),
            (0x8a, 0xb11f),
            (0x8c, 0xa0e0),
            (0x8d, 0x9b3f),
            (0x8f, 0xb1bf),
            (0x90, 0xf5ff),
            (0x92, 0xb15f),
            (0x93, 0x1b1f),
            (0x95, 0xf5bf),
            (0x96, 0x7adf),
            (0x98, 0x0f0f),
            (0x99, 0x5555),
        ] {
            self.set(
                &globals,
                Value::string(vec![key]),
                Value::Num((pattern << 16) | if pattern == 0 { 0 } else { 0x8000 }),
            )?;
        }
        for name in BUILTINS.split_whitespace() {
            self.set(
                &globals,
                Value::name(name),
                Value::Native(name.to_owned().into()),
            )?;
        }
        for (name, functions) in [
            ("string", "char byte len sub lower upper reverse rep"),
            ("table", "pack unpack insert remove"),
            ("coroutine", "create resume status yield"),
        ] {
            let t = self.table()?;
            for method in functions.split_whitespace() {
                let native = match method {
                    "create" => "cocreate".into(),
                    "resume" => "coresume".into(),
                    "status" => "costatus".into(),
                    "yield" | "pack" | "unpack" => method.into(),
                    "insert" => "add".into(),
                    "remove" => "deli".into(),
                    _ => format!("{name}.{method}"),
                };
                self.set(&t, Value::name(method), Value::Native(native.into()))?;
            }
            self.set(&globals, Value::name(name), t)?;
        }
        Ok(())
    }
    pub(super) fn unary(&self, op: &str, a: Value, devices: &mut impl Devices) -> Answer<Value> {
        Ok(match op {
            "not" | "!" => Value::Bool(!a.truth()),
            "-" => Value::Num(a.number().wrapping_neg()),
            "~" => Value::Num(!a.number()),
            "#" => Value::int(self.length(&a)? as i32),
            "@" | "%" | "$" => devices
                .call(
                    match op {
                        "@" => "peek",
                        "%" => "peek2",
                        _ => "peek4",
                    },
                    &[a],
                )?
                .into_iter()
                .next()
                .unwrap_or_default(),
            _ => return Err(format!("unknown unary {op}")),
        })
    }
    pub(super) fn binary(&mut self, op: &str, a: Value, b: Value) -> Answer<Value> {
        let order = || match (&a, &b) {
            (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
            _ => a.number().cmp(&b.number()),
        };
        Ok(match op {
            "==" => Value::Bool(a == b),
            "!=" | "~=" => Value::Bool(a != b),
            "<" => Value::Bool(order().is_lt()),
            ">" => Value::Bool(order().is_gt()),
            "<=" => Value::Bool(order().is_le()),
            ">=" => Value::Bool(order().is_ge()),
            ".." => {
                let mut s = a.bytes();
                s.extend(b.bytes());
                super::strings::check_size(s.len())?;
                Value::string(s)
            }
            _ => Value::Num(
                fixed::binary(op, a.number(), b.number())
                    .ok_or_else(|| format!("unknown operator {op}"))?,
            ),
        })
    }
    pub(super) fn library(
        &mut self,
        name: &str,
        args: &[Value],
        devices: &mut impl Devices,
    ) -> Answer<Vec<Value>> {
        self.spend(match name {
            "peek" | "peek2" | "peek4" => args
                .get(1)
                .map_or(1, |count| (count.number() >> 16).max(1) as usize),
            "cls" => 8198,
            "map" | "mapdraw" | "sspr" | "memcpy" | "memset" | "reload" => 8192,
            "rectfill" | "circfill" | "spr" | "line" | "rect" | "circ" | "tline" | "rrect"
            | "rrectfill" | "oval" | "ovalfill" | "reset" => 128,
            "print" => match args.first() {
                Some(Value::Bytes(bytes)) => bytes.len() * 8,
                Some(v) => v.bytes().len() * 8,
                None => 0,
            },
            _ => 1,
        })?;
        let a = args.first().unwrap_or(&Value::Nil);
        let b = args.get(1).unwrap_or(&Value::Nil);
        let result = match name {
            "rnd" => {
                if let Value::Table(_) = a {
                    // Table draws use eight fractional bits.
                    let n = devices.random((self.length(a)? as i32) << 8);
                    self.get(a, &Value::int(1 + (n >> 8)))?
                } else {
                    Value::Num(devices.random(if args.is_empty() { 65536 } else { a.number() }))
                }
            }
            "add" | "del" | "deli" | "count" | "pack" | "unpack" => {
                return self.sequence(name, args);
            }
            "rawlen" => Value::int(self.length(a)? as i32),
            "inext" => {
                let Value::Table(id) = a else {
                    return Err("expected table for inext".into());
                };
                // Only numeric keys advance the cursor; strings are not coerced.
                let index = match b {
                    Value::Num(n) => n >> 16,
                    _ => 0,
                };
                let key = Value::int(index + 1);
                return Ok(match self.raw(*id, &key)? {
                    Value::Nil => vec![Value::Nil],
                    value => vec![key, value],
                });
            }
            "next" => {
                let Value::Table(id) = a else {
                    return Err("expected table for next".into());
                };
                return Ok(self
                    .data(*id)?
                    .next(b)
                    .map_or_else(|| vec![Value::Nil], |(k, v)| vec![k, v]));
            }
            "rawget" => match a {
                Value::Table(id) => self.raw(*id, b)?,
                _ => return Err("expected table".into()),
            },
            "rawset" => {
                self.set(a, b.clone(), args.get(2).cloned().unwrap_or_default())?;
                a.clone()
            }
            "rawequal" => Value::Bool(a == b),
            "setmetatable" => self.metatable(a, Some(b))?,
            "getmetatable" => self.metatable(a, None)?,
            "cocreate" => {
                let Value::Function(id) = a else {
                    return Err("expected coroutine function".into());
                };
                Value::Thread(self.alloc(Object::Thread(Thread::New(*id)))?)
            }
            "costatus" => {
                let Value::Thread(id) = a else {
                    return Err("expected thread".into());
                };
                Value::name(match self.objects.get(*id) {
                    Some(Object::Thread(Thread::Dead)) => "dead",
                    Some(Object::Thread(Thread::Running)) => "running",
                    _ => "suspended",
                })
            }
            "assert" if a.truth() => return Ok(args.to_vec()),
            "error" | "assert" => return Err("guest assertion or error".into()),
            "pal" => {
                let Value::Table(id) = a else {
                    return devices.call(name, args);
                };
                // Like scalar pal(), table keys wrap modulo 16. In particular
                // the final entry of a 16-element list maps colour zero.
                let mut key = Value::Nil;
                while let Some((k, v)) = self.data(*id)?.next(&key) {
                    self.spend(1)?;
                    key = k;
                    if matches!(key, Value::Num(_)) {
                        devices.call("pal", &[key.clone(), v, b.clone()])?;
                    }
                }
                return Ok(vec![]);
            }
            _ => {
                if (matches!(
                    name,
                    "sub"
                        | "chr"
                        | "ord"
                        | "split"
                        | "tostr"
                        | "tonum"
                        | "type"
                        | "select"
                        | "tostring"
                ) || name.starts_with("string."))
                    && let Some(values) = self.string_call(name, args, devices)?
                {
                    return Ok(values);
                }
                return devices.call(name, args);
            }
        };
        Ok(vec![result])
    }
    fn sequence(&mut self, name: &str, args: &[Value]) -> Answer<Vec<Value>> {
        if name == "pack" {
            let t = self.table()?;
            for (i, v) in args.iter().enumerate() {
                self.set(&t, Value::int(i as i32 + 1), v.clone())?;
            }
            self.set(&t, Value::name("n"), Value::int(args.len() as i32))?;
            return Ok(vec![t]);
        }
        let Some(t @ Value::Table(id)) = args.first() else {
            return Ok(vec![]);
        };
        let n = self.length(t)? as i32;
        let b = args.get(1).unwrap_or(&Value::Nil);
        let at = |i: usize, d: i32| {
            args.get(i)
                .filter(|v| v.truth())
                .map_or(d, |v| v.number() >> 16)
        };
        let get = |i| self.get(t, &Value::int(i));
        let value = match name {
            "unpack" => {
                let range = at(1, 1)..=at(2, n);
                if range.clone().count() > 32767 {
                    return Err("too many results".into());
                }
                // Unlike the other sequence helpers, unpack bypasses __index.
                return range.map(|i| self.raw(*id, &Value::int(i))).collect();
            }
            "count" => {
                let mut count = 0;
                for i in 1..=n {
                    let v = get(i)?;
                    if v != Value::Nil && (*b == Value::Nil || *b == v) {
                        count += 1;
                    }
                }
                Value::int(count)
            }
            "add" => {
                let pos = at(2, n + 1).clamp(1, n + 1);
                for i in (pos..=n).rev() {
                    let v = self.get(t, &Value::int(i))?;
                    self.set(t, Value::int(i + 1), v)?;
                }
                self.set(t, Value::int(pos), b.clone())?;
                b.clone()
            }
            _ => {
                if n == 0 {
                    return Ok(vec![]);
                }
                let pos = if name == "deli" {
                    at(1, n).clamp(1, n)
                } else {
                    let Some(i) = (1..=n).find(|&i| get(i).as_ref() == Ok(b)) else {
                        return Ok(vec![]);
                    };
                    i
                };
                let removed = get(pos)?;
                for i in pos..=n {
                    let v = self.get(t, &Value::int(i + 1))?;
                    self.set(t, Value::int(i), v)?;
                }
                removed
            }
        };
        Ok(vec![value])
    }
}
