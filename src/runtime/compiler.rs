//! Lower guest syntax into immutable instructions. Only program counters and
//! guest data survive a host call, never a Rust evaluation stack.
use super::{Name, Poll, Value, dispatch::Arithmetic};

fn names_of(names: &[String]) -> Vec<Name> {
    names.iter().map(|s| Name::from(s.as_str())).collect()
}
use crate::syntax::{self, Expr, Stmt};
use std::{cell::Cell, collections::BTreeMap};

/// A hint into the ordered field vector, not a guest handle. A hit must
/// compare the key again after deletion, reset or restoring an older state.
#[derive(Debug)]
pub(super) struct Global {
    pub key: Value,
    pub slot: Cell<usize>,
}

impl Global {
    fn new(name: &str) -> Self {
        Self {
            key: Value::name(name),
            slot: Cell::new(usize::MAX),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Results {
    One,
    Many,
    Discard,
    Method,
}

#[derive(Debug)]
pub(super) enum Destination {
    Name(String),
    Local(usize),
    Global(Global),
    Field,
}

#[derive(Debug)]
pub(super) enum Op {
    Collect,
    LocalField(usize),
    FieldOperand(usize, usize),
    LocalNumber(usize, i32, Arithmetic),
    LocalPair(usize, usize, Arithmetic),
    EmptyScope,
    Exit(usize, usize),
    MarkLocal(usize),
    MarkExpression(usize),
    AssignLocal(usize, usize),
    LocalKey(usize),
    WithNumber(i32, Arithmetic),
    WithLocal(usize, Arithmetic),
    Push(Value),
    Load(String),
    LoadLocal(usize),
    StoreLocal(usize),
    LoadGlobal(Global),
    StoreGlobal(Global),
    Closure(usize),
    Vararg(Results),
    Enter,
    Leave,
    Mark,
    Bind(Vec<Name>),
    Assign(Vec<Destination>),
    StoreMany(Vec<Destination>),
    Index(Option<String>),
    LocalIndex,
    ReadField(Global),
    ReadTarget,
    Method(String),
    New,
    Field,
    Append(i32),
    Unary(String),
    Binary(Arithmetic, String),
    Call(Results),
    Return,
    Short(bool, usize),
    Branch(usize),
    Jump(usize, usize),
    ForNext(Name, usize),
    IterCall,
    IterNext(Vec<Name>, usize),
    DrawGate(usize),
    Sample(Poll),
    Yield,
}

struct CallbackWait {
    after_draw: usize,
    before_update: usize,
}

#[derive(Default)]
pub(super) struct Function {
    pub params: Vec<Name>,
    pub all_iterator: bool,
    has_goto: bool,
    pub ops: Vec<Op>,
    pub cycles: Vec<u32>,
}
pub(crate) struct Program(pub(super) Vec<Function>, Option<CallbackWait>);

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
    pub(super) fn wait_destination(&self, pc: usize) -> Option<usize> {
        let wait = self.1.as_ref()?;
        (pc == wait.after_draw).then_some(wait.before_update)
    }

    pub fn compile(source: &[u8]) -> Result<Self, String> {
        let mut chunk = syntax::parse(HELPERS)?;
        chunk.extend(syntax::parse(source)?);
        let mut program = Self(Vec::new(), None);
        program.function(&[], &chunk)?;
        specialize(&mut program.0, 0, &mut vec![]);
        for function in &mut program.0 {
            function.compute_cycles();
        }
        // The first helper defines all; its first closure is the iterator.
        // Mark that specific prototype, never the replaceable global binding.
        let Some(Op::Closure(iterator)) = program.0[1]
            .ops
            .iter()
            .find(|op| matches!(op, Op::Closure(_)))
        else {
            return Err("missing all iterator".into());
        };
        let iterator = *iterator;
        program.0[iterator].all_iterator = true;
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
            c.program.1 = Some(c.callbacks());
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
            params: names_of(params),
            all_iterator: false,
            has_goto: !c.gotos.is_empty(),
            cycles: vec![0; c.ops.len()],
            ops: c.ops,
        };
        Ok(index)
    }
}

// A closure inherits just the bindings live at its definition. Keep the
// original code layout (including loop exit cleanup) for saved PCs. A
// backward goto can re-execute a binding, so keep dynamic resolution there.
fn specialize(functions: &mut [Function], base: usize, locals: &mut Vec<Name>) {
    let Some((f, children)) = functions.split_first_mut() else {
        return;
    };
    if f.has_goto {
        return;
    }
    let outer = locals.len();
    locals.extend(f.params.iter().cloned());
    let mut scopes = vec![];
    let mut exits = vec![];
    for pc in 0..f.ops.len() {
        if exits.last() == Some(&pc) {
            // This Leave handles the loop's unbound exit path. The body
            // Leave already removed the same scope in this linear walk.
            exits.pop();
            continue;
        }
        // Preserve the dynamic resolver's walk limit on oversized scopes.
        if locals.len() >= 1024 && matches!(f.ops[pc], Op::Load(_) | Op::Assign(_) | Op::Index(_)) {
            continue;
        }
        let offset = |name: &str| locals.iter().rev().position(|n| &**n == name);
        match &f.ops[pc] {
            Op::Closure(id) => specialize(&mut children[*id - base - 1..], *id, locals),
            Op::Enter => scopes.push(locals.len()),
            Op::Leave => locals.truncate(scopes.pop().expect("balanced lexical scope")),
            Op::Bind(names) => locals.extend(names.iter().cloned()),
            Op::IterNext(names, end) => {
                locals.extend(names.iter().cloned());
                exits.push(*end);
            }
            Op::ForNext(name, end) => {
                locals.push(name.clone());
                exits.push(*end);
            }
            Op::Load(name) => {
                if let Some(depth) = offset(name) {
                    // The register VM reads a captured variable in two cycles
                    // instead of a local move. Only lexical scope matters,
                    // not whether a save or closure materialized the frame.
                    if depth >= locals.len() - outer {
                        f.cycles[pc] = 1;
                    }
                    f.ops[pc] = Op::LoadLocal(depth);
                } else if offset("_ENV").is_none() {
                    f.ops[pc] = Op::LoadGlobal(Global::new(name));
                }
            }
            Op::Assign(targets) => {
                if let [Destination::Name(name)] = targets.as_slice() {
                    if let Some(depth) = offset(name) {
                        if depth >= locals.len() - outer {
                            f.cycles[pc] = 2;
                        }
                        f.ops[pc] = Op::StoreLocal(depth);
                    } else if offset("_ENV").is_none() {
                        f.ops[pc] = Op::StoreGlobal(Global::new(name));
                    }
                } else if targets.len() > 1 && offset("_ENV").is_none() {
                    let mut resolved = Vec::with_capacity(targets.len());
                    for target in targets {
                        resolved.push(match target {
                            Destination::Name(name) => offset(name).map_or_else(
                                || Destination::Global(Global::new(name)),
                                Destination::Local,
                            ),
                            _ => Destination::Field,
                        });
                    }
                    f.ops[pc] = Op::StoreMany(resolved);
                }
            }
            Op::Index(name) => {
                let local = name.as_ref().is_some_and(|n| offset(n).is_some());
                if let Op::Push(Value::Bytes(key)) = &f.ops[pc - 1] {
                    f.ops[pc - 1] = Op::ReadField(Global {
                        key: Value::Bytes(key.clone()),
                        slot: Cell::new(usize::MAX),
                    });
                }
                f.ops[pc] = if local {
                    Op::LocalIndex
                } else {
                    Op::Index(None)
                };
            }
            _ => (),
        }
    }
    locals.truncate(outer);
    // Keep each trailing instruction at its original PC for branches and
    // suspended callers. The leading load skips it only on a fast-path hit.
    fuse_loads(&mut f.ops, &mut f.cycles);
}

fn fuse_loads(ops: &mut [Op], surcharges: &mut [u32]) {
    for pc in 1..ops.len() {
        ops[pc - 1] = match (&ops[pc - 1], &ops[pc]) {
            (Op::Enter, Op::Leave) => Op::EmptyScope,
            (Op::Leave, Op::Jump(to, depth)) => Op::Exit(*to, *depth),
            (Op::Mark, Op::LoadLocal(depth))
                if !matches!(ops.get(pc + 1), Some(Op::ReadField(..) | Op::Binary(..))) =>
            {
                // MarkLocal already costs one local move. Carry only the
                // upvalue surcharge from the load it always skips.
                surcharges[pc - 1] = surcharges[pc];
                Op::MarkLocal(*depth)
            }
            (Op::LoadLocal(depth), Op::ReadField(..)) => Op::LocalField(*depth),
            (Op::LoadLocal(depth), Op::Binary(kind, _)) => Op::WithLocal(*depth, *kind),
            (Op::Push(Value::Num(n)), Op::Binary(kind, _)) => Op::WithNumber(*n, *kind),
            _ => continue,
        }
    }
    for pc in 1..ops.len() {
        ops[pc - 1] = match (&ops[pc - 1], &ops[pc]) {
            (Op::LoadLocal(a), Op::LocalField(b))
                if matches!(ops.get(pc + 3), Some(Op::Binary(..))) =>
            {
                Op::FieldOperand(*a, *b)
            }
            (Op::LoadLocal(a), Op::Push(_)) => Op::LocalKey(*a),
            (Op::LoadLocal(a), Op::WithNumber(n, kind)) => Op::LocalNumber(*a, *n, *kind),
            (Op::LoadLocal(a), Op::WithLocal(b, kind)) => Op::LocalPair(*a, *b, *kind),
            _ => continue,
        };
    }
    // Specialize single-result assignments, leaving the mark and operands
    // recoverable if the operation needs a guest metamethod.
    for pc in 0..ops.len().saturating_sub(4) {
        ops[pc] = match &ops[pc..pc + 5] {
            [
                Op::MarkLocal(t),
                _,
                Op::LoadLocal(k),
                Op::LocalIndex,
                Op::Bind(names),
            ] if names.len() == 1 => Op::AssignLocal(*t, *k),
            [
                Op::MarkLocal(a),
                _,
                Op::WithLocal(b, _),
                _,
                Op::StoreLocal(dst),
            ] if a == dst => Op::AssignLocal(*a, *b),
            [
                Op::MarkLocal(a),
                _,
                Op::WithLocal(..) | Op::LocalPair(..),
                ..,
            ] => Op::MarkExpression(*a),
            [
                Op::MarkLocal(a),
                _,
                Op::Push(Value::Num(_)),
                Op::WithLocal(..),
                _,
            ] if matches!(ops.get(pc + 5), Some(Op::Binary(..))) => Op::MarkExpression(*a),
            _ => continue,
        };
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
            | Op::DrawGate(i)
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
            self.emit(Op::Sample(Poll::AfterDraw));
        }
        self.patch(skip);
    }
    // Yield before a 30 Hz update and after each draw opportunity.
    fn callbacks(&mut self) -> CallbackWait {
        self.callback("_init");
        let start = self.ops.len();
        self.emit(Op::Load("_update60".into()));
        let slow = self.emit(Op::Branch(0));
        self.emit(Op::Sample(Poll::Update60));
        self.callback("_update60");
        let draw = self.emit(Op::Jump(0, 0));
        self.patch(slow);
        self.emit(Op::Yield);
        let before_update = self.emit(Op::Sample(Poll::Update30));
        self.callback("_update");
        self.patch(draw);
        let gate = self.emit(Op::DrawGate(0));
        self.callback("_draw");
        self.patch(gate);
        self.emit(Op::Yield);
        let after_draw = self.emit(Op::Jump(start, 0));
        // Only the loop back edge, _update60 lookup, branch and yield run
        // between these saved PCs. Keep that path free of guest mutations.
        CallbackWait {
            after_draw,
            before_update,
        }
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
                    self.emit(Op::Bind(names_of(names)));
                }
                Stmt::LocalFunction(name, expr) => {
                    self.emit(Op::Mark);
                    self.emit(Op::Bind(vec![name.as_str().into()]));
                    self.emit(Op::Mark);
                    self.expr(expr)?;
                    self.emit(Op::Assign(vec![Destination::Name(name.clone())]));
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
                    if let Destination::Name(name) = &target {
                        self.emit(Op::Load(name.clone()));
                    } else {
                        self.emit(Op::ReadTarget);
                    }
                    self.expr(rhs)?;
                    self.emit(Op::Binary(Arithmetic::decode(op), op.clone()));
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
                    self.loop_body(None, Op::ForNext(name.as_str().into(), 0), body)?;
                }
                Stmt::ForIn(names, values, body) => {
                    self.enter();
                    self.list(values)?;
                    self.emit(Op::Bind(vec![
                        "$iter".into(),
                        "$state".into(),
                        "$key".into(),
                    ]));
                    self.loop_body(Some("$iter"), Op::IterNext(names_of(names), 0), body)?;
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
            self.emit(Op::IterCall);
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
    fn target(&mut self, e: &Expr) -> Result<Destination, String> {
        match e {
            Expr::Var(name) => Ok(Destination::Name(name.clone())),
            Expr::Index(obj, key) => {
                self.expr(obj)?;
                self.expr(key)?;
                Ok(Destination::Field)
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
            Expr::Bytes(s) => Op::Push(Value::string(s.clone())),
            Expr::Var(name) => Op::Load(name.clone()),
            Expr::Vararg => Op::Vararg(results),
            Expr::Paren(inner) => return self.expr(inner),
            Expr::Function(params, _, body) => Op::Closure(self.program.function(params, body)?),
            Expr::Index(t, k) => {
                self.expr(t)?;
                self.expr(k)?;
                // Keep the receiver name for local-index specialization.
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
                Op::Binary(Arithmetic::decode(op), op.clone())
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
