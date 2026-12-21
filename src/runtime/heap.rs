//! Stable handles keep closures and cyclic tables intact across snapshots.
use super::{Answer, Frame, Id, Thread, Value, Vm, compiler::Global};
use super::{Name, PendingWrite, handles::Handles};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

#[derive(Serialize, Deserialize)]
pub(super) enum Object {
    Free,
    // Name, value, parent, and a derived ancestor hint. The parent keeps
    // every ancestor live, so the hint is neither traced nor serialized.
    Local(Name, Value, Option<Id>, #[serde(skip)] Option<Id>),
    Closure(usize, Option<Id>),
    Table(Table),
    Thread(Thread),
}
#[derive(Serialize, Deserialize, Default)]
pub(super) struct Table {
    array: Vec<Value>,
    fields: Vec<(Value, Value)>,
    // next(t, key) may resume after removing key, even across a yield.
    // These are weak cursor identities, not references to live guest objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<(Value, usize)>,
    // Keep iteration and snapshot order independent of the lookup index.
    // Store positions, not cloned keys or references into a movable Vec.
    #[serde(skip)]
    sorted: OnceCell<Vec<usize>>,
    meta: Option<Id>,
}
impl Object {
    pub fn empty_table() -> Self {
        Self::Table(Table::default())
    }
}
fn array_index(k: &Value) -> Option<usize> {
    match k {
        Value::Num(n) if *n > 0 && *n & 65535 == 0 => Some((*n as usize >> 16) - 1),
        _ => None,
    }
}
const LINEAR_FIELDS: usize = 32;

impl Table {
    fn position(&self, key: &Value) -> Option<usize> {
        if self.fields.len() < LINEAR_FIELDS {
            if let Value::Bytes(s) = key {
                return self
                    .fields
                    .iter()
                    .position(|(k, _)| matches!(k,Value::Bytes(other) if s==other));
            }
            return self.fields.iter().position(|(k, _)| k == key);
        }
        let sorted = self.sorted.get_or_init(|| {
            let mut order: Vec<_> = (0..self.fields.len()).collect();
            order.sort_unstable_by(|&a, &b| self.fields[a].0.cmp(&self.fields[b].0));
            order
        });
        let pos = sorted
            .binary_search_by(|&i| self.fields[i].0.cmp(key))
            .ok()?;
        Some(sorted[pos])
    }

    fn insert(&mut self, key: Value, value: Value) {
        // Adding new fields invalidates an in-progress traversal.
        self.removed.clear();
        if let Some(sorted) = self.sorted.get_mut() {
            let at = sorted.partition_point(|&i| self.fields[i].0 < key);
            sorted.insert(at, self.fields.len());
        }
        self.fields.push((key, value));
    }

    fn replace(&mut self, i: usize, value: Value) {
        if value == Value::Nil {
            self.sorted.take();
            let (key, _) = self.fields.remove(i);
            if self.fields.is_empty() {
                self.removed.clear();
                return;
            }
            for (_, cursor) in &mut self.removed {
                if *cursor > i {
                    *cursor -= 1;
                }
            }
            if i < self.fields.len() {
                self.removed.push((key, i));
            }
        } else {
            self.fields[i].1 = value;
        }
    }

    #[inline(always)]
    pub(super) fn cached(&self, global: &Global) -> Option<&Value> {
        // Fused dispatch charges different cycles than generic lookup. A
        // cold slot after load must choose the same path as a warm rewind.
        let slot = self.global_slot(global)?;
        Some(&self.fields[slot].1)
    }
    #[inline]
    fn global_slot(&self, global: &Global) -> Option<usize> {
        let slot = global.slot.get();
        if let Some((Value::Bytes(key), _)) = self.fields.get(slot)
            && let Value::Bytes(name) = &global.key
            && key == name
        {
            return Some(slot);
        }
        let found = self.position(&global.key)?;
        global.slot.set(found);
        Some(found)
    }

    #[inline]
    pub(super) fn has_metatable(&self) -> bool {
        self.meta.is_some()
    }
    pub(super) fn empty_sequence(&self) -> bool {
        self.array.is_empty() && self.meta.is_none()
    }
    pub(super) fn numeric_item(&self, bits: i32) -> Option<&Value> {
        self.array_item(bits).or_else(|| self.numeric_miss(bits))
    }
    #[inline]
    fn array_item(&self, bits: i32) -> Option<&Value> {
        if bits > 0 && bits & 65535 == 0 {
            self.array
                .get((bits >> 16) as usize - 1)
                .filter(|v| !matches!(v, Value::Nil))
        } else {
            None
        }
    }
    #[inline(never)]
    fn numeric_miss(&self, bits: i32) -> Option<&Value> {
        if (bits <= 0 || bits & 65535 != 0)
            && let Some(i) = self.position(&Value::Num(bits))
        {
            return Some(&self.fields[i].1);
        }
        if self.meta.is_none() {
            Some(&Value::Nil)
        } else {
            None
        }
    }
    pub(super) fn get(&self, key: &Value) -> Option<&Value> {
        if let Some(i) = array_index(key) {
            return self.array.get(i).filter(|v| **v != Value::Nil);
        }
        self.position(key).map(|i| &self.fields[i].1)
    }
    #[inline]
    pub(super) fn write(&mut self, key: Value, value: Value, fuel: &mut usize) -> Answer<()> {
        if matches!(key, Value::Nil) {
            return Err("nil table key".into());
        }
        let cost = array_index(&key).map_or(self.fields.len() / 8, |i| {
            (i + 1).saturating_sub(self.array.len())
        });
        *fuel = fuel
            .checked_sub(cost + 1)
            .ok_or("guest instruction budget exceeded")?;
        self.put(key, value);
        Ok(())
    }
    pub(super) fn push_item(&mut self, v: Value, fuel: &mut usize) -> Answer<()> {
        self.write(Value::int(self.array.len() as i32 + 1), v, fuel)
    }
    fn put(&mut self, key: Value, value: Value) {
        if let Some(i) = array_index(&key) {
            if i >= self.array.len() {
                if value == Value::Nil {
                    return;
                }
                if i == self.array.len() {
                    self.array.push(value);
                    return;
                }
                self.array.resize(i + 1, Value::Nil);
            }
            self.array[i] = value;
            while self.array.last() == Some(&Value::Nil) {
                self.array.pop();
            }
        } else if let Some(i) = self.position(&key) {
            self.replace(i, value);
        } else if value != Value::Nil {
            self.insert(key, value);
        }
    }
    pub fn next(&self, key: &Value) -> Option<(Value, Value)> {
        let first = if *key == Value::Nil {
            Some(0)
        } else {
            array_index(key).map(|i| i + 1)
        };
        if let Some(start) = first {
            for (i, v) in self.array.iter().enumerate().skip(start) {
                if *v != Value::Nil {
                    return Some((Value::int(i as i32 + 1), v.clone()));
                }
            }
        }
        let field = if first.is_some() {
            0
        } else if let Some(i) = self.position(key) {
            i + 1
        } else {
            self.removed.iter().rev().find(|(k, _)| k == key)?.1
        };
        self.fields.get(field).cloned()
    }
}
fn install(objects: &mut Vec<Object>, id: Id, value: Object) {
    #[cfg(feature = "profile")]
    crate::profile::Counter::HeapObjects.add(1);
    if id >= objects.len() {
        objects.resize_with(id, || Object::Free);
        objects.push(value);
    } else {
        objects[id] = value;
    }
}

impl Frame {
    #[inline(always)]
    pub(super) fn bind_one(&mut self, id: Id, name: &Name, value: Value) {
        self.locals.push(super::Binding {
            id,
            name: name.clone(),
            value,
            parent: self.env,
        });
        self.env = Some(id);
    }
    pub(super) fn materialize(&mut self, objects: &mut Vec<Object>, handles: &mut Handles) {
        for binding in self.locals.drain(..) {
            handles.mark(binding.id);
            install(
                objects,
                binding.id,
                Object::Local(binding.name, binding.value, binding.parent, None),
            );
        }
    }
}
impl Vm {
    // Reserve the same handles as heap allocation, even when an uncaptured
    // local never needs a heap object. Guest tostring observes handle order.
    #[inline]
    fn reserve(&mut self) -> Answer<Id> {
        self.spend(4)?;
        let id = self.free.reserve();
        if id >= 131072 {
            return Err("guest heap limit".into());
        }
        Ok(id)
    }
    pub(super) fn alloc(&mut self, o: Object) -> Answer<Id> {
        let id = self.reserve()?;
        self.free.mark(id);
        install(&mut self.objects, id, o);
        Ok(id)
    }
    pub(super) fn capture(&mut self) -> Answer<()> {
        self.frames
            .last_mut()
            .ok_or("missing call frame")?
            .materialize(&mut self.objects, &mut self.free);
        Ok(())
    }
    pub(super) fn table(&mut self) -> Answer<Value> {
        self.alloc(Object::empty_table()).map(Value::Table)
    }
    pub(super) fn data(&self, id: Id) -> Answer<&Table> {
        match self.objects.get(id) {
            Some(Object::Table(t)) => Ok(t),
            _ => Err("expected table".into()),
        }
    }
    // Inline the built-in all iterator only when array reads cannot invoke
    // guest code. Its upvalues remain ordinary mutable locals so a saved or
    // suspended iterator can always switch back to the guest implementation.
    pub(super) fn advance_all(&mut self, env: Id) -> Answer<Option<Value>> {
        let Some(Object::Local(_, last, Some(index), _)) = self.objects.get(env) else {
            return Ok(None);
        };
        let index = *index;
        let Some(Object::Local(_, Value::Num(n), Some(items), _)) = self.objects.get(index) else {
            return Ok(None);
        };
        let Some(Object::Local(_, Value::Table(id), _, _)) = self.objects.get(*items) else {
            return Ok(None);
        };
        let table = self.data(*id)?;
        if table.meta.is_some() || table.array.len() >= 32767 || *n < 0 || *n & 65535 != 0 {
            return Ok(None);
        }
        let mut pos = (*n >> 16) as usize;
        // Charge the same paths as HELPERS: initial checks and increment,
        // optional equality check, hole scans, final bounds check and return.
        let mut cost = 18;
        if pos != 0 {
            if pos >= 32767 {
                return Ok(None);
            }
            cost += 5 + last.bytes_len() / 16;
            if table.array.get(pos - 1).unwrap_or(&Value::Nil) != last {
                pos -= 1;
                cost -= 6;
            }
        }
        while matches!(table.array.get(pos), Some(Value::Nil)) {
            pos += 1;
            cost += 19;
        }
        let value = table.array.get(pos).cloned().unwrap_or_default();
        cost += if pos < table.array.len() { 11 } else { 6 };
        self.spend(cost + 8 + value.bytes_len() / 16)?;
        if let Object::Local(_, slot, _, _) = &mut self.objects[index] {
            *slot = Value::int(pos as i32 + 1);
        }
        if let Object::Local(_, slot, _, _) = &mut self.objects[env] {
            *slot = value.clone();
        }
        Ok(Some(value))
    }

    pub(super) fn length(&self, v: &Value) -> Answer<usize> {
        match v {
            Value::Table(id) => Ok(self.data(*id)?.array.len()),
            Value::Bytes(s) => Ok(s.len()),
            _ => Err("expected sequence".into()),
        }
    }
    pub(super) fn meta(&self, id: Id, key: &str) -> Answer<Value> {
        if let Some(m) = self.data(id)?.meta {
            let table = self.data(m)?;
            if table.fields.len() < LINEAR_FIELDS {
                return Ok(table
                    .fields
                    .iter()
                    .find_map(|(k, v)| match k {
                        Value::Bytes(s) if s.data == key.as_bytes() => Some(v.clone()),
                        _ => None,
                    })
                    .unwrap_or_default());
            }
            return Ok(table.get(&Value::name(key)).cloned().unwrap_or_default());
        }
        Ok(Value::Nil)
    }
    pub(super) fn metatable(&mut self, v: &Value, new: Option<&Value>) -> Answer<Value> {
        let Value::Table(id) = v else {
            return Ok(Value::Nil);
        };
        let Some(Object::Table(t)) = self.objects.get_mut(*id) else {
            return Err("invalid table".into());
        };
        if let Some(new) = new {
            t.meta = match new {
                Value::Table(m) => Some(*m),
                Value::Nil => None,
                _ => return Err("invalid metatable".into()),
            };
            Ok(v.clone())
        } else {
            Ok(t.meta.map(Value::Table).unwrap_or_default())
        }
    }
    pub(super) fn get(&self, t: &Value, k: &Value) -> Answer<Value> {
        let mut table = t.clone();
        for _ in 0..64 {
            match table {
                Value::Table(id) => {
                    if let Some(value) = self.data(id)?.get(k) {
                        return Ok(value.clone());
                    }
                    if let Value::Table(m) = self.meta(id, "__index")? {
                        table = Value::Table(m);
                    } else {
                        return Ok(Value::Nil);
                    }
                }
                Value::Bytes(ref s) => {
                    let i = k.number() >> 16;
                    let at = if i < 0 { s.len() as i32 + i } else { i - 1 };
                    return Ok(s
                        .get(at as usize)
                        .map_or(Value::Nil, |&b| Value::string(vec![b])));
                }
                _ => return Err("attempt to index non-table".into()),
            }
        }
        Err("cyclic __index".into())
    }
    // Only name resolution through a local _ENV consults the cart globals
    // for missing bindings. Ordinary table indexing does not.
    pub(super) fn lookup(&self, t: &Value, k: &Value) -> Answer<Value> {
        let value = self.get(t, k)?;
        if value == Value::Nil
            && matches!(t,Value::Table(id) if *id!=0)
            && matches!(k, Value::Bytes(_))
        {
            return self.get(&Value::Table(0), k);
        }
        Ok(value)
    }
    pub(super) fn raw(&self, id: Id, key: &Value) -> Answer<Value> {
        Ok(self.data(id)?.get(key).cloned().unwrap_or_default())
    }
    pub(super) fn index(
        &mut self,
        program: &super::Program,
        t: Value,
        k: Value,
        method: bool,
    ) -> Answer<()> {
        let results = if method {
            self.push(t.clone())?;
            super::Results::Method
        } else {
            super::Results::One
        };
        if let Value::Table(id) = t {
            if let Some(v) = self.data(id)?.get(&k) {
                let v = v.clone();
                self.frame()?.accept_index(method, v);
                return Ok(());
            }
            return self.index_miss(program, id, k, results);
        }
        let v = self.get(&t, &k)?;
        self.frame()?.accept_index(method, v);
        Ok(())
    }
    // Inline only a two-argument __index returning receiver.field[key].
    // Either lookup may still require guest code; in that case start the
    // ordinary call with both original arguments and no fuel spent here.
    fn delegated_index(
        &mut self,
        program: &super::Program,
        f: Id,
        id: Id,
        key: &Value,
    ) -> Answer<Option<Value>> {
        use super::Op;
        let Some(Object::Closure(code, _)) = self.objects.get(f) else {
            return Ok(None);
        };
        let Some(function) = program.0.get(*code) else {
            return Ok(None);
        };
        let [
            Op::Mark,
            Op::LocalField(1),
            Op::ReadField(field),
            _,
            Op::LoadLocal(0),
            Op::Index(None),
            Op::Return,
            ..,
        ] = function.ops.as_slice()
        else {
            return Ok(None);
        };
        if function.params.len() != 2
            || self.frames.len() >= super::MAX_FRAMES
            || !self.free.room_for(2)
        {
            return Ok(None);
        }
        let source = self.data(id)?;
        let Some(Value::Table(target)) = source.global_slot(field).map(|i| &source.fields[i].1)
        else {
            return Ok(None);
        };
        let table = self.data(*target)?;
        let value = match table.get(key) {
            Some(v) => v.clone(),
            None if table.meta.is_none() => Value::Nil,
            None => return Ok(None),
        };
        // Two parameter bindings, seven instructions and both string loads.
        self.spend(2 * 4 + 7 + field.key.bytes_len() / 16 + key.bytes_len() / 16)?;
        self.free.reserve();
        self.free.reserve();
        Ok(Some(value))
    }
    // The first raw lookup already missed. Follow each __index edge once,
    // preserving the receiver of a method call across a yielding metamethod.
    fn index_miss(
        &mut self,
        program: &super::Program,
        mut id: Id,
        k: Value,
        results: super::Results,
    ) -> Answer<()> {
        let method = matches!(results, super::Results::Method);
        for depth in 0..64 {
            if depth != 0
                && let Some(v) = self.data(id)?.get(&k)
            {
                let v = v.clone();
                self.frame()?.accept_index(method, v);
                return Ok(());
            }
            match self.meta(id, "__index")? {
                Value::Function(f) => {
                    if let Some(v) = self.delegated_index(program, f, id, &k)? {
                        self.frame()?.accept_index(method, v);
                        return Ok(());
                    }
                    return self.invoke_args(program, f, &mut [Value::Table(id), k], results);
                }
                Value::Table(next) => id = next,
                _ => {
                    self.frame()?.accept_index(method, Value::Nil);
                    return Ok(());
                }
            }
        }
        Err("cyclic __index".into())
    }
    pub(super) fn operator(&self, op: &str, a: &Value, b: &Value) -> Answer<Option<Id>> {
        let name = match op {
            "+" => "__add",
            "-" => "__sub",
            "*" => "__mul",
            "/" => "__div",
            "%" => "__mod",
            "^" => "__pow",
            ".." => "__concat",
            _ => return Ok(None),
        };
        for v in [a, b] {
            if let Value::Table(id) = v
                && let Value::Function(f) = self.meta(*id, name)?
            {
                return Ok(Some(f));
            }
        }
        Ok(None)
    }
    // Assignment follows __newindex only for absent keys. Keep set() raw
    // for rawset, constructors and library operations.
    pub(super) fn new_index(&mut self, mut t: Value, k: Value, v: Value) -> Answer<PendingWrite> {
        for _ in 0..64 {
            let Value::Table(id) = t else {
                return Err("assignment to non-table".into());
            };
            let table = self.data(id)?;
            if table.meta.is_some() && table.get(&k).is_none() {
                match self.meta(id, "__newindex")? {
                    f @ (Value::Function(_) | Value::Native(_)) => return Ok(Some((f, [t, k, v]))),
                    Value::Table(next) => {
                        t = Value::Table(next);
                        continue;
                    }
                    Value::Nil => (),
                    _ => return Err("invalid __newindex".into()),
                }
            }
            self.set(&t, k, v)?;
            return Ok(None);
        }
        Err("cyclic __newindex".into())
    }
    pub(super) fn set(&mut self, t: &Value, k: Value, v: Value) -> Answer<()> {
        let Value::Table(id) = t else {
            return Err("assignment to non-table".into());
        };
        let Some(Object::Table(table)) = self.objects.get_mut(*id) else {
            return Err("invalid table".into());
        };
        table.write(k, v, &mut self.fuel)
    }
    #[inline(always)]
    pub(super) fn bind_one(&mut self, name: &Name, value: Value) -> Answer<()> {
        let id = self.reserve()?;
        self.frame()?.bind_one(id, name, value);
        Ok(())
    }
    pub(super) fn bind(
        &mut self,
        names: &[Name],
        values: impl IntoIterator<Item = Value>,
    ) -> Answer<()> {
        let mut values = values.into_iter();
        for name in names {
            self.bind_one(name, values.next().unwrap_or_default())?;
        }
        Ok(())
    }
    pub(super) fn local(&mut self, name: &str) -> Answer<Option<Id>> {
        self.capture()?;
        let mut env = self.frames.last().and_then(|f| f.env);
        for _ in 0..1024 {
            let Some(id) = env else {
                return Ok(None);
            };
            let Some(Object::Local(n, _, parent, _)) = self.objects.get(id) else {
                return Err("invalid local reference".into());
            };
            if name == &**n {
                return Ok(Some(id));
            }
            env = *parent;
        }
        Err("excessive local bindings".into())
    }
    fn environment(&mut self) -> Answer<Value> {
        if let Some(id) = self.local("_ENV")?
            && let Object::Local(_, v, _, _) = &self.objects[id]
        {
            return Ok(v.clone());
        }
        Ok(Value::Table(0))
    }
    pub(super) fn read_field(&mut self, program: &super::Program, field: &Global) -> Answer<()> {
        let t = self.pop()?;
        if let Value::Table(id) = t {
            let table = self.data(id)?;
            let value = if let Some(i) = table.global_slot(field) {
                table.fields[i].1.clone()
            } else if table.meta.is_some() {
                return self.index_miss(program, id, field.key.clone(), super::Results::One);
            } else {
                Value::Nil
            };
            self.frame()?.stack.push(value);
            return Ok(());
        }
        self.index(program, t, field.key.clone(), false)
    }

    #[inline]
    pub(super) fn load_global(&self, global: &Global) -> Answer<Value> {
        let table = self.data(0)?;
        if let Some(i) = table.global_slot(global) {
            return Ok(table.fields[i].1.clone());
        }
        if table.meta.is_none() {
            return Ok(Value::Nil);
        }
        self.get(&Value::Table(0), &global.key)
    }

    pub(super) fn store_global(&mut self, global: &Global, value: Value) -> Answer<PendingWrite> {
        if self.data(0)?.meta.is_some() {
            return self.new_index(Value::Table(0), global.key.clone(), value);
        }
        let cost = self.data(0)?.fields.len() / 8 + 1;
        self.spend(cost)?;
        let Object::Table(table) = &mut self.objects[0] else {
            return Err("invalid globals".into());
        };
        if let Some(i) = table.global_slot(global) {
            table.replace(i, value);
        } else if value != Value::Nil {
            global.slot.set(table.fields.len());
            table.insert(global.key.clone(), value);
        }
        Ok(None)
    }

    pub(super) fn load(&mut self, name: &str) -> Answer<Value> {
        if let Some(id) = self.local(name)?
            && let Object::Local(_, v, _, _) = &self.objects[id]
        {
            return Ok(v.clone());
        }
        let env = self.environment()?;
        self.lookup(&env, &Value::name(name))
    }
    pub(super) fn store(&mut self, name: &str, v: Value) -> Answer<PendingWrite> {
        if let Some(id) = self.local(name)?
            && let Object::Local(_, slot, _, _) = &mut self.objects[id]
        {
            *slot = v;
            return Ok(None);
        }
        let env = self.environment()?;
        self.new_index(env, Value::name(name), v)
    }
    pub(super) fn collect(&mut self) -> Answer<()> {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Collections.add(1);
        for f in &mut self.frames {
            f.materialize(&mut self.objects, &mut self.free);
        }
        let mut seen = Handles::default();
        let mut pending = vec![0];
        let mut weak = Vec::new();
        trace_frames(&self.frames, &mut pending);
        pending.extend(self.resumes.iter().map(|r| r.0));
        let mut bytes = 0;
        while let Some(id) = pending.pop() {
            let object = self.objects.get(id).ok_or("dangling guest reference")?;
            if !seen.mark(id) {
                continue;
            }
            #[cfg(feature = "profile")]
            crate::profile::Counter::Visited.add(1);
            match object {
                Object::Local(_, v, parent, _) => {
                    bytes += trace(v, &mut pending);
                    pending.extend(parent);
                }
                Object::Closure(_, env) => pending.extend(env),
                Object::Table(t) => {
                    pending.extend(t.meta);
                    for v in &t.array {
                        bytes += trace(v, &mut pending);
                    }
                    if !t.removed.is_empty() {
                        weak.push(id);
                    }
                    for (key, _) in &t.removed {
                        bytes += 32 + key.bytes_len();
                    }
                    for (k, v) in &t.fields {
                        bytes += trace(k, &mut pending) + trace(v, &mut pending);
                    }
                }
                Object::Thread(Thread::Paused(frames, _)) => trace_frames(frames, &mut pending),
                Object::Thread(Thread::New(f)) => pending.push(*f),
                Object::Thread(_) => (),
                Object::Free => return Err("released guest reference".into()),
            }
            if bytes > 16 * 1024 * 1024 {
                return Err("guest data limit".into());
            }
        }
        // A recycled handle must never resume a previous object's traversal.
        for id in weak {
            if let Object::Table(t) = &mut self.objects[id] {
                t.removed.retain(|(key, _)| match key {
                    Value::Table(k) | Value::Function(k) | Value::Thread(k) => seen.contains(*k),
                    _ => true,
                });
            }
        }
        self.free.sweep(seen, &mut self.objects);
        Ok(())
    }
}
fn trace(v: &Value, queue: &mut Vec<Id>) -> usize {
    match v {
        Value::Table(id) | Value::Function(id) | Value::Thread(id) => queue.push(*id),
        Value::Bytes(s) => return 32 + s.len(),
        _ => (),
    };
    32
}
fn trace_frames(frames: &[Box<Frame>], queue: &mut Vec<Id>) {
    for f in frames {
        queue.extend(f.env);
        queue.extend(f.scopes.iter().flatten());
        for v in f.stack.iter().chain(&f.args) {
            trace(v, queue);
        }
    }
}
