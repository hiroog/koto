// The reading of the files that a program uses (self/load.k) and the names in them (self/names.k), in koto,
// give what those of the compiler give: the same tree of all files, or the same error at the same place.
// This is the compiler itself with other functions around it, so that its own `load_uses` is what runs here.
#![cfg(windows)] // it runs programs that need the runtime
#![allow(dead_code)]
include!("../src/main.rs");

mod shown;
use std::collections::HashMap;
use std::process::Command;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

// (the tests run there, too)
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

// what self/resolve.k prints for the program at `path`
fn resolved(path: &str, target: codegen::Target, binding: bool) -> String {
    let src = std::fs::read_to_string(path).unwrap();
    let mut prog = ast::Program::default();
    prog.add_file(path.to_string(), &src);
    let done = lexer::lex(&src, 0).and_then(|toks| parser::Parser::new(toks).program()).and_then(|p| {
        let files = std::mem::take(&mut prog.files);
        prog = p;
        prog.files = files;
        load_uses(&mut prog, target, binding)
    });
    match done {
        Ok(()) => shown::short(&format!("{prog:?}")),
        Err(e) => format!("error {}:{}:{} {}", prog.files[e.pos.file as usize].path, e.pos.line, e.pos.col, e.msg),
    }
}

// Why a file cannot be read: Windows says it in its language and with a number, the C runtime in words.
fn same_reasons(s: &str) -> String {
    let Some(end) = s.find("(os error ") else { return s.to_string() };
    if !s.starts_with("error ") {
        return s.to_string();
    }
    let number: String = s[end + 10..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let words = match number.as_str() {
        "2" | "3" => "No such file or directory",
        "5" => "Permission denied",
        "123" => "Invalid argument",
        n => panic!("what does the C runtime say for {n}? {s}"),
    };
    // `cannot read <path>: <reason> (os error 2)`; there is no `: ` in the reason
    let from = s[..end].rfind(": ").unwrap() + 2;
    format!("{}{words}{}", &s[..from], &s[end + 10 + number.len() + 1..])
}

fn exe(test: &str, flags: &[&str]) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    let exe = d.join("resolve.exe");
    let o = Command::new(KOTO).arg("build").arg(root().join("self/resolve.k")).arg("-o").arg(&exe).args(flags).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

// runs self/resolve.k (`c`) for all these programs; gives what the compiler says for each
fn compare(c: Command, paths: &[String], binding: bool) -> Vec<String> {
    compare_for(codegen::Target::Windows, c, paths, binding)
}

fn compare_for(target: codegen::Target, mut c: Command, paths: &[String], binding: bool) -> Vec<String> {
    if target == codegen::Target::Linux {
        c.arg("--target=linux");
    }
    if binding {
        c.arg("--bind");
    }
    let o = c.current_dir(root()).args(paths).output().unwrap();
    assert!(o.status.success(), "{:?} {}", o.status, String::from_utf8_lossy(&o.stderr));
    let clean = |s: &str| s.trim_end_matches('\n').replace('\r', "");
    let got = clean(&String::from_utf8(o.stdout).unwrap());
    let got: Vec<&str> = got.strip_prefix("file ").unwrap().split("\nfile ").collect();
    assert_eq!(got.len(), paths.len());
    let mut all = Vec::new();
    for (path, got) in paths.iter().zip(got) {
        let got = got.strip_prefix(&format!("{path}\n")).unwrap();
        let want = same_reasons(&clean(&resolved(path, target, binding)));
        if got != want {
            let at = got.bytes().zip(want.bytes()).take_while(|(g, w)| g == w).count();
            let part = |s: &str| String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(200).min(s.len())..(at + 200).min(s.len())]).into_owned();
            panic!("{path}\nkoto: {}\nrust: {}", part(got), part(&want));
        }
        all.push(want);
    }
    all
}

#[test]
fn all_examples() {
    let mut all = Vec::new();
    for d in ["examples", "self"] {
        for f in std::fs::read_dir(d).unwrap() {
            let name = f.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".k") {
                all.push(format!("{d}/{name}"));
            }
        }
    }
    all.sort();
    assert!(all.len() > 55);
    // other ways to write a path
    let here = root().to_str().unwrap();
    for f in ["examples/count_names.k", "self/resolve.k"] {
        all.extend([format!("./{f}"), format!(".\\.\\{f}"), format!("self/../{f}"), f.replace('/', "//./"), f.to_uppercase(), format!("{here}\\{f}"), format!("{}/{f}", &here[2..]), format!("{}{f}", &here[..2]), format!("{f}/.")]);
    }
    let exe = exe("names_examples", &["--verify"]);
    for binding in [false, true] {
        for (path, want) in all.iter().zip(compare(Command::new(&exe), &all, binding)) {
            assert!(want.starts_with("Program("), "{path}: {want}");
        }
        // and by the JIT, where every index is checked
        let mut c = Command::new(KOTO);
        c.args(["self/resolve.k", "--debug", "--"]);
        compare(c, &all, binding);
    }
}

// Files that use each other, with one name in several of them, in every place where a name can be.
const FILES: [(&str, &str); 6] = [
    ("a.k", r#"use "c.k";
const N: i64 = 100;
const LIMIT = 7;
static mut count: i64 = 5;
struct Item { a: i32 }
struct Pair<T> { a: T, b: [T; N] }
enum Kind { One, Two(i64) }
type Number = i64;
fn release(x: i64) -> i64 { helper(x) + N }
fn helper(x: i64) -> i64 { deep(x) * 2 }
fn min(a: i64, b: i64) -> i64 { 1000 }
fn uses_min() -> i64 { min(1, 2) }
fn item(x: i32) -> Item { Item { a: x } }
fn kind(k: Kind) -> i64 { match k { Kind::One => 1, Kind::Two(n) => n } }
fn only_a() -> i64 { count += 1; count }
fn both() -> i64 { 1 }
extern fn strlen(s: *u8) -> u64;
extern fn labs(x: Number) -> i32;
extern fn abs(x: i32) -> i32;
extern "msvcrt" fn qsort(p: *void, n: [i64; 3], f: fn(*Item, *void) -> i32, k: Option<Vec<[u8]>>);
"#),
    ("b.k", r#"use "a.k" as a; use "t.k";
struct Item { b: f64 }
enum Kind: i32 { Three = N, Four = LIMIT + 1 }
const N = 3;
const count = 'a';
type Text = *u8;
type Again = Text;
type Loop = a::Number;
fn helper(x: i64) -> i64 { x - 1 }
fn both() -> i64 { 2 }
fn b(x: i64) -> i64 { helper(x) + min(x, 3) + both() + a::both() }
extern fn strlen(s: Again) -> u64;
extern fn labs(x: Loop) -> i32;
extern fn abs(x: i32) -> i32;
extern "msvcrt" fn qsort(p: *void, n: [i64; 4], f: fn(*Item, *void) -> i32, k: Option<Vec<[u8]>>);
"#),
    ("c.k", r#"fn deep(x: i64) -> i64 { x + 1 }
const HIDDEN: i64 = 9;
const LIMIT: i64 = 8;
static table: [i64; LIMIT] = [HIDDEN; LIMIT];
struct Item { c: *Item }
fn both() -> i64 { 3 }
extern fn strlen(s: *void) -> u64;
extern fn abs(x: i32) -> i32;
extern fn abs(x: u32) -> i32;
extern fn qsort(p: *void, n: [i64; 1 + 2], f: fn(*Item, *void) -> i32, k: Option<Vec<[u8]>>);
fn main_of(x: i64) -> ! { loop { } }
"#),
    ("lib/a.k", r#"use "../c.k" as c; use "../t.k" as main;
const N = c::HIDDEN;
fn both() -> i64 { c::both() + N }
fn helper<T>(x: T, f: fn(T) -> T) -> Option<T> { let y: T = f(x); Some(y) }
extern fn qsort(p: *void, n: [i64; 3], f: fn(*Item, *void) -> i32, k: Option<Vec<[u8]>>);
struct Item { d: c::Item, e: *c::Item }
"#),
    ("decls.k", r#"extern fn labs(x: i32) -> i32;
const RAND_MAX = 32767;
struct Item;
fn min(a: i64, b: i64) -> i64 { a }
"#),
    ("t.k", r#"use "a.k";
use "b.k";
use "lib/a.k" as s;
use "decls.k" as d from "test.h";
enum Kind { X, Y }
enum Shape<T> { Dot(T), Line { from: T, to: *Item }, Nothing }
struct Mine { p: s::Item, more: [Number; N], q: Vec<Option<Pair<i64>>>, f: fn(*s::Item) -> Kind }
const TWO: Number = N - 1;
const N: i64 = 2;
const LIMIT = 5;
static count: i64 = 1;
struct Item { a: i64, b: Kind }
fn helper<T, U>(x: T, y: U) -> Option<U> { None }
fn both() -> i64 { s::both() }
static f: fn(i64) -> i64 = s::both;
static mut zeros: [Item; TWO];
extern fn strlen(s: *u8) -> i64;
extern fn labs(x: i32) -> i32;
fn release(x: i64) -> i64 { x + 1 }
fn pick(o: Option<i64>) -> i64 { match o { Some(hidden) => hidden, None => 0 } }
fn at(v: [i64; 3]) -> i64 { let mut HIDDEN = 0; HIDDEN += 1; let v = v; HIDDEN(v); v[HIDDEN] }
fn times(x: i64, release: fn(i64) -> i64) -> i64 { release(x) * release }
fn min(a: i64, b: i64) -> i64 { d::min(a, b) + d::RAND_MAX }
inline fn each<T, Item>(all: [T], x: *Item, f: fn(T) -> Item) {
    for mut a in all, HIDDEN in 0.. { a = f(a) as Item; HIDDEN; }
    for N in N..LIMIT { N; } N;
    for i in 0..5 { let i = i; loop { break; } while i < N { continue; } }
}
fn whole() -> i64 {
    print(release(1)); print(min(1, 2)); print(uses_min()); print(b(10)); print(only_a());
    let x = item(4); print(x.a); let y = &x.a; y[0] -= 1;
    let k = Kind::Y; print(match k { Kind::X => 1, Kind::Y | Kind::Z(3) => 2 });
    let times = times(2); print(times); print(times(times));
    defer { let N = 1; N; } defer release(N);
    let Shape::Line { from, to: mut z } = shape() else { from; return N; }; from;
    if let Some(1..=5) = pick(from) { from } else if let Ok(count) = z { count; } count;
    while let Some(helper) = helper(1, 2) { helper(helper); }
    if N > 1 && let Some(from) = pick(from) && from > N && let Some(count) = pick(count) { from + count } else { from + count }; count;
    while count > N && let Some(count) = pick(count) && helper(count) { let N = count; N; } helper(count);
    match k { LIMIT => LIMIT, N..TWO => { let LIMIT = 1; LIMIT } s::N => 1, _ => LIMIT };
    let q = s::helper::<Number>(1, helper)?; let w: [Item; N] = [Item { b: N, .. }; N]; let e = [N, count][N..LIMIT];
    (f)(N); x.f(count); -N; !count; &zeros[N..]; { let count = N; count } = count;
    size_of::<Pair<Item>>(); { N } release(x as Number); return LIMIT + s::N;
}
"#),
];

fn write(d: &Path, name: &str, text: &str) {
    let p = d.join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn directory(test: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn edges_and_errors() {
    let d = directory("names_edges");
    FILES.iter().for_each(|f| write(&d, f.0, f.1));
    write(&d, "empty.k", "");
    write(&d, "two.dots.k", "const N = 1;");
    write(&d, "lib/two.dots.k", "const N = 2;");
    write(&d, "lib/.k", "const N = 3;");
    write(&d, "x.k.k", "const N = 4;");
    write(&d, "日本/É.k", "const 名 = 1; use \"é.k\";");
    write(&d, "日本/n.k", "const N = 5; use \"É.k\"; use \"é.k\" as e;");
    write(&d, "has_main.k", "use \"nothing.k\"; fn f() {} fn main() {}");
    write(&d, "bad_word.k", "const A = 1;\nconst B = $;");
    write(&d, "bad_tree.k", "const A = 1;\nconst B;");
    write(&d, "deep_error.k", "use \"a.k\";\n\n use \"lib/uses_bad.k\"; use \"nothing.k\";");
    write(&d, "lib/uses_bad.k", "use \"../bad_tree.k\" as b;");
    write(&d, "unread.k", "use \"decls.k\" from \"a.h\"; use \"lib/unread.k\"; const N = 1;");
    write(&d, "lib/unread.k", "use \"../decls.k\" from \"a.h\"; use \"nothing.k\" from \"a.h\";");
    write(&d, "consts.k", "const LIMIT = 7; const OTHER = 8; fn f() { let OTHER = 1; }");
    write(&d, "consts_2.k", "use \"consts.k\"; const OTHER = 9;");
    write(&d, "options.k", "enum Option<T> { None, Some(T) } struct Result { a: i64 } fn alloc() {} const abs = 1;");
    write(&d, "loops.k", "type A = *B; type B = *A; struct S { a: i64 } extern fn f(x: A); extern fn g() -> !; extern fn h(x: S) -> S; extern fn k(x: Option<A>, y: [A], z: Vec<A>); extern fn m(f: fn(A) -> S); extern fn n(x: [A; M]); const M = 1;");
    write(&d, "loops_2.k", "type A = *C; type C = *A; struct S { a: i64 } extern fn f(x: A); extern fn g(); extern fn h(x: S) -> S; extern fn k(x: Option<C>, y: [C], z: Vec<C>); extern fn m(f: fn(C) -> *S); extern fn n(x: [C; M]); const M = 1;");
    std::fs::write(d.join("not_utf8.k"), b"const A = \"\xff\";").unwrap();
    write(&d, "lib/x.k.k", "const N = 6;");
    write(&d, "named_main.k", "const main = 1; fn f() { main; }");
    write(&d, "one.k", "extern fn f(x: i64); extern fn g(x: i64); extern fn g(x: u8); extern fn h(x: [u8; 3]); extern fn k(x: Option<i64>); extern fn m(f: fn(i64) -> i64);");
    write(&d, "two.k", "extern fn f(x: i64); extern fn f(x: u8); extern fn g(x: u8); extern fn h(x: [u8; 4]); extern fn k(x: Option<u8>); extern fn m(f: fn(u8) -> i64);");
    write(&d, "three.k", "extern fn f(x: u8); extern fn g(x: u8); extern fn h(x: [u8; 1 + 2]); extern fn k(x: Option<i64>); extern fn m(f: fn(i64) -> u8);");
    let mut all: Vec<String> = [
        "fn min() {} fn f() { min(); }", "use \"b.k\"; use \"a.k\"; enum X<Item> { A(Item) } const C: Item = 1;", "use \"x.k.k\" as x; use \"lib/x.k.k\" as y; const N = 1; fn f() { x::N; y::N; }", "use \"named_main.k\" as m; fn main() { m::main; main(); }", "use \"named_main.k\";",
        "use \"one.k\" as a; use \"two.k\" as b; use \"three.k\" as c;", "use \"three.k\" as c; use \"two.k\" as b; use \"one.k\" as a;", "use \"one.k\"; use \"two.k\"; use \"three.k\"; fn x() { h(1); }",
        "use \"decls.k\" as d from \"a.h\"; fn f() { match x { Some(d::min) => 1 } }", "use \"consts_2.k\"; fn f() { let S::A(LIMIT) = 1 else { let x = LIMIT; }; LIMIT; }", "use \"consts_2.k\"; fn f() { let S::A(OTHER, LIMIT) = LIMIT(1) else { return; }; LIMIT; }", "use \"b.k\"; use \"a.k\"; fn f() {\n let\n Kind::A(x) = 1 else { }; }",
        "", "fn main() {}", "use \"empty.k\";", "use \"t.k\"; fn f() {}", "use \"p0.k\";", "use \"nothing.k\";", "use \"nothing.k\" from \"a.h\";", "use \"lib/nothing.k\" as x from \"a.h\", \"b.h\"; fn f() { x::y(); }", "use \"\";", "use \"lib\";", "use \"a.k\\0b\";", "use \"no?.k\";", "use \"not_utf8.k\";", "use \"nothing/../a.k\";",
        "use \"has_main.k\";", "use \"bad_word.k\";", "use \"bad_tree.k\";", "use \"deep_error.k\";", "use \"empty.k\"; use \"unread.k\";", "use \"unread.k\"; fn f() { N; min(1, 2); }",
        "use \"a.k\"; use \"./A.K\" as x; use \"lib/../a.k\" as y; use \"lib//.//..\\\\a.k\" as z; fn f() { x::both(); y::both(); z::both(); both(); }", "use \"a.k \"; use \"a.k.\"; use \"a.k\";",
        "use \"two.dots.k\"; use \"lib/two.dots.k\" as l; use \"lib/.k\" as k; use \"x.k.k\" as x; fn f() { N; l::N; k::N; x::N; } const N = 5;", "use \"x.k.k\" as x; use \"lib/../two.dots.k\" as t; use \"日本/n.k\" as n; use \"./日本/../日本/É.k\"; const N = 1; fn f() { n::N; 名; }",
        "use \"a.k\" as a; fn a() {}", "use \"a.k\" as a; struct a {}", "use \"a.k\" as a; enum a { B } const a = 1;", "use \"a.k\" as a; type a = i64; extern fn a();", "use \"b.k\"; use \"a.k\" as N; use \"a.k\" as f; const N = 1; fn f() {}", "use \"a.k\" as a; fn f(a: i64) { a; a::both(); let a = a::N; a(a); }",
        "use \"options.k\"; fn f(x: Option<i64>, y: Result) { alloc(); abs(1); Some(1); abs; }", "use \"options.k\" as o; fn f(x: Option<i64>, y: Result) { alloc(); abs(1); o::alloc(); o::abs; }", "use \"options.k\" as o; fn f(x: o::Option<i64>) {}", "use \"options.k\"; enum Option { A } fn alloc() {} fn abs() {} fn f() { let abs = abs(); alloc(); }", "use \"options.k\"; fn f() { let abs = 1; abs(2); match x { Some(abs) => 1, _ => 2 } }", "use \"options.k\" as o; fn f() { let abs = 1; abs(2); abs; }",
        "use \"consts_2.k\"; fn f(LIMIT: i64) { LIMIT; LIMIT(1); { let LIMIT = LIMIT; } match LIMIT { Some(LIMIT) => LIMIT, _ => LIMIT } }", "use \"consts_2.k\"; fn f() { LIMIT; }", "use \"consts_2.k\"; fn f() { match x { S::A(LIMIT, y) | S::B { x: LIMIT, y } => LIMIT(y), _ => LIMIT } }", "use \"consts_2.k\"; fn f() { let S::A(LIMIT) | Some(LIMIT) = 1 else { LIMIT; }; LIMIT; }", "use \"consts_2.k\"; fn f() { match x { S::A(x) | S::B(OTHER) => 1 } }", "use \"consts_2.k\"; fn f(x: i64) { let OTHER = OTHER; OTHER; for LIMIT in 0..LIMIT {} }", "use \"consts_2.k\"; fn f() { for LIMIT in a, y in LIMIT { } }", "use \"consts_2.k\"; use \"consts.k\"; fn f() { let OTHER = 1; OTHER; let LIMIT = 1; LIMIT; }", "use \"consts_2.k\"; use \"consts.k\"; fn f() { OTHER; }", "use \"consts_2.k\"; use \"consts.k\"; fn f() { match x { Some(OTHER) => 1 } }",
        "use \"consts.k\" as c; fn f() { match x { Some(c::LIMIT) => 1 } }", "use \"consts.k\" as c; fn f() { match x { Some(c::f) => 1 } }", "use \"consts.k\" as c; fn f() { match x { Some(c::nothing) => 1 } }", "use \"consts.k\"; fn f() { match x { Some(LIMIT | 5) => 1 } }", "use \"consts.k\"; fn f() { match x { Some(f) => f(1), A { f } => f, LIMIT => 5 } f; }",
        "use \"consts.k\" as c; fn f(x: c::Nothing, y: c::LIMIT) {}", "use \"consts.k\" as c; fn f() { c::Nothing {}; }", "use \"consts.k\" as c; fn f() { c::A::B; }", "use \"consts.k\" as c; fn f() { LIMIT; }", "use \"consts.k\" as c; fn f(x: LIMIT) { nothing; nothing(); Nothing::A; Nothing {}; }", "use \"consts.k\" as c; const LIMIT = c::LIMIT; fn f() { c::OTHER; LIMIT; }",
        "use \"loops.k\"; use \"loops_2.k\";", "use \"loops.k\"; use \"loops_2.k\"; fn x() { f(1); g(); h(1); k(1); m(1); n(1); }", "use \"loops.k\"; use \"loops_2.k\"; extern fn f(x: *i64); extern fn g() -> *Kind; extern fn k(x: Option<i64>, y: i64); fn x() { f(1); }", "use \"loops.k\" as a; use \"loops_2.k\" as b; extern fn f(x: *i64); extern fn f(x: *i64); fn x() { f(1); a::f(1); b::f(1); }",
        "use \"a.k\" as a; extern fn strlen(s: *u8) -> u64; extern fn strlen(s: *Nothing) -> u64; fn f() { strlen(1); a::strlen(1); }", "use \"a.k\"; extern fn strlen(s: Kind, t: [i64; both()]) -> u64;", "use \"a.k\" as a; extern fn strlen(s: a::Nothing);", "use \"a.k\" as a; extern fn strlen(s: [u8; a::nothing]);", "use \"a.k\" as a; extern fn strlen(s: [u8; { let N = 1; a::N + N }]) -> [a::Item; a::N];",
        "use \"b.k\"; fn f() { helper(1); a::helper(2); both(); N; }", "use \"b.k\"; fn f() { uses_min(); }", "use \"b.k\"; use \"a.k\"; fn f(x: Item) { }", "use \"b.k\"; use \"a.k\"; fn f() { Item { b: 1 }; }", "use \"b.k\"; use \"a.k\"; fn f() { Kind::One; }", "use \"b.k\"; use \"a.k\"; fn f() { match x { Kind::One => 1 } }", "use \"b.k\"; use \"a.k\"; fn f() { let both = 1; both(1); }", "use \"b.k\"; use \"a.k\"; fn f() { let both = 1; both; }",
        "use \"b.k\"; use \"a.k\"; const X: i64 = both();", "use \"b.k\"; use \"a.k\"; static X: [i64; N];", "use \"b.k\"; use \"a.k\"; enum X { A(Item) }", "use \"b.k\"; use \"a.k\"; enum X: Item { A }", "use \"b.k\"; use \"a.k\"; enum X { A = N }", "use \"b.k\"; use \"a.k\"; struct X<Item> { a: Item, b: Kind }", "use \"b.k\"; use \"a.k\"; type X = fn(*[Vec<Item>]) -> i64;", "use \"b.k\"; use \"a.k\"; type X = fn(i64) -> Item;",
    ]
    .map(String::from)
    .to_vec();
    let slashes = d.to_str().unwrap().replace('\\', "/");
    all.push(format!("use \"{slashes}/a.k\"; use \"a.k\"; use \"{}/b.k\";", &slashes[2..]));
    all.push(format!("use \"{}a.k\";", &slashes[..2]));
    // everything that a function can have, with a name that is in two files in each place
    for s in ["N;", "N + 1;", "1 + N;", "-N;", "&N;", "N?;", "N.x;", "N[1];", "a[N];", "[N; 1];", "[1; N];", "[1, N];", "a[N..];", "a[..N];", "a[1..N];", "N(1);", "a(1, N);", "a::<[i64; N]>(1);", "(a)(N);", "(N)(1);", "S { a: N };", "S::A(N);", "S::A { x: N };", "1 as [i64; N];", "N as i64;", "if N { }", "if 1 { N }", "if 1 { } else { N }", "match N { }", "match 1 { N => 1 }", "match 1 { 1..N => 1 }", "match 1 { N..1 => 1 }", "match 1 { 1 | N => 1 }", "match 1 { S::A(1..=N) => 1 }", "match 1 { 1 => N }", "{ N }",
        "let x = N;", "let x: [i64; N] = 1;", "let S::A(1..=N) = 1 else { };", "let S::A(x) = N else { };", "let S::A(x) = 1 else { N };", "let S::A(x): [i64; N] = 1 else { };", "x = N;", "N = 1;", "N += 1;", "while N { }", "while 1 { N; }", "loop { N; }", "for i in N..1 { }", "for i in 0..N { }", "for i in 0..1 { N; }", "for x in N { }", "for x in a, i in N.. { }", "for x in a { N; }", "return N;", "defer N; 1", "N", "let N = N;"] {
        for head in ["use \"b.k\"; use \"a.k\";", "use \"a.k\" as x;", "use \"b.k\" as x; const N = 1;"] {
            all.push(format!("{head} fn f() {{ let y = 1; {s} }}"));
        }
        // a local variable that is a constant somewhere: from here on, and up to the end of its block
        for (before, after) in [("let N = 0;", ""), ("{ let N = 0; }", ""), ("", "N;"), ("let N = 0; {", "} N;")] {
            all.push(format!("use \"consts_2.k\"; fn f() {{ {before} {s} {after} }}").replace('N', "LIMIT"));
        }
    }
    let paths: Vec<String> = (0..all.len()).map(|k| d.join(format!("p{k}.k")).to_str().unwrap().to_string()).collect();
    for (path, src) in paths.iter().zip(&all) {
        std::fs::write(path, src).unwrap();
    }
    let exe = exe("names_edges", &["--debug", "--verify"]);
    let mut said = Vec::new();
    for binding in [false, true] {
        for part in paths.chunks(100) {
            said.extend(compare(Command::new(&exe), part, binding));
        }
    }
    assert!(said.iter().filter(|s| s.starts_with("Program(")).count() > 200);
    for what in MESSAGES.iter().chain(&["cannot read", "(`koto bind ", "cannot contain NULs", "valid UTF-8", "`main` belongs in the program", "bad_word.k:2:11 ", "bad_tree.k:2:8 "]) {
        assert!(said.iter().any(|s| s.starts_with("error ") && s.contains(what)), "nothing gives {what}");
    }
}

// `use .. for`: the files of another target are not read, and what is in them is not there.
#[test]
fn files_for_a_target() {
    let d = directory("names_targets");
    write(&d, "w.k", "const N = 1; fn only_w() {} fn name() {}");
    write(&d, "l.k", "use \"w.k\" for windows; const N = 2; fn only_l() {} fn name() {}");
    write(&d, "both.k", "use \"w.k\" as os for windows; use \"l.k\" as os for linux; fn name() { os::name(); os::N; }");
    write(&d, "bad.k", "const = 1;");
    let programs = [
        "use \"w.k\" for windows; use \"l.k\" for linux; fn main() { name(); N; }", "use \"both.k\"; fn main() { name(); }", "use \"w.k\" as os for windows; use \"l.k\" as os for linux; const N = 3; fn main() { os::name(); os::N; N; }",
        "use \"w.k\" as os for windows; use \"l.k\" as os for linux; fn main() { os::only_w(); }", "use \"w.k\" as os for windows; use \"l.k\" as os for linux; fn main() { os::only_l(); }", "use \"w.k\" as os for windows; fn os() {}", "use \"w.k\" for windows; fn main() { only_w(); }",
        "use \"nothing.k\" for linux; fn main() {}", "use \"nothing.k\" for windows; fn main() {}", "use \"bad.k\" for linux; fn main() {}", "use \"bad.k\" for windows; fn main() {}",
        "use \"w.k\" for linux; use \"w.k\" as w; fn main() { w::N; N; }", "use \"nothing.k\" from \"a.h\" for windows; use \"nothing.k\" from \"b.h\" for linux; fn main() { f(); }",
    ];
    let paths: Vec<String> = (0..programs.len()).map(|k| d.join(format!("p{k}.k")).to_str().unwrap().to_string()).collect();
    paths.iter().zip(programs).for_each(|(path, src)| std::fs::write(path, src).unwrap());
    let exe = exe("names_targets", &["--debug", "--verify"]);
    let good = [codegen::Target::Windows, codegen::Target::Linux].map(|target| {
        let said = compare_for(target, Command::new(&exe), &paths, false);
        compare_for(target, Command::new(&exe), &paths, true);
        said.iter().enumerate().filter(|s| s.1.starts_with("Program(")).map(|s| s.0).collect::<Vec<_>>()
    });
    assert_eq!(good, [vec![0, 1, 2, 3, 6, 7, 9], vec![0, 1, 2, 4, 5, 6, 8, 10, 11]]);
}

// Types that lead to themselves, next to one that has no name. (Code generation has an error for them.)
#[test]
fn types_without_an_end() {
    let d = directory("names_loops");
    write(&d, "a.k", "type A = B; type B = A; extern fn f(x: A); extern fn g(x: *i64, y: i64); extern fn h(x: A, y: A);");
    write(&d, "t.k", "use \"a.k\"; type C = C; extern fn f(x: *i64); extern fn g(x: C, y: C); extern fn h(x: *i64, y: C);");
    write(&d, "b.k", "type A = *B; type B = [A]; type D = Option<D>; extern fn f(x: A); extern fn g(x: fn(A) -> B); extern fn h(x: D);");
    write(&d, "u.k", "use \"b.k\"; type C = *[C]; extern fn f(x: *[C]); extern fn g(x: fn(*[*i64]) -> C); extern fn h(x: Option<Option<C>>);");
    let mut c = Command::new(KOTO);
    c.arg(root().join("self/resolve.k")).args(["--debug", "--"]);
    let mut paths = ["t.k", "u.k"].map(|p| d.join(p).to_str().unwrap().to_string()).to_vec();
    // two files with types like these, and one that uses both
    let mut x = 1u64;
    let mut pick = |n: u64| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    fn ty(pick: &mut dyn FnMut(u64) -> u64, names: &str, depth: u32) -> String {
        let inside = |pick: &mut dyn FnMut(u64) -> u64| ty(pick, names, depth + 1);
        match pick(if depth < 3 { 9 } else { 4 }) {
            0..3 => names[pick(3) as usize..][..1].to_string(),
            3 => "i64".to_string(),
            4 | 5 => format!("*{}", inside(pick)),
            6 => format!("[{}]", inside(pick)),
            7 => format!("Option<{}>", inside(pick)),
            _ => format!("fn({}) -> {}", inside(pick), inside(pick)),
        }
    }
    for k in 0..100 {
        for (file, names) in [("l", "ABC"), ("m", "DEF")] {
            let mut text = String::new();
            names.chars().for_each(|n| text += &format!("type {n} = {}; ", ty(&mut pick, names, 0)));
            (0..6).for_each(|n| text += &format!("extern fn f{n}(x: {}); ", ty(&mut pick, names, 0)));
            write(&d, &format!("{file}{k}.k"), &text);
        }
        write(&d, &format!("r{k}.k"), &format!("use \"l{k}.k\"; use \"m{k}.k\"; fn g() {{ f0(1); }} fn main() {{}}"));
        paths.push(d.join(format!("r{k}.k")).to_str().unwrap().to_string());
    }
    let said = compare(c, &paths, false);
    assert!(said[..2].iter().all(|s| s.starts_with("Program(")), "{said:?}");
    // some declarations are the same and some are not
    let same = said[2..].iter().filter(|s| s.starts_with("Program(")).count();
    assert!((10..90).contains(&same), "{same}");
    // the compiler itself comes to an end as well
    write(&d, "main.k", "use \"a.k\"; extern fn f(x: *i64); fn main() {}");
    let o = Command::new(KOTO).arg(d.join("main.k")).output().unwrap();
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && said.contains("a.k:1:1: error: type `A` is defined by itself"), "{said}");
}

// all errors of src/names.rs
const MESSAGES: [&str; 7] = [
    "is also the name of a file here", "there is no type `", "there is no function, constant or static `", ": write `use \"..\" as file;` for one of them", "unknown name `", ", which this file does not `use`", "is a constant, but a name in here is a new variable",
];

// FILES, with some names in the place of others
#[test]
fn other_names() {
    let d = directory("names_random");
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    // names, and what is between them; not the `use` lines
    let parts = |s: &str| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let is_name = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic());
        for c in s.chars() {
            match out.last_mut() {
                Some(l) if (c.is_ascii_alphanumeric() || c == '_') == is_name(l) => l.push(c),
                _ => out.push(c.into()),
            }
        }
        out
    };
    let split: Vec<(&str, Vec<&str>, Vec<String>)> = FILES
        .iter()
        .map(|(name, text)| {
            let (uses, rest): (Vec<&str>, Vec<&str>) = text.split_inclusive('\n').partition(|l| l.starts_with("use "));
            (*name, uses, parts(&rest.concat()))
        })
        .collect();
    let words: Vec<String> = "N LIMIT HIDDEN TWO count Item Pair Kind Number Text Shape release helper min both deep item b f s a d x T abs strlen labs qsort RAND_MAX table main_of s::N s::Item s::both s::helper d::min d::Item d::labs a::N a::both c::Item c::HIDDEN i64 u8 void Option print"
        .split(' ')
        .map(String::from)
        .collect();
    let keywords = "fn inline extern const static let mut struct enum type match if else while loop for in break continue return defer as true false null use Some None Ok Err Vec main";
    let mut paths = Vec::new();
    let mut files = Vec::new();
    for k in 0..1500 {
        let d = d.join(k.to_string());
        for (name, uses, rest) in &split {
            // sometimes without one of the files, or with a name for it
            let mut head = String::new();
            for u in uses {
                head += &match random(12) {
                    0 => String::new(),
                    1 if !u.contains(" as ") => u.replacen("\";", ["\" as a;", "\" as c;", "\" as both;"][random(3)], 1),
                    _ => u.to_string(),
                };
            }
            let mut rest = rest.clone();
            for _ in 0..random(4) {
                let at = random(rest.len());
                // (not in a `type`: one that leads to itself can keep src/names.rs busy for ever)
                let line = rest[..at].iter().rposition(|x| x.contains('\n')).map_or(0, |n| n + 1);
                if rest[line] != "type" && rest[at].starts_with(|c: char| c.is_ascii_alphabetic()) && !keywords.split(' ').any(|w| w == rest[at]) {
                    let word = &words[random(words.len())];
                    let new = at > 1 && ["fn", "struct", "enum", "const", "static", "type", "let", "mut", "for"].contains(&rest[at - 2].as_str()) || rest.get(at + 1).is_some_and(|x| x.starts_with(": "));
                    let known = word.split_once("::").is_none_or(|(file, _)| !new && head.contains(&format!(" as {file}")));
                    if known {
                        rest[at] = word.clone();
                    }
                }
            }
            files.push((d.clone(), *name, head + &rest.concat()));
        }
        paths.push(d.join("t.k").to_str().unwrap().to_string());
        paths.push(d.join("b.k").to_str().unwrap().to_string());
        if k % 4 == 0 {
            paths.push(d.join("lib/a.k").to_str().unwrap().to_string());
        }
    }
    // (as they are, they are a good program)
    let base = directory("names_base");
    FILES.iter().for_each(|f| write(&base, f.0, f.1));
    paths.push(base.join("t.k").to_str().unwrap().to_string());
    let exe = exe("names_random", &["--debug"]);
    let programs: Vec<&[String]> = paths.chunks(100).collect();
    // (four at a time)
    std::thread::scope(|scope| {
        for part in files.chunks(files.len().div_ceil(4)) {
            scope.spawn(move || part.iter().for_each(|f| write(&f.0, f.1, &f.2)));
        }
    });
    let said: Vec<String> = std::thread::scope(|scope| {
        let all: Vec<_> = programs.chunks(programs.len().div_ceil(4)).map(|some| {
            let exe = &exe;
            scope.spawn(move || some.iter().flat_map(|part| [false, true].into_iter().flat_map(|b| compare(Command::new(exe), part, b)).collect::<Vec<_>>()).collect::<Vec<_>>())
        }).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let mut kinds: HashMap<&str, usize> = HashMap::new();
    for s in &said {
        let kind = if s.starts_with("Program(") { "tree" } else { MESSAGES.iter().find(|m| s.contains(*m)).copied().unwrap_or("syntax") };
        *kinds.entry(kind).or_default() += 1;
    }
    let last = said.last().unwrap();
    println!("{kinds:?}");
    assert!(last.starts_with("Program("), "{last}");
    // (names of constants in patterns: only in `edges_and_errors`)
    assert!(kinds["tree"] > 1500 && MESSAGES[..6].iter().all(|m| kinds.get(m).is_some_and(|&n| n > 20)), "{kinds:?}");
}
