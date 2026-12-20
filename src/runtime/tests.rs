use super::{Answer, Devices, Op, Program, Value, Vm};

#[derive(Default)]
struct Output(Vec<Vec<Value>>);

impl Devices for Output {
    fn call(&mut self, name: &str, args: &[Value]) -> Answer<Vec<Value>> {
        assert_eq!(name, "printh");
        self.0.push(args.to_vec());
        Ok(vec![])
    }

    fn sample(&mut self) {}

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
fn all_empty_and_sparse_arrays_match_guest_iterator() {
    check_all(b"for v in all({}) do printh(v) end", &[]);
    check_all(
        b"for v in all({nil,false,nil,nil,5}) do printh(v) end",
        &[Value::Bool(false), Value::int(5)],
    );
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
