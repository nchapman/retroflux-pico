//! Stable handles keep closures and cyclic tables intact across snapshots.
use super::{Answer, Frame, Id, Thread, Value, Vm};
use serde::{Deserialize, Serialize};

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
    fn get(&self, key: &Value) -> Option<&Value> {
        if let Some(i) = array_index(key) {
            return self.array.get(i).filter(|v| **v != Value::Nil);
        }
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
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
        } else if let Some(i) = self.fields.iter().position(|(k, _)| *k == key) {
            if value == Value::Nil {
                self.fields.remove(i);
            } else {
                self.fields[i].1 = value;
            }
        } else if value != Value::Nil {
            self.fields.push((key, value));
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
            self.fields
                .iter()
                .position(|(k, _)| k == key)
                .map_or(self.fields.len(), |i| i + 1)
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
            if self.data(id)?.get(&k).is_some() {
                break;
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
        self.frame()?.accept(results, vec![v]);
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
    pub(super) fn bind(&mut self, names: &[String], values: Vec<Value>) -> Answer<()> {
        let mut values = values.into_iter();
        for name in names {
            let parent = self.frame()?.env;
            let id = self.alloc(Object::Local(
                name.clone(),
                values.next().unwrap_or_default(),
                parent,
            ))?;
            self.frame()?.env = Some(id);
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
