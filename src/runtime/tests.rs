use super::{Answer, Devices, Op, Program, Value, Vm};

#[derive(Default)]
struct Output(Vec<Vec<Value>>);

impl Devices for Output {
    fn call(&mut self, name: &str, args: &[Value]) -> Answer<Vec<Value>> {
        assert_eq!(name, "printh");
        self.0.push(args.to_vec());
        Ok(vec![])
    }

    fn sample(&mut self, _: super::Poll) {}

    fn random(&mut self, _: i32) -> i32 {
        unreachable!()
    }

    fn sample_graphics(&self, _: &str, _: i32, _: i32) -> i32 {
        unreachable!()
    }
}

fn run(program: &Program) -> (Vec<Vec<Value>>, usize) {
    let mut vm = Vm::new();
    vm.install().unwrap();
    let mut output = Output::default();
    vm.run(program, &mut output).unwrap();
    (output.0, vm.fuel)
}

#[test]
fn cached_field_reads_recheck_the_key_after_a_slot_moves() {
    let program = Program::compile(
        br#"
        local function read(t) return t.abcdefghx end
        local t={abcdefghx=1,abcdefghy=2}
        printh(read(t))
        t.abcdefghx=nil
        printh(read(t))
        t.abcdefghx=3
        printh(read(t))
        printh(read({abcdefghx=4,[false]=5}))
        "#,
    )
    .unwrap();
    assert_eq!(
        run(&program).0,
        [Value::int(1), Value::Nil, Value::int(3), Value::int(4)].map(|v| vec![v])
    );
}

#[test]
fn rawlen_counts_bytes_and_ignores_table_fallbacks() {
    let program = Program::compile(
        br#"local a=setmetatable({5,false,9},{__len=function() return 42 end})
        printh(rawlen(a),rawlen("abc"))"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [vec![Value::int(3), Value::int(3)]]);
}

fn check_all(source: &[u8], expected: &[Value]) {
    let mut program = Program::compile(source).unwrap();
    let (actual, fuel) = run(&program);
    let iterator = program.0.iter_mut().find(|f| f.all_iterator).unwrap();
    iterator.all_iterator = false;
    let (ordinary, ordinary_fuel) = run(&program);
    assert_eq!(
        ordinary,
        expected
            .iter()
            .cloned()
            .map(|v| vec![v])
            .collect::<Vec<_>>()
    );
    assert_eq!(actual, ordinary);
    assert_eq!(fuel, ordinary_fuel);
}

#[test]
fn callback_waits_match_collecting_after_every_yield() {
    let program = Program::compile(
        br#"
        local n,items=0,{}
        function _draw()
            n+=1
            items[1]={n}
            if n==2 then flip() end
            if n==3 then _update60=function() items[1]=nil _update60=nil end end
            printh(n,tostr(items[1]))
        end
    "#,
    )
    .unwrap();
    let mut normal = Vm::new();
    let mut reference = Vm::new();
    normal.install().unwrap();
    reference.install().unwrap();
    let mut actual = Output::default();
    let mut expected = Output::default();
    for step in 1..=12 {
        normal.run(&program, &mut actual).unwrap();
        reference.run(&program, &mut expected).unwrap();
        reference.collect().unwrap();
        assert_eq!(actual.0, expected.0);
        assert_eq!(normal.fuel, reference.fuel);
        let state = serde_json::to_vec(&normal).unwrap();
        assert!(
            state == serde_json::to_vec(&reference).unwrap(),
            "step {step}"
        );
        normal = serde_json::from_slice(&state).unwrap();
        normal.validate(&program).unwrap();
    }
}

#[test]
fn deep_captures_share_mutations_across_collection_and_restore() {
    let program = Program::compile(
        br#"
        local x=1
        local a,b,c,d,e,f,g,h=1,2,3,4,5,6,7,8
        local i,j,k,l,m,n,o,p=9,10,11,12,13,14,15,16
        local function advance() x+=h end
        local function show() printh(x,a,i,p) end
        advance() show() flip()
        advance() show() flip()
    "#,
    )
    .unwrap();
    let mut vm = Vm::new();
    vm.install().unwrap();
    let mut output = Output::default();
    vm.run(&program, &mut output).unwrap();
    assert_eq!(output.0, [[9, 1, 9, 16].map(Value::int)]);
    let state = serde_json::to_vec(&vm).unwrap();
    let mut restored: Vm = serde_json::from_slice(&state).unwrap();
    restored.validate(&program).unwrap();
    for machine in [&mut vm, &mut restored] {
        let mut output = Output::default();
        machine.run(&program, &mut output).unwrap();
        assert_eq!(output.0, [[17, 1, 9, 16].map(Value::int)]);
    }
    assert_eq!(
        serde_json::to_vec(&vm).unwrap(),
        serde_json::to_vec(&restored).unwrap()
    );
}

#[test]
fn constructor_expands_final_results_and_add_preserves_holes_and_aliases() {
    let program = Program::compile(
        br#"
        local function tail() return nil,4 end
        local t={1,tail()}
        local x=add(t,false)
        add(t,nil)
        local alias=add(t,t)
        add(t,2,2)
        printh(#t,t[1],t[2],t[3],t[4],x,t[5],alias==t,t[6]==t)
    "#,
    )
    .unwrap();
    assert_eq!(
        run(&program).0,
        [vec![
            Value::int(6),
            Value::int(1),
            Value::int(2),
            Value::Nil,
            Value::int(4),
            Value::Bool(false),
            Value::Bool(false),
            Value::Bool(true),
            Value::Bool(true)
        ]]
    );
}

fn check_assignments(source: &[u8], expected: Vec<Value>) {
    let mut program = Program::compile(source).unwrap();
    let fast = run(&program);
    // Restore the original mark, leaving both operands and the operation
    // at their original PCs. Compare guest output and remaining fuel.
    let mut restored = 0;
    for op in &mut program.0[0].ops {
        if matches!(op, Op::AssignLocal(..)) {
            *op = Op::Mark;
            restored += 1;
        }
    }
    assert!(restored > 0);
    let ordinary = run(&program);
    assert_eq!(ordinary.0, [expected]);
    assert_eq!(fast, ordinary);
}

#[test]
fn indexed_bindings_and_numeric_updates_match_ordinary_loop_costs() {
    check_assignments(
        br#"local items={9,11,13}
            local total=0
            for i=3,1,-1 do
                local n=items[i]
                if n then total+=n end
            end
            local divisor=4
            local q=total
            q=q\divisor
            total=total%divisor
            local bits=12
            bits=bits&divisor
            printh(total,q,bits)"#,
        vec![Value::int(1), Value::int(8), Value::int(4)],
    );
}

#[test]
fn local_assignments_fall_back_to_guest_index_and_arithmetic() {
    check_assignments(
        br#"local t=setmetatable({false},{__index=function(t,k) return k+1 end})
            local i=1
            local first=t[i]
            i=2
            local missing=t[i]
            local v=setmetatable({n=7},{__mod=function(a,b) return a.n+b end})
            v=v%missing
            printh(first,missing,v)"#,
        vec![Value::Bool(false), Value::int(3), Value::int(10)],
    );
}

#[test]
fn cached_field_arithmetic_observes_rebinding_and_non_numeric_values() {
    let mut program = Program::compile(
        br#"settings={scale=2}
            local t={amount=3}
            local function score() return settings.scale*t.amount end
            local a=score()
            local b=score()
            settings={other=1,scale=5}
            t.amount=setmetatable({},{__mul=function(n,t) return n+9 end})
            printh(a,b,score())"#,
    )
    .unwrap();
    let fast = run(&program);
    assert_eq!(fast.0, [vec![Value::int(6), Value::int(6), Value::int(14)]]);
    // A field read represents Push(key) and the following Index. Restore
    // the push to exercise ordinary indexing and compare instruction costs.
    for function in &mut program.0 {
        for op in &mut function.ops {
            if let Op::ReadField(field) = op {
                *op = Op::Push(field.key.clone());
            }
        }
    }
    assert_eq!(fast, run(&program));
}

#[test]
fn numeric_calls_follow_rebound_globals_and_match_ordinary_call_costs() {
    let mut program = Program::compile(
        br#"
        op=band
        for i=1,4 do
            local x,y=-3,6
            local a,b,c=abs(x),min(x,y),op(y,3)
            printh(a,b,c)
            if i==2 then op=max end
            if i==3 then op=function(a,b) return a+b end end
        end
    "#,
    )
    .unwrap();
    let fast = run(&program);
    for op in &mut program.0[0].ops {
        if matches!(op, Op::MarkLocal(_)) {
            *op = Op::Mark;
        }
    }
    let ordinary = run(&program);
    assert_eq!(ordinary.0, [2, 2, 6, 9].map(|c| [3, -3, c].map(Value::int)));
    assert_eq!(fast, ordinary);
}

#[test]
fn field_and_nested_operands_match_unfused_loads_across_iterations() {
    let mut program = Program::compile(
        br#"
        local t={scale=3}
        local f={}
        for i=1,3 do
            local x,y=4,0.25
            local a=x*t.scale
            local b=x*(1-y)+i*y
            f[i]=function() return a,b end
            if i==2 then t.scale=setmetatable({},{__mul=function(n,t) return n+6 end}) end
        end
        for i=1,3 do printh(f[i]()) end
    "#,
    )
    .unwrap();
    let fast = run(&program);
    let mut replaced = [false; 3];
    for op in &mut program.0[0].ops {
        match op {
            Op::FieldOperand(depth, _) => {
                *op = Op::LoadLocal(*depth);
                replaced[0] = true;
            }
            Op::MarkExpression(_) => {
                *op = Op::Mark;
                replaced[1] = true;
            }
            Op::Exit(..) => {
                *op = Op::Leave;
                replaced[2] = true;
            }
            _ => (),
        }
    }
    assert_eq!(replaced, [true; 3]);
    let ordinary = run(&program);
    assert_eq!(
        ordinary.0,
        [[12, 13], [12, 14], [10, 15]].map(|[a, b]| [Value::int(a), Value::Num(b << 14)])
    );
    assert_eq!(fast, ordinary);
}

#[test]
fn all_empty_and_sparse_arrays_match_guest_iterator() {
    check_all(b"for v in all({}) do printh(v) end", &[]);
    check_all(
        b"for v in all({nil,false,nil,nil,5}) do printh(v) end",
        &[Value::Bool(false), Value::int(5)],
    );
}

#[test]
fn empty_all_preserves_scope_and_rebound_iterators() {
    check_all(
        br#"
        local n=12
        local alias=all
        do
            local n=99
            for v in alias({x=1}) do printh(v) end
        end
        printh(n)
        all=function(t) return next,{answer=42},nil end
        for v in all({}) do printh(v) end
    "#,
        &[Value::int(12), Value::name("answer")],
    );
}

#[test]
fn delegated_index_matches_guest_reads_methods_and_nested_misses() {
    let mut program = Program::compile(
        br#"
        local methods={abcdefghijklmnop=42,read=function(self) return self.x end}
        local t=setmetatable({x=7,implementation_table=methods},
            {__index=function(obj,k) return obj.implementation_table[k] end})
        printh(t.abcdefghijklmnop,t:read(),t.missing)
        setmetatable(methods,{__index=function() return 11 end})
        printh(t.missing)
    "#,
    )
    .unwrap();
    let actual = run(&program);
    let getter = program
        .0
        .iter_mut()
        .find(|f| {
            matches!(
                f.ops.as_slice(),
                [
                    Op::Mark,
                    Op::LocalField(1),
                    Op::ReadField(..),
                    _,
                    Op::LoadLocal(0),
                    Op::Index(None),
                    Op::Return,
                    ..
                ]
            )
        })
        .unwrap();
    getter.ops[1] = Op::LoadLocal(1);
    let ordinary = run(&program);
    assert_eq!(
        ordinary.0,
        [
            vec![Value::int(42), Value::int(7), Value::Nil],
            vec![Value::int(11)]
        ]
    );
    assert_eq!(actual, ordinary);
}

#[test]
fn all_revisits_shifted_slot_after_delete() {
    check_all(
        b"local t={1,2,3,4} for v in all(t) do printh(v) del(t,v) end",
        &[Value::int(1), Value::int(2), Value::int(3), Value::int(4)],
    );
}

#[test]
fn all_charges_for_current_and_previous_byte_strings() {
    check_all(
        br#"local s=chr(0,255).."abcdefghijklmn"
            for v in all({s,s..s}) do printh(v) end"#,
        &[
            Value::string(b"\0\xffabcdefghijklmn".to_vec()),
            Value::string(b"\0\xffabcdefghijklmn".repeat(2)),
        ],
    );
}

#[test]
fn all_shares_progress_with_ordinary_calls() {
    check_all(
        b"local iter=all({1,2,3})
          printh(iter())
          for v in iter do printh(v) break end
          printh(iter())",
        &[Value::int(1), Value::int(2), Value::int(3)],
    );
}

#[test]
fn numeric_prefixes_preserve_fuel_and_resume_at_guest_arithmetic() {
    let mut program = Program::compile(
        br#"
        local a,b,c,d=2,3,4,5
        local t=setmetatable({},{__add=function(x,y) return x+11 end})
        local sum=a*b+c*d
        local diff=a-b*c+d
        local mixed=a*b+t
        local cmp=a*b<c*d
        printh(sum,diff,mixed,cmp)
    "#,
    )
    .unwrap();
    let fast = run(&program);
    let mut count = 0;
    for op in &mut program.0[0].ops {
        if matches!(op, Op::MarkExpression(_)) {
            *op = Op::Mark;
            count += 1;
        }
    }
    assert!(count >= 4);
    let ordinary = run(&program);
    assert_eq!(
        ordinary.0,
        [vec![
            Value::int(26),
            Value::int(-5),
            Value::int(17),
            Value::Bool(true)
        ]]
    );
    assert_eq!(fast, ordinary);
}

#[test]
fn numeric_constant_indices_match_ordinary_loads_with_holes_and_metatables() {
    let mut program = Program::compile(
        br#"
        local t={7,nil,9}
        local a=3+t[1]
        local b=t[2]
        setmetatable(t,{__index=function(_,k) return k+12 end})
        local c=4+t[2]
        printh(a,b,c,t[3])
    "#,
    )
    .unwrap();
    let fast = run(&program);
    let mut count = 0;
    for op in &mut program.0[0].ops {
        if let Op::LocalKey(depth) = op {
            *op = Op::LoadLocal(*depth);
            count += 1;
        }
    }
    assert!(count >= 2);
    let ordinary = run(&program);
    assert_eq!(
        ordinary.0,
        [vec![
            Value::int(10),
            Value::Nil,
            Value::int(18),
            Value::int(9)
        ]]
    );
    assert_eq!(fast, ordinary);
}

#[test]
fn pairs_can_remove_the_current_field_without_ending_iteration() {
    let program = Program::compile(
        br#"
        local t={}
        for i=1,6 do t[{}]=i end
        local total=0
        for k,v in pairs(t) do
            total+=v
            t[k]=nil
        end
        printh(total,next(t)==nil)
        local u={a=1,b=2,c=3}
        local n=0
        for k in pairs(u) do u[k]=nil n+=1 end
        printh(n,next(u)==nil)
    "#,
    )
    .unwrap();
    assert_eq!(
        run(&program).0,
        [21, 3].map(|n| vec![Value::int(n), Value::Bool(true)])
    );
}

#[test]
fn deleted_field_cursor_survives_other_removals_and_restore() {
    let program = Program::compile(
        br#"
        local t={}
        for i=1,5 do t[{}]=i end
        local first=next(t)
        local second=next(t,first)
        local third=next(t,second)
        local fourth=next(t,third)
        t[second]=nil
        t[first]=nil
        t[third]=nil
        flip()
        printh(next(t,second)==fourth,t[second])
    "#,
    )
    .unwrap();
    let mut vm = Vm::new();
    vm.install().unwrap();
    let mut output = Output::default();
    vm.run(&program, &mut output).unwrap();
    let mut restored: Vm = serde_json::from_slice(&serde_json::to_vec(&vm).unwrap()).unwrap();
    restored.validate(&program).unwrap();
    restored.run(&program, &mut output).unwrap();
    assert_eq!(output.0, [vec![Value::Bool(true), Value::Nil]]);
}

#[test]
fn pairs_does_not_consume_a_key_when_binding_runs_out_of_fuel() {
    let program = Program::compile(b"for k,v in pairs(t) do printh(k,v) end").unwrap();
    let ops = &program.0[0].ops;
    let pc = ops
        .iter()
        .position(|op| matches!(op, Op::IterCall))
        .unwrap();
    let mut vm = Vm::new();
    vm.fuel = 100;
    let table = vm.table().unwrap();
    vm.set(&table, Value::int(1), Value::int(42)).unwrap();
    let mut frame = super::Frame::new(0, None, super::Results::Discard);
    frame.pc = pc;
    for value in [
        Value::Native(String::from("next").into()),
        table,
        Value::Nil,
    ] {
        frame.bind_one(vm.free.reserve(), &"slot".into(), value);
    }
    // The call fits, but the two loop variables need eight more units.
    let error = frame
        .dispatch(
            &program.0[0],
            &mut vm.objects,
            &mut 17,
            &mut Output::default(),
            &mut vm.free,
        )
        .unwrap_err();
    assert_eq!(error, "guest instruction budget exceeded");
    assert_eq!(frame.locals.len(), 3);
    assert_eq!(frame.locals[2].value, Value::Nil);
}

#[test]
fn pairs_matches_ordinary_mark_for_sparse_array_and_long_key() {
    let mut program = Program::compile(
        br#"local t={10,nil,false}
            t["abcdefghijklmnop"]=42
            for k,v in pairs(t) do printh(k,v) end"#,
    )
    .unwrap();
    let (actual, fuel) = run(&program);
    // IterCall falls back to an ordinary result mark before loading next.
    let call = program.0[0]
        .ops
        .iter_mut()
        .find(|op| matches!(op, Op::IterCall))
        .unwrap();
    *call = Op::Mark;
    let (ordinary, ordinary_fuel) = run(&program);
    assert_eq!(
        ordinary,
        [
            vec![Value::int(1), Value::int(10)],
            vec![Value::int(3), Value::Bool(false)],
            vec![Value::name("abcdefghijklmnop"), Value::int(42)],
        ]
    );
    assert_eq!(actual, ordinary);
    assert_eq!(fuel, ordinary_fuel);
}

#[test]
fn inext_starts_without_a_key_and_stops_at_the_first_raw_hole() {
    let program = Program::compile(
        br#"
        local a=setmetatable({15,false,17,[5]=20,[0]=90},{__index=function() return 42 end})
        for i,v in inext,a do printh(i,v) end
        printh(inext(a,3))
        printh(inext(a,4))
        printh(inext(a,-0.5))
        printh(inext(a,'1'))
    "#,
    )
    .unwrap();
    assert_eq!(
        run(&program).0,
        [
            vec![Value::int(1), Value::int(15)],
            vec![Value::int(2), Value::Bool(false)],
            vec![Value::int(3), Value::int(17)],
            vec![Value::Nil],
            vec![Value::int(5), Value::int(20)],
            vec![Value::int(0), Value::int(90)],
            vec![Value::int(1), Value::int(15)],
        ]
    );
}

#[test]
fn string_index_returns_nil_outside_the_string_and_terminates_all() {
    let program = Program::compile(
        br#"
        local s='ab'
        printh(s[-3],s[-2],s[-1],s[0],s[1],s[2],s[3])
        local n=0
        for v in all(s) do
            n+=1
            if n>2 then break end
            printh(v)
        end
        printh(n)
    "#,
    )
    .unwrap();
    let a = Value::name("a");
    let b = Value::name("b");
    assert_eq!(
        run(&program).0,
        [
            vec![
                Value::Nil,
                a.clone(),
                b.clone(),
                Value::Nil,
                a.clone(),
                b.clone(),
                Value::Nil
            ],
            vec![a],
            vec![b],
            vec![Value::int(2)],
        ]
    );
}

#[test]
fn repeated_local_append_preserves_saved_prefixes_within_one_step() {
    let program = Program::compile(
        br#"local s,piece,saved="","x"
            for i=1,20000 do
                s=s..piece
                if i==77 then saved=s piece="y" end
            end
            printh(#s..":"..#saved..":"..sub(s,76,79)..":"..sub(saved,-1))"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [vec![Value::name("20000:77:xxyy:x")]]);
}

#[test]
fn scanning_a_long_string_with_ord_finishes_in_one_step() {
    let program = Program::compile(
        br#"local s="abc"
            for i=1,13 do s=s..s end
            local n=0
            for i=1,#s do n+=ord(s,i)-97 end
            printh(n)"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [vec![Value::int(24576)]]);
}

#[test]
fn deep_non_tail_calls_unwind_in_order() {
    let program = Program::compile(
        br#"local function sum(n)
                if n==0 then return 0 end
                return 1+sum(n-1)
            end
            printh(sum(512))"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [vec![Value::int(512)]]);
}

#[test]
fn tail_calls_forward_multiple_results_without_growing_the_stack() {
    let program = Program::compile(
        br#"local function descend(n)
                if n==0 then return 4,5 end
                return descend(n-1)
            end
            local function outer() return 3,descend(20000) end
            printh(outer())"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [[3, 4, 5].map(Value::int)]);
}

#[test]
fn optimized_append_and_non_tail_recursion_still_enforce_limits() {
    for (source, message) in [
        (
            "local s='abcdefgh' for i=1,16 do s=s..s end local x=s..'!' s=s..x",
            "string too large",
        ),
        (
            "local function f() return 1+f() end f()",
            "guest call stack overflow",
        ),
    ] {
        let program = Program::compile(source.as_bytes()).unwrap();
        let mut vm = Vm::new();
        vm.install().unwrap();
        let error = vm.run(&program, &mut Output::default()).unwrap_err();
        assert!(error.ends_with(message), "{error}");
    }
}

#[test]
fn newindex_routes_missing_environment_and_field_writes_in_reverse_order() {
    let program = Program::compile(
        br#"local order=0
            local sink={}
            local proxy=setmetatable({present=false},{__newindex=function(obj,key,val)
                order=order*10+val
                rawset(sink,key,val)
            end})
            do
                local _ENV=proxy
                east,north=2,3
                present=4
            end
            local relay=setmetatable({},{__newindex=proxy})
            relay.width=5
            rawset(proxy,'solid',6)
            printh(order,sink.east,sink.north,sink.width,proxy.present,proxy.solid)"#,
    )
    .unwrap();
    assert_eq!(run(&program).0, [[325, 2, 3, 5, 4, 6].map(Value::int)]);
}

#[test]
fn newindex_resumes_remaining_targets_after_a_checkpoint() {
    let program = Program::compile(
        br#"local t=setmetatable({},{__newindex=function(obj,key,value)
                flip()
                rawset(obj,key,value)
            end})
            local n=0
            t.a,n,t.b=3,4,5
            printh(t.a,n,t.b)"#,
    )
    .unwrap();
    let mut vm = Vm::new();
    vm.install().unwrap();
    let mut output = Output::default();
    for _ in 0..2 {
        vm.run(&program, &mut output).unwrap();
        assert!(output.0.is_empty());
        vm = serde_json::from_slice(&serde_json::to_vec(&vm).unwrap()).unwrap();
        vm.validate(&program).unwrap();
    }
    vm.run(&program, &mut output).unwrap();
    assert_eq!(output.0, [[3, 4, 5].map(Value::int)]);
}

#[test]
fn newindex_accepts_native_functions_and_bounds_table_cycles() {
    let program =
        Program::compile(b"local t=setmetatable({},{__newindex=rawset}) t[3]=9 printh(t[3])")
            .unwrap();
    assert_eq!(run(&program).0, [[Value::int(9)]]);
    let program = Program::compile(b"local t={} setmetatable(t,{__newindex=t}) t.x=1").unwrap();
    let mut vm = Vm::new();
    vm.install().unwrap();
    let error = vm.run(&program, &mut Output::default()).unwrap_err();
    assert!(error.ends_with("cyclic __newindex"), "{error}");
}
