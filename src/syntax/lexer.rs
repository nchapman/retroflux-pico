//! Byte-oriented scanner. Names map each console byte to the same Unicode
//! codepoint; string constants (including field keys) never undergo UTF-8 conversion.
use crate::fixed;

#[derive(Debug, PartialEq)]
pub(super) enum Kind {
    Symbol(&'static str),
    Name(String),
    Number(i32),
    Bytes(Vec<u8>),
    Eol,
    Eof,
}

pub(super) struct Token {
    pub kind: Kind,
    pub line: usize,
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

// Longest prefix first, including the rotate and logical shift assignments.
const SYMBOLS: &[&str] = &[
    "<<>=", ">><=", ">>>=", "<<=", ">>=", "^^=", "..=", "...", "<<>", ">><", ">>>", "<<", ">>",
    "^^", "..", "::", "<=", ">=", "==", "~=", "!=", "+=", "-=", "*=", "/=", "%=", "^=", "\\=",
    "&=", "|=", "=", "+", "-", "*", "/", "%", "^", "\\", "&", "|", "~", "<", ">", "#", "@", "$",
    "?", ".", ":", ",", ";", "(", ")", "[", "]", "{", "}",
];

fn letter(c: u8) -> bool {
    c.is_ascii_alphabetic() || matches!(c, b'_' | 0x10..=0x1f | 0x7f..)
}

pub(super) fn lex(source: &[u8]) -> Result<Vec<Token>, String> {
    let mut scanner = Scanner {
        rest: source,
        line: 1,
    };
    let mut tokens = Vec::new();
    loop {
        let kind = scanner
            .next()
            .map_err(|msg| format!("line {}: {msg}", scanner.line))?;
        let done = kind == Kind::Eof;
        tokens.push(Token {
            kind,
            line: scanner.line,
        });
        if done {
            return Ok(tokens);
        }
    }
}

struct Scanner<'a> {
    rest: &'a [u8],
    line: usize,
}

type Scan<T> = Result<T, &'static str>;

impl Scanner<'_> {
    fn pop(&mut self) -> Option<u8> {
        self.rest.split_off_first().copied()
    }

    fn newline(&mut self, first: u8) {
        if matches!(
            (first, self.rest.first()),
            (b'\r', Some(b'\n')) | (b'\n', Some(b'\r'))
        ) {
            self.pop();
        }
        self.line += 1;
    }

    fn next(&mut self) -> Scan<Kind> {
        while let Some(&c) = self.rest.first() {
            match self.rest {
                [b'\n' | b'\r', ..] => {
                    self.pop();
                    self.newline(c);
                    return Ok(Kind::Eol);
                }
                [b' ' | b'\t' | 11 | 12, ..] => {
                    self.pop();
                }
                [b'-', b'-', ..] | [b'/', b'/', ..] => {
                    self.rest = &self.rest[2..];
                    if c == b'-' && self.long(true)?.is_some() {
                        continue;
                    }
                    while !matches!(self.rest.first(), None | Some(b'\n' | b'\r')) {
                        self.pop();
                    }
                }
                [b'\'' | b'"', ..] => return self.quoted(c).map(Kind::Bytes),
                [b'0'..=b'9', ..] | [b'.', b'0'..=b'9', ..] => return self.number(),
                _ if letter(c) => {
                    let len = self
                        .rest
                        .iter()
                        .take_while(|&&b| letter(b) || b.is_ascii_digit())
                        .count();
                    let (name, rest) = self.rest.split_at(len);
                    self.rest = rest;
                    if let Some(keyword) = KEYWORDS.iter().find(|s| s.as_bytes() == name) {
                        return Ok(Kind::Symbol(keyword));
                    }
                    return Ok(Kind::Name(name.iter().copied().map(char::from).collect()));
                }
                _ => {
                    if c == b'['
                        && let Some(bytes) = self.long(false)?
                    {
                        return Ok(Kind::Bytes(bytes));
                    }
                    for symbol in SYMBOLS {
                        if let Some(rest) = self.rest.strip_prefix(symbol.as_bytes()) {
                            self.rest = rest;
                            return Ok(Kind::Symbol(symbol));
                        }
                    }
                    return Err("unexpected character");
                }
            }
        }
        Ok(Kind::Eof)
    }

    fn number(&mut self) -> Scan<Kind> {
        let start = self.rest;
        let hex = matches!(start, [b'0', b'x' | b'X', ..]);
        if hex || matches!(start, [b'0', b'b' | b'B', ..]) {
            self.rest = &start[2..];
        }
        while self
            .rest
            .first()
            .is_some_and(|&b| b == b'.' || b.is_ascii_digit() || (hex && b.is_ascii_hexdigit()))
        {
            self.pop();
        }
        fixed::parse(&start[..start.len() - self.rest.len()])
            .map(Kind::Number)
            .ok_or("malformed number")
    }

    fn long(&mut self, comment: bool) -> Scan<Option<Vec<u8>>> {
        let Some(after) = self.rest.strip_prefix(b"[") else {
            return Ok(None);
        };
        let level = after.iter().take_while(|&&b| b == b'=').count();
        if after.get(level) != Some(&b'[') {
            return if level != 0 && !comment {
                Err("invalid long string delimiter")
            } else {
                Ok(None)
            };
        }
        self.rest = &after[level + 1..];
        if let Some(&c @ (b'\r' | b'\n')) = self.rest.first() {
            self.pop();
            self.newline(c);
        }
        let mut bytes = Vec::new();
        let mut nested = 0;
        while let Some(c) = self.pop() {
            // z8lua counts nested plain [[ even in a delimited long literal.
            if c == b'[' && self.rest.first() == Some(&b'[') {
                self.pop();
                nested += 1;
                if !comment {
                    bytes.extend(b"[[");
                }
            } else if c == b']'
                && self.rest.starts_with(&after[..level])
                && self.rest.get(level) == Some(&b']')
            {
                let tail = &self.rest[..level + 1];
                self.rest = &self.rest[level + 1..];
                if nested == 0 {
                    return Ok(Some(bytes));
                }
                nested -= 1;
                if !comment {
                    bytes.push(c);
                    bytes.extend(tail);
                }
            } else if matches!(c, b'\r' | b'\n') {
                self.newline(c);
                if !comment {
                    bytes.push(b'\n');
                }
            } else if !comment {
                bytes.push(c);
            }
        }
        Err(if comment {
            "unfinished long comment"
        } else {
            "unfinished long string"
        })
    }

    fn quoted(&mut self, quote: u8) -> Scan<Vec<u8>> {
        self.pop();
        let mut bytes = Vec::new();
        while let Some(c) = self.pop() {
            match c {
                _ if c == quote => return Ok(bytes),
                b'\n' | b'\r' => break,
                b'\\' if self.rest.first() == Some(&b'z') => {
                    self.pop();
                    while let Some(&space @ (b' ' | 9..=13)) = self.rest.first() {
                        self.pop();
                        if matches!(space, b'\r' | b'\n') {
                            self.newline(space);
                        }
                    }
                }
                b'\\' => bytes.push(self.escape()?),
                _ => bytes.push(c),
            }
        }
        Err("unfinished string")
    }

    fn escape(&mut self) -> Scan<u8> {
        let c = self.pop().ok_or("missing escape")?;
        Ok(match c {
            b'*' => 1,
            b'#' => 2,
            b'-' => 3,
            b'|' => 4,
            b'+' => 5,
            b'^' => 6,
            b'a' => 7,
            b'b' => 8,
            b't' => 9,
            b'n' => 10,
            b'v' => 11,
            b'f' => 12,
            b'r' => 13,
            b'\\' | b'\'' | b'"' => c,
            b'\r' | b'\n' => {
                self.newline(c);
                b'\n'
            }
            b'x' => {
                let mut value = 0;
                for _ in 0..2 {
                    let digit = self
                        .pop()
                        .and_then(|b| char::from(b).to_digit(16))
                        .ok_or("expected hex digit")?;
                    value = value * 16 + digit as u8;
                }
                value
            }
            b'0'..=b'9' => {
                let mut value = u16::from(c - b'0');
                for _ in 0..2 {
                    let Some(&digit @ b'0'..=b'9') = self.rest.first() else {
                        break;
                    };
                    self.pop();
                    value = value * 10 + u16::from(digit - b'0');
                }
                u8::try_from(value).map_err(|_| "decimal escape exceeds a byte")?
            }
            _ => return Err("invalid escape"),
        })
    }
}
