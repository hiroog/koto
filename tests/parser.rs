// The parser in koto (self/parser.k) gives what that of the compiler gives: the same tree with the
// same places, or the same error. The tree of src/parser.rs is taken from its `{:?}`, so that nothing in
// it can be forgotten here.
#![cfg(windows)] // it runs programs that need the runtime
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../src/ast.rs"]
#[allow(dead_code)]
mod ast;
#[path = "../src/bind_names.rs"]
#[allow(dead_code)]
mod bind_names;
#[path = "../src/lexer.rs"]
#[allow(dead_code)]
mod lexer;
#[path = "../src/names.rs"]
#[allow(dead_code)]
mod names;
#[path = "../src/parser.rs"]
#[allow(dead_code)]
mod parser;
mod shown;
use shown::short;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

// what self/parse.k prints for it
fn shown(src: &str) -> String {
    match lexer::lex(src, 0).and_then(|toks| parser::Parser::new(toks).program()) {
        Ok(p) => short(&format!("{p:?}")),
        Err(e) => format!("error {}:{} {}", e.pos.line, e.pos.col, e.msg),
    }
}

// `found Float(1e300, None)`: koto writes the number with all its digits
fn same_floats(s: &str) -> String {
    let Some((before, after)) = s.split_once("found Float(") else { return s.to_string() };
    let (x, rest) = after.split_once(',').unwrap();
    format!("{before}found Float({:?},{rest}", x.parse::<f64>().unwrap())
}

fn exe(test: &str, flags: &[&str]) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    let exe = d.join("parse.exe");
    let o = Command::new(KOTO).arg("build").arg(root().join("self/parse.k")).arg("-o").arg(&exe).args(flags).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

// `output`: of self/parse.k for `all`, names of files and what is in them
fn compare(output: std::process::Output, all: &[(String, String)]) {
    assert!(output.status.success(), "{:?} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // (the C runtime writes \n as \r\n; a \r of the text itself can only be in an error or a file name)
    let clean = |s: &str| s.trim_end_matches('\n').replace('\r', "");
    let got = clean(&String::from_utf8(output.stdout).unwrap());
    let got: Vec<&str> = got.strip_prefix("file ").unwrap().split("\nfile ").collect();
    assert_eq!(got.len(), all.len());
    for ((name, src), got) in all.iter().zip(got) {
        let got = same_floats(got.strip_prefix(&format!("{name}\n")).unwrap());
        let want = same_floats(&clean(&shown(src)));
        if got != want {
            let at = got.bytes().zip(want.bytes()).take_while(|(g, w)| g == w).count();
            let part = |s: &str| String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(200).min(s.len())..(at + 100).min(s.len())]).into_owned();
            panic!("{name}\nkoto: {}\nrust: {}\n{}", part(&got), part(&want), if src.len() < 3000 { src } else { "" });
        }
    }
}

fn koto_files() -> Vec<(String, String)> {
    let mut all = Vec::new();
    for d in ["examples", "self"] {
        for f in std::fs::read_dir(root().join(d)).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "k") {
                all.push((format!("{d}/{}", p.file_name().unwrap().to_str().unwrap()), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    all.sort();
    assert!(all.len() > 50);
    all
}

#[test]
fn all_examples() {
    let all = koto_files();
    for (name, src) in &all {
        assert!(shown(src).starts_with("Program("), "{name}");
    }
    let names = || all.iter().map(|f| &f.0);
    compare(Command::new(exe("parser_examples", &["--verify"])).current_dir(root()).args(names()).output().unwrap(), &all);
    // and by the JIT, where every index is checked
    compare(Command::new(KOTO).current_dir(root()).args(["self/parse.k", "--debug", "--"]).args(names()).output().unwrap(), &all);
}

#[test]
fn edges_and_errors() {
    let mut all: Vec<String> = [
        "", "x", "5", "1.5", "1e300", "1.0f32", "0.1", "7u8", "0xFFi32", "'a'", "\"ab\"", "\"\"", ";", "a::b", "fn", "\"",
        // definitions
        "struct S;", "struct S {}", "struct S { a: i64 }", "struct S { a: i64, }", "struct S { a: i64 b: i64 }", "struct S<T> { a: T }", "struct S<T>;", "struct S<T, T> { a: T }", "struct S<> { }", "struct S<T,> { }", "struct Some { }", "struct 5", "struct S { f::a: i64 }",
        "enum E { }", "enum E { A }", "enum E: i32 { A = 5, B, C = 1 + 2, }", "enum E<T, U> { A(T, *U,), B { x: T, y: [U] }, C() = 7, D {} }", "enum E { A(i64 i64) }", "enum E { A B }", "enum None { A }", "enum E { None }",
        "const A: i64 = 5;", "const A = 5;", "const A = S { a: 1 };", "const A;", "const Ok = 1;", "static a: i64;", "static mut a: [i64; 3] = [1, 2, 3];", "static mut a = 5;", "static mut mut a: i64;",
        "type A = *i64;", "type A = [*fn(i64, *u8,) -> !; 4 * N];", "type A = fn();", "type A = fn() -> fn() -> i64;", "type A = fn(i64;", "type A = (i64);", "type = 5;", "type A = ();", "type A = !;", "type A = [i64; 3;", "type A = [i64, 3];",
        "type A = Vec<Vec<i64>>;", "type A = Vec<(), i64>;", "type A = Vec<()>;", "type A = Vec;", "type A = Option<Vec<Option<()>>>;", "type A = P<i64, (), Q<R<S>>>;", "type A = P<>;", "type A = P<i64;", "type A = P<i64>>;", "type A = P<i64>= 5;", "type A = Vec<i64>= 5;", "type A = a::B<c::D>;",
        "extern fn f();", "extern \"a.dll\" fn f(a: i64, b: *u8) -> i32;", "extern fn f(a: i64) -> i64 { a }", "extern \"a.dll\" fn f() { }", "extern fn f<T>();", "extern \"\\xff\" fn f();", "extern \"é\\\"\\\\\\n\" fn f();", "extern fn f() -> !;", "extern struct S;", "extern fn Err();", "extern fn f()",
        "fn f() { }", "inline fn f<T, U>(mut a: T, b: U,) -> T { a }", "fn f(a) { }", "fn f(a: i64 b: i64) { }", "fn f(Some: i64) { }", "fn f() -> { }", "fn f() -> () { }", "fn f()", "fn f() {", "inline struct S;", "fn a::b() { }", "fn f(mut mut a: i64) { }",
        "fn f() { let v = Vec<i32>::new(); let w = Vec<Vec<*u8>>::with_capacity(n + 1); }", "fn f() { g(Vec<a::T<u8>>::new(), S { v: Vec<[u8; 4]>::new(), .. }).x; }", "static a: Vec<u8> = Vec<u8>::new();",
        "fn f() { Vec<i32>::new; }", "fn f() { if Vec<i32>::new { } }", "fn f() { Vec<i32>; }", "fn f() { Vec<i32>::; }", "fn f() { Vec<i32>::<u8>(); }", "fn f() { Vec<i32, u8>::new(); }", "fn f() { Vec < 3; }", "fn f() { Vec<i32>::new { a: 1 }; }",
        "use \"a.k\";", "use \"a.k\" as a;", "use \"a.k\" from \"a.h\", \"b.h\";", "use \"a.k\" as a from \"a.h\";", "use \"a.k\" as a; use \"b.k\" as a;", "use \"a.k\"; use \"a.k\";",
        "use \"a.k\" for linux;", "use \"a.k\" as a for windows;", "use \"a.k\" as a from \"a.h\", \"b.h\" for windows; fn f() { a::g(); }", "use \"a.k\" for mac;", "use \"a.k\" for Linux;", "use \"a.k\" for;", "use \"a.k\" for \"linux\";", "use \"a.k\" for linux, windows;", "use \"a.k\" for linux as a;", "use \"a.k\" for linux from \"a.h\";", "use \"a.k\" for linux", "use \"a.k\" as a; use \"b.k\" for a::linux;",
        "use \"a.k\" as a for linux; use \"b.k\" as a for windows;", "use \"a.k\" as a for linux; use \"b.k\" as a for linux;", "use \"a.k\" as a; use \"b.k\" as a for linux;", "use \"a.k\" as a for windows; use \"b.k\" as a;", "use \"a.k\" as a for linux; use \"b.k\" as a for windows; use \"c.k\" as a for linux;", "use a;", "use \"a\" as 5;", "use \"a\" as Some;", "use \"a\" as Vec;", "use \"a\" from;", "use \"a\" from \"b\",;", "use \"a\"", "use \"\\xe3\\x81\";", "use 5.5;", "use \"\\\\a\\tb\u{3000}\u{200b}\\0\" as x;",
        "use \"\\xE3\\x81\\x82\\xC2\\x80\\xED\\x9F\\xBF\\xEE\\x80\\x80\\xF0\\x90\\x80\\x80\\xF4\\x8F\\xBF\\xBF\";", "use \"\\xC1\\x80\";", "use \"\\xC2\";", "use \"\\xC2a\";", "use \"\\xE0\\x9F\\x80\";", "use \"\\xE1\\x80a\";", "use \"\\xED\\xA0\\x80\";", "use \"\\xF0\\x8F\\x80\\x80\";", "use \"\\xF4\\x90\\x80\\x80\";", "use \"\\xF1\\x80\\x80\\xC0\";", "use \"\\xF5\\x80\\x80\\x80\";", "use \"\\x80\";", "use \"\\xF1\\x80\\x80\";",
        // names of files
        "use \"a.k\" as a; fn f(x: a::T) -> a::U<a::V> { a::g(a::h::<a::T>(1), a::E::A, a::S { b: 1 }, b::c, a::b::c::d) }", "use \"a.k\" as a; fn a::f() { }", "a::b use \"a.k\" as a;", "use \"a.k\" as a; fn f() { x.a::b }", "use \"a.k\" as a; fn f() { let a::b = 5; }", "use \"a.k\" as a; struct S { a::b: i64 }",
        "use \"a.k\" as a; fn f() { let a::E::A(x) = 5 else { return; }; match x { a::E::B => 1, a::N => 2, a::N..=a::M => 3 } }", "use \"a.k\" as a; use \"b.k\" as b; fn f() { a::b::c; b::a::c; a::a::a; a:: 5; a::; }",
    ]
    .map(String::from)
    .to_vec();
    all.extend(["0.0", "5.0", "1000.0", "1e3", "1.5", "0.1", "0.0001", "0.00015", "0.00009999", "1.5e-9", "1e-5", "5e-324", "123456.789", "9999999999999998.0", "9007199254740993.0", "1e15", "1e16", "1.5e16", "12345678901234567890.0", "1e20", "1e22", "1.7976931348623157e308", "2.5f32", "16777216f32", "1e20f64"].map(|x| format!("fn f() {{ let {x} = 1; }}")));
    all.extend(bind_names::BUILTIN.iter().flat_map(|b| [format!("use \"a\" as {b};"), format!("use \"a\" as {b}_;")]));

    // in a function
    let statements = [
        // expressions
        "1 + 2 * 3 - 4 / 5 % 6", "a || b && c == d | e ^ f & g << h + i * j", "a * b + c << d & e ^ f | g != h && i || j", "a < b == c > d <= e >= f != g", "a - b - c", "a << b >> c", "-a.b[c]?", "!-&a", "&a[1..2]", "-a as i64 * b", "a as i64 as u8", "a + b as i64 + c", "- 5", "0x10u8 + 'a' + 1.5e3f32 + 1e999", "true && false == null",
        "a = b = c", "a += 1", "a -= 1;", "a *= b;", "a /= b;", "a = ;", "a +", "(a", "(a, b)", "()", "().x", "(((a)))", "(f)(1)", "(f.g)(1)", "f(1)(2)[3](4).x(5)", "f()?(1)", "f(a, b,)", "f(a b)", "f(,)", "f::<i64>(1)", "f::<i64, (), Vec<Vec<i64>>>(1, 2)", "f::<i64>", "f::<>(1)", "f::5", "f::<i64>= 5",
        "a[1]", "a[1..]", "a[..2]", "a[..]", "a[1..2]", "a[1..=2]", "a[]", "a[1, 2]", "a.5", "a.b.c", "a.if", "[1, 2, 3]", "[1, 2,]", "[]", "[1; 5]", "[1; 5", "[a, b][..]", "\"a\\n\\xff\"[0]",
        "S { }", "S { a: 1, b: S { .. }, .. }", "S { a: 1 b: 2 }", "S { a }", "S { a, b }", "S { .., a: 1 }", "S { a: 1", "S { 5: 1 }",
        "E::A", "E::A(1, 2)", "E::A()", "E::A { x: 1, .. }", "E::A { }", "E::A { x }", "E::Some(1)", "Some(1)", "Some", "None", "Ok(())", "Err(E::A(1))", "Some { x: 1 }", "None::<i64>", "Some::<i64>(1)", "Some::x", "Option::Some(1)", "a::b::c",
        "a as *i64", "a as **S < b", "a as S < b", "a as S<b>", "a as S<b> < c", "a as S<b> > c", "a as S < b > (c)", "a as S < b > c", "a as S<b>(c)", "a as *S<T<b>>", "a as S < T<b>> 5", "a as S < T < b >> c", "a as S < T < b >= c", "a as Vec<b>", "a as Vec<b> < c", "a as Vec < b > c", "a as S < 5", "a as S < [b; { c }] > 1.5", "a as S <", "a as fn(i64) -> i64", "a as [S < b", "a as S<b, c>", "f(a as S < b, c > d)", "f(a as S < b, c > (d))", "f(a as S < b, c > .5)", "a as **S<T<U<b>>> x",
        "a as S < { defer 5 } > 1", "a as S < [b; { defer { return; }; 1 }] > c; return;", "a as S < [b; { defer x; break; 1 }] > c; break;",
        // statements
        "let a = 5;", "let mut a: i64 = 5;", "let a", "let a: i64;", "let a = 5", "let 5 = a;", "let Some = 5;", "let mut Some(x) = a;", "let mut E::A = a;", "let _ = f();",
        "let Some(x) = a else { return; };", "let Some(x): Option<i64> = a else { return };", "let E::A { x, mut y, z: Some(w), .. } | E::B = a else { return; }; x", "let Some(x) = a;", "let Some(x) = S { .. } else { return; };", "let Some(x) = (S { .. }) else { return; };", "let Some(x) = a else return;", "let Some(x) = a else { return; }", "let None = a else { return; };",
        "if a { }", "if a { 1 } else { 2 }", "if a { } else if b { } else { c }", "if a { } else 5", "if a", "if a { 1 } b", "if a { } { }", "let x = if a { 1 } else { 2 } + 3;", "if S { a: 1 } { }", "if (S { a: 1 }).a { }", "if a == E::A { x: 1 } { }", "if f(S { a: 1 }) { }", "if a[S { b: 1 }.b] { }", "if a == Some { }", "if a == None { }", "if a { } else { } else { }",
        "if let Some(x) = a { x } else { 5 }", "if let Some(x) = a { }", "if let Some(x) = a { } else if b { } else if let 5 = c { }", "if let 1..=5 | 7 = a { }", "if let Some(x) = a && b { }", "if let Some(x) = (a && b) { }", "if let Some(x) = a || b { }", "if a && let Some(x) = b { }", "if let x { }", "let x = let y;",
        "if let Some(x) = a && x > 1 && y || z { }", "if let Some(x) = a && x > 1 && y { 1 } else if b && let 5 = c && let 6 = d { 2 } else { 3 }", "if a && b && let Some(x) = c && d && e && f { x; } -1", "if a || b && let 5 = c { }", "if a && let 5 = c || b { }", "if a && b || c && d || e { }", "if a && b == c && d | e && !f { }", "if (let 5 = a) { }", "if a && (let 5 = b) { }", "if a && let 5 = b && { }", "if a && { } { }", "if a && let 5 = b", "if a && let x { }", "a && let 5 = b", "if a == b && let 5 = S { } { }", "if a && let 5 = (S { }) { }", "let x = if a && let 5 = b { 1 } else { 2 } + 3;", "if a && let 5 = b { } + 1", "if a && let 5 = b { } (1)", "if a && let 5 = b { }.c", "if a && let 5 = b { 1 } c", "defer if a && let 5 = b { } g();", "if a &&\n let 5 =\n b\n && c { }", "if let 5 = a as i64 && b as S < c { }",
        "while a && let 5 = b { }", "while let Some(x) = a.pop() && x > 1 && y { x; } 5", "while a && let 5 = b || c { }", "while a && b { }", "defer { while a && let 5 = b { break; } } c", "defer { while a && let 5 = b { return; } } c", "match a { 1 => if b && let 5 = c { 2 } else { 3 }, _ => 4 }",
        "if a { } + 1", "if a { } - 1", "if a { } & b;", "if a { } [1, 2]", "if a { } (1)", "if a { }.b", "if a { }.b = 5;", "if a { }? + 1", "if a { } as i64", "if a { } == b", "if a { } * b;", "match a { } || b", "{ a }.b + c * d as i64", "{ a } = 5;", "{ } ;", "{ a }", "{ a } b", "{ { } }", "{ a b }", "if a { } = 1;", "if a { } += 1", "if a { }.b c", "{ a } % b",
        "while a { }", "while a { b; }", "while S { } { }", "while let Some(x) = a.pop() { x; }", "while let 5 = a || b { }", "while", "loop { break; }", "loop { continue; } 5", "loop a", "break;", "break", "continue 5;", "return;", "return a;", "return a", "return S { a: 1 };", "return }",
        "for i in 0..5 { }", "for i in 0..n + 1 { i; }", "for i in 0..=5 { }", "for x in a { }", "for mut x in a.b, y in c[1..2], i in 0.. { }", "for i in 0.. { }", "for i in 0.., j in 1.. { }", "for i in 0..5, x in a { }", "for x in a, i in 0..5 { }", "for mut i in 0.. { }", "for mut i in 0..5 { }", "for x in a, x in b { }", "for x in a, y in b, x in 0.. { }", "for x in a, { }", "for x in S { } { }", "for x a { }", "for Some in a { }", "for x in [1, 2] { }",
        "for rev i in 0..5 { }", "for rev x in a { }", "for rev mut x in a.b, y in c[1..2], i in 0.. { }", "for rev in 0..5 { }", "for rev in rev { }", "for rev rev in 0..5 { }", "for mut rev in a { }", "for rev mut rev in a, i in 0.. { }", "for rev rev i in 0..5 { }", "for x in a, rev y in b { }", "for x in a, rev mut y in b { }", "for x in a, rev in b { }", "for rev i in 0.. { }", "for rev mut i in 0..5 { }", "for i in rev 0..5 { }", "for rev { }", "for rev 5 in a { }", "defer { for rev i in 0..5 { break; } } b", "0b101", "a 0b11u8", "-0b1i8",
        "defer f(); g();", "defer f();", "defer { f(); } g();", "defer { f(); }; g();", "defer { f(); }", "defer a = 5; b", "defer a += 5; b", "defer a = 5 b", "defer f() g();", "defer if a { } g();", "defer if a { }; g();", "defer match a { } g();", "defer return; b", "defer break; b", "defer continue; b", "defer f()?; b", "defer { return; } b",
        "defer { loop { break; } } b", "defer { loop { continue; } } b", "defer { while a { return; } } b", "defer { break; } b", "defer { for i in 0..5 { if a { break; } } continue; } b", "defer { for x in a { x?; } } b", "defer { while let 5 = a { break; } } b", "loop { defer { break; } a; }", "defer { defer { break; } a; } b", "defer { loop { defer { break; } a; } } b", "defer { loop { defer { loop { break; } } a; } } b", "loop { defer a; break; }", "loop { defer a; }",
        "defer match a { 1 => break, _ => 2 }; b", "defer match a { 1 => return 5, _ => 2 }; b", "defer match a { 1 => continue, _ => 2 }; b", "defer { loop { match a { 1 => break, 2 => continue, _ => return } } } b", "defer defer a; b", "defer { let x = 1; } b", "defer let x = 1; b", "{ defer a; } return;", "defer a; { return; }",
        "a b", "a; ; b", "a 5", "a { }", "a 1.5e300", "a 1.0", "a 2.5f32", "a 5u8", "a \"b\\xff\"", "a 'c'", "a else", "a 0x5", ")", "=", "a }", "fn", "struct S;", "a ? b", "a?.b?", "..", "a..b", "5 = 5;", "a::<b>::c",
    ];
    all.extend(statements.iter().map(|s| format!("fn f() {{ {s} }}")));
    all.extend(statements.iter().map(|s| format!("fn f() {{\n    x = {s};\n    loop {{ {s}\n}} }}")));

    let patterns = [
        "_", "x", "5", "-5", "'a'", "\"ab\"", "1.5", "A", "A..B", "1..=5", "1..", "..5", "-5..-1", "1 | 2 | 3..5", "| 1 | 2", "1 || 2", "!5", "&a", "(1)", "f(1)", "A + 1", "a.b", "S { a: 1 }", "true | false", "null", "mut x", "_ | 5", "x if x > 0", "1 if a", "if", "",
        "E::A", "E::A()", "E::A(x)", "E::A(x, mut y, _, 5, B..C, F::G(z))", "E::A(..)", "E::A(x, ..)", "E::A(.., x)", "E::A(x y)", "E::A(1 | 2, x | y, _ | 3)", "E::A { }", "E::A { x, mut y }", "E::A { x: 5, y: _, z: mut w, .. }", "E::A { x: }", "E::A { mut x: 5 }", "E::A { 5 }", "E::A { x: Some(1 | 2) | None }", "E::A { x", "E::A(x", "E::A(mut)", "E::A(mut Some)", "E::A(x.y)", "E::A(x + 1)", "E::A(\"a\")", "E::A(-1)", "E::A(f(1))", "E::A({ 1 })", "E::", "E::5",
        "Some", "Some(x)", "Some(Some(None))", "Some { x }", "None", "None | Some(5)", "Ok(())", "Ok(_) | Err(..)", "Some::A", "Option::Some(x)", "Some..None", "E::A..E::B", "E::A | F::B(x) | 5",
    ];
    for p in patterns {
        all.push(format!("fn f() {{ match a {{ {p} => 1, _ => 2 }} }}"));
        all.push(format!("fn f() {{ if let {p} = a {{ }} let {p} = a else {{ return; }}; }}"));
        all.push(format!("fn f() {{ while let {p} = a {{ }} }}"));
        all.push(format!("fn f() {{ match a {{ E::X({p}) => {{ }} E::Y {{ x: {p} }} => 1 }} }}"));
    }
    for arms in ["", "1 => 2", "1 => 2,", "1 => 2 3 => 4", "1 => { 2 } 3 => { 4 }", "1 => { 2 }, 3 => 4", "1 => a = 5, 2 => b += 1", "1 => return, 2 => return a, 3 => break, 4 => continue", "1 => return", "1 => break 5", "1 => { 2 } + 3", "1 => if a { } 2 => 3", "1 => if a { 1 } else { 2 }, 2 => 3", "1 => S { a: 1 }, 2 => ()", "1 2", "1 = 2", "1 =>", "1 => let x = 5", "1 => for x in a { }", "1 => a; 2 => b", ", 1 => 2", "1 => 2,, 3 => 4"] {
        all.push(format!("fn f() {{ match a {{ {arms} }} }}"));
        all.push(format!("fn f() {{ x = match S {{ a: 1 }}.a {{ {arms} }}; }}"));
        all.push(format!("fn f() {{ let x = match (S {{ }}) {{ {arms} }} + 1; }}"));
    }

    // definitions of the examples, broken in up to three places
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    // words, single signs, and what is between them; a definition starts at a line that starts with a letter
    let mut definitions: Vec<Vec<String>> = Vec::new();
    for (_, src) in koto_files() {
        for line in src.split_inclusive('\n') {
            if line.starts_with(|c: char| c.is_ascii_lowercase()) || definitions.is_empty() {
                definitions.push(Vec::new());
            }
            let line = line.split("//").next().unwrap(); // (also ends some strings)
            let mut rest = line;
            while let Some(c) = rest.chars().next() {
                let kind = |c: char| if c.is_alphanumeric() || c == '_' { 1 } else if c.is_whitespace() { 2 } else { 0 };
                let n = match rest[1.min(c.len_utf8())..].find('"') {
                    Some(n) if c == '"' => n + 2,
                    _ if kind(c) == 0 => c.len_utf8(),
                    _ => rest.find(|x| kind(x) != kind(c)).unwrap_or(rest.len()),
                };
                definitions.last_mut().unwrap().push(rest[..n].to_string());
                rest = &rest[n..];
            }
            definitions.last_mut().unwrap().push("\n".into());
        }
    }
    let odd: Vec<&str> = "fn inline extern const static let mut struct enum match if else while loop for in break continue return defer as true null \
        ( ) { } [ ] , ; : :: -> => . .. ..= + - * / % = == != < <= > >= && || ! ? & | ^ << >> += -= x y Some None Ok Vec a::b E::A(x) S{a:1} 1 2.5 \"s\" _ type use"
        .split_whitespace()
        .collect();
    for _ in 0..6000 {
        let mut part = definitions[random(definitions.len())].clone();
        for _ in 0..random(4) {
            let at = random(part.len());
            match random(5) {
                0 => part.insert(at, format!(" {} ", odd[random(odd.len())])),
                1 => part[at] = format!(" {} ", odd[random(odd.len())]),
                2 => part[at] = String::new(),
                3 => part.insert(at, part[at].clone()),
                _ => {
                    let other = random(part.len());
                    part.swap(at, other);
                }
            }
        }
        all.push(part.concat());
    }
    let good = all.iter().filter(|s| shown(s).starts_with("Program(")).count();
    assert!(good > 1500 && all.len() - good > 3000, "{good} of {}", all.len());

    let exe = exe("parser_edges", &["--debug", "--verify"]);
    let d = exe.parent().unwrap();
    let all: Vec<(String, String)> = all.into_iter().enumerate().map(|(k, src)| (format!("{k}.k"), src)).collect();
    for (name, src) in &all {
        std::fs::write(d.join(name), src).unwrap();
    }
    for part in all.chunks(500) {
        compare(Command::new(&exe).current_dir(d).args(part.iter().map(|f| &f.0)).output().unwrap(), part);
    }
}
