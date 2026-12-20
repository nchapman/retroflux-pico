use super::{Expr::*, Stmt, parse};

#[test]
fn source_ends_at_nul_but_escaped_nul_is_data() {
    assert_eq!(
        parse(b"return 'a\\0b'\0???").unwrap(),
        [Stmt::Return(vec![Bytes(b"a\0b".to_vec())])]
    );
}

#[test]
fn names_and_keys_round_trip_console_bytes() {
    assert_eq!(
        parse(b"local \x10\x7f\xff={\x80=1} return \x10\x7f\xff.\x80").unwrap(),
        [
            Stmt::Local(
                vec!["\u{10}\u{7f}ÿ".into()],
                vec![Table(vec![(Some(Bytes(vec![128])), Number(65536))])]
            ),
            Stmt::Return(vec![Index(
                Box::new(Var("\u{10}\u{7f}ÿ".into())),
                Box::new(Bytes(vec![128]))
            )])
        ]
    );
}

#[test]
fn strings_comments_and_mixed_line_endings() {
    let code = b"--[[skip [[nested]] ]] // ignore\r\nreturn [=[\n\rhi\r\n]]\rthere]=],\n'\\*\\#\\-\\|\\+\\^\\a\\b\\t\\n\\v\\f\\r\\x0e\\015\\z \r\n \xff',[[[[a]]]]";
    assert_eq!(
        parse(code).unwrap(),
        [Stmt::Return(vec![
            Bytes(b"hi\n]]\nthere".to_vec()),
            Bytes((1..=15).chain([255]).collect()),
            Bytes(b"[[a]]".to_vec())
        ])]
    );
    assert!(
        parse(b"--x\r\n\n\r'\\xg0'")
            .unwrap_err()
            .starts_with("line 3:")
    );
}

#[test]
fn priority_and_associativity() {
    let code = b"return -a^b^c..d..e, a|b^^c&d<<e+f*g,0x8000,.5,0b1.1";
    let var = |name: &str| Var(name.into());
    let bin = |a, op: &str, b| Binary(Box::new(a), op.into(), Box::new(b));
    let negative = Unary(
        "-".into(),
        Box::new(bin(var("a"), "^", bin(var("b"), "^", var("c")))),
    );
    let shift = bin(
        var("d"),
        "<<",
        bin(var("e"), "+", bin(var("f"), "*", var("g"))),
    );
    assert_eq!(
        parse(code).unwrap(),
        [Stmt::Return(vec![
            bin(negative, "..", bin(var("d"), "..", var("e"))),
            bin(
                var("a"),
                "|",
                bin(var("b"), "^^", bin(var("c"), "&", shift))
            ),
            Number(i32::MIN),
            Number(32768),
            Number(98304),
        ])]
    );
}

#[test]
fn compound_and_binary_spellings() {
    for op in [
        "+", "-", "*", "/", "%", "^", "\\", "&", "|", "^^", "<<", ">>", ">>>", "<<>", ">><", "..",
    ] {
        let code = format!("a[k()]{op}=b {op} c");
        assert!(
            matches!(&parse(code.as_bytes()).unwrap()[..], [Stmt::Compound(Index(..),a,Binary(_,b,_))] if a==op && b==op)
        );
    }
    for op in ["!=", "~=", "~", "and", "or", "==", "<", ">", "<=", ">="] {
        let code = format!("return @x {op} %y");
        let stmts = parse(code.as_bytes()).unwrap();
        let Stmt::Return(args) = &stmts[0] else {
            panic!()
        };
        assert!(matches!(&args[..], [Binary(_,s,_)] if s == op));
    }
    assert!(parse(b"return #t,~v,$addr,not false").is_ok());
}

#[test]
fn short_forms_and_print_expression() {
    let code = b"if x!=y a() else b()\nwhile (x) x-=1\n? 'ok',x\r\n?\nlocal width=?'w'\n";
    let stmts = parse(code).unwrap();
    let Stmt::If(cases, otherwise) = &stmts[0] else {
        panic!()
    };
    assert_eq!((cases.len(), cases[0].1.len(), otherwise.len()), (1, 1, 1));
    assert!(matches!(&stmts[1],Stmt::While(Paren(_),body) if body.len()==1));
    let print = |args| Call(Box::new(Var("print".into())), args);
    assert_eq!(
        stmts[2..],
        [
            Stmt::Call(print(vec![Bytes(b"ok".to_vec()), Var("x".into())])),
            Stmt::Call(print(vec![])),
            Stmt::Local(vec!["width".into()], vec![print(vec![Bytes(vec![b'w'])])])
        ]
    );
}

#[test]
fn declarations_calls_and_closures() {
    let code = br#"
        function obj.inner:run(arg,...)
            local function capture(x) return function() return x end end
            local data={[arg]=nil; false, capture(arg), ...;}
            self:consume(data):finish 'x'
            return (capture{arg}), ...
        end
    "#;
    let stmts = parse(code).unwrap();
    let Stmt::Assign(targets, values) = &stmts[0] else {
        panic!()
    };
    assert!(matches!(targets[0], Index(..)));
    let Function(params, true, body) = &values[0] else {
        panic!()
    };
    assert_eq!(params, &["self", "arg"]);
    assert!(
        matches!(&body[..],[Stmt::LocalFunction(_,Function(..)),Stmt::Local(..),Stmt::Call(Method(_,name,_)),Stmt::Return(values)] if name=="finish" && matches!(&values[..],[Paren(_),Vararg]))
    );
}

#[test]
fn control_flow_and_scope_boundaries() {
    let code = br#"
        local x,y
        for i=3,1,-1 do if i==2 do break end end
        for k,v in it,t do x,y=y,x end
        repeat local z=f() until z
        while true do if x then break elseif y then goto done else f() end end
        do local n=0 ::again:: n+=1 if (n<10) goto again end
        local skipped ::done::
    "#;
    assert!(matches!(
        &parse(code).unwrap()[..],
        [
            Stmt::Local(..),
            Stmt::For(_, _, _, Some(_), _),
            Stmt::ForIn(..),
            Stmt::Repeat(..),
            Stmt::While(..),
            Stmt::Do(_),
            Stmt::Local(..),
            Stmt::Label(_)
        ]
    ));
    for code in [
        "break",
        "while true do function f() break end end",
        "goto x",
        "::x:: ::x::",
        "goto x local a ::x:: a=1",
        "repeat goto x local y ::x:: until y",
        "do ::x:: end goto x",
        "::x:: function f() goto x end",
        "function f() return ... end",
    ] {
        assert!(parse(code.as_bytes()).is_err(), "{code}");
    }
}

#[test]
fn malformed_input_fails_without_recovery() {
    for code in [
        "a=1..2",
        "a=0x",
        "a=0b2",
        "a='\\256'",
        "a='\\q'",
        "a='",
        "a=[=x",
        "--[[",
        "a=[==[ ]=]",
        "f()=1",
        "(a)=1",
        "a,f()=1",
        "a:b",
        "return; f()",
        "if x\nf()",
        "while x f()",
        "do",
        "end",
        "a={b=}",
        "function a(...,b) end",
    ] {
        assert!(parse(code.as_bytes()).is_err(), "{code}");
    }
}

#[test]
fn bounds_recursive_and_iteratively_built_trees() {
    for (start, unit, end) in [
        ("", "do ", ""),
        ("", "while x do ", ""),
        ("", "for i=1,2 do ", ""),
        ("", "function f() ", ""),
        ("return ", "(", "x"),
        ("return ", "x^", "x"),
        ("return ", "not ", "x"),
        ("return ", "{", ""),
        ("return ", "x+", "x"),
        ("f", "()", ""),
        ("function f", ".k", "() end"),
        ("return ", "{x=", ""),
    ] {
        let code = format!("{start}{}{end}", unit.repeat(4096));
        let error = parse(code.as_bytes()).unwrap_err();
        assert!(
            error.contains("nesting") || error.contains("too deep"),
            "{unit}: {error}"
        );
    }
    // No individual chain or parenthesis group hits either limit on its own.
    let mixed = format!(
        "return {}f{}",
        "(".repeat(10),
        format!("){}", ".x".repeat(16)).repeat(10)
    );
    assert!(parse(mixed.as_bytes()).unwrap_err().contains("too deep"));
    assert!(parse("f() ".repeat(2048).as_bytes()).is_ok());
}
