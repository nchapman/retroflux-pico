//! Resumable stack machine for the console dialect. No native pointers or
//! host callbacks are retained in the guest heap.
mod compiler;
mod heap;
mod library;
mod strings;
use crate::fixed;
pub(crate) use compiler::Program;
use compiler::{Op, Results};
use heap::Object;
use serde::{Deserialize, Serialize};

type Id = usize;
type Answer<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub(crate) enum Value {
    #[default]
    Nil,
    Bool(bool),
    Num(i32),
    Bytes(Vec<u8>),
    Table(Id),
    Function(Id),
    Native(String),
    Thread(Id),
}
impl Value {
    pub fn int(n: i32) -> Self {
        Self::Num(n << 16)
    }
    pub fn number(&self) -> i32 {
        match self {
            Self::Num(n) => *n,
            Self::Bytes(s) => fixed::parse(s).unwrap_or(0),
            _ => 0,
        }
    }
    pub fn truth(&self) -> bool {
        !matches!(self, Self::Nil | Self::Bool(false))
    }
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Bytes(s) => s.clone(),
            Self::Num(n) => fixed::format(*n).into_bytes(),
            Self::Bool(b) => b.to_string().into_bytes(),
            Self::Nil => b"nil".to_vec(),
            Self::Table(_) => b"[table]".to_vec(),
            Self::Thread(_) => b"[thread]".to_vec(),
            _ => b"[function]".to_vec(),
        }
    }
    fn bytes_len(&self) -> usize {
        if let Self::Bytes(s) = self {
            s.len()
        } else {
            0
        }
    }
    fn name(s: &str) -> Self {
        Self::Bytes(s.chars().map(|c| c as u8).collect())
    }
}

pub(crate) trait Devices {
    fn call(&mut self, name: &str, args: &[Value]) -> Answer<Vec<Value>>;
    fn sample(&mut self);
    fn random(&mut self, range: i32) -> i32;
}

#[derive(Serialize, Deserialize)]
struct Frame {
    function: usize,
    pc: usize,
    env: Option<Id>,
    scopes: Vec<Option<Id>>,
    stack: Vec<Value>,
    marks: Vec<usize>,
    args: Vec<Value>,
    results: Results,
}
impl Frame {
    fn new(function: usize, env: Option<Id>, results: Results) -> Self {
        Self {
            function,
            pc: 0,
            env,
            scopes: vec![],
            stack: vec![],
            marks: vec![],
            args: vec![],
            results,
        }
    }
    fn pop(&mut self) -> Answer<Value> {
        self.stack.pop().ok_or_else(|| "missing operand".into())
    }
    fn single(&mut self) -> Answer<Value> {
        let start = self.marks.pop().ok_or("missing argument mark")?;
        if start > self.stack.len() {
            return Err("invalid argument mark".into());
        }
        self.stack.truncate(start + 1);
        if self.stack.len() == start {
            Ok(Value::Nil)
        } else {
            self.pop()
        }
    }
    fn list(&mut self) -> Answer<Vec<Value>> {
        let start = self.marks.pop().ok_or("missing argument mark")?;
        if start > self.stack.len() {
            return Err("invalid argument mark".into());
        }
        Ok(self.stack.split_off(start))
    }
    fn accept_index(&mut self, method: bool, value: Value) {
        if method {
            let receiver = self.stack.pop().unwrap_or_default();
            self.stack.push(value);
            self.marks.push(self.stack.len());
            self.stack.push(receiver);
        } else {
            self.stack.push(value);
        }
    }
    fn accept(&mut self, how: Results, values: Vec<Value>) {
        match how {
            Results::Discard => (),
            // OP_SELF keeps the receiver live while __index runs, even
            // if that lookup yields before returning a callable.
            Results::Method => {
                self.accept_index(true, values.into_iter().next().unwrap_or_default())
            }
            Results::One => self
                .stack
                .push(values.into_iter().next().unwrap_or_default()),
            Results::Many => self.stack.extend(values),
        }
    }
    fn unwind(&mut self, depth: usize) -> Answer<()> {
        if depth > self.scopes.len() {
            return Err("invalid scope".into());
        }
        while self.scopes.len() > depth {
            self.env = self.scopes.pop().flatten();
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Vm {
    objects: Vec<Object>,
    free: Vec<Id>,
    frames: Vec<Frame>,
    // Native coroutine resumes use the same instruction dispatcher, with a
    // boundary marking where to deliver yielded values to the caller.
    resumes: Vec<(Id, usize, Results)>,
    #[serde(skip)]
    fuel: usize,
}

impl Vm {
    pub fn new() -> Self {
        Self {
            objects: vec![Object::empty_table()],
            free: vec![],
            frames: vec![Frame::new(0, None, Results::Discard)],
            resumes: vec![],
            fuel: 0,
        }
    }
    pub fn validate(&mut self, program: &Program) -> Result<(), &'static str> {
        if self.frames.len() > 256 || self.objects.len() > 131072 || self.data(0).is_err() {
            return Err("invalid VM size or globals");
        }
        // Snapshots are taken between host steps. A coroutine yield
        // always returns to its guest caller before the host can save.
        if !self.resumes.is_empty() {
            return Err("active coroutine at frame boundary");
        }
        let valid = |f: &Frame| {
            program
                .0
                .get(f.function)
                .is_some_and(|p| f.pc < p.ops.len())
                && f.marks.iter().all(|&i| i <= f.stack.len())
        };
        if !self.frames.iter().all(valid)
            || self.objects.iter().any(|o| match o {
                Object::Closure(code, _) => *code >= program.0.len(),
                Object::Thread(Thread::Running) => true,
                Object::Thread(Thread::Paused(frames, _)) => {
                    frames.is_empty() || frames.len() >= 256 || !frames.iter().all(valid)
                }
                _ => false,
            })
        {
            return Err("invalid suspended instruction");
        }
        self.collect().map_err(|_| "invalid guest graph")
    }
    fn spend(&mut self, n: usize) -> Answer<()> {
        self.fuel = self
            .fuel
            .checked_sub(n)
            .ok_or("guest instruction budget exceeded")?;
        Ok(())
    }
    fn frame(&mut self) -> Answer<&mut Frame> {
        self.frames
            .last_mut()
            .ok_or_else(|| "missing call frame".into())
    }
    #[inline]
    fn pop(&mut self) -> Answer<Value> {
        self.frame()?.pop()
    }
    #[inline]
    fn push(&mut self, v: Value) -> Answer<()> {
        if let Value::Bytes(s) = &v {
            self.spend(s.len() / 16)?;
        }
        self.frame()?.stack.push(v);
        Ok(())
    }
    pub fn run(&mut self, program: &Program, devices: &mut impl Devices) -> Answer<()> {
        // Initialization may scan the entire map or generate thousands of
        // particles in one tick. Keep work finite even for non-yielding carts.
        self.fuel = 24_000_000;
        while let Some(frame) = self.frames.last() {
            let (id, pc) = (frame.function, frame.pc);
            let op = program
                .0
                .get(id)
                .and_then(|f| f.ops.get(pc))
                .ok_or("invalid program counter")?;
            if frame.stack.len() > 65536 || frame.scopes.len() > 256 || frame.marks.len() > 256 {
                return Err("guest stack limit".into());
            }
            self.spend(1)?;
            if self.objects.len() >= 100_000 && self.free.is_empty() {
                self.collect()?;
                if self.objects.len() >= 100_000 && self.free.len() < 4096 {
                    return Err("guest heap limit".into());
                }
            }
            self.frame()?.pc += 1;
            // Keep the common stack and binding operations in the dispatch
            // loop; calls and table construction have much larger stack frames.
            match op {
                Op::Push(v) => self.push(v.clone())?,
                Op::Binary(op) => self.apply_binary(program, op)?,
                Op::LoadLocal(depth) => {
                    let id = self.local_at(*depth)?;
                    let Some(Object::Local(_, v, _)) = self.objects.get(id) else {
                        return Err("invalid binding".into());
                    };
                    self.push(v.clone())?;
                }
                Op::StoreLocal(depth) => {
                    let id = self.local_at(*depth)?;
                    let v = self.frame()?.single()?;
                    let Some(Object::Local(_, slot, _)) = self.objects.get_mut(id) else {
                        return Err("invalid binding".into());
                    };
                    *slot = v;
                }
                Op::ReadField(field, fallback) => {
                    self.spend(1 + field.key.bytes_len() / 16)?;
                    self.frame()?.pc += 1;
                    self.read_field(program, field, *fallback)?;
                }
                Op::LoadGlobal(global) => self.push(self.load_global(global)?)?,
                Op::StoreGlobal(global) => {
                    let v = self.frame()?.single()?;
                    self.store_global(global, v)?;
                }
                Op::Enter => {
                    let f = self.frame()?;
                    f.scopes.push(f.env);
                }
                Op::Leave => {
                    let f = self.frame()?;
                    f.env = f.scopes.pop().ok_or("scope underflow")?;
                }
                Op::Mark => {
                    let f = self.frame()?;
                    f.marks.push(f.stack.len());
                }
                Op::Branch(to) => {
                    if !self.pop()?.truth() {
                        self.frame()?.pc = *to;
                    }
                }
                Op::Short(truth, to) => {
                    let v = self.pop()?;
                    if v.truth() == *truth {
                        self.push(v)?;
                        self.frame()?.pc = *to;
                    }
                }
                Op::Jump(to, depth) => {
                    let f = self.frame()?;
                    f.unwind(*depth)?;
                    f.pc = *to;
                }

                _ => match self.execute(program, devices, op) {
                    Ok(true) => break,
                    Ok(false) => (),
                    Err(e) => {
                        return Err(format!("guest function {id} instruction {pc}: {e}"));
                    }
                },
            }
        }
        self.collect()?;
        Ok(())
    }
    fn execute(&mut self, program: &Program, devices: &mut impl Devices, op: &Op) -> Answer<bool> {
        match op {
            Op::Load(name) => {
                let v = self.load(name)?;
                self.push(v)?;
            }
            Op::Closure(code) => {
                let env = self.frame()?.env;
                let id = self.alloc(Object::Closure(*code, env))?;
                self.push(Value::Function(id))?;
            }
            Op::Vararg(results) => {
                let args = self.frame()?.args.clone();
                self.frame()?.accept(*results, args);
            }
            Op::Bind(names) if names.len() == 1 => {
                let value = self.frame()?.single()?;
                self.bind_one(&names[0], value)?;
            }
            Op::Bind(names) => {
                let values = self.frame()?.list()?;
                self.bind(names, values)?;
            }
            Op::Assign(targets) => self.assign(targets)?,
            Op::Index(base) => {
                let k = self.pop()?;
                let t = self.pop()?;
                let fallback = match base {
                    Some(name) => self.local(name)?.is_some(),
                    None => false,
                };
                self.index(program, t, k, false, fallback)?;
            }
            Op::ReadTarget => {
                let [.., t, k] = self.frame()?.stack.as_slice() else {
                    return Err("missing target".into());
                };
                let (t, k) = (t.clone(), k.clone());
                self.index(program, t, k, false, true)?;
            }
            Op::Method(name) => {
                let t = self.pop()?;
                self.index(program, t, Value::name(name), true, false)?;
            }
            Op::New => {
                let t = self.table()?;
                self.push(t)?;
            }
            Op::Field => {
                let v = self.pop()?;
                let k = self.pop()?;
                let t = self.pop()?;
                self.set(&t, k, v)?;
                self.push(t)?;
            }
            Op::Append(start) => {
                let args = self.frame()?.list()?;
                let t = self.pop()?;
                for (i, v) in args.into_iter().enumerate() {
                    self.set(&t, Value::int(start + i as i32), v)?;
                }
                self.push(t)?;
            }
            Op::Unary(op) => {
                let a = self.pop()?;
                let v = self.unary(op, a, devices)?;
                self.push(v)?;
            }
            Op::ForNext(name, to) => self.for_next(name, *to)?,
            Op::IterNext(names, to) => {
                let args = self.frame()?.list()?;
                let key = args.first().cloned().unwrap_or_default();
                if key == Value::Nil {
                    self.frame()?.pc = *to;
                } else {
                    self.store("$key", key)?;
                    self.bind(names, args)?;
                }
            }
            Op::Call(results) => {
                let args = self.frame()?.list()?;
                let f = self.pop()?;
                return self.call(program, devices, f, args, *results);
            }
            Op::Return => self.return_values()?,
            Op::Sample => devices.sample(),
            Op::Yield => return Ok(true),
            _ => unreachable!("handled by the dispatch loop"),
        }
        Ok(false)
    }
    #[inline]
    fn apply_binary(&mut self, program: &Program, op: &str) -> Answer<()> {
        let stack = &mut self.frame()?.stack;
        if let [.., Value::Num(a), Value::Num(b)] = stack.as_slice()
            && op != ".."
        {
            let result = match op {
                "==" => Value::Bool(a == b),
                "!=" | "~=" => Value::Bool(a != b),
                "<" => Value::Bool(a < b),
                "<=" => Value::Bool(a <= b),
                ">" => Value::Bool(a > b),
                ">=" => Value::Bool(a >= b),
                _ => Value::Num(fixed::binary(op, *a, *b).ok_or("unknown operator")?),
            };
            stack.pop();
            *stack.last_mut().ok_or("missing operand")? = result;
            return Ok(());
        }
        self.binary_slow(program, op)
    }
    fn binary_slow(&mut self, program: &Program, op: &str) -> Answer<()> {
        let b = self.pop()?;
        let a = self.pop()?;
        if let Some(f) = self.operator(op, &a, &b)? {
            self.invoke(program, f, vec![a, b], Results::One)
        } else {
            let v = self.binary(op, a, b)?;
            self.push(v)
        }
    }
    fn return_values(&mut self) -> Answer<()> {
        let mut frame = self.frames.pop().ok_or("missing return frame")?;
        let values = frame.list()?;
        if self
            .resumes
            .last()
            .is_some_and(|r| r.1 == self.frames.len())
        {
            self.suspend(values, None)?;
        } else if let Some(caller) = self.frames.last_mut() {
            caller.accept(frame.results, values);
        }
        Ok(())
    }
    fn assign(&mut self, targets: &[Option<String>]) -> Answer<()> {
        if let [target] = targets {
            let v = self.frame()?.single()?;
            if let Some(name) = target {
                return self.store(name, v);
            }
            let k = self.pop()?;
            let t = self.pop()?;
            return self.set(&t, k, v);
        }
        let mut values = self.frame()?.list()?;
        values.resize(targets.len(), Value::Nil);
        for (name, v) in targets.iter().zip(values).rev() {
            if let Some(name) = name {
                self.store(name, v)?;
            } else {
                let k = self.pop()?;
                let t = self.pop()?;
                self.set(&t, k, v)?;
            }
        }
        Ok(())
    }
    fn for_next(&mut self, name: &str, to: usize) -> Answer<()> {
        let i = self.load("$index")?;
        let limit = self.load("$end")?.number();
        let step = self.load("$step")?.number();
        let n = i.number();
        if i == Value::Nil || (if step > 0 { n > limit } else { n < limit }) {
            self.frame()?.pc = to;
        } else {
            self.store(
                "$index",
                n.checked_add(step).map(Value::Num).unwrap_or_default(),
            )?;
            self.bind_one(name, Value::Num(n))?;
        }
        Ok(())
    }
    fn call(
        &mut self,
        program: &Program,
        devices: &mut impl Devices,
        f: Value,
        mut args: Vec<Value>,
        results: Results,
    ) -> Answer<bool> {
        self.spend(args.len())?;
        match f {
            Value::Function(id) => self.invoke(program, id, args, results)?,
            Value::Native(name) => {
                if name == "flip" || name == "yield" {
                    if name == "flip" {
                        devices.sample();
                    }
                    if !self.resumes.is_empty() {
                        self.suspend(args, Some(results))?;
                        return Ok(false);
                    }
                    self.frame()?.accept(results, vec![]);
                    return Ok(true);
                }
                if name == "coresume" {
                    return self.resume(program, args, results).map(|()| false);
                }
                let values = self.library(&name, &args, devices)?;
                self.frame()?.accept(results, values);
            }
            Value::Table(id) => {
                let Value::Function(code) = self.meta(id, "__call")? else {
                    return Err("table is not callable".into());
                };
                args.insert(0, Value::Table(id));
                self.invoke(program, code, args, results)?;
            }
            other => {
                return Err(format!(
                    "attempt to call {}",
                    String::from_utf8_lossy(&other.bytes())
                ));
            }
        }
        Ok(false)
    }
    fn invoke(
        &mut self,
        program: &Program,
        id: Id,
        mut args: Vec<Value>,
        results: Results,
    ) -> Answer<()> {
        if self.frames.len() >= 256 {
            return Err("guest call stack overflow".into());
        }
        let Some(&Object::Closure(code, env)) = self.objects.get(id) else {
            return Err("invalid closure".into());
        };
        let params = &program.0.get(code).ok_or("invalid function")?.params;
        let mut frame = Frame::new(code, env, results);
        if args.len() > params.len() {
            frame.args = args.split_off(params.len());
        }
        self.frames.push(frame);
        self.bind(params, args)
    }
    fn resume(&mut self, program: &Program, mut args: Vec<Value>, results: Results) -> Answer<()> {
        let Some(&Value::Thread(id)) = args.first() else {
            return Err("expected coroutine".into());
        };
        args.remove(0);
        let Some(Object::Thread(thread)) = self.objects.get_mut(id) else {
            return Err("invalid coroutine".into());
        };
        let state = std::mem::replace(thread, Thread::Running);
        let depth = self.frames.len();
        match state {
            Thread::New(f) => self.invoke(program, f, args, Results::Many)?,
            Thread::Paused(mut frames, mode) => {
                if depth + frames.len() > 256 {
                    return Err("guest call stack overflow".into());
                }
                frames
                    .last_mut()
                    .ok_or("missing suspended frame")?
                    .accept(mode, args);
                self.frames.extend(frames);
            }
            other => {
                *thread = other;
                self.frame()?.accept(
                    results,
                    vec![Value::Bool(false), Value::name("cannot resume coroutine")],
                );
                return Ok(());
            }
        }
        self.resumes.push((id, depth, results));
        Ok(())
    }
    fn suspend(&mut self, mut values: Vec<Value>, mode: Option<Results>) -> Answer<()> {
        let (id, depth, results) = self.resumes.pop().ok_or("no coroutine")?;
        if depth > self.frames.len() {
            return Err("invalid coroutine boundary".into());
        }
        let state = match mode {
            Some(how) => Thread::Paused(self.frames.split_off(depth), how),
            None => Thread::Dead,
        };
        *self.objects.get_mut(id).ok_or("invalid thread")? = Object::Thread(state);
        values.insert(0, Value::Bool(true));
        self.frame()?.accept(results, values);
        Ok(())
    }
}
#[test]
fn reject_forged_resume_into_globals_at_restore() {
    let mut vm = Vm::new();
    let program = Program::compile(b"flip()").unwrap();
    vm.resumes.push((0, 0, Results::One));
    assert!(vm.validate(&program).is_err());
}

#[derive(Serialize, Deserialize)]
enum Thread {
    New(Id),
    Running,
    Paused(Vec<Frame>, Results),
    Dead,
}
