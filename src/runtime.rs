//! Resumable stack machine for the console dialect. No native pointers or
//! host callbacks are retained in the guest heap.
mod compiler;
mod dispatch;
mod handles;
mod heap;
mod library;
#[cfg(feature = "profile")]
pub mod profile;
mod strings;
use crate::fixed;
pub(crate) use compiler::Program;
use compiler::{Destination, Op, Results};
use heap::Object;
use serde::{Deserialize, Serialize};

type Name = std::rc::Rc<str>;
type Id = usize;
type Answer<T> = Result<T, String>;

// Short keys dominate field lookup. Cache a big-endian prefix for one-word
// comparisons; the length distinguishes embedded and trailing NULs.
#[derive(Debug, Deserialize)]
#[serde(from = "Vec<u8>")]
pub(crate) struct Bytes {
    #[serde(skip)]
    prefix: u64,
    data: Vec<u8>,
}
impl Serialize for Bytes {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.data.serialize(s)
    }
}
impl From<Vec<u8>> for Bytes {
    fn from(data: Vec<u8>) -> Self {
        let mut word = [0; 8];
        let len = data.len().min(8);
        word[..len].copy_from_slice(&data[..len]);
        Self {
            prefix: u64::from_be_bytes(word),
            data,
        }
    }
}
impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.data
    }
}
impl PartialEq for Bytes {
    #[inline]
    fn eq(&self, rhs: &Self) -> bool {
        self.prefix == rhs.prefix
            && self.len() == rhs.len()
            && (self.len() <= 8 || self.data == rhs.data)
    }
}
impl Eq for Bytes {}
impl Ord for Bytes {
    #[inline]
    fn cmp(&self, rhs: &Self) -> std::cmp::Ordering {
        self.prefix
            .cmp(&rhs.prefix)
            .then_with(|| self.data.cmp(&rhs.data))
    }
}
impl PartialOrd for Bytes {
    fn partial_cmp(&self, rhs: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(rhs))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub(crate) enum Value {
    #[default]
    Nil,
    Bool(bool),
    Num(i32),
    Bytes(std::rc::Rc<Bytes>),
    Table(Id),
    Function(Id),
    Native(std::rc::Rc<String>),
    Thread(Id),
}
impl Value {
    pub fn int(n: i32) -> Self {
        Self::Num(n << 16)
    }
    #[inline(always)]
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
            Self::Bytes(s) => s.to_vec(),
            Self::Num(n) => fixed::format(*n).into_bytes(),
            Self::Bool(b) => b.to_string().into_bytes(),
            Self::Nil => b"nil".to_vec(),
            Self::Table(_) => b"[table]".to_vec(),
            Self::Thread(_) => b"[thread]".to_vec(),
            _ => b"[function]".to_vec(),
        }
    }
    pub(crate) fn bytes_len(&self) -> usize {
        if let Self::Bytes(s) = self {
            s.len()
        } else {
            0
        }
    }
    fn name(s: &str) -> Self {
        Self::string(s.chars().map(|c| c as u8).collect())
    }
    pub fn string(bytes: Vec<u8>) -> Self {
        Self::Bytes(Bytes::from(bytes).into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Poll {
    Update30,
    Update60,
    AfterDraw,
    Flip,
}

pub(crate) trait Devices {
    fn call(&mut self, name: &str, args: &[Value]) -> Answer<Vec<Value>>;
    fn sample(&mut self, poll: Poll);
    fn charge_cpu(&mut self, _cycles: u32) {}
    fn draw_due(&mut self) -> bool {
        true
    }
    fn random(&mut self, range: i32) -> i32;
    fn sample_graphics(&self, name: &str, a: i32, b: i32) -> i32;
}

// Recent bindings live contiguously until a closure, dynamic name lookup,
// suspended coroutine or collection needs the linked guest environment.
struct Binding {
    id: Id,
    name: Name,
    value: Value,
    parent: Option<Id>,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    #[serde(skip)]
    locals: Vec<Binding>,
    function: usize,
    pc: usize,
    env: Option<Id>,
    scopes: Vec<Option<Id>>,
    stack: Vec<Value>,
    marks: Vec<usize>,
    // Remaining targets and field-stack boundary while __newindex runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assignment: Option<(usize, usize)>,
    args: Vec<Value>,
    results: Results,
}
impl Frame {
    fn new(function: usize, env: Option<Id>, results: Results) -> Self {
        Self {
            locals: vec![],
            function,
            pc: 0,
            env,
            scopes: vec![],
            stack: vec![],
            marks: vec![],
            assignment: None,
            args: vec![],
            results,
        }
    }
    fn pop(&mut self) -> Answer<Value> {
        self.stack.pop().ok_or_else(|| "missing operand".into())
    }
    #[inline(always)]
    fn single(&mut self) -> Answer<Value> {
        let start = self.marks.pop().ok_or("missing argument mark")?;
        if start > self.stack.len() {
            return Err("invalid argument mark".into());
        }
        if self.stack.len() > start + 1 {
            self.stack.truncate(start + 1);
        }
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
    #[inline(always)]
    fn leave(&mut self) -> Answer<()> {
        let parent = self.scopes.pop().ok_or("scope underflow")?;
        self.restore_scope(parent);
        Ok(())
    }
    #[inline(always)]
    fn restore_scope(&mut self, parent: Option<Id>) {
        while self.env != parent
            && let Some(binding) = self.locals.pop()
        {
            self.env = binding.parent;
        }
        self.env = parent;
    }
    fn unwind(&mut self, depth: usize) -> Answer<()> {
        if depth > self.scopes.len() {
            return Err("invalid scope".into());
        }
        while self.scopes.len() > depth {
            self.leave()?;
        }
        Ok(())
    }
}

// Calls, returns and coroutine switches transfer only the box pointer.
// The buffers and frame header are reused together.
type Frames = Vec<Box<Frame>>;

// A __newindex callable and its receiver, key and value.
type PendingWrite = Option<(Value, [Value; 3])>;

// Guest calls use an explicit stack. Allow deep recursive traversals without
// relying on the native stack, while retaining a finite per-VM guard.
const MAX_FRAMES: usize = 16_384;

#[derive(Serialize, Deserialize)]
pub(crate) struct Vm {
    objects: Vec<Object>,
    free: handles::Handles,
    frames: Frames,
    // Native coroutine resumes use the same instruction dispatcher, with a
    // boundary marking where to deliver yielded values to the caller.
    resumes: Vec<(Id, usize, Results)>,
    #[serde(skip)]
    fuel: usize,
    // Empty buffers only: no guest handles or state survive here.
    #[serde(skip)]
    spare_frames: Frames,
}

impl Vm {
    pub fn new() -> Self {
        Self {
            objects: vec![Object::empty_table()],
            free: handles::Handles::rebuild(&[Object::empty_table()]),
            frames: vec![Box::new(Frame::new(0, None, Results::Discard))],
            resumes: vec![],
            fuel: 0,
            spare_frames: vec![],
        }
    }
    pub fn stopped() -> Self {
        let mut vm = Self::new();
        vm.frames.clear();
        vm
    }

    pub fn validate(&mut self, program: &Program) -> Result<(), &'static str> {
        if self.frames.len() > MAX_FRAMES || self.objects.len() > 131072 || self.data(0).is_err() {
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
        if !self.frames.iter().all(|f| valid(f))
            || self.objects.iter().any(|o| match o {
                Object::Closure(code, _) => *code >= program.0.len(),
                Object::Thread(Thread::Running) => true,
                Object::Thread(Thread::Paused(frames, _)) => {
                    frames.is_empty()
                        || frames.len() >= MAX_FRAMES
                        || !frames.iter().all(|f| valid(f))
                }
                _ => false,
            })
        {
            return Err("invalid suspended instruction");
        }
        self.free = handles::Handles::rebuild(&self.objects);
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
            .map(Box::as_mut)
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
        // A previous yield (or restore) already collected the heap. If we
        // only test for _update60 and yield again, roots and edges are unchanged.
        let wait = match self.frames.as_slice() {
            [frame] if frame.function == 0 && frame.scopes.is_empty() => {
                program.wait_destination(frame.pc)
            }
            _ => None,
        };
        // Initialization may scan the entire map or generate thousands of
        // particles in one tick. Keep work finite even for non-yielding carts.
        self.fuel = 24_000_000;
        while !self.frames.is_empty() {
            if self.free.full() {
                self.collect()?;
                if self.free.low_space() {
                    return Err("guest heap limit".into());
                }
            }
            let frame = self.frames.last_mut().ok_or("missing frame")?;
            let id = frame.function;
            let function = program.0.get(id).ok_or("invalid function")?;
            let op = frame.dispatch(
                function,
                &mut self.objects,
                &mut self.fuel,
                devices,
                &mut self.free,
            )?;
            let pc = frame.pc - 1;
            let outcome = match op {
                Op::IterCall => self.iter_call(program).map(|()| false),
                Op::Call(results) => self.call(program, devices, *results),
                Op::Return => self.return_values().map(|()| false),
                _ => self.execute(program, devices, op),
            };
            match outcome {
                Ok(true) => break,
                Ok(false) => (),
                Err(e) => return Err(format!("guest function {id} instruction {pc}: {e}")),
            }
        }
        #[cfg(feature = "profile")]
        crate::profile::Counter::Fuel.add((24_000_000 - self.fuel) as u64);
        if !matches!((wait, self.frames.as_slice()), (Some(pc), [frame])
            if frame.function == 0 && frame.pc == pc)
        {
            self.collect()?;
        }
        Ok(())
    }
    fn execute(&mut self, program: &Program, devices: &mut impl Devices, op: &Op) -> Answer<bool> {
        match op {
            Op::Collect => (),
            Op::Binary(_, op) => self.binary_slow(program, op, devices)?,
            Op::LoadGlobal(global) => self.push(self.load_global(global)?)?,
            Op::StoreGlobal(global) => {
                let v = self.frame()?.single()?;
                let pending = self.store_global(global, v)?;
                return self.finish_write(program, devices, pending);
            }
            Op::ReadField(field) => {
                self.spend(1 + field.key.bytes_len() / 16)?;
                self.frame()?.pc += 1;
                self.read_field(program, field)?;
            }
            Op::Load(name) => {
                let v = self.load(name)?;
                self.push(v)?;
            }
            Op::Closure(code) => {
                self.capture()?;
                let env = self.frame()?.env;
                let id = self.alloc(Object::Closure(*code, env))?;
                self.push(Value::Function(id))?;
            }
            Op::Vararg(results) => {
                let args = self.frame()?.args.clone();
                self.frame()?.accept(*results, args);
            }
            Op::Assign(targets) | Op::StoreMany(targets) => {
                let pending = self.assign(targets)?;
                return self.finish_write(program, devices, pending);
            }
            Op::Index(_) | Op::LocalIndex => {
                let k = self.pop()?;
                let t = self.pop()?;
                self.index(program, t, k, false)?;
            }
            Op::ReadTarget => {
                let [.., t, k] = self.frame()?.stack.as_slice() else {
                    return Err("missing target".into());
                };
                let (t, k) = (t.clone(), k.clone());
                self.index(program, t, k, false)?;
            }
            Op::Method(name) => {
                let t = self.pop()?;
                self.index(program, t, Value::name(name), true)?;
            }
            Op::New => {
                let t = self.table()?;
                self.push(t)?;
            }
            Op::Unary(op) => {
                let a = self.pop()?;
                let v = self.unary(op, a, devices)?;
                self.push(v)?;
            }
            Op::IterNext(names, to) if names.len() == 1 => {
                let key = self.frame()?.single()?;
                if matches!(key, Value::Nil) {
                    self.frame()?.pc = *to;
                } else {
                    *self.slot(0)? = key.clone();
                    self.bind_one(&names[0], key)?;
                }
            }
            Op::IterNext(names, to) => {
                let args = self.frame()?.list()?;
                let key = args.first().cloned().unwrap_or_default();
                if key == Value::Nil {
                    self.frame()?.pc = *to;
                } else {
                    *self.slot(0)? = key;
                    self.bind(names, args)?;
                }
            }
            Op::DrawGate(end) => {
                if !devices.draw_due() {
                    self.frame()?.pc = *end;
                }
            }
            Op::Sample(poll) => devices.sample(*poll),
            Op::Yield => return Ok(true),
            _ => unreachable!("handled by the dispatch loop"),
        }
        Ok(false)
    }
    fn binary_slow(
        &mut self,
        program: &Program,
        op: &str,
        devices: &mut impl Devices,
    ) -> Answer<()> {
        let b = self.pop()?;
        let a = self.pop()?;
        if let Some(f) = self.operator(op, &a, &b)? {
            self.invoke_args(program, f, &mut [a, b], Results::One)
        } else {
            let v = self.binary(op, a, b)?;
            if op == ".." {
                devices.charge_cpu(strings::concat_cycles(v.bytes_len()));
            }
            self.push(v)
        }
    }
    fn return_values(&mut self) -> Answer<()> {
        let mut frame = self.frames.pop().ok_or("missing return frame")?;
        if self
            .resumes
            .last()
            .is_some_and(|r| r.1 == self.frames.len())
        {
            self.suspend(frame.list()?, None)?;
        } else {
            let start = frame.marks.pop().ok_or("missing return mark")?;
            if start > frame.stack.len() {
                return Err("invalid return mark".into());
            }
            if let Some(caller) = self.frames.last_mut() {
                match frame.results {
                    Results::Many => caller.stack.extend(frame.stack.drain(start..)),
                    Results::Discard => (),
                    how => caller.accept_index(
                        matches!(how, Results::Method),
                        frame
                            .stack
                            .get_mut(start)
                            .map(std::mem::take)
                            .unwrap_or_default(),
                    ),
                }
            }
        }
        self.recycle(frame);
        Ok(())
    }
    fn recycle(&mut self, mut frame: Box<Frame>) {
        if frame.stack.capacity() <= 256
            && frame.args.capacity() <= 256
            && self.spare_frames.len() < 32
        {
            frame.locals.clear();
            frame.stack.clear();
            frame.args.clear();
            frame.scopes.clear();
            frame.marks.clear();
            frame.env = None;
            self.spare_frames.push(frame);
        }
    }
    fn finish_write(
        &mut self,
        program: &Program,
        devices: &mut impl Devices,
        pending: PendingWrite,
    ) -> Answer<bool> {
        let Some((function, args)) = pending else {
            return Ok(false);
        };
        let frame = self.frame()?;
        frame.stack.push(function);
        frame.marks.push(frame.stack.len());
        frame.stack.extend(args);
        self.call(program, devices, Results::Discard)
    }
    fn assign(&mut self, targets: &[Destination]) -> Answer<PendingWrite> {
        let frame = self.frame()?;
        let start = frame.marks.pop().ok_or("missing assignment mark")?;
        let (count, mut fields) = frame.assignment.take().unwrap_or((targets.len(), start));
        if start > frame.stack.len() || fields > start || count > targets.len() {
            return Err("invalid assignment mark".into());
        }
        // Targets are stacked below their RHS. Commit from right to left,
        // keeping unevaluated writes rooted if a metamethod suspends us.
        for (i, target) in targets[..count].iter().enumerate().rev() {
            let v = self
                .frame()?
                .stack
                .get_mut(start + i)
                .map(std::mem::take)
                .unwrap_or_default();
            let pending = match target {
                Destination::Name(name) => self.store(name, v)?,
                Destination::Local(depth) => {
                    *self.slot(*depth)? = v;
                    None
                }
                Destination::Global(key) => self.store_global(key, v)?,
                Destination::Field => {
                    fields = fields.checked_sub(2).ok_or("missing target")?;
                    let stack = &mut self.frame()?.stack;
                    let t = std::mem::take(&mut stack[fields]);
                    let k = std::mem::take(&mut stack[fields + 1]);
                    self.new_index(t, k, v)?
                }
            };
            if pending.is_some() {
                let frame = self.frame()?;
                if i == 0 {
                    frame.stack.truncate(fields);
                } else {
                    frame.assignment = Some((i, fields));
                    frame.marks.push(start);
                    frame.pc -= 1;
                }
                return Ok(pending);
            }
        }
        self.frame()?.stack.truncate(fields);
        Ok(None)
    }
    #[inline]
    fn slot(&mut self, depth: usize) -> Answer<&mut Value> {
        dispatch::local_at(
            &mut self.objects,
            self.frames.last_mut().ok_or("missing frame")?,
            depth,
        )
    }
    #[inline]
    fn iter_call(&mut self, program: &Program) -> Answer<()> {
        if !self.try_iterator(program)? {
            let f = self.frame()?;
            f.marks.push(f.stack.len());
        }
        Ok(())
    }
    fn try_iterator(&mut self, program: &Program) -> Answer<bool> {
        let f = self.frame()?;
        if f.stack.len() > 65533 || f.marks.len() > 254 {
            return Ok(false);
        }
        let pc = f.pc;
        let Some(Op::IterNext(names, to)) = program.0[f.function].ops.get(pc + 5) else {
            return Ok(false);
        };
        let extra = self.slot(0)?.bytes_len() / 16 + self.slot(1)?.bytes_len() / 16;
        let (key, value) = match self.slot(2)? {
            Value::Function(id) if names.len() == 1 => {
                let id = *id;
                if self.frames.len() >= MAX_FRAMES {
                    return Ok(false);
                }
                let Some(&Object::Closure(code, Some(env))) = self.objects.get(id) else {
                    return Ok(false);
                };
                if !program.0.get(code).is_some_and(|f| f.all_iterator) {
                    return Ok(false);
                }
                let Some(item) = self.advance_all(env)? else {
                    return Ok(false);
                };
                (item, Value::Nil)
            }
            Value::Native(name) if name.as_str() == "next" => {
                let Value::Table(t) = *self.slot(1)? else {
                    return Ok(false);
                };
                let k = self.slot(0)?.clone();
                self.spend(1)?;
                self.data(t)?.next(&k).unwrap_or_default()
            }
            _ => return Ok(false),
        };
        // Load iterator, mark, load state/key, call with two args, IterNext.
        self.spend(8 + extra)?;
        if matches!(key, Value::Nil) {
            self.frame()?.pc = *to;
        } else {
            self.frame()?.pc += 6;
            *self.slot(0)? = key.clone();
            if let [name] = names.as_slice() {
                self.bind_one(name, key)?
            } else {
                self.bind(names, [key, value])?
            }
        }
        Ok(true)
    }
    #[inline]
    fn scalar(name: &str, args: &[Value], devices: &mut impl Devices) -> Option<Value> {
        let num = |i: usize| args.get(i).map_or(0, Value::number);
        let n = match name {
            "rnd" if !matches!(args.first(), Some(Value::Table(_))) => {
                devices.random(if args.is_empty() { 65536 } else { num(0) })
            }
            "mget" | "sget" | "pget" => devices.sample_graphics(name, num(0), num(1)),
            "min" | "max" | "mid" | "ceil" | "flr" | "cos" | "sin" | "atan2" | "sqrt" | "abs"
            | "sgn" | "band" | "bor" | "bxor" | "bnot" | "shl" | "shr" | "lshr" | "rotl"
            | "rotr" => fixed::math(name, &[num(0), num(1), num(2)])?,
            _ => return None,
        };
        Some(Value::Num(n))
    }
    // Only the built-in all factory immediately consumed by a generic for.
    // Neither its closure nor its private locals can escape this empty loop.
    fn empty_all(&mut self, program: &Program, id: Id, table: Id, start: usize) -> Answer<bool> {
        if !matches!(self.objects.get(id), Some(Object::Closure(1, _)))
            || !self.data(table)?.empty_sequence()
            || !self.free.room_for(7)
            || self.frames.len() >= MAX_FRAMES - 1
        {
            return Ok(false);
        }
        let f = self.frames.last().ok_or("missing caller")?;
        if f.marks.last() != Some(&(start - 1))
            || f.scopes.len() >= 256
            || f.marks.len() > 254
            || start > 65534
        {
            return Ok(false);
        }
        let ops = &program.0[f.function].ops;
        let [
            Op::Bind(bindings),
            Op::Enter,
            Op::IterCall,
            _,
            _,
            _,
            _,
            Op::Call(Results::Many),
            Op::IterNext(names, end),
            ..,
        ] = &ops[f.pc..]
        else {
            return Ok(false);
        };
        if bindings.len() != 3
            || names.len() != 1
            || !matches!(ops.get(*end..), Some([Op::Leave, Op::Leave, ..]))
        {
            return Ok(false);
        }
        let Some(Op::Closure(code)) = program.0[1].ops.get(5) else {
            return Ok(false);
        };
        if !program.0[*code].all_iterator {
            return Ok(false);
        }
        // Seven factory instructions; four factory and three loop handles;
        // Bind/Enter/IterCall; advance_all on an empty array; iterator call
        // and IterNext; then both scope exits.
        self.spend(7 + 7 * 4 + 3 + 32 + 8 + 2)?;
        for _ in 0..7 {
            self.free.reserve();
        }
        let f = self.frame()?;
        f.marks.pop();
        f.pc = *end + 2;
        // The skipped Enter never opened the body scope. Only the outer
        // scope entered before evaluating the iterator needs to be popped.
        f.leave()?;
        Ok(true)
    }
    fn call(
        &mut self,
        program: &Program,
        devices: &mut impl Devices,
        results: Results,
    ) -> Answer<bool> {
        let caller = self.frames.len().checked_sub(1).ok_or("missing frame")?;
        let frame = &mut self.frames[caller];
        let start = frame.marks.pop().ok_or("missing argument mark")?;
        if start == 0 || start > frame.stack.len() {
            return Err("invalid argument mark".into());
        }
        // Lend the operand stack to the callee rather than copying arguments
        // into an intermediate list. Restore it before any possible suspension.
        let mut stack = std::mem::take(&mut frame.stack);
        let f = std::mem::take(&mut stack[start - 1]);
        self.spend(stack.len() - start)?;
        match f {
            Value::Function(id) => {
                let skipped = match (results, &stack[start..]) {
                    (Results::Many, [Value::Table(t)]) => self.empty_all(program, id, *t, start)?,
                    _ => false,
                };
                // Only a bare return f(...) forwards the caller's result mode.
                // A preceding return value needs its own frame to survive.
                let frame = &self.frames[caller];
                if !skipped
                    && matches!(results, Results::Many)
                    && frame.marks.last() == Some(&(start - 1))
                    && matches!(
                        program.0[frame.function].ops.get(frame.pc),
                        Some(Op::Return)
                    )
                {
                    let mode = frame.results;
                    let frame = self.frames.pop().ok_or("missing caller")?;
                    self.recycle(frame);
                    self.invoke_args(program, id, &mut stack[start..], mode)?;
                    return Ok(false);
                }
                if !skipped {
                    self.invoke_args(program, id, &mut stack[start..], results)?;
                }
            }
            Value::Native(name) if matches!(name.as_str(), "run" | "stop") => {
                // End the entire guest, even from a nested call or coroutine.
                // The machine replaces this VM before the next host step.
                devices.call(&name, &stack[start..])?;
                return Ok(true);
            }
            Value::Native(name) if matches!(name.as_str(), "flip" | "yield" | "coresume") => {
                let args = stack.split_off(start);
                stack.pop();
                self.frames[caller].stack = stack;
                if name.as_str() == "coresume" {
                    return self.resume(program, args, results).map(|()| false);
                }
                if name.as_str() == "flip" {
                    devices.sample(Poll::Flip);
                }
                if !self.resumes.is_empty() {
                    self.suspend(args, Some(results))?;
                    return Ok(false);
                }
                self.frame()?.accept(results, vec![]);
                return Ok(true);
            }
            Value::Native(name) => {
                let values = self.library(&name, &stack[start..], devices)?;
                stack.truncate(start - 1);
                let f = &mut self.frames[caller];
                f.stack = stack;
                f.accept(results, values);
                return Ok(false);
            }
            Value::Table(id) => {
                let Value::Function(code) = self.meta(id, "__call")? else {
                    return Err("table is not callable".into());
                };
                stack[start - 1] = Value::Table(id);
                self.invoke_args(program, code, &mut stack[start - 1..], results)?;
            }
            other => {
                return Err(format!(
                    "attempt to call {}",
                    String::from_utf8_lossy(&other.bytes())
                ));
            }
        }
        stack.truncate(start - 1);
        self.frames[caller].stack = stack;
        Ok(false)
    }
    fn invoke_args(
        &mut self,
        program: &Program,
        id: Id,
        args: &mut [Value],
        results: Results,
    ) -> Answer<()> {
        if self.frames.len() >= MAX_FRAMES {
            return Err("guest call stack overflow".into());
        }
        let Some(&Object::Closure(code, env)) = self.objects.get(id) else {
            return Err("invalid closure".into());
        };
        let params = &program.0.get(code).ok_or("invalid function")?.params;
        let mut frame = self
            .spare_frames
            .pop()
            .unwrap_or_else(|| Box::new(Frame::new(code, env, results)));
        frame.function = code;
        frame.pc = 0;
        frame.env = env;
        frame.results = results;
        if args.len() > params.len() {
            frame
                .args
                .extend(args[params.len()..].iter_mut().map(std::mem::take));
        }
        self.spend(4 * params.len())?;
        let mut args = args.iter_mut();
        for name in params {
            let id = self.free.reserve();
            if id >= 131072 {
                return Err("guest heap limit".into());
            }
            frame.bind_one(
                id,
                name,
                args.next().map(std::mem::take).unwrap_or_default(),
            );
        }
        self.frames.push(frame);
        Ok(())
    }
    fn resume(&mut self, program: &Program, mut args: Vec<Value>, results: Results) -> Answer<()> {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Resumes.add(1);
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
            Thread::New(f) => self.invoke_args(program, f, &mut args, Results::Many)?,
            Thread::Paused(mut frames, mode) => {
                if depth + frames.len() > MAX_FRAMES {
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
            Some(how) => {
                for frame in &mut self.frames[depth..] {
                    frame.materialize(&mut self.objects, &mut self.free);
                }
                Thread::Paused(self.frames.split_off(depth), how)
            }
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
    Paused(Frames, Results),
    Dead,
}

#[cfg(test)]
mod tests;
