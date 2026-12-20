//! PICO-8 Lua syntax, following jtothebell/z8lua e692857 (MIT), llex.c and lparser.c.
mod expr;
mod lexer;
mod stmt;
#[cfg(test)]
mod tests;

use lexer::{Kind, Token};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stmt {
    Local(Vec<String>, Vec<Expr>),
    LocalFunction(String, Expr),
    Assign(Vec<Expr>, Vec<Expr>),
    Compound(Expr, String, Expr),
    Call(Expr),
    Return(Vec<Expr>),
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Repeat(Vec<Stmt>, Expr),
    For(String, Expr, Expr, Option<Expr>, Vec<Stmt>),
    ForIn(Vec<String>, Vec<Expr>, Vec<Stmt>),
    Do(Vec<Stmt>),
    Break,
    Label(String),
    Goto(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Nil,
    Bool(bool),
    Number(i32),
    Bytes(Vec<u8>),
    Var(String),
    Vararg,
    Index(Box<Expr>, Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Function(Vec<String>, bool, Vec<Stmt>),
    Table(Vec<(Option<Expr>, Expr)>),
    Paren(Box<Expr>),
}

type Parsed<T> = Result<T, String>;

pub(crate) fn parse(source: &[u8]) -> Result<Vec<Stmt>, String> {
    // FAKE-08 passes LuaString.c_str() to Lua. Legacy streams can include
    // the terminator in the declared size, unlike most PXA streams.
    let end = source.iter().position(|&b| b == 0).unwrap_or(source.len());
    let tokens = lexer::lex(&source[..end])?;
    let mut parser = Parser {
        tokens: &tokens,
        emit_eol: false,
        braces: -1,
        depth: 0,
        height: 0,
        vararg: true,
        loops: 0,
        jumps: Vec::new(),
    };
    parser.skip_lines();
    let body = parser.function_block()?;
    if parser.kind() != &Kind::Eof {
        return parser.error("unexpected block terminator");
    }
    Ok(body)
}

struct Parser<'a> {
    tokens: &'a [Token],
    emit_eol: bool,
    braces: i32,
    depth: usize,
    height: usize,
    vararg: bool,
    loops: usize,
    jumps: Vec<stmt::Jump>,
}

impl Parser<'_> {
    fn line(&self) -> usize {
        self.tokens[0].line
    }
    fn kind(&self) -> &Kind {
        &self.tokens[0].kind
    }
    fn symbol(&self) -> &'static str {
        match self.kind() {
            Kind::Symbol(s) => s,
            _ => "",
        }
    }
    fn error<T>(&self, msg: &str) -> Parsed<T> {
        Err(format!("line {}: {msg}", self.line()))
    }

    // The pinned lexer emits a single EOL on request, not one per nested
    // short statement. Newlines inside comments/literals belong to the token.
    fn skip_lines(&mut self) {
        while self.kind() == &Kind::Eol {
            if self.emit_eol {
                self.emit_eol = false;
                break;
            }
            self.tokens = &self.tokens[1..];
        }
        if self.symbol() == "?" {
            self.emit_eol = true;
        }
        // A condition beginning with '(' starts at one. An opening paren
        // after the matching ')' disqualifies shorthand while (a call).
        match self.symbol() {
            "(" if self.braces > 0 => self.braces += 1,
            "(" | ")" => self.braces -= 1,
            _ => {}
        }
    }

    fn advance(&mut self) {
        self.tokens = &self.tokens[1..];
        self.skip_lines();
    }

    fn eat(&mut self, symbol: &str) -> bool {
        if self.symbol() != symbol {
            return false;
        }
        self.advance();
        true
    }

    fn expect(&mut self, symbol: &str) -> Parsed<()> {
        if self.eat(symbol) {
            Ok(())
        } else {
            self.error(&format!("expected '{symbol}'"))
        }
    }

    fn name(&mut self) -> Parsed<String> {
        let Kind::Name(name) = self.kind() else {
            return self.error("expected name");
        };
        let name = name.clone();
        self.advance();
        Ok(name)
    }

    fn key(&mut self) -> Parsed<Expr> {
        Ok(Expr::Bytes(self.name()?.chars().map(|c| c as u8).collect()))
    }

    // Recursive descent and the resulting tree have different worst cases:
    // a flat chain of calls or additions uses little parser stack but builds a
    // deep tree. Track the tallest child of each active production as we parse.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth >= 64 {
            return self.error("syntax nesting limit exceeded");
        }
        self.depth += 1;
        let siblings = std::mem::take(&mut self.height);
        let result = parse(self)?;
        self.grow()?;
        self.height = self.height.max(siblings);
        self.depth -= 1;
        Ok(result)
    }

    fn grow(&mut self) -> Parsed<()> {
        self.height += 1;
        if self.height > 128 {
            return self.error("syntax tree too deep");
        }
        Ok(())
    }
}
