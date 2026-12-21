use super::{Expr, Kind, Parsed, Parser, Stmt};
use std::collections::BTreeMap;

pub(super) struct Jump {
    name: String,
    line: usize,
    locals: usize,
}

impl Parser<'_> {
    pub(super) fn function_block(&mut self) -> Parsed<Vec<Stmt>> {
        let loops = std::mem::take(&mut self.loops);
        let jumps = std::mem::take(&mut self.jumps);
        let body = self.block()?;
        if let Some(jump) = self.jumps.first() {
            return Err(format!("line {}: no visible label for goto", jump.line));
        }
        self.jumps = jumps;
        self.loops = loops;
        Ok(body)
    }

    fn follows_block(&self) -> bool {
        matches!(
            self.kind(),
            Kind::Eof | Kind::Eol | Kind::Symbol("end" | "else" | "elseif" | "until")
        )
    }

    fn block(&mut self) -> Parsed<Vec<Stmt>> {
        let mut body = Vec::new();
        let mut labels = BTreeMap::new();
        let first_jump = self.jumps.len();
        let mut locals = 0;
        let mut last_action = 0;
        while !self.follows_block() {
            if self.eat(";") {
                continue;
            }
            let line = self.line();
            let first_new = self.jumps.len();
            let stmt = self.nested(Self::statement)?;
            // Jumps leaving a child block shed its locals.
            for jump in &mut self.jumps[first_new..] {
                jump.locals = locals;
            }
            match &stmt {
                Stmt::Local(names, _) => locals += names.len(),
                Stmt::LocalFunction(..) => locals += 1,
                Stmt::Label(name) => {
                    if labels.insert(name.clone(), (body.len(), locals)).is_some() {
                        return Err(format!("line {line}: duplicate label"));
                    }
                }
                Stmt::Goto(name) => self.jumps.push(Jump {
                    name: name.clone(),
                    line,
                    locals,
                }),
                _ => {}
            }
            if !matches!(stmt, Stmt::Label(_)) {
                last_action = body.len() + 1;
            }
            let returned = matches!(stmt, Stmt::Return(_));
            body.push(stmt);
            if returned {
                break;
            }
        }
        // Trailing labels are outside the locals' scope, except in repeat,
        // where the until condition still sees them.
        for jump in self.jumps.split_off(first_jump) {
            if let Some(&(index, active)) = labels.get(&jump.name) {
                if (index < last_action || self.symbol() == "until") && jump.locals < active {
                    return Err(format!("line {}: goto enters local scope", jump.line));
                }
            } else {
                self.jumps.push(jump);
            }
        }
        Ok(body)
    }

    fn statement(&mut self) -> Parsed<Stmt> {
        match self.symbol() {
            "local" => self.local(),
            "function" => self.declaration(),
            "if" => self.conditional(),
            "while" => self.while_loop(),
            "for" => self.for_loop(),
            "repeat" => {
                self.advance();
                let body = self.loop_body()?;
                self.expect("until")?;
                Ok(Stmt::Repeat(body, self.expr()?))
            }
            "do" => {
                self.advance();
                let body = self.block()?;
                self.expect("end")?;
                Ok(Stmt::Do(body))
            }
            "break" => {
                if self.loops == 0 {
                    return self.error("break outside loop");
                }
                self.advance();
                Ok(Stmt::Break)
            }
            "goto" => {
                self.advance();
                Ok(Stmt::Goto(self.name()?))
            }
            "::" => {
                self.advance();
                let label = self.name()?;
                self.expect("::")?;
                Ok(Stmt::Label(label))
            }
            "return" => {
                self.advance();
                let values = if self.follows_block() || self.symbol() == ";" {
                    Vec::new()
                } else {
                    self.expressions()?
                };
                self.eat(";");
                Ok(Stmt::Return(values))
            }
            _ => self.assignment_or_call(),
        }
    }

    fn names(&mut self, first: String) -> Parsed<Vec<String>> {
        let mut names = vec![first];
        while self.eat(",") {
            names.push(self.name()?);
        }
        Ok(names)
    }

    fn local(&mut self) -> Parsed<Stmt> {
        self.advance();
        if self.eat("function") {
            return Ok(Stmt::LocalFunction(self.name()?, self.function(false)?));
        }
        let first = self.name()?;
        let names = self.names(first)?;
        let values = if self.eat("=") {
            self.expressions()?
        } else {
            Vec::new()
        };
        Ok(Stmt::Local(names, values))
    }

    fn declaration(&mut self) -> Parsed<Stmt> {
        self.advance();
        let mut target = Expr::Var(self.name()?);
        let mut method = false;
        while !method && matches!(self.symbol(), "." | ":") {
            method = self.symbol() == ":";
            self.advance();
            self.grow()?;
            target = Expr::Index(Box::new(target), Box::new(self.key()?));
        }
        Ok(Stmt::Assign(vec![target], vec![self.function(method)?]))
    }

    fn assignment_or_call(&mut self) -> Parsed<Stmt> {
        let first = self.suffixed()?;
        match first {
            Expr::Call(..) | Expr::Method(..) => return Ok(Stmt::Call(first)),
            Expr::Var(_) | Expr::Index(..) => {}
            _ => return self.error("expected variable or call"),
        }
        if let Some(op) = self.symbol().strip_suffix('=')
            && !matches!(op, "" | "=" | "!" | "~" | "<" | ">")
        {
            self.advance();
            return Ok(Stmt::Compound(first, op.into(), self.expr()?));
        }
        let mut targets = vec![first];
        while self.eat(",") {
            let target = self.suffixed()?;
            if !matches!(target, Expr::Var(_) | Expr::Index(..)) {
                return self.error("expected variable");
            }
            targets.push(target);
        }
        self.expect("=")?;
        Ok(Stmt::Assign(targets, self.expressions()?))
    }

    fn loop_body(&mut self) -> Parsed<Vec<Stmt>> {
        self.loops += 1;
        let body = self.block()?;
        self.loops -= 1;
        Ok(body)
    }

    fn for_loop(&mut self) -> Parsed<Stmt> {
        self.advance();
        let first = self.name()?;
        let stmt = if self.eat("=") {
            let start = self.expr()?;
            self.expect(",")?;
            let limit = self.expr()?;
            let step = if self.eat(",") {
                Some(self.expr()?)
            } else {
                None
            };
            self.expect("do")?;
            Stmt::For(first, start, limit, step, self.loop_body()?)
        } else {
            let names = self.names(first)?;
            self.expect("in")?;
            let values = self.expressions()?;
            self.expect("do")?;
            Stmt::ForIn(names, values, self.loop_body()?)
        };
        self.expect("end")?;
        Ok(stmt)
    }

    fn condition(&mut self) -> Parsed<Expr> {
        self.advance();
        self.braces = if self.symbol() == "(" { 1 } else { -1 };
        self.expr()
    }

    fn conditional(&mut self) -> Parsed<Stmt> {
        let enclosing_short = self.emit_eol;
        let line = self.line();
        let condition = self.condition()?;
        let short = self.line() == line
            && self.braces <= 0
            && self.kind() != &Kind::Eof
            && !matches!(self.symbol(), "then" | "do");
        if short {
            self.emit_eol = true;
        } else if !self.eat("do") {
            self.expect("then")?;
        }
        let mut cases = vec![(condition, self.block()?)];
        while self.symbol() == "elseif" && (!short || self.line() == line) {
            let condition = self.condition()?;
            if !self.eat("do") {
                self.expect("then")?;
            }
            cases.push((condition, self.block()?));
        }
        let otherwise = if (!short || self.line() == line) && self.eat("else") {
            self.block()?
        } else {
            Vec::new()
        };
        self.finish(short, enclosing_short)?;
        Ok(Stmt::If(cases, otherwise))
    }

    fn while_loop(&mut self) -> Parsed<Stmt> {
        let enclosing_short = self.emit_eol;
        let line = self.line();
        let condition = self.condition()?;
        let short = self.line() == line
            && self.braces == 0
            && self.kind() != &Kind::Eof
            && self.symbol() != "do";
        if short {
            self.emit_eol = true;
        } else {
            self.expect("do")?;
        }
        let body = self.loop_body()?;
        self.finish(short, enclosing_short)?;
        Ok(Stmt::While(condition, body))
    }

    fn finish(&mut self, short: bool, enclosing_short: bool) -> Parsed<()> {
        if !short {
            return self.expect("end");
        }
        if self.kind() == &Kind::Eol {
            // One newline closes all nested shorthand statements.
            if !enclosing_short {
                self.advance();
            }
        } else if self.follows_block() {
            self.emit_eol = false;
        } else {
            return self.error("expected end of line");
        }
        Ok(())
    }
}
