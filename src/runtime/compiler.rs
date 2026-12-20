//! Lower guest syntax into immutable instructions. Only program counters and
//! guest data survive a host call, never a Rust evaluation stack.
use super::Value;
use crate::syntax::{self, Expr, Stmt};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Results {
    One,
    Many,
    Discard,
    Method,
}

#[derive(Debug)]
pub(super) enum Op {
    Push(Value),
    Load(String),
    Closure(usize),
    Vararg(Results),
    Enter,
    Leave,
    Mark,
    Bind(Vec<String>),
    Assign(Vec<Option<String>>),
    Index(Option<String>),
    ReadTarget,
    Method(String),
    New,
    Field,
    Append(i32),
    Unary(String),
    Binary(String),
    Call(Results),
    Return,
    Short(bool, usize),
    Branch(usize),
    Jump(usize, usize),
    ForNext(String, usize),
    IterNext(Vec<String>, usize),
    Sample,
    Yield,
}

#[derive(Default)]
pub(super) struct Function {
    pub params: Vec<String>,
    pub ops: Vec<Op>,
}
pub(crate) struct Program(pub(super) Vec<Function>);

// These are guest-level library functions so callbacks (including yields)
// run on the ordinary guest stack. Iteration tolerates deleting the current item.
const HELPERS: &[u8] = br#"
function all(items)
 local n,last=0,nil
 return function()
  if not items then return end
  if n==0 or items[n]==last then n=n+1 end
  while n<=#items and items[n]==nil do n=n+1 end
  last=items[n]
  return last
 end
end
function foreach(items,apply)
 for item in all(items) do apply(item) end
end
function pairs(t) return next,t,nil end
function ipairs(t)
 return function(a,i)
  i=i+1
  if a[i]!=nil then return i,a[i] end
 end,t,0
end
"#;

impl Program {
    pub fn compile(source: &[u8]) -> Result<Self, String> {
        let mut chunk = syntax::parse(HELPERS)?;
        chunk.extend(syntax::parse(source)?);
        let mut program = Self(Vec::new());
        program.function(&[], &chunk)?;
        Ok(program)
    }

    fn function(&mut self, params: &[String], body: &[Stmt]) -> Result<usize, String> {
        let index = self.0.len();
        self.0.push(Function::default());
        let mut c = Compiler {
            program: self,
            ops: vec![],
            depth: 0,
            breaks: vec![],
            labels: BTreeMap::new(),
            gotos: vec![],
        };
        c.statements(body)?;
        if index == 0 {
            c.callbacks();
        }
        c.emit(Op::Mark);
        c.emit(Op::Return);
        for (at, name, depth) in &c.gotos {
            let &(pc, to_depth) = c
                .labels
                .get(name)
                .ok_or_else(|| format!("unknown label {name}"))?;
            if to_depth > *depth {
                return Err("jump into nested scope".into());
            }
            c.ops[*at] = Op::Jump(pc, to_depth);
        }
        c.program.0[index] = Function {
            params: params.to_vec(),
            ops: c.ops,
        };
        Ok(index)
    }
}

struct Compiler<'a> {
    program: &'a mut Program,
    ops: Vec<Op>,
    depth: usize,
    breaks: Vec<Vec<usize>>,
    labels: BTreeMap<String, (usize, usize)>,
    gotos: Vec<(usize, String, usize)>,
}

impl Compiler<'_> {
    fn emit(&mut self, op: Op) -> usize {
        let at = self.ops.len();
        self.ops.push(op);
        at
    }
    fn patch(&mut self, at: usize) {
        let dest = self.ops.len();
        match &mut self.ops[at] {
            Op::Branch(i)
            | Op::Short(_, i)
            | Op::Jump(i, _)
            | Op::ForNext(_, i)
            | Op::IterNext(_, i) => *i = dest,
            _ => unreachable!("not a branch"),
        }
    }
    fn enter(&mut self) {
        self.emit(Op::Enter);
        self.depth += 1;
    }
    fn leave(&mut self) {
        self.emit(Op::Leave);
        self.depth -= 1;
    }
    fn block(&mut self, body: &[Stmt]) -> Result<(), String> {
        self.enter();
        self.statements(body)?;
        self.leave();
        Ok(())
    }
    fn callback(&mut self, name: &str) {
        self.emit(Op::Load(name.into()));
        let skip = self.emit(Op::Branch(0));
        self.emit(Op::Load(name.into()));
        self.emit(Op::Mark);
        self.emit(Op::Call(Results::Discard));
        // The glue calls flip() after _draw, which polls before yielding.
        if name == "_draw" {
            self.emit(Op::Sample);
        }
        self.patch(skip);
    }
    // FAKE-08's cart glue yields before a 30 Hz update and after each draw.
    fn callbacks(&mut self) {
        self.callback("_init");
        let start = self.ops.len();
        self.emit(Op::Load("_update60".into()));
        let slow = self.emit(Op::Branch(0));
        self.emit(Op::Sample);
        self.callback("_update60");
        let draw = self.emit(Op::Jump(0, 0));
        self.patch(slow);
        self.emit(Op::Yield);
        self.emit(Op::Sample);
        self.callback("_update");
        self.patch(draw);
        self.callback("_draw");
        self.emit(Op::Yield);
        self.emit(Op::Jump(start, 0));
    }
    fn finish_loop(&mut self) {
        for at in self.breaks.pop().unwrap_or_default() {
            self.ops[at] = Op::Jump(self.ops.len(), self.depth);
        }
    }
    fn statements(&mut self, body: &[Stmt]) -> Result<(), String> {
        for s in body {
            match s {
                Stmt::Local(names, values) => {
                    self.list(values)?;
                    self.emit(Op::Bind(names.clone()));
                }
                Stmt::LocalFunction(name, expr) => {
                    self.emit(Op::Mark);
                    self.emit(Op::Bind(vec![name.clone()]));
                    self.emit(Op::Mark);
                    self.expr(expr)?;
                    self.emit(Op::Assign(vec![Some(name.clone())]));
                }
                Stmt::Assign(lhs, rhs) => {
                    let targets = lhs
                        .iter()
                        .map(|e| self.target(e))
                        .collect::<Result<_, _>>()?;
                    self.list(rhs)?;
                    self.emit(Op::Assign(targets));
                }
                Stmt::Compound(lhs, op, rhs) => {
                    let target = self.target(lhs)?;
                    self.emit(Op::Mark);
                    if let Some(name) = &target {
                        self.emit(Op::Load(name.clone()));
                    } else {
                        self.emit(Op::ReadTarget);
                    }
                    self.expr(rhs)?;
                    self.emit(Op::Binary(op.clone()));
                    self.emit(Op::Assign(vec![target]));
                }
                Stmt::Call(e) => self.expression(e, Results::Discard)?,
                Stmt::Return(values) => {
                    self.list(values)?;
                    self.emit(Op::Return);
                }
                Stmt::Do(body) => self.block(body)?,
                Stmt::If(branches, otherwise) => {
                    let mut exits = vec![];
                    for (test, body) in branches {
                        self.expr(test)?;
                        let skip = self.emit(Op::Branch(0));
                        self.block(body)?;
                        exits.push(self.emit(Op::Jump(0, self.depth)));
                        self.patch(skip);
                    }
                    self.block(otherwise)?;
                    for at in exits {
                        self.patch(at);
                    }
                }
                Stmt::While(test, body) => {
                    self.breaks.push(vec![]);
                    let start = self.ops.len();
                    self.expr(test)?;
                    let end = self.emit(Op::Branch(0));
                    self.block(body)?;
                    self.emit(Op::Jump(start, self.depth));
                    self.patch(end);
                    self.finish_loop();
                }
                Stmt::Repeat(body, test) => {
                    self.breaks.push(vec![]);
                    let start = self.ops.len();
                    self.enter();
                    self.statements(body)?;
                    self.expr(test)?;
                    self.leave();
                    self.emit(Op::Branch(start));
                    self.finish_loop();
                }
                Stmt::For(name, first, last, step, body) => {
                    self.enter();
                    self.emit(Op::Mark);
                    self.expr(first)?;
                    self.expr(last)?;
                    if let Some(step) = step {
                        self.expr(step)?;
                    } else {
                        self.emit(Op::Push(Value::int(1)));
                    }
                    self.emit(Op::Bind(vec![
                        "$index".into(),
                        "$end".into(),
                        "$step".into(),
                    ]));
                    self.loop_body(None, Op::ForNext(name.clone(), 0), body)?;
                }
                Stmt::ForIn(names, values, body) => {
                    self.enter();
                    self.list(values)?;
                    self.emit(Op::Bind(vec![
                        "$iter".into(),
                        "$state".into(),
                        "$key".into(),
                    ]));
                    self.loop_body(Some("$iter"), Op::IterNext(names.clone(), 0), body)?;
                }
                Stmt::Break => {
                    let at = self.emit(Op::Jump(0, 0));
                    self.breaks.last_mut().ok_or("break outside loop")?.push(at);
                }
                Stmt::Label(name) => {
                    self.labels
                        .insert(name.clone(), (self.ops.len(), self.depth));
                }
                Stmt::Goto(name) => {
                    let at = self.emit(Op::Jump(0, 0));
                    self.gotos.push((at, name.clone(), self.depth));
                }
            }
        }
        Ok(())
    }
    fn loop_body(&mut self, iter: Option<&str>, next: Op, body: &[Stmt]) -> Result<(), String> {
        self.breaks.push(vec![]);
        let start = self.ops.len();
        self.enter();
        if let Some(iter) = iter {
            self.emit(Op::Mark);
            self.emit(Op::Load(iter.into()));
            self.emit(Op::Mark);
            self.emit(Op::Load("$state".into()));
            self.emit(Op::Load("$key".into()));
            self.emit(Op::Call(Results::Many));
        }
        let end = self.emit(next);
        self.statements(body)?;
        self.leave();
        self.emit(Op::Jump(start, self.depth));
        self.patch(end);
        self.emit(Op::Leave);
        self.finish_loop();
        self.leave();
        Ok(())
    }
    fn target(&mut self, e: &Expr) -> Result<Option<String>, String> {
        match e {
            Expr::Var(name) => Ok(Some(name.clone())),
            Expr::Index(obj, key) => {
                self.expr(obj)?;
                self.expr(key)?;
                Ok(None)
            }
            _ => Err("invalid assignment target".into()),
        }
    }
    fn list(&mut self, args: &[Expr]) -> Result<(), String> {
        self.emit(Op::Mark);
        self.args(args)
    }
    fn args(&mut self, args: &[Expr]) -> Result<(), String> {
        if let Some((last, rest)) = args.split_last() {
            for e in rest {
                self.expr(e)?;
            }
            self.expression(last, Results::Many)?;
        }
        Ok(())
    }
    fn expr(&mut self, e: &Expr) -> Result<(), String> {
        self.expression(e, Results::One)
    }
    fn expression(&mut self, e: &Expr, results: Results) -> Result<(), String> {
        let op = match e {
            Expr::Nil => Op::Push(Value::Nil),
            Expr::Bool(b) => Op::Push(Value::Bool(*b)),
            Expr::Number(n) => Op::Push(Value::Num(*n)),
            Expr::Bytes(s) => Op::Push(Value::Bytes(s.clone())),
            Expr::Var(name) => Op::Load(name.clone()),
            Expr::Vararg => Op::Vararg(results),
            Expr::Paren(inner) => return self.expr(inner),
            Expr::Function(params, _, body) => Op::Closure(self.program.function(params, body)?),
            Expr::Index(t, k) => {
                self.expr(t)?;
                self.expr(k)?;
                // z8lua reuses a temporary table register for the result.
                // A named local can stay live for the post-read sandbox check.
                Op::Index(match &**t {
                    Expr::Var(name) => Some(name.clone()),
                    _ => None,
                })
            }
            Expr::Unary(op, a) => {
                self.expr(a)?;
                Op::Unary(op.clone())
            }
            Expr::Binary(a, op, b) => {
                self.expr(a)?;
                if matches!(&**op, "and" | "or") {
                    let at = self.emit(Op::Short(op == "or", 0));
                    self.expr(b)?;
                    self.patch(at);
                    return Ok(());
                }
                self.expr(b)?;
                Op::Binary(op.clone())
            }
            Expr::Call(f, args) => {
                self.expr(f)?;
                self.list(args)?;
                Op::Call(results)
            }
            Expr::Method(obj, name, args) => {
                self.expr(obj)?;
                self.emit(Op::Method(name.clone()));
                self.args(args)?;
                Op::Call(results)
            }
            Expr::Table(fields) => {
                self.emit(Op::New);
                let mut i = 1;
                for (n, (key, val)) in fields.iter().enumerate() {
                    if let Some(k) = key {
                        self.expr(k)?;
                    } else if n + 1 == fields.len() {
                        self.emit(Op::Mark);
                        self.expression(val, Results::Many)?;
                        self.emit(Op::Append(i));
                        break;
                    } else {
                        self.emit(Op::Push(Value::int(i)));
                        i += 1;
                    }
                    self.expr(val)?;
                    self.emit(Op::Field);
                }
                return Ok(());
            }
        };
        self.emit(op);
        Ok(())
    }
}
