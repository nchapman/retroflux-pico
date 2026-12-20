use super::{Expr, Kind, Parsed, Parser};

fn precedence(op: &str) -> u8 {
    match op {
        "or" => 1,
        "and" => 2,
        "==" | "!=" | "~=" | "<" | ">" | "<=" | ">=" => 3,
        "|" => 4,
        "^^" | "~" => 5,
        "&" => 6,
        "<<" | ">>" | ">>>" | "<<>" | ">><" => 7,
        ".." => 8,
        "+" | "-" => 9,
        "*" | "/" | "\\" | "%" => 10,
        "^" => 12,
        _ => 0,
    }
}

impl Parser<'_> {
    pub(super) fn expressions(&mut self) -> Parsed<Vec<Expr>> {
        let mut list = vec![self.expr()?];
        while self.eat(",") {
            list.push(self.expr()?);
        }
        Ok(list)
    }

    pub(super) fn expr(&mut self) -> Parsed<Expr> {
        self.subexpr(1)
    }

    fn subexpr(&mut self, min: u8) -> Parsed<Expr> {
        self.nested(|p| {
            let mut left = match p.symbol() {
                op @ ("-" | "~" | "#" | "not" | "@" | "%" | "$") => {
                    p.advance();
                    Expr::Unary(op.into(), Box::new(p.subexpr(11)?))
                }
                _ => p.atom()?,
            };
            loop {
                let op = p.symbol();
                let priority = precedence(op);
                if priority < min {
                    break;
                }
                p.advance();
                let right_assoc = matches!(op, "^" | "..");
                let right = p.subexpr(priority + u8::from(!right_assoc))?;
                p.grow()?;
                left = Expr::Binary(Box::new(left), op.into(), Box::new(right));
            }
            Ok(left)
        })
    }

    fn atom(&mut self) -> Parsed<Expr> {
        let value = match self.kind() {
            Kind::Number(n) => Expr::Number(*n),
            Kind::Bytes(b) => Expr::Bytes(b.clone()),
            Kind::Symbol("nil") => Expr::Nil,
            Kind::Symbol("true" | "false") => Expr::Bool(self.symbol() == "true"),
            Kind::Symbol("...") if self.vararg => Expr::Vararg,
            Kind::Symbol("...") => return self.error("vararg outside variadic function"),
            Kind::Symbol("{") => return self.table(),
            Kind::Symbol("function") => {
                self.advance();
                return self.function(false);
            }
            _ => return self.suffixed(),
        };
        self.advance();
        Ok(value)
    }

    pub(super) fn suffixed(&mut self) -> Parsed<Expr> {
        self.nested(|p| {
            let mut value = if p.eat("(") {
                let inner = p.expr()?;
                p.expect(")")?;
                Expr::Paren(Box::new(inner))
            } else if p.eat("?") {
                let args = if matches!(p.kind(), Kind::Eol | Kind::Eof) {
                    Vec::new()
                } else {
                    p.expressions()?
                };
                if p.kind() == &Kind::Eol {
                    p.advance();
                }
                Expr::Call(Box::new(Expr::Var("print".into())), args)
            } else {
                Expr::Var(p.name()?)
            };
            loop {
                value = match p.kind() {
                    Kind::Symbol(".") => {
                        p.advance();
                        Expr::Index(Box::new(value), Box::new(p.key()?))
                    }
                    Kind::Symbol("[") => Expr::Index(Box::new(value), Box::new(p.index()?)),
                    Kind::Symbol(":") => {
                        p.advance();
                        Expr::Method(Box::new(value), p.name()?, p.arguments()?)
                    }
                    Kind::Symbol("(" | "{") | Kind::Bytes(_) => {
                        Expr::Call(Box::new(value), p.arguments()?)
                    }
                    _ => return Ok(value),
                };
                p.grow()?;
            }
        })
    }

    fn index(&mut self) -> Parsed<Expr> {
        self.expect("[")?;
        let key = self.expr()?;
        self.expect("]")?;
        Ok(key)
    }

    fn arguments(&mut self) -> Parsed<Vec<Expr>> {
        if self.eat("(") {
            if self.eat(")") {
                return Ok(Vec::new());
            }
            let args = self.expressions()?;
            self.expect(")")?;
            Ok(args)
        } else if matches!(self.kind(), Kind::Bytes(_) | Kind::Symbol("{")) {
            Ok(vec![self.atom()?])
        } else {
            self.error("expected call arguments")
        }
    }

    fn table(&mut self) -> Parsed<Expr> {
        self.expect("{")?;
        let mut fields = Vec::new();
        while self.symbol() != "}" {
            let key = match self.kind() {
                Kind::Symbol("[") => Some(self.index()?),
                Kind::Name(_)
                    if self.tokens[1..]
                        .iter()
                        .find(|t| self.emit_eol || t.kind != Kind::Eol)
                        .is_some_and(|t| t.kind == Kind::Symbol("=")) =>
                {
                    Some(self.key()?)
                }
                _ => None,
            };
            if key.is_some() {
                self.expect("=")?;
            }
            fields.push((key, self.expr()?));
            if !self.eat(",") && !self.eat(";") {
                break;
            }
        }
        self.expect("}")?;
        Ok(Expr::Table(fields))
    }

    pub(super) fn function(&mut self, method: bool) -> Parsed<Expr> {
        self.expect("(")?;
        let mut args = Vec::new();
        if method {
            args.push("self".into());
        }
        let mut vararg = false;
        if self.symbol() != ")" {
            loop {
                if self.eat("...") {
                    vararg = true;
                    break;
                }
                args.push(self.name()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        let outer = std::mem::replace(&mut self.vararg, vararg);
        let body = self.function_block()?;
        self.vararg = outer;
        self.expect("end")?;
        Ok(Expr::Function(args, vararg, body))
    }
}
