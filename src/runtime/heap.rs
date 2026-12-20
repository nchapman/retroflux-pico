//! Stable handles keep closures and cyclic tables intact across snapshots.
use super::{Answer, Frame, Id, Thread, Value, Vm, compiler::Global};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

#[derive(Serialize, Deserialize)]
pub(super) enum Object {
    Free,
    Local(String, Value, Option<Id>),
    Closure(usize, Option<Id>),
    Table(Table),
    Thread(Thread),
}
#[derive(Serialize, Deserialize, Default)]
pub(super) struct Table {
    array: Vec<Value>,
    fields: Vec<(Value, Value)>,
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
impl Table {
    fn position(&self, key: &Value) -> Option<usize> {
        if self.fields.len() < 24 {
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
        if let Some(sorted) = self.sorted.get_mut() {
            let at = sorted.partition_point(|&i| self.fields[i].0 < key);
            sorted.insert(at, self.fields.len());
        }
        self.fields.push((key, value));
    }

    fn replace(&mut self, i: usize, value: Value) {
        if value == Value::Nil {
            self.sorted.take();
            self.fields.remove(i);
        } else {
            self.fields[i].1 = value;
        }
    }

    #[inline]
    fn global_slot(&self, global: &Global) -> Option<usize> {
        let slot = global.slot.get();
        if self
            .fields
            .get(slot)
            .is_some_and(|(key, _)| *key == global.key)
        {
            return Some(slot);
        }
        let found = self.position(&global.key)?;
        global.slot.set(found);
        Some(found)
    }

    fn get(&self, key: &Value) -> Option<&Value> {
        if let Some(i) = array_index(key) {
            return self.array.get(i).filter(|v| **v != Value::Nil);
        }
        self.position(key).map(|i| &self.fields[i].1)
    }
    fn put(&mut self, key: Value, value: Value) {
        if let Some(i) = array_index(&key) {
            if i >= self.array.len() {
                if value == Value::Nil {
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
    pub fn next(&self, key: &Value) -> Vec<Value> {
        let first = if *key == Value::Nil {
            Some(0)
        } else {
            array_index(key).map(|i| i + 1)
        };
        if let Some(start) = first {
            for (i, v) in self.array.iter().enumerate().skip(start) {
                if *v != Value::Nil {
                    return vec![Value::int(i as i32 + 1), v.clone()];
                }
            }
        }
        let field = if first.is_some() {
            0
        } else {
            self.position(key).map_or(self.fields.len(), |i| i + 1)
        };
        self.fields
            .get(field)
            .map_or_else(|| vec![Value::Nil], |(k, v)| vec![k.clone(), v.clone()])
    }
}
impl Vm {
    pub(super) fn alloc(&mut self, o: Object) -> Answer<Id> {
        self.spend(4)?;
        if let Some(id) = self.free.pop() {
            self.objects[id] = o;
            Ok(id)
        } else {
            if self.objects.len() >= 131072 {
                return Err("guest heap limit".into());
            }
            self.objects.push(o);
            Ok(self.objects.len() - 1)
        }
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
    pub(super) fn length(&self, v: &Value) -> Answer<usize> {
        match v {
            Value::Table(id) => Ok(self.data(*id)?.array.len()),
            Value::Bytes(s) => Ok(s.len()),
            _ => Err("expected sequence".into()),
        }
    }
    pub(super) fn meta(&self, id: Id, key: &str) -> Answer<Value> {
        if let Some(m) = self.data(id)?.meta {
            return Ok(self
                .data(m)?
                .get(&Value::name(key))
                .cloned()
                .unwrap_or_default());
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
                    return Ok(Value::Bytes(
                        s.get(at as usize).copied().into_iter().collect(),
                    ));
                }
                _ => return Err("attempt to index non-table".into()),
            }
        }
        Err("cyclic __index".into())
    }
    // z8lua OP_GETTABLE and OP_GETTABUP consult the cart sandbox for
    // missing string keys. Native raw operations never take this path.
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
        fallback: bool,
    ) -> Answer<()> {
        let results = if method {
            self.push(t.clone())?;
            super::Results::Method
        } else {
            super::Results::One
        };
        let mut object = t.clone();
        for _ in 0..64 {
            let Value::Table(id) = object else { break };
            if let Some(v) = self.data(id)?.get(&k) {
                let v = v.clone();
                self.frame()?.accept_index(method, v);
                return Ok(());
            }
            match self.meta(id, "__index")? {
                Value::Function(f) => return self.invoke(program, f, vec![object, k], results),
                next @ Value::Table(_) => object = next,
                _ => break,
            }
        }
        let v = if !fallback {
            self.get(&t, &k)?
        } else {
            self.lookup(&t, &k)?
        };
        self.frame()?.accept_index(method, v);
        Ok(())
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
    pub(super) fn set(&mut self, t: &Value, k: Value, v: Value) -> Answer<()> {
        let Value::Table(id) = t else {
            return Err("assignment to non-table".into());
        };
        if k == Value::Nil {
            return Err("nil table key".into());
        }
        let table = self.data(*id)?;
        let cost = array_index(&k).map_or(table.fields.len() / 8, |i| {
            (i + 1).saturating_sub(table.array.len())
        });
        self.spend(cost + 1)?;
        let Some(Object::Table(table)) = self.objects.get_mut(*id) else {
            return Err("invalid table".into());
        };
        table.put(k, v);
        Ok(())
    }
    pub(super) fn bind_one(&mut self, name: &str, value: Value) -> Answer<()> {
        let parent = self.frame()?.env;
        let id = self.alloc(Object::Local(name.to_owned(), value, parent))?;
        self.frame()?.env = Some(id);
        Ok(())
    }
    pub(super) fn bind(&mut self, names: &[String], values: Vec<Value>) -> Answer<()> {
        let mut values = values.into_iter();
        for name in names {
            self.bind_one(name, values.next().unwrap_or_default())?;
        }
        Ok(())
    }
    pub(super) fn local(&self, name: &str) -> Answer<Option<Id>> {
        let mut env = self.frames.last().and_then(|f| f.env);
        for _ in 0..1024 {
            let Some(id) = env else {
                return Ok(None);
            };
            let Some(Object::Local(n, _, parent)) = self.objects.get(id) else {
                return Err("invalid local reference".into());
            };
            if name == n {
                return Ok(Some(id));
            }
            env = *parent;
        }
        Err("excessive local bindings".into())
    }
    fn environment(&self) -> Answer<Value> {
        if let Some(id) = self.local("_ENV")?
            && let Object::Local(_, v, _) = &self.objects[id]
        {
            return Ok(v.clone());
        }
        Ok(Value::Table(0))
    }
    #[inline]
    pub(super) fn local_at(&self, depth: usize) -> Answer<Id> {
        let mut env = self.frames.last().and_then(|f| f.env);
        for _ in 0..depth {
            let Some(Object::Local(_, _, parent)) = env.and_then(|id| self.objects.get(id)) else {
                return Err("invalid binding depth".into());
            };
            env = *parent;
        }
        env.ok_or_else(|| "missing local".into())
    }

    pub(super) fn read_field(
        &mut self,
        program: &super::Program,
        field: &Global,
        fallback: bool,
    ) -> Answer<()> {
        let t = self.pop()?;
        if let Value::Table(id) = t {
            let table = self.data(id)?;
            let value = if let Some(i) = table.global_slot(field) {
                table.fields[i].1.clone()
            } else if table.meta.is_some() {
                return self.index(program, t, field.key.clone(), false, fallback);
            } else if fallback && id != 0 {
                self.load_global(field)?
            } else {
                Value::Nil
            };
            self.frame()?.stack.push(value);
            return Ok(());
        }
        self.index(program, t, field.key.clone(), false, fallback)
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

    pub(super) fn store_global(&mut self, global: &Global, value: Value) -> Answer<()> {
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
        Ok(())
    }

    pub(super) fn load(&self, name: &str) -> Answer<Value> {
        if let Some(id) = self.local(name)?
            && let Object::Local(_, v, _) = &self.objects[id]
        {
            return Ok(v.clone());
        }
        let env = self.environment()?;
        self.lookup(&env, &Value::name(name))
    }
    pub(super) fn store(&mut self, name: &str, v: Value) -> Answer<()> {
        if let Some(id) = self.local(name)?
            && let Object::Local(_, slot, _) = &mut self.objects[id]
        {
            *slot = v;
            return Ok(());
        }
        self.set(&self.environment()?, Value::name(name), v)
    }
    pub(super) fn collect(&mut self) -> Answer<()> {
        let mut seen = vec![false; self.objects.len()];
        let mut pending = vec![0];
        trace_frames(&self.frames, &mut pending);
        pending.extend(self.resumes.iter().map(|r| r.0));
        let mut bytes = 0;
        while let Some(id) = pending.pop() {
            let mark = seen.get_mut(id).ok_or("dangling guest reference")?;
            if *mark {
                continue;
            }
            *mark = true;
            match &self.objects[id] {
                Object::Local(_, v, parent) => {
                    bytes += trace(v, &mut pending);
                    pending.extend(parent);
                }
                Object::Closure(_, env) => pending.extend(env),
                Object::Table(t) => {
                    pending.extend(t.meta);
                    for v in &t.array {
                        bytes += trace(v, &mut pending);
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
        self.free.clear();
        for (id, live) in seen.into_iter().enumerate().rev() {
            if !live {
                if id + 1 == self.objects.len() {
                    self.objects.pop();
                } else {
                    self.objects[id] = Object::Free;
                    self.free.push(id);
                }
            }
        }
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
fn trace_frames(frames: &[Frame], queue: &mut Vec<Id>) {
    for f in frames {
        queue.extend(f.env);
        queue.extend(f.scopes.iter().flatten());
        for v in f.stack.iter().chain(&f.args) {
            trace(v, queue);
        }
    }
}
