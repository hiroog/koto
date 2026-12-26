// The type checker in koto (self/types.k, self/check.k) finds what the compiler finds: the same layouts, constants
// and types, or the same error at the same place.
// This is the compiler itself with other functions around it. Its type checker makes machine code as it goes, so
// what it finds is written down on the way (src/codegen/trace.rs, which is only there in a test).
#![cfg(windows)] // it runs programs that need the runtime
#![allow(dead_code)]
include!("../src/main.rs");
include!("shared/clif.rs");

use codegen::trace;
use std::process::Command;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

// what self/typed.k prints for the program at `path`
fn typed(path: &str) -> String {
    let src = std::fs::read_to_string(path).unwrap();
    let mut prog = ast::Program::default();
    prog.add_file(path.to_string(), &src);
    trace::TRACE.with(|t| t.borrow_mut().clear());
    let done = lexer::lex(&src, 0).and_then(|toks| parser::Parser::new(toks).program()).and_then(|p| {
        let files = std::mem::take(&mut prog.files);
        prog = p;
        prog.files = files;
        load_uses(&mut prog, codegen::Target::Windows, false)?;
        let opts = codegen::Options { target: codegen::Target::Windows, opt_speed: false, verify: false, print_clif: false, print_asm: false, debug: false };
        codegen::compile_object(&prog, &opts).map(|_| ())
    });
    let mut out = trace::TRACE.with(|t| t.take());
    match done {
        Err(e) if e.msg != trace::DONE => out += &format!("error {}:{}:{} {}\n", prog.files[e.pos.file as usize].path, e.pos.line, e.pos.col, e.msg),
        _ => {}
    }
    out
}

fn exe(test: &str, flags: &[&str]) -> PathBuf {
    build_with_clif(test, "self/typed.k", flags)
}

// what is compared: line ends do not count, nor in which words the system says why it cannot read a file
fn clean(s: &str) -> String {
    let s = s.trim_end_matches('\n').replace('\r', "");
    match s.starts_with("error ") && s.contains(" cannot read ") {
        true => s[..s.find(" cannot read ").unwrap()].to_string(),
        false => s,
    }
}

// the first line that differs, with some before it
fn difference(got: &str, want: &str) -> String {
    let (g, w): (Vec<&str>, Vec<&str>) = (got.lines().collect(), want.lines().collect());
    let n = g.iter().zip(&w).take_while(|(g, w)| g == w).count();
    let line = |x: &[&str]| x.get(n).copied().unwrap_or("(the end)").to_string();
    format!("line {}, after {:?}\nkoto: {}\nrust: {}", n + 1, &g[n.saturating_sub(3)..n], line(&g), line(&w))
}

// Runs self/typed.k for all these programs, and the compiler. Gives what the compiler says, and which differ.
fn compare_some(mut c: Command, paths: &[String]) -> (Vec<String>, Vec<String>) {
    let o = c.current_dir(root()).args(paths).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{:?} {} {:?}", o.status, String::from_utf8_lossy(&o.stderr), paths);
    let got: Vec<&str> = out.strip_prefix("file ").unwrap().split("\nfile ").collect();
    assert_eq!(got.len(), paths.len());
    let (mut all, mut bad) = (Vec::new(), Vec::new());
    for (path, got) in paths.iter().zip(got) {
        if let Ok(d) = std::env::var("KOTO_EXPECTED") {
            std::fs::write(Path::new(&d).join(path.replace(['/', '\\', ':'], "_")), typed(path)).unwrap(); // (to compare by hand)
        }
        let (got, want) = (clean(got.strip_prefix(path.as_str()).unwrap().trim_start_matches(['\r', '\n'])), clean(&typed(path)));
        if got != want {
            bad.push(format!("{path}\n{}", difference(&got, &want)));
        }
        all.push(want);
    }
    (all, bad)
}

// the same, on four threads
fn compare(command: &(dyn Fn() -> Command + Sync), paths: &[String]) -> Vec<String> {
    let parts: Vec<&[String]> = paths.chunks(paths.len().div_ceil(4).min(100)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(part) = parts.get(k) else { break };
                let r = compare_some(command(), part);
                done.lock().unwrap().push((k, r));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    let bad: Vec<&String> = done.iter().flat_map(|d| &d.1.1).collect();
    assert!(bad.is_empty(), "{} of {} differ\n{}", bad.len(), paths.len(), bad.iter().take(12).map(|s| s.as_str()).collect::<Vec<_>>().join("\n\n"));
    done.into_iter().flat_map(|d| d.1.0).collect()
}

fn programs_in(dir: &str) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(root().join(dir)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".k")).map(|n| format!("{dir}/{n}")).collect();
    all.sort();
    all
}

#[test]
fn all_examples() {
    let mut all = programs_in("examples");
    all.extend(programs_in("self"));
    assert!(all.len() > 60);
    let exe = exe("check_examples", &["--verify"]);
    let said = compare(&|| Command::new(&exe), &all);
    // what is not a program has no `main`
    for (path, said) in all.iter().zip(&said) {
        let last = said.lines().last().unwrap();
        assert!(!last.starts_with("error ") || last.ends_with("no `fn main()` found"), "{path}: {last}");
    }
    // and by the JIT, where every index is checked
    compare(&|| { let mut c = Command::new(KOTO); c.args(["self/typed.k", "--debug", "--"]); c }, &all);
}

// Declarations of every kind. `other_declarations` puts other words in the place of some.
const DECLS: &str = r#"const N: i64 = 3;
const M: i64 = N * 2 + 1;
const PLAIN = 7 * 2 - 1;
const HALF = 0.5;
const THIRD: f32 = 1.0 / 3.0;
const BIG: u64 = 0xFFFF_FFFF_FFFF_FFFF;
const LOW: i8 = -128;
const WORD: u16 = BIG as u16 >> 3;
const SIZE: i32 = size_of::<Pair<Row, u8>>() + N as i32;
const LETTER = 'a';
const YES: bool = N < 4 && !(HALF == 0.25) || LOW > 0;
const COLOR: Color = Color::Green;
const NUMBER: i64 = Color::Blue as i64 % 7 << 2;
const MASK: u32 = !0 ^ 0xF0 & 0x3C | 1;
const CUT: u8 = 300.7 as u8 - 5;
type Number = i64;
type Row = [f32; N];
type Text = [u8];
type Act = fn(*Item, Number) -> *Item;
type Maybe = Option<Number>;
enum Color { Red, Green = 5, Blue }
enum Wide: i64 { Low = -5, High = 5000000000 }
enum Small: u8 { A, B = 254, C }
enum Neg { A = -300, B }
enum Shape { Dot, Line(f32, f32), Box { at: Row, size: u8, next: *Shape }, Many(Vec<Shape>), Name(Text) }
enum Tree<T> { Leaf(T), Node { left: *Tree<T>, right: *Tree<T>, n: [T; N] }, Nothing }
struct Item { a: u8, b: i32, c: Color, d: bool, e: Shape, f: Row }
struct Pair<A, B> { a: A, b: B, c: [A; 2] }
struct List<T> { all: Vec<T>, last: Option<T>, next: *List<T>, act: fn(T) -> bool }
struct Handle;
struct Lanes { x: f32, v: f32x8, w: i32x4, h: *Handle, p: *void }
struct Deep { a: Pair<Item, Maybe>, b: Result<Tree<u16>, Text>, c: Act, d: List<Pair<u8, Small>> }
static zero: i32;
static mut count: Number = N + M;
static table: [Item; 2] = [Item { a: 1, .. }, Item { a: LETTER, b: -1, c: Color::Blue, d: YES, e: Shape::Line(1.0, HALF), f: [0.5; N] }];
static names: [Text; N] = ["a", "bc", ""];
static act: fn(*void) -> i32 = back;
static tree: Tree<i32> = Tree::Node { left: null, right: null, n: [1, 2, 3] };
static some: Maybe = Some(M);
static done: Result<(), i32> = Err(-1);
static list: List<u8> = List { all: Vec<u8>::new(), .. };
static pair: Pair<Color, f32> = Pair { b: 1.5, a: COLOR, c: [Color::Red, Color::Green] };
static raw: *u8 = "text";
extern fn strlen(s: *u8) -> u64;
extern "msvcrt" fn qsort(p: *void, n: u64, size: u64, f: fn(*void, *void) -> i32);
extern "msvcrt" fn abs(x: i32) -> i32;
extern "MSVCRT" fn abs(x: i32) -> i32;
extern fn give(x: Lanes, y: Color) -> Item;
extern fn back(p: *void) -> i32 { 1 }
fn plain(a: Item, b: Text, c: [Row; 2]) -> Maybe { None }
fn needs(f: fn(Text) -> bool, x: Number) -> i64 { x }
fn log(n: i64, text: Format) { print(text); }
fn made<T, U>(x: T, f: fn(T) -> U, all: [T], more: Pair<T, U>) -> Option<U> { Some(f(x)) }
inline fn small(f: Act, x: *Item) -> *Item { return f(x, 1); }
fn main() { }
"#;

// what an error about a declaration says
const DECLARED: [&str; 58] = [
    "struct `", "type `", "is defined by itself", "write the type: `const ", "a constant is a number, a `bool` or", "constant: expected", "array length must be from 1", "array length must be an integer", "does not fit in",
    "is not a constant, or needs", "` is not a constant", "cannot use `size_of`", "can only be an enum without values", "cannot apply ", "cannot cast ", "differ: `", "a constant is needed here", "is not defined for", "division by zero in a constant",
    "overflow in a constant division", "cannot shift", "contains itself by value", "field `", "only the name of", "is not a type with types as parameters", "`void` is only used as", "write the types: `", "a `Format` can only be", "unknown type `",
    "cannot cross the C calling", "by value is supported only when calling C", "takes ", "leads to types inside types without end", "cannot be `()`", "unknown enum `", "has no variant", "write `", "has no field `", "given twice", "missing field `",
    "the tag of an enum is an integer", "has no variants", "the number of a variant is an integer literal", "variant `", "have the same number", "the number of `", "do not fit in an i32", "of `Box<T>` uses", "function `", "`main` cannot have types", "`main` cannot be `extern`",
    "`main` cannot be `inline`", "is declared here as", "is declared here in", "C would get different values", "` has size 0", "static initializer: expected", "a static needs a constant",
];

fn directory(test: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// what an error in a function says
const BODIES: [&str; 151] = [
    "main must be `fn main()` or `fn main() -> i64`", "unknown name `", "`, found `", " elements, found ", " (`x[..]` is a slice of the whole array `x`)", " (`p[0..n]` is a slice of `n` elements)",
    " (`v[..]` is a slice of the elements of a `Vec`)", " (of a pointer to a `Vec`, `v[0][a..b]` is a slice of the", " (`s.ptr` is the pointer in a slice `s`)", " (get the value out with `?`, `let .. else` or `match`)",
    ": expected `", "`, but its body ends with `", "` must not return (`-> !`): end it with a `loop` without", "` may be an `Err`, and nothing looks at it: hand it on with", "initializer of `",
    "left side of assignment is not assignable", "while condition", "for-range must be over integers, found `", "range end", "`break`/`continue` outside of a loop", "return value",
    "a `for` goes over arrays, slices and ranges (`a..b`)", "` cannot be `mut`: declare `", "` cannot be `mut`: the array has no name, so nothing could", "`: go over what it points to (`p[0]`)",
    "a pointer does not know how many elements there are: go", " elements, but here the length is ", "`: declare it with `let mut`", "cannot assign to a temporary value", "`: declare it with `", "static mut",
    "` is a koto function here, not a value: it can be called,", "` is a `Format`: it can only stand where a format string", "` uses koto's own calling convention; only an `extern fn`", "unknown variable `",
    "vector lane index must be a constant 0..", "only pointers, arrays and slices can be indexed, found `", "index must be an integer, found `", "cannot take a slice of a temporary array, except as an", ", found `",
    "only arrays, slices and pointers have slices", "`: take the slice of what it points to (`p[0][a..]`)", "a pointer does not know how many elements there are: write", "the ends of a slice must be integers, found `", " for `[",
    " is out of bounds", "` (lanes: x y z w or [k])", "a slice has `.ptr` and `.len`, no `", "` hides the constant `", " is out of bounds for `[", "a temporary array can only be indexed by a constant (store",
    "` is an enum: get at its values with `match`", "` are not known (`struct ", "`null` is a pointer, but `", "a slice is written without `&`: `x[..]`", "`&` needs a variable, a field or an element",
    "` (a `for` loop variable lives in a register)", "cannot take the address of a temporary value (a constant or", "array element", "function pointer", "only function pointers can be called, found `", "call through `",
    "a `*void` has no elements: convert it first (`p as *T`)", "` is not known (`struct ", "if condition", "operand of && / ||", "this would compare addresses, not text: compare a `[u8]`",
    "` here. Write the type in the call that decides it: `", "a pointer is not a number: the address of an element is", "` (use `as` to convert)", "`, which has values (use `match`)", "` (lane counts differ)", " argument(s), ",
    "argument of `", "masks come from comparisons; they cannot be constructed", "lane of `", "to print several values, start with a format string:", "buffer of `format`",
    "\", values..)` with a function that gives the memory: the", "buffer size must be an integer, found `", "alloc count must be an integer, found `", "cannot print `", "free expects a pointer", "second argument of `",
    "`, which gives `format` its memory", "the format string has ", " argument(s) and then a format string with its values, ", "with a number of decimals (`.N`)", "as a character (`", "in a width or in hexadecimal",
    "in hexadecimal", "(print its parts)", "cannot splat into `", "splat value", "select needs a mask (from a vector comparison), found `", "select branches", "select works on vectors",
    "mask and values have different lane counts", "hsum needs f32xN or i32xN, found `", "` needs a mask, found `", "shuffle works on 4-lane vectors, found `", "shuffle lanes must be constants 0..3",
    "` calls itself; recursive functions cannot be inline", " type(s), ", "`pop` gives the `Option<T>` that every program has, but", "` in `", " (a string literal is a `[u8]` only where that type is",
    ">` is not known here: write it, `", "`, so there is no pointer to one: give the name of a", ">` is not known here", " value(s), ", "` (end the literal with `..` to make the other fields zero)",
    "` is not known here: write it, as in `let x: ", "a `Vec` is made by `Vec<T>::new()` or `Vec<T>::with_capacity(n)`", "the capacity must be an integer, found `", "a `Vec` has `.push(x)`, `.append(s)`, `.format(\"..\", ..)`",
    "argument of `push`", "argument of `append`", "`format` writes text into a `Vec<u8>`, found `", "` needs a variable, a field or an element", "a `Vec` has `.ptr`, `.len` and `.cap`, no `",
    "` cannot be compared with `==` (write a function)", "enum `", "` and `", "`: the variant ", "has values", "value of `", "this would compare addresses, not text", "`==` cannot compare all values", "` has a `",
    " (use `match`)", "`match` works on enums, integers, `bool` and text (`[u8]`),", "never reached: the patterns above take all of its values", "this `match` does not handle ",
    "this `else` must leave: end it with `return`, `break` or", "`?` works on `Option<T>` and `Result<T, E>`, found `", "` needs a function that returns `", "`?` returns the error as it is: it is `",
    "`: give it a name, and look at it in the arm", "pattern: expected `", "` is there twice in this pattern", "a range is a pattern for integers, not for `", "this range is empty",
    "patterns joined by `|` name the same values: `", "a name has one type in patterns joined by `|`: `", "` is `mut` in only some of the patterns joined by `|`", " named (`..` leaves out the last ones)",
    "` is not in the pattern (`..` leaves out the others)", "` needs an arm `_ => ..` for all other values", "no `mut` in the pattern of a `let .. else`: `", "` in the format string (known: `{}`, `{:8}`, `{:.3}`,",
];

fn is_good(said: &str) -> bool {
    !said.lines().any(|l| l.starts_with("error "))
}

// the errors of these programs that have one of these texts
fn kinds<'a>(said: &[String], texts: &[&'a str]) -> Vec<&'a str> {
    texts.iter().filter(|w| said.iter().any(|s| s.rfind("\nerror ").map_or(s.starts_with("error "), |_| true) && s[s.rfind("\nerror ").unwrap_or(0)..].contains(**w))).copied().collect()
}

// writes the programs, and compares them
fn compare_texts(test: &str, all: &[String]) -> Vec<String> {
    let d = directory(test);
    let paths: Vec<String> = (0..all.len()).map(|k| d.join(format!("p{k}.k")).to_str().unwrap().to_string()).collect();
    std::thread::scope(|scope| {
        for (paths, all) in paths.chunks(paths.len().div_ceil(4)).zip(all.chunks(all.len().div_ceil(4))) {
            scope.spawn(move || paths.iter().zip(all).for_each(|(p, s)| std::fs::write(p, s).unwrap()));
        }
    });
    let exe = exe(test, &["--debug", "--verify"]);
    let said = compare(&|| Command::new(&exe), &paths);
    // those without an error have the same machine code too (tests/gen.rs has the examples)
    let good: Vec<String> = paths.into_iter().zip(&said).filter(|(_, s)| is_good(s)).map(|p| p.0).collect();
    let (count, errors) = compare_objects(&build_with_clif(test, "self/gen.k", &["--verify"]), &good);
    println!("{test}: {count} object files are the same, {errors} programs have the same error for Linux");
    said
}

#[test]
fn declaration_errors() {
    let d = directory("check_declarations");
    std::fs::write(d.join("a.k"), "extern fn labs(x: i32) -> i32; extern \"one\" fn exit(x: i32); extern fn same(x: *u8, y: u32) -> i32; struct S { a: i64 } extern fn give(s: S) -> S;").unwrap();
    std::fs::write(d.join("b.k"), "extern fn main();").unwrap();
    let deep = |n: usize| format!("struct Box<T> {{ a: *T }} static x: Box<{}i64>;", "*".repeat(n));
    let mut all: Vec<String> = [
        "use \"b.k\";", "enum E { A = 255 } static x: E;", "enum E { A = 254, B, C } static x: E;", "enum E { A = -1 } static x: E;", "enum E { A = -0x80000000, B = 0x7FFFFFFF } static x: E;", "enum E { A = 0x80000000 }", "enum E { A = -0x80000001 }", "struct S { a: [u8; 16777216] } static x: S;",
        "use \"a.k\" as a; struct S { a: u32, b: f32 } extern fn give(s: S) -> *void;", "use \"a.k\" as a; struct S { a: u32, b: f32, c: u8 } extern fn give(s: S) -> i64;", "use \"a.k\" as a; struct S { a: u32 } extern fn give(s: S) -> i64;", "use \"a.k\" as a; struct S { a: f64 } extern fn give(s: f64) -> S;", "static a: [i64; 2] = [1; 3];", "const A: i64 = 1 << 63; const B: u8 = 1 << 7; const C: u8 = 1 << 8;", "const A = -null;", "const A = B; const B = 1 == 1;",
        "struct S { a: S }", "struct S { a: [T; 2] } struct T { s: Option<S> }", "enum E { A(E) }", "enum E { A } struct E;", "enum E { A } enum E { A }", "struct S<T> { a: T } enum S { B }", "type S = i64; type S = i64;", "struct S; struct S;", "type A = B; type B = [C]; type C = fn(A);", "type Option = i64; const X: Option = 5;",
        "enum Option { A } fn f(x: Option) {}", "struct Result<T> { a: T } fn f(x: Result<i64>) {}", "struct Format { a: i64 } fn f(x: Format, y: Format) -> Format { x }", "fn f(x: Format, y: i64) {}", "fn f() -> Format {}", "fn f<Format>(x: Format) {}", "extern fn f(x: Format);", "struct S { x: Format }",
        "enum Box<T> { A }", "struct Box<T> { a: i64 }", "struct Box<T> { a: Box<T, T> }", "struct Box<T> { a: [T; X] }", "struct Box<T> { a: T, b: Nothing }", "struct Box<T> { a: T, a: T } static x: Box<i32>;", "struct Box<T> { a: T, b: *Box<Box<T>> } static x: Box<i32>;", "enum Box<T> { A(*T), B([T]) } fn f(x: Box<()>) {}", "struct Box<T> { a: fn(T) } fn f(x: Box<()>) {}",
        "const A = B; const B = A;", "const A = 5u8;", "const A: i64 = B; const B = 5i64;", "const A = true;", "const A: *u8 = null;", "const A: u8 = 256;", "const A: i8 = 200;", "const A: u8 = -1;", "const A: i8 = 0xFF;", "const A: i8 = 0x100;", "const A: i32 = 1 / 0;", "const A: i32 = 1 % 0;", "const A: i32 = 0x80000000 / -1;", "const A: i64 = 0x8000000000000000 % -1;", "const A: i64 = 0x8000000000000000 / -1;",
        "const A: i32 = 1 << 32;", "const A: i32 = 1 >> -1;", "const A: bool = 1 && 2;", "const A: bool = true + false;", "const A: bool = !(true ^ false) == true;", "const A: f32 = 1.0 % 2.0;", "const A: f64 = !1.0;", "const A: bool = -true;", "const A: i64 = 1i32;", "const A: f32 = 1;", "const A: i64 = 1 + 1u8;", "const A: i64 = 1i64 + 1u8;", "const A: i64 = X;", "const A: i64 = size_of::<i64>(1);",
        "const A: i64 = size_of::<S>(); struct S { a: [i64; A] }", "struct S { a: [i64; size_of::<i64>()] }", "const A: u8 = size_of::<[i64; 100]>(); static x: [i32; A] = [A as i32; A];", "const A: i64 = B(1);", "enum E { A, B(i64) } const X: E = E::A;", "enum E { A, B } const X: E = E::C;", "enum E { A, B } const X: E = E::B(1);", "enum E { A, B } const X: E = -E::B;", "enum E { A, B } const X: bool = E::A < E::B;", "enum E { A, B } const X: bool = E::A != E::B;", "enum E { A, B = 9 } const X: f32 = E::B as f32; const Y: u8 = E::B as u8;", "const X: Y = Y::A;",
        "const A: i8 = 200.5 as i8; const B: u16 = -5.0 as u16; const C: u64 = 1e30 as u64; const D: i64 = -1e30 as i64; const E: u32 = 5e9 as u32; const F: i16 = -40000.0 as i16; const G: u64 = (0.0 / 0.0) as u64; const H: i8 = (0.0 / 0.0) as i8;", "const A: f32 = 16777217 as f32; const B: f64 = 0xFFFFFFFFFFFFFFFFu64 as f64; const C: f32 = 0xFFFFFFFFFFFFFFFFu64 as f32; const D: f32 = 0.1 + 0.2; const E: bool = 0.0 / 0.0 == 0.0 / 0.0; const F: bool = 0.0 / 0.0 != 0.0;", "const A: bool = 1.5 as bool;", "const A: bool = 5 as bool;", "const A: f64 = true as f64;", "const A: i32 = true as i32; const B: i64 = 'a' as i64 + 'b' as i64; const C: u8 = 'b' - 'a';",
        "struct S { a: [i64; 0] }", "struct S { a: [i64; 16777217] }", "struct S { a: [i64; 1.5] }", "struct S { a: [i64; -1] }", "fn f(x: [i64; true]) {}", "struct S { a: i64, a: i64 }", "struct S { a: void }", "struct S { a: Option }", "struct S { a: i64<u8> }", "struct S { a: Option<i64, i64> }", "struct S; fn f(x: S) {}", "struct S; fn f(x: *S, y: [*S; 2]) {}", "struct S; type T = S; fn f(x: T) {}", "type T = *void; fn f(x: T, y: void) {}",
        "enum E { }", "enum E { A, A }", "enum E { A = 1, B = 0, C }", "enum E: f32 { A }", "enum E: u8 { A = 256 }", "enum E: u8 { A = 255, B }", "enum E { A = 5000000000 }", "enum E: Nothing { A }", "enum E { A = 1 + 1 }", "enum E: i8 { A = -128, B = 0xFF }", "enum E { A = 'x' }", "enum E: u64 { A = 0xFFFFFFFFFFFFFFFF, B(f32x8) } static x: E;", "enum E { A(u8, u16), B(f32, u8), C(f64), D(i32x4), E(u32, u32), F(E2) } enum E2 { A(f32), B(i32), C(u8) } static x: E;",
        "fn f() {} fn f() {}", "fn f<T>(x: T) {} fn f() {}", "extern fn f(); fn f() {}", "extern fn f(x: Option<i64>) {}", "extern fn f(x: [u8]) {}", "struct S { a: i64 } extern fn f(x: S) {}", "struct S { a: i64 } extern fn f() -> S { S { a: 1 } }", "enum E { A, B } extern fn f(x: E, y: bool, z: f32) -> E { x }", "extern fn f(x: Vec<i64>);", "extern fn f() -> [u8];", "extern fn f(x: f32x4);", "extern fn f() -> !; fn g(x: fn(i64) -> !, y: fn([u8]) -> !) -> ! { f(); }", "fn f(x: fn([u8])) {} inline fn g(x: fn([u8])) {} fn h(x: fn(fn([u8]))) {} struct S { a: Vec<u8> } fn i(x: fn(S) -> S) {}",
        "use \"a.k\" as a; extern fn labs(x: u32) -> i32;", "use \"a.k\" as a; extern fn labs(x: *u8) -> i32;", "use \"a.k\" as a; extern fn labs(x: i32);", "use \"a.k\" as a; extern \"two\" fn exit(x: i32);", "use \"a.k\" as a; extern \"ONE\" fn exit(x: u32);", "use \"a.k\"; extern fn same(x: *u8, y: i64) -> i32;", "struct S { a: u32, b: f32 } use \"a.k\" as a; extern fn give(s: S) -> i64;", "extern fn f(x: i32);\nextern fn f(x: u32);", "extern \"a\" fn f(); extern fn f(); extern \"b\" fn f();", "extern fn f(x: i32); extern fn f(x: i32, y: i32);",
        "const f = 5; fn f() {}", "const f: i64 = 5; extern fn f();", "static f: i64; fn f() {}", "static f: i64; const f = 1;", "static f: i64; static f: i64;", "struct S { } static f: S;", "static f: ();", "static f: i64 = g(); fn g() -> i64 { 1 }", "static f: fn() = g; fn g() {}", "static f: fn() = g; extern fn g() {}", "static f: fn(i64) = g; extern fn g();", "static f: fn() -> i64 = null; static p: *u8 = null; static n: i64 = null;", "static p: *void = \"a\"; static q: *i8 = \"a\";", "static p: *i8 = \"a\";", "static p: i64 = \"a\";",
        "static a: [i64; 3] = [1, 2];", "static a: [i64; 3] = [1; 2];", "static a: [i64; 3] = [1; 3 + X];", "static a: [i64; 3] = [1, 2, 3.0];", "static a: [i64; 3] = 5;", "static a: [i64] = [1][..];", "static a: Vec<i64> = Vec<i64>::new();", "static a: Vec<i64> = Vec::with_capacity(5);", "struct S { a: i64, b: u8 } static a: S = S { a: 1 };", "struct S { a: i64, b: u8 } static a: S = S { a: 1, a: 2, .. };", "struct S { a: i64, b: u8 } static a: S = S { c: 1, .. };", "struct S { a: i64, b: u8 } struct T { a: i64 } static a: S = T { a: 1 };", "struct S { a: i64, b: u8 } type T = S; static a: S = T { a: 1, b: 300 };", "struct S<T> { a: T } type U = S<i64>; type V = S<u8>; static a: S<i64> = U { a: 1 }; static b: S<i64> = V { a: 1 };", "struct S<T> { a: T } static a: S<i64> = S { a: 1u8 };", "struct S<T> { a: T } static a: i64 = S { a: 1u8 };",
        "static a: Option<i64> = Some(1, 2);", "static a: Option<i64> = Some;", "static a: Option<i64> = None; static b: Option<u8> = Some(256);", "static a: Option<i64> = Ok(1);", "static a: i64 = Some(1);", "enum E { A { x: i64 }, B(i64), C } static a: E = E::A(1);", "enum E { A { x: i64 }, B(i64), C } static a: E = E::B { x: 1 };", "enum E { A { x: i64 }, B(i64), C } static a: E = E::C(1);", "enum E { A { x: i64 }, B(i64), C } static a: E = E::A { .. };", "enum E { A { x: i64, y: u8 }, B(i64), C } static a: E = E::A { y: 2 };", "enum E { A } enum F { A } static a: E = F::A;", "enum E { A } type F = E; type G = Option<E>; static a: E = F::A; static b: Option<E> = G::Some(E::A); static c: Option<E> = G::Some(E::B);", "static a: Option<i64> = Option::Nothing;", "type F = i64; static a: Option<i64> = F::A;",
        "struct S { a: i64 } static a: S = 1;", "static a: f32x4 = 1.0;", "static a: bool = 1;", "static a: bool = !false; static b: u8 = 'a'; static c: f32 = 1e40; static d: f64 = -0.0;", "fn main<T>(x: T) {}", "extern fn main() {}", "inline fn main() {}", "fn f<T>(x: Nothing<T>) {}", "fn f<T>(x: Option<T, T>) {}", "fn f<T>(x: *void, y: T, z: Nothing) {}", "fn f<T>(x: T) -> Nothing {}", "fn f<T>(x: [Nothing], y: Vec<T>) {}", "fn f<T>(x: T<i64>) {}",
    ].iter().map(|s| format!("{s}\nfn main() {{ }}")).collect();
    all.extend((13..18).map(|n| deep(n) + "fn main() { }"));
    all.push(DECLS.to_string());
    let said = compare_texts("check_declarations", &all);
    assert!(is_good(said.last().unwrap()), "{}", said.last().unwrap());
    for what in DECLARED {
        assert!(said.iter().any(|s| s.lines().last().unwrap().starts_with("error ") && s.contains(what)), "nothing gives {what}");
    }
}

// numbers below n, the same ones each time
fn numbers() -> impl FnMut(usize) -> usize {
    let mut seed = 1u64;
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    }
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
}

// the words of a program, and what is between them
fn words_of(s: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for c in s.chars() {
        match parts.last_mut() {
            Some(l) if (c.is_ascii_alphanumeric() || c == '_') == is_name(l) && is_name(l) => l.push(c),
            _ => parts.push(c.into()),
        }
    }
    parts
}

// the program with some words in the place of others, up to three. `words`: where words are
fn changed(parts: &[String], words: &[usize], more: &[&str], random: &mut impl FnMut(usize) -> usize) -> String {
    let signs = ["*", "[", "]", "<", ">", "(", ")", ",", "+", "-", "/", "=", "&", "|", "!", ":", ";", ".."];
    let mut p = parts.to_vec();
    for _ in 0..1 + random(3) {
        let at = words[random(words.len())];
        match random(12) {
            0 => p[at] = String::new(),
            1 => p[at] = format!("{}{}", signs[random(signs.len())], p[at]),
            2 => p[at] = format!("{}, {}", p[at], parts[words[random(words.len())]]),
            3..6 => p[at] = more[random(more.len())].to_string(),
            _ => p[at] = parts[words[random(words.len())]].clone(),
        }
    }
    p.concat()
}

// DECLS, with some words in the place of others
#[test]
fn other_declarations() {
    let mut random = numbers();
    let parts = words_of(DECLS);
    let words: Vec<usize> = (0..parts.len()).filter(|&k| is_name(&parts[k])).collect();
    let more = ["void", "Format", "Vec", "Option", "Result", "i8", "u64", "f64", "f32x4", "m32x4", "null", "true", "0", "1", "2", "255", "256", "0x80", "1.5", "300", "T", "A", "size_of", "Some", "None"];
    let all: Vec<String> = (0..4000).map(|_| changed(&parts, &words, &more, &mut random)).collect();
    let said = compare_texts("check_other_declarations", &all);
    let kinds = kinds(&said, &DECLARED);
    let good = said.iter().filter(|s| is_good(s)).count();
    println!("{good} without an error, {} kinds of errors", kinds.len());
    assert!(good > 100 && kinds.len() > 30, "{good} {kinds:?}");

    // `Lanes` as it is cannot be passed to C on Linux, so that most of these have an error there: once more without that
    let d = directory("check_other_declarations");
    let paths: Vec<String> = said.iter().enumerate().filter(|(_, s)| is_good(s)).map(|(k, _)| d.join(format!("p{k}_4.k")).to_str().unwrap().to_string()).collect();
    for (path, text) in paths.iter().zip(all.iter().zip(&said).filter(|(_, s)| is_good(s)).map(|a| a.0)) {
        std::fs::write(path, text.replace("f32x8", "f32x4")).unwrap();
    }
    let linux: Vec<Way> = WAYS.into_iter().filter(|w| w.linux).collect();
    let (count, errors) = compare_ways(&d.join("gen.exe"), &paths, &linux);
    println!("without f32x8: {count} object files are the same for Linux, {errors} programs have the same error");
    assert!(count > 200, "{count}");
}

// what the lines of tests/check_bodies.txt use
const BEFORE: &str = r#"struct P { x: i32, y: f32 }
struct H;
struct G<T> { a: T, b: [T; 2] }
enum E { A, B(i64), C { p: P, q: *E }, D(u8, u8) }
enum Color { Red, Green = 5, Blue }
enum U { V(*u8), W([P; 1]) }
const N = 3;
const K: i64 = 2;
const F = 0.5;
static mut table: [i32; 4];
static fixed: [i64; 3] = [1, 2, 3];
static act: fn(i32) -> i32 = twice;
extern fn puts(s: *u8) -> i32;
extern fn exit(code: i32) -> !;
extern fn twice(x: i32) -> i32 { x * 2 }
fn id<T>(x: T) -> T { x }
fn or<T>(x: Option<T>, y: T) -> T { match x { Some(z) => z, None => y } }
fn made<T>() -> i64 { size_of::<T>() }
fn log(n: i64, text: Format) { print("{}: {}", n, text); }
fn apply(f: fn([u8]) -> i64, s: [u8]) -> i64 { f(s) }
fn length(s: [u8]) -> i64 { s.len }
fn map<T, U>(x: T, f: fn(T) -> U) -> U { f(x) }
fn same<T>(x: T, y: T) -> bool { x == y }
fn room(p: *u8, n: i64) -> [u8] { p[0..n] }
fn risky(x: i64) -> Result<i64, [u8]> { if x < 0 { return Err("less"); } Ok(x) }
inline fn small(x: i64, f: fn(i64) -> i64) -> i64 { if x > 5 { return 5; } f(x) }
fn more(x: i64) -> i64 { x + 1 }
fn stop() -> ! { loop { } }
"#;


// `a; b { c; } d;`: the statements on their own
fn statements(line: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (k, c) in line.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => {
                out.push(&line[from..=k]);
                from = k + 1;
            }
            _ => {}
        }
    }
    out.push(&line[from..]);
    out
}

// Each line of tests/check_bodies.txt is a program, a function, or the statements of one, and most have an error. A line is
// checked as it is, and without each of its statements: so the errors after the first one are found as well.
#[test]
fn body_errors() {
    let mut all = vec![format!("{BEFORE}fn main() {{ }}")];
    for line in include_str!("check_bodies.txt").lines() {
        if line.contains("fn main(") {
            all.push(line.to_string());
            continue;
        }
        if line.starts_with("fn ") || line.starts_with("inline fn ") {
            all.push(format!("{BEFORE}{line}\nfn main() {{ }}"));
            continue;
        }
        let parts = statements(line);
        all.push(format!("{BEFORE}fn main() {{\n    {line}\n}}"));
        // (in a function with types as parameters other rules hold for `()`, and an `inline fn` is only checked)
        all.push(format!("{BEFORE}fn some<T>(t: T) {{\n    {line}\n}}\ninline fn main_part() {{ {line} }}\nfn main() {{ some(1); some(\"a\"); }}"));
        for k in 0..parts.len() {
            let rest: String = parts.iter().enumerate().filter(|p| p.0 != k).map(|p| *p.1).collect();
            all.push(format!("{BEFORE}fn main() {{\n    {rest}\n}}"));
        }
    }
    let said = compare_texts("check_bodies", &all);
    assert!(is_good(&said[0]), "{}", said[0]);
    let missing: Vec<&str> = BODIES.iter().filter(|b| kinds(&said, &[b]).is_empty()).copied().collect();
    assert!(missing.is_empty(), "nothing gives {missing:#?}");
}

// All text in tests/run.rs: whole programs, and parts of them, which are put into a function.
#[test]
fn programs_of_other_tests() {
    let source = include_str!("run.rs");
    let bytes = source.as_bytes();
    let (mut all, mut k) = (Vec::new(), 0);
    while k < bytes.len() {
        let rest = &source[k..];
        let (text, len) = if rest.starts_with("//") {
            ("".to_string(), rest.find('\n').unwrap_or(rest.len()))
        } else if rest.starts_with("'\"'") {
            ("".to_string(), 3)
        } else if rest.starts_with("r#\"") {
            let end = rest.find("\"#").unwrap();
            (rest[3..end].to_string(), end + 2)
        } else if rest.starts_with('"') {
            let mut end = 1;
            while bytes[k + end] != b'"' {
                end += if bytes[k + end] == b'\\' { 2 } else { 1 };
            }
            (rest[1..end].replace("\\\n", "").replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\"), end + 1)
        } else {
            ("".to_string(), rest.chars().next().unwrap().len_utf8())
        };
        k += len;
        if text.len() < 4 {
            continue;
        }
        for text in [text.clone(), text.replace("{{", "{").replace("}}", "}")] {
            if text.contains("fn main") {
                all.push(text);
            } else {
                all.push(format!("{BEFORE}{text}\nfn main() {{ }}"));
                all.push(format!("{BEFORE}fn main() {{\n{text}\n}}"));
            }
        }
    }
    all.sort();
    all.dedup();
    let said = compare_texts("check_programs_of_other_tests", &all);
    let good = said.iter().filter(|s| is_good(s)).count();
    println!("{} programs, {good} without an error, {} kinds of errors", all.len(), kinds(&said, &BODIES).len());
    assert!(good > 80, "{good} of {}", all.len());
}

// All examples, with some words in the place of others.
#[test]
fn other_examples() {
    let d = directory("check_other_examples");
    let more = ["void", "Vec", "Option", "i8", "i32", "i64", "u8", "u64", "f64", "f32", "bool", "null", "true", "0", "1", "2", "300", "1.5", "None", "Some", "Ok", "Err", "x", "i", "n", "s", "len", "ptr", "mut", "return", "break", "print", "min", "abs", "as i32", "as u8", "as f64", "match", "if", "_"];
    let mut random = numbers();
    let (mut paths, mut n) = (Vec::new(), 0);
    let names = programs_in("examples");
    for path in &names {
        let text = std::fs::read_to_string(root().join(path)).unwrap().replace('\r', "");
        // (they use each other)
        std::fs::write(d.join(path.strip_prefix("examples/").unwrap()), &text).unwrap();
        let parts = words_of(&text);
        let words: Vec<usize> = (0..parts.len()).filter(|&k| is_name(&parts[k])).collect();
        for _ in 0..4000 / names.len() {
            let to = d.join(format!("p{n}_.k"));
            std::fs::write(&to, changed(&parts, &words, &more, &mut random)).unwrap();
            paths.push(to.to_str().unwrap().to_string());
            n += 1;
        }
    }
    let exe = exe("check_other_examples", &["--debug", "--verify"]);
    let said = compare(&|| Command::new(&exe), &paths);
    let good = said.iter().filter(|s| is_good(s)).count();
    let kinds = kinds(&said, &BODIES);
    println!("{good} without an error, {} kinds of errors", kinds.len());
    assert!(good > 300 && kinds.len() > 50, "{good} {kinds:?}");
}

// (for programs from elsewhere: KOTO_PROGRAMS is a directory)
#[test]
fn others() {
    let Ok(d) = std::env::var("KOTO_PROGRAMS") else { return };
    let mut all: Vec<String> = std::fs::read_dir(&d).unwrap().map(|f| f.unwrap().path().to_str().unwrap().replace('\\', "/")).filter(|n| n.ends_with(".k")).collect();
    all.sort();
    let exe = exe("check_others", &["--debug"]);
    compare(&|| Command::new(&exe), &all);
}
