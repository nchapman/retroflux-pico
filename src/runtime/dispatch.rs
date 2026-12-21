//! Run straight through instructions that cannot change the active frame.
//! Keep the code, stack and heap borrows across operations; hand back the
//! first operation that needs the whole VM (e.g. a metamethod or allocation).
use super::{Answer, Devices, Frame, Object, Op, Results, Value, Vm, fixed, handles::Handles};

#[derive(Debug, Clone, Copy)]
pub(super) enum Arithmetic {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Other,
}
impl super::compiler::Function {
    #[inline]
    fn fetch(&self, pc: usize, devices: &mut impl Devices) -> Answer<&Op> {
        let op = self.ops.get(pc).ok_or("invalid program counter")?;
        #[cfg(feature = "profile")]
        {
            crate::profile::Counter::Dispatch.add(1);
            crate::profile::dispatch(op);
        }
        devices.charge_cpu(self.cycles[pc]);
        Ok(op)
    }

    pub(super) fn compute_cycles(&mut self) {
        for (pc, op) in self.ops.iter().enumerate() {
            self.cycles[pc] += op.cycles(self.ops.get(pc + 1));
        }
    }
}

impl Op {
    // Approximate register-VM costs for the stack operations. Marks and
    // lexical scopes have no corresponding work in the console VM.
    fn cycles(&self, next: Option<&Op>) -> u32 {
        match self {
            Op::Mark | Op::Enter | Op::Leave | Op::EmptyScope | Op::Bind(_) | Op::StoreLocal(_) => {
                0
            }
            Op::StoreMany(targets) => targets.len() as u32,
            Op::LoadLocal(_) if matches!(next, Some(Op::Index(_))) => 0,
            Op::LoadGlobal(_)
            | Op::StoreGlobal(_)
            | Op::ForNext(..)
            | Op::Exit(..)
            | Op::New
            | Op::ReadField(..)
            | Op::LocalField(_)
            | Op::LocalIndex
            | Op::Index(_) => 2,
            Op::Call(_) | Op::LocalKey(_) | Op::FieldOperand(..) | Op::IterNext(..) => 3,
            Op::Closure(_) | Op::Vararg(_) => 2,
            // The loop back edge already charges the two cycles measured
            // per pairs/all entry. IterCall only selects the dispatch path.
            Op::IterCall => 0,
            _ => 1,
        }
    }
}
impl Arithmetic {
    pub fn decode(name: &str) -> Self {
        match name {
            "+" => Self::Add,
            "-" => Self::Sub,
            "*" => Self::Mul,
            "/" => Self::Div,
            "\\" => Self::FloorDiv,
            "%" => Self::Mod,
            "&" => Self::And,
            "==" => Self::Eq,
            "!=" | "~=" => Self::Ne,
            "<" => Self::Lt,
            "<=" => Self::Le,
            ">" => Self::Gt,
            ">=" => Self::Ge,
            _ => Self::Other,
        }
    }
    #[inline]
    fn evaluate(self, a: i32, b: i32) -> Option<Value> {
        Some(match self {
            Self::Add => Value::Num(a.wrapping_add(b)),
            Self::Sub => Value::Num(a.wrapping_sub(b)),
            Self::Mul => Value::Num(fixed::multiply(a, b)),
            Self::Div => Value::Num(fixed::divide(a, b)),
            Self::FloorDiv => Value::Num(fixed::floor_divide(a, b)),
            Self::Mod => Value::Num(fixed::modulo(a, b)),
            Self::And => Value::Num(a & b),
            Self::Eq => Value::Bool(a == b),
            Self::Ne => Value::Bool(a != b),
            Self::Lt => Value::Bool(a < b),
            Self::Le => Value::Bool(a <= b),
            Self::Gt => Value::Bool(a > b),
            Self::Ge => Value::Bool(a >= b),
            Self::Other => return None,
        })
    }
}

#[inline(always)]
pub(super) fn local_at<'a>(
    objects: &'a mut [Object],
    frame: &'a mut Frame,
    depth: usize,
) -> Answer<&'a mut Value> {
    let n = frame.locals.len();
    if depth < n {
        return Ok(&mut frame.locals[n - depth - 1].value);
    }
    captured_at(objects, frame, depth - n)
}

#[inline(never)]
fn captured_at<'a>(
    objects: &'a mut [Object],
    frame: &Frame,
    depth: usize,
) -> Answer<&'a mut Value> {
    let mut id = frame
        .locals
        .first()
        .map_or(frame.env, |b| b.parent)
        .ok_or("missing local")?;
    // Captured bindings can change value, but never parent. Remember each
    // complete span lazily so closures sharing a chain share its shortcuts.
    const STRIDE: usize = 8;
    for _ in 0..depth / STRIDE {
        if let Some(Object::Local(_, _, _, Some(target))) = objects.get(id) {
            id = *target;
        } else {
            let head = id;
            for _ in 0..STRIDE {
                let Some(Object::Local(_, _, Some(parent), _)) = objects.get(id) else {
                    return Err("invalid binding depth".into());
                };
                id = *parent;
            }
            if let Object::Local(_, _, _, hint) = &mut objects[head] {
                *hint = Some(id);
            }
        }
    }
    for _ in 0..depth % STRIDE {
        let Some(Object::Local(_, _, Some(parent), _)) = objects.get(id) else {
            return Err("invalid binding depth".into());
        };
        id = *parent;
    }
    let Some(Object::Local(_, slot, _, _)) = objects.get_mut(id) else {
        return Err("invalid binding".into());
    };
    Ok(slot)
}

#[inline(always)]
fn charge(fuel: &mut usize, units: usize) -> Answer<()> {
    *fuel = fuel
        .checked_sub(units)
        .ok_or("guest instruction budget exceeded")?;
    Ok(())
}

impl Frame {
    #[inline]
    fn field_operand(
        &mut self,
        a: usize,
        b: usize,
        objects: &mut [Object],
        tail: &[Op],
        fuel: &mut usize,
    ) -> Answer<usize> {
        let lhs = local_at(objects, self, a)?;
        if let Value::Num(n) = *lhs {
            if let [_, Op::ReadField(field), _, Op::Binary(kind, _), ..] = tail
                && let Value::Table(id) = *local_at(objects, self, b)?
                && let Some(Object::Table(t)) = objects.get(id)
                && let Some(Value::Num(m)) = t.cached(field)
                && let Some(result) = kind.evaluate(n, *m)
                && self.stack.len() <= 65534
            {
                charge(fuel, 4 + field.key.bytes_len() / 16)?;
                self.stack.push(result);
                return Ok(4);
            }
            self.stack.push(Value::Num(n));
        } else {
            charge(fuel, lhs.bytes_len() / 16)?;
            let v = lhs.clone();
            self.stack.push(v);
        }
        Ok(0)
    }
    #[inline(always)]
    fn local_field(
        &mut self,
        depth: usize,
        objects: &mut [Object],
        tail: &[Op],
        fuel: &mut usize,
    ) -> Answer<usize> {
        let t = local_at(objects, self, depth)?;
        if let Value::Table(id) = *t
            && let Some(Op::ReadField(key)) = tail.first()
        {
            if let Some(Object::Table(table)) = objects.get(id)
                && let Some(v) = table.cached(key)
            {
                charge(fuel, 2 + key.key.bytes_len() / 16)?;
                if let Value::Num(n) = v
                    && let Some(Op::Binary(kind, _)) = tail.get(2)
                {
                    return Ok(2 + self.combine(*kind, *n, fuel)?);
                }
                self.stack.push(v.clone());
                return Ok(2);
            }
            self.stack.push(Value::Table(id));
        } else {
            charge(fuel, t.bytes_len() / 16)?;
            let v = t.clone();
            self.stack.push(v);
        }
        Ok(0)
    }
    #[inline(always)]
    fn combine(&mut self, kind: Arithmetic, rhs: i32, fuel: &mut usize) -> Answer<usize> {
        if let Some(slot @ Value::Num(_)) = self.stack.last_mut()
            && let Some(v) = kind.evaluate(slot.number(), rhs)
        {
            if self.stack.len() > 65535 {
                return Err("guest stack limit".into());
            }
            charge(fuel, 1)?;
            *self.stack.last_mut().ok_or("missing operand")? = v;
            Ok(1)
        } else {
            self.stack.push(Value::Num(rhs));
            Ok(0)
        }
    }
    #[inline(never)]
    fn direct(
        &mut self,
        objects: &mut [Object],
        results: Results,
        fuel: &mut usize,
        devices: &mut impl Devices,
    ) -> Answer<bool> {
        let start = *self.marks.last().ok_or("missing argument mark")?;
        if start == 0 || start > self.stack.len() {
            return Err("invalid argument mark".into());
        }
        let Value::Native(name) = &self.stack[start - 1] else {
            return Ok(false);
        };
        #[cfg(feature = "profile")]
        crate::profile::native(name);
        let args = &self.stack[start..];
        if name.as_str() == "add"
            && let [Value::Table(id), v] = args
        {
            let Some(Object::Table(t)) = objects.get_mut(*id) else {
                return Err("invalid table".into());
            };
            charge(fuel, args.len() + 1)?;
            t.push_item(v.clone(), fuel)?;
            let result = self.pop()?;
            self.stack.truncate(start - 1);
            if !matches!(results, Results::Discard) {
                self.accept_index(matches!(results, Results::Method), result);
            }
        } else if let Some(v) = Vm::scalar(name, args, devices) {
            charge(fuel, args.len() + 1)?;
            self.stack.truncate(start - 1);
            match results {
                Results::Discard => (),
                Results::Method => self.accept_index(true, v),
                _ => self.stack.push(v),
            }
        } else if matches!(results, Results::Discard)
            && matches!(
                name.as_str(),
                "rectfill" | "circfill" | "spr" | "line" | "rect" | "circ" | "pset" | "pal"
            )
            && !matches!(args.first(), Some(Value::Table(_)))
        {
            charge(
                fuel,
                args.len()
                    + if matches!(name.as_str(), "pal" | "pset") {
                        1
                    } else {
                        128
                    },
            )?;
            devices.call(name, args)?;
            self.stack.truncate(start - 1);
        } else {
            return Ok(false);
        }
        self.marks.pop();
        Ok(true)
    }

    #[inline]
    fn append(&mut self, start: i32, objects: &mut [Object], fuel: &mut usize) -> Answer<()> {
        let first = self.marks.pop().ok_or("missing argument mark")?;
        if first == 0 || first > self.stack.len() {
            return Err("invalid argument mark".into());
        }
        let Value::Table(id) = self.stack[first - 1] else {
            return Err("assignment to non-table".into());
        };
        let Some(Object::Table(t)) = objects.get_mut(id) else {
            return Err("invalid table".into());
        };
        for (i, v) in self.stack.drain(first..).enumerate() {
            t.write(Value::int(start + i as i32), v, fuel)?;
        }
        Ok(())
    }
    #[inline]
    fn write_field(&mut self, op: &Op, objects: &mut [Object], fuel: &mut usize) -> Answer<bool> {
        let init = match op {
            Op::Field => true,
            Op::Assign(targets) if matches!(targets.as_slice(), [super::Destination::Field]) => {
                false
            }
            _ => return Ok(false),
        };
        let end = if init {
            self.stack.len().checked_sub(1)
        } else {
            self.marks.last().copied()
        };
        let Some(Value::Table(id)) = end
            .and_then(|n| n.checked_sub(2))
            .and_then(|i| self.stack.get(i))
        else {
            return Err("assignment to non-table".into());
        };
        let Some(Object::Table(table)) = objects.get_mut(*id) else {
            return Err("invalid table".into());
        };
        // Leave the operands intact when a write may call guest code.
        if !init && table.has_metatable() {
            return Ok(false);
        }
        let v = if init { self.pop()? } else { self.single()? };
        let k = self.pop()?;
        table.write(k, v, fuel)?;
        if !init {
            self.stack.pop();
        }
        Ok(true)
    }
    #[inline]
    fn fast_index(
        &mut self,
        op: &Op,
        objects: &[Object],
        fuel: &mut usize,
        pc: &mut usize,
    ) -> Answer<bool> {
        match op {
            Op::ReadTarget => {
                let [.., Value::Table(id), key] = self.stack.as_slice() else {
                    return Ok(false);
                };
                let Some(Object::Table(table)) = objects.get(*id) else {
                    return Ok(false);
                };
                let Some(v) = table.get(key) else {
                    return Ok(false);
                };
                self.stack.push(v.clone());
            }
            Op::ReadField(key) => {
                let Some(Value::Table(id)) = self.stack.last() else {
                    return Ok(false);
                };
                let Some(Object::Table(table)) = objects.get(*id) else {
                    return Ok(false);
                };
                let Some(v) = table.cached(key) else {
                    return Ok(false);
                };
                charge(fuel, 1 + key.key.bytes_len() / 16)?;
                *pc += 1;
                *self.stack.last_mut().ok_or("missing receiver")? = v.clone();
            }
            Op::LocalIndex | Op::Index(None) => {
                let [.., Value::Table(id), Value::Num(bits)] = self.stack.as_slice() else {
                    return Ok(false);
                };
                let Some(Object::Table(table)) = objects.get(*id) else {
                    return Ok(false);
                };
                let Some(v) = table.numeric_item(*bits) else {
                    return Ok(false);
                };
                self.stack.pop();
                *self.stack.last_mut().ok_or("missing receiver")? = v.clone();
            }

            _ => unreachable!(),
        }
        Ok(true)
    }

    #[inline(always)]
    fn mark(&mut self) -> Answer<()> {
        if self.marks.len() >= 256 {
            return Err("guest stack limit".into());
        }
        self.marks.push(self.stack.len());
        Ok(())
    }
    #[inline(always)]
    fn mark_local(&mut self, depth: usize, objects: &mut [Object], fuel: &mut usize) -> Answer<()> {
        self.mark()?;
        let v = local_at(objects, self, depth)?.clone();
        // ord borrows its first argument and pays for the bytes it returns.
        // Charging for the whole string here makes a linear scan quadratic.
        let cost = match self.stack.last() {
            Some(Value::Native(name)) if name.as_str() == "ord" => 0,
            _ => v.bytes_len() / 16,
        };
        charge(fuel, 1 + cost)?;
        self.stack.push(v);
        Ok(())
    }
    #[inline(always)]
    fn enter(&mut self) -> Answer<()> {
        if self.scopes.len() >= 256 {
            return Err("guest stack limit".into());
        }
        self.scopes.push(self.env);
        Ok(())
    }
    // Only numeric, frame-local operands are safe to read without pushing
    // arguments. Use the current callable, not the name at the call site.
    #[inline]
    fn local_math(&self, name: &str, tail: &[Op]) -> Option<(i32, usize)> {
        let [Op::MarkLocal(a), _, rest @ ..] = tail else {
            return None;
        };
        if self.stack.len() > 65533 || self.marks.len() >= 256 || name == "tonum" {
            return None;
        }
        let number = |depth: usize| match self.locals.iter().rev().nth(depth)?.value {
            Value::Num(n) => Some(n),
            _ => None,
        };
        let (rhs, argc) = match rest {
            [Op::Call(Results::One | Results::Many), ..] => (0, 1),
            [
                Op::Push(Value::Num(n)),
                Op::Call(Results::One | Results::Many),
                ..,
            ] => (*n, 2),
            [Op::LoadLocal(b), Op::Call(Results::One | Results::Many), ..] => (number(*b)?, 2),
            _ => return None,
        };
        Some((fixed::math(name, &[number(*a)?, rhs])?, argc))
    }
    #[inline(always)]
    fn load_global(
        &mut self,
        key: &super::compiler::Global,
        objects: &mut [Object],
        fuel: &mut usize,
        ops: &[Op],
        pc: &mut usize,
    ) -> Answer<bool> {
        let Some(Object::Table(table)) = objects.first() else {
            return Ok(false);
        };
        let Some(v) = table.cached(key) else {
            return Ok(false);
        };
        if let Value::Native(name) = v
            && let Some((n, argc)) = self.local_math(name, &ops[*pc..])
        {
            #[cfg(feature = "profile")]
            crate::profile::native(name);
            // Mark, argument loads, Call, argument transfer and native cost.
            #[cfg(feature = "profile")]
            crate::profile::Counter::FusedMath.add(1);
            charge(fuel, 3 + 2 * argc)?;
            self.stack.push(Value::Num(n));
            *pc += argc + 2;
            return Ok(true);
        }
        if let Value::Table(id) = v
            && let Some(Op::ReadField(field)) = ops.get(*pc)
            && let Some(Object::Table(t)) = objects.get(*id)
            && let Some(value) = t.cached(field)
        {
            // ReadField replaces the key push; its original Index still
            // occupies the next PC. Charge and consume both slots.
            charge(fuel, 2 + field.key.bytes_len() / 16)?;
            self.stack.push(value.clone());
            *pc += 2;
            return Ok(true);
        }
        if let Value::Bytes(bytes) = v {
            charge(fuel, bytes.len() / 16)?;
        }
        if let Value::Num(n) = v
            && let Some(Op::Binary(kind, _)) = ops.get(*pc)
        {
            *pc += self.combine(*kind, *n, fuel)?;
            return Ok(true);
        }
        self.stack.push(v.clone());
        match ops.get(*pc) {
            Some(Op::Mark) => {
                charge(fuel, 1)?;
                self.mark()?;
                *pc += 1;
            }
            Some(Op::MarkLocal(depth)) => {
                charge(fuel, 1)?;
                self.mark_local(*depth, objects, fuel)?;
                *pc += 2;
            }
            _ => (),
        }
        Ok(true)
    }
    #[inline(always)]
    fn load_local(
        &mut self,
        depth: usize,
        op: &Op,
        objects: &mut [Object],
        fuel: &mut usize,
    ) -> Answer<usize> {
        let v = local_at(objects, self, depth)?;
        if let Value::Num(n) = v
            && let Op::WithLocal(_, kind) = op
        {
            let n = *n;
            return self.combine(*kind, n, fuel);
        }
        if let Value::Bytes(bytes) = v {
            charge(fuel, bytes.len() / 16)?;
        }
        let v = v.clone();
        self.stack.push(v);
        Ok(0)
    }

    #[inline]
    fn try_binary(&mut self, kind: Arithmetic) -> bool {
        let [.., a, b] = self.stack.as_slice() else {
            return false;
        };
        let value = match (a, b) {
            (Value::Num(a), Value::Num(b)) => {
                let Some(value) = kind.evaluate(*a, *b) else {
                    return false;
                };
                value
            }
            _ => match kind {
                Arithmetic::Eq => Value::Bool(a == b),
                Arithmetic::Ne => Value::Bool(a != b),
                _ => return false,
            },
        };
        self.stack.pop();
        if let Some(slot) = self.stack.last_mut() {
            *slot = value;
        }
        true
    }
    #[inline]
    fn bind_list(
        &mut self,
        names: &[super::Name],
        handles: &mut Handles,
        fuel: &mut usize,
    ) -> Answer<()> {
        charge(fuel, 4 * names.len())?;
        if let [name] = names {
            let value = self.single()?;
            self.bind_one(handles.reserve(), name, value);
        } else {
            let start = self.marks.pop().ok_or("missing binding mark")?;
            if start > self.stack.len() {
                return Err("invalid binding mark".into());
            }
            for (i, name) in names.iter().enumerate() {
                let value = self
                    .stack
                    .get_mut(start + i)
                    .map(std::mem::take)
                    .unwrap_or_default();
                let id = handles.reserve();
                if id >= 131072 {
                    return Err("guest heap limit".into());
                }
                self.bind_one(id, name, value);
            }
            self.stack.truncate(start);
        }
        Ok(())
    }
    #[inline(always)]
    fn for_next(
        &mut self,
        objects: &mut [Object],
        name: &super::Name,
        handles: &mut Handles,
        fuel: &mut usize,
    ) -> Answer<bool> {
        // Numeric for stores index, limit, step in consecutive lexical slots.
        let step = local_at(objects, self, 0)?.number();
        let limit = local_at(objects, self, 1)?.number();
        let index = local_at(objects, self, 2)?;
        let n = index.number();
        if matches!(index, Value::Nil) || (if step > 0 { n > limit } else { n < limit }) {
            return Ok(false);
        }
        *index = n.checked_add(step).map(Value::Num).unwrap_or_default();
        charge(fuel, 4)?;
        self.bind_one(handles.reserve(), name, Value::Num(n));
        Ok(true)
    }
    #[inline(always)]
    fn local_arithmetic(
        &mut self,
        objects: &mut [Object],
        depth: usize,
        op: &Op,
        kind: Arithmetic,
        fuel: &mut usize,
    ) -> Answer<usize> {
        let a = local_at(objects, self, depth)?;
        if let Value::Num(n) = *a {
            let rhs = match op {
                Op::LocalNumber(_, rhs, _) => Some(*rhs),
                Op::LocalPair(_, b, _) => {
                    if let Value::Num(rhs) = *local_at(objects, self, *b)? {
                        Some(rhs)
                    } else {
                        None
                    }
                }
                _ => unreachable!(),
            };
            if let Some(rhs) = rhs
                && let Some(v) = kind.evaluate(n, rhs)
            {
                if self.stack.len() >= 65535 {
                    return Err("guest stack limit".into());
                }
                charge(fuel, 2)?;
                self.stack.push(v);
                return Ok(2);
            }
            self.stack.push(Value::Num(n));
        } else {
            charge(fuel, a.bytes_len() / 16)?;
            let v = a.clone();
            self.stack.push(v);
        }
        Ok(0)
    }
    #[inline(always)]
    fn short(&mut self, truth: bool, to: usize, mut pc: usize, fuel: &mut usize) -> Answer<usize> {
        let v = self.stack.last().ok_or("missing operand")?;
        if v.truth() == truth {
            charge(fuel, v.bytes_len() / 16)?;
            pc = to;
        } else {
            self.stack.pop();
        }

        Ok(pc)
    }
    #[inline]
    fn control(
        &mut self,
        ops: &[Op],
        op: &Op,
        fuel: &mut usize,
        mut pc: usize,
        objects: &mut [Object],
        handles: &mut Handles,
    ) -> Answer<usize> {
        match op {
            Op::EmptyScope => {
                if self.scopes.len() >= 256 {
                    return Err("guest stack limit".into());
                }
                charge(fuel, 1)?;
                pc += 1;
            }
            Op::Exit(to, depth) => {
                charge(fuel, 1)?;
                pc = *to;
                // A same-depth back edge re-enters with the same parent.
                // Drop this iteration's locals but reuse the scope marker.
                if matches!(ops.get(pc), Some(Op::Enter)) && self.scopes.len() == *depth + 1 {
                    charge(fuel, 1)?;
                    self.restore_scope(*self.scopes.last().ok_or("scope underflow")?);
                    pc += 1;
                    if let Some(Op::ForNext(name, end)) = ops.get(pc) {
                        charge(fuel, 1)?;
                        pc = if self.for_next(objects, name, handles, fuel)? {
                            pc + 1
                        } else {
                            *end
                        };
                    }
                } else {
                    self.leave()?;
                    self.unwind(*depth)?;
                }
            }
            Op::Branch(to) => {
                if !self.pop()?.truth() {
                    pc = *to;
                    if self.scopes.len() < 256 && matches!(ops.get(pc), Some(Op::EmptyScope)) {
                        charge(fuel, 2)?;
                        pc += 2;
                    }
                } else if matches!(ops.get(pc), Some(Op::Enter)) {
                    charge(fuel, 1)?;
                    self.enter()?;
                    pc += 1;
                }
            }
            Op::Jump(to, depth) => {
                self.unwind(*depth)?;
                pc = *to;
            }
            _ => unreachable!(),
        }
        Ok(pc)
    }
    #[inline(always)]
    fn local_key(
        &mut self,
        objects: &mut [Object],
        depth: usize,
        tail: &[Op],
        fuel: &mut usize,
    ) -> Answer<usize> {
        let Some(Op::Push(key)) = tail.first() else {
            unreachable!()
        };
        let t = local_at(objects, self, depth)?;
        charge(fuel, 1 + t.bytes_len() / 16 + key.bytes_len() / 16)?;
        let t = t.clone();
        if let (Value::Table(id), Value::Num(n), Some(Op::LocalIndex)) = (&t, key, tail.get(1))
            && self.stack.len() <= 65534
            && let Some(Object::Table(table)) = objects.get(*id)
            && let Some(v) = table.numeric_item(*n)
        {
            charge(fuel, 1)?;
            if let Value::Num(rhs) = v
                && let Some(Op::Binary(kind, _)) = tail.get(2)
            {
                return Ok(2 + self.combine(*kind, *rhs, fuel)?);
            }
            self.stack.push(v.clone());
            return Ok(2);
        }
        self.stack.push(t);
        self.stack.push(key.clone());
        Ok(1)
    }
    // Bypass the mark and temporary values for numeric indexing without
    // metamethods or a numeric update. Otherwise resume at the second load.
    #[inline]
    fn assign_local(
        &mut self,
        operands: (usize, usize),
        tail: &[Op],
        objects: &mut [Object],
        fuel: &mut usize,
        handles: &mut Handles,
        devices: &mut impl Devices,
    ) -> Answer<usize> {
        let (a, b) = operands;
        // A unique accumulator can grow in place. Its cached comparison
        // prefix is stable once the first eight bytes have been written.
        if self.stack.len() <= 65534
            && self.marks.len() < 256
            && let [_, _, Op::Binary(_, op), Op::StoreLocal(_), ..] = tail
            && op == ".."
            && let Value::Bytes(rhs) = local_at(objects, self, b)?.clone()
            && let Value::Bytes(lhs) = local_at(objects, self, a)?
            && lhs.len() >= 8
            && let Some(bytes) = std::rc::Rc::get_mut(lhs)
        {
            let len = bytes.len() + rhs.len();
            super::strings::check_size(len)?;
            // Vec growth is amortized over the appended bytes, not the prefix.
            charge(fuel, 4 + rhs.len() / 8)?;
            // Account for the operand and binary op skipped by fusion.
            devices.charge_cpu(2 + super::strings::concat_cycles(len));
            bytes.data.extend_from_slice(&rhs);
            return Ok(4);
        }
        if self.stack.len() <= 65534
            && self.marks.len() < 256
            && let Value::Num(rhs) = *local_at(objects, self, b)?
        {
            let lhs = local_at(objects, self, a)?;
            match (tail, lhs) {
                ([_, _, _, Op::Bind(names), ..], Value::Table(id)) => {
                    let id = *id;
                    if let Some(Object::Table(table)) = objects.get(id)
                        && let Some(item) = table.numeric_item(rhs)
                    {
                        charge(fuel, 4 + 4)?;
                        self.bind_one(handles.reserve(), &names[0], item.clone());
                        return Ok(4);
                    }
                }
                ([_, Op::WithLocal(_, kind), ..], slot @ Value::Num(_)) => {
                    if let Some(v) = kind.evaluate(slot.number(), rhs) {
                        charge(fuel, 4)?;
                        *slot = v;
                        return Ok(4);
                    }
                }
                _ => (),
            }
        }
        self.mark_local(a, objects, fuel)?;
        Ok(1)
    }

    #[inline]
    fn mark_expression(
        &mut self,
        depth: usize,
        tail: &[Op],
        objects: &mut [Object],
        fuel: &mut usize,
    ) -> Answer<usize> {
        let skip = self.expression(depth, tail, objects, fuel)?;
        if skip != 0 {
            return Ok(skip);
        }
        self.mark_local(depth, objects, fuel)?;
        Ok(1)
    }
    // Keep a numeric prefix of a marked expression in a register. Stop at
    // the first unsupported operand so dispatch can resume at its original
    // PC, including when guest arithmetic invokes a yielding metamethod.
    #[inline(never)]
    fn expression(
        &mut self,
        depth: usize,
        tail: &[Op],
        objects: &mut [Object],
        fuel: &mut usize,
    ) -> Answer<usize> {
        if self.stack.len() > 65533 || self.marks.len() >= 256 {
            return Ok(0);
        }
        let Value::Num(mut acc) = *local_at(objects, self, depth)? else {
            return Ok(0);
        };
        let mut i = 1;
        loop {
            let (kind, rhs, skip) = match &tail[i..] {
                [
                    Op::Push(Value::Num(n)),
                    Op::WithLocal(b, inner),
                    _,
                    Op::Binary(k, _),
                    ..,
                ] => {
                    let Value::Num(m) = *local_at(objects, self, *b)? else {
                        break;
                    };
                    let Some(Value::Num(rhs)) = inner.evaluate(*n, m) else {
                        break;
                    };
                    (*k, rhs, 4)
                }
                [Op::WithLocal(b, k), _, ..] => {
                    let Value::Num(n) = *local_at(objects, self, *b)? else {
                        break;
                    };
                    (*k, n, 2)
                }
                [
                    Op::LocalPair(a, b, Arithmetic::Mul),
                    _,
                    _,
                    Op::Binary(k, _),
                    ..,
                ] => {
                    let Value::Num(x) = *local_at(objects, self, *a)? else {
                        break;
                    };
                    let Value::Num(y) = *local_at(objects, self, *b)? else {
                        break;
                    };
                    (*k, fixed::multiply(x, y), 4)
                }
                _ => break,
            };
            let Some(Value::Num(result)) = kind.evaluate(acc, rhs) else {
                break;
            };
            acc = result;
            i += skip;
        }
        if i == 1 {
            return Ok(0);
        }
        charge(fuel, i)?;
        self.mark()?;
        self.stack.push(Value::Num(acc));
        Ok(i)
    }
    // If the iterator state is still frame-local, advance a two-variable
    // native next loop without transferring control back to the VM. Captured
    // state and other iterators use the ordinary IterCall path.
    #[inline]
    fn pairs(
        &mut self,
        ops: &[Op],
        pc: usize,
        objects: &[Object],
        fuel: &mut usize,
        handles: &mut Handles,
    ) -> Answer<Option<usize>> {
        let [.., iter, state, key] = self.locals.as_mut_slice() else {
            return Ok(None);
        };
        let Value::Native(name) = &iter.value else {
            return Ok(None);
        };
        let Value::Table(id) = state.value else {
            return Ok(None);
        };
        if name.as_str() != "next" || self.stack.len() > 65533 || self.marks.len() > 254 {
            return Ok(None);
        }
        let Some(Op::IterNext(names, to)) = ops.get(pc + 5) else {
            return Ok(None);
        };
        let [a, b] = names.as_slice() else {
            return Ok(None);
        };
        let Some(Object::Table(t)) = objects.get(id) else {
            return Ok(None);
        };
        // Five instructions through Call, two arguments, next, and IterNext.
        charge(fuel, 9 + key.value.bytes_len() / 16)?;
        let Some((k, v)) = t.next(&key.value) else {
            return Ok(Some(*to));
        };
        charge(fuel, 8)?;
        let key_id = handles.reserve();
        let value_id = handles.reserve();
        // Reservations are monotonic until collection. Check the higher
        // handle before advancing the key or installing either binding.
        if value_id >= 131072 {
            return Err("guest heap limit".into());
        }
        key.value = k.clone();
        self.bind_one(key_id, a, k);
        self.bind_one(value_id, b, v);
        Ok(Some(pc + 6))
    }
    #[inline]
    pub(super) fn dispatch<'a>(
        &mut self,
        function: &'a super::compiler::Function,
        objects: &mut [Object],
        budget: &mut usize,
        devices: &mut impl Devices,
        handles: &mut Handles,
    ) -> Answer<&'a Op> {
        let ops = &function.ops;
        let mut remaining = *budget;
        let fuel = &mut remaining;
        if self.scopes.len() > 256 || self.marks.len() > 256 {
            return Err("guest stack limit".into());
        }
        let mut pc = self.pc;
        let pending = loop {
            let op = function.fetch(pc, devices)?;
            if self.stack.len() > 65536 {
                return Err("guest stack limit".into());
            }
            charge(fuel, 1)?;
            pc += 1;
            match op {
                Op::Push(v) => {
                    if let Value::Bytes(bytes) = v {
                        charge(fuel, bytes.len() / 16)?;
                    }
                    self.stack.push(v.clone());
                }
                Op::LocalNumber(a, _, kind) | Op::LocalPair(a, _, kind) => {
                    pc += self.local_arithmetic(objects, *a, op, *kind, fuel)?
                }
                Op::FieldOperand(a, b) => {
                    pc += self.field_operand(*a, *b, objects, &ops[pc..], fuel)?
                }
                Op::LocalField(depth) => {
                    pc += self.local_field(*depth, objects, &ops[pc..], fuel)?
                }
                Op::WithNumber(n, kind) => pc += self.combine(*kind, *n, fuel)?,
                Op::WithLocal(depth, _) | Op::LoadLocal(depth) => {
                    pc += self.load_local(*depth, op, objects, fuel)?
                }
                Op::StoreLocal(depth) => *local_at(objects, self, *depth)? = self.single()?,
                Op::LoadGlobal(key) => {
                    if !self.load_global(key, objects, fuel, ops, &mut pc)? {
                        break op;
                    }
                }
                Op::Append(start) => self.append(*start, objects, fuel)?,
                Op::Field | Op::Assign(_) if self.write_field(op, objects, fuel)? => (),
                Op::ReadTarget | Op::ReadField(..) | Op::LocalIndex | Op::Index(None) => {
                    if !self.fast_index(op, objects, fuel, &mut pc)? {
                        break op;
                    }
                }
                Op::Unary(symbol) if symbol == "-" => {
                    let Some(Value::Num(n)) = self.stack.last_mut() else {
                        break op;
                    };
                    *n = n.wrapping_neg();
                }
                Op::Binary(kind, _) => {
                    if !self.try_binary(*kind) {
                        break op;
                    }
                }
                Op::Call(results) => {
                    if !self.direct(objects, *results, fuel, devices)? {
                        break op;
                    }
                }
                Op::Bind(names) => {
                    self.bind_list(names, handles, fuel)?;
                    if handles.full() {
                        break &Op::Collect;
                    }
                }
                Op::IterCall => {
                    let Some(next) = self.pairs(ops, pc, objects, fuel, handles)? else {
                        break op;
                    };
                    pc = next;
                    if handles.full() {
                        break &Op::Collect;
                    }
                }
                Op::ForNext(name, to) => {
                    if !self.for_next(objects, name, handles, fuel)? {
                        pc = *to;
                    }
                    if handles.full() {
                        break &Op::Collect;
                    }
                }
                Op::EmptyScope | Op::Exit(..) | Op::Jump(..) | Op::Branch(_) => {
                    pc = self.control(ops, op, fuel, pc, objects, handles)?;
                    if handles.full() {
                        break &Op::Collect;
                    }
                }
                Op::LocalKey(depth) => {
                    pc += self.local_key(objects, *depth, &ops[pc..], fuel)?;
                }
                Op::AssignLocal(a, b) => {
                    pc +=
                        self.assign_local((*a, *b), &ops[pc..], objects, fuel, handles, devices)?;
                    if handles.full() {
                        break &Op::Collect;
                    }
                }
                Op::MarkLocal(depth) => {
                    self.mark_local(*depth, objects, fuel)?;
                    pc += 1;
                }
                Op::MarkExpression(a) => {
                    pc += self.mark_expression(*a, &ops[pc..], objects, fuel)?
                }
                Op::Enter => self.enter()?,
                Op::Leave => self.leave()?,
                Op::Mark => self.mark()?,
                Op::Short(truth, to) => pc = self.short(*truth, *to, pc, fuel)?,
                _ => break op,
            }
        };
        *budget = remaining;
        self.pc = pc;
        Ok(pending)
    }
}
