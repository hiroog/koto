// The compiler in koto (self/gen.k) makes the same object files as the compiler in Rust, byte for byte: machine code,
// data, symbols, the line table and the unwind information. It is the compiler itself with other functions around it.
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

fn programs_in(dir: &str) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(root().join(dir)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".k")).map(|n| format!("{dir}/{n}")).collect();
    all.sort();
    all
}

#[test]
fn all_examples() {
    std::env::set_current_dir(root()).unwrap(); // (files that a program uses are found from its path)
    let mut all = programs_in("examples");
    all.extend(programs_in("self"));
    let programs: Vec<String> = all.into_iter().filter(|p| std::fs::read_to_string(p).unwrap().lines().any(|l| l.starts_with("fn main("))).collect();
    let gen_exe = build_with_clif("gen", "self/gen.k", &["--verify"]);
    let count = compare_objects(&gen_exe, &programs);
    assert!(count > 150 && count == 3 * programs.len(), "{count}");
}

// The compiler in koto, compiled by itself: that one makes the same files as well.
#[test]
fn compiled_by_itself() {
    std::env::set_current_dir(root()).unwrap();
    let first = build_with_clif("gen_itself", "self/gen.k", &[]);
    let (obj, second) = (first.with_file_name("second.obj"), first.with_file_name("second.exe"));
    let o = Command::new(&first).args(["self/gen.k"]).arg(&obj).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    let lib = first.with_file_name("koto_clif");
    link::link(&obj, &second, &[lib.to_str().unwrap().to_string()], link::Linker::Msvc, false).unwrap();
    let count = compare_objects(&second, &["examples/count_names.k", "examples/scene.k", "self/gen.k"].map(String::from));
    assert_eq!(count, 9);
}

// what the examples do not have
#[test]
fn more_programs() {
    let programs = [
        // results in registers and in memory: up to 8 integers and 8 floats, together more than 8
        "struct A { a: [i64; 7], b: [f64; 8], c: u8 }
        struct B { a: [i64; 8], b: f32, c: u8 }
        struct C { a: [f32; 9], b: i32 }
        fn a(x: i64) -> A { A { a: [x; 7], b: [1.5; 8], c: 2 } }
        fn b(x: i64) -> B { B { a: [x; 8], b: 1.5, c: 2 } }
        fn c(x: i32) -> C { C { a: [0.5; 9], b: x } }
        fn main() { let x = a(1); let y = b(2); let z = c(3); print(\"{} {} {} {} {} {}\", x.a[6], x.b[7], x.c, y.a[7], y.b, z.a[8]); print(z.b); }",
        // `n` gets its type from the last line, so what was made for an `i64` is not used
        "inline fn both<T>(x: T, y: T) -> T { x + y }
        fn id<T>(x: T) -> T { x }
        inline fn with<T>(x: T, f: fn(T) -> T) -> T { f(x) }
        fn on<T>(x: T, f: fn(T) -> T) -> T { f(x) }
        fn main() { let mut n = 1; let k: u8 = 3; print(both(n, 2)); print(id(n)); print(with(n, id)); print(on(n, id)); print(\"a text {}\", n); n = k; print(n); }",
        // the same numbers lead to the same arm, in ranges that are apart and lie in each other
        "fn f(x: i64, y: Option<i64>) -> i64 { match x { 1 | 3 | 9 => 1, 0..=4 | 20..30 => 2, -5 => match y { Some(1 | 3) => 5, Some(0..9) => 6, _ => 7 }, _ => 3 } }
        fn main() { for i in -6..32 { print(\"{} {}\", f(i, Some(i)), f(i, None)); } }",
        // `bool` inside of others, the first and last numbers of a type
        "fn f(x: Option<bool>, y: bool) -> i64 { match x { Some(true) => 1, Some(false) => if y { 2 } else { 3 }, None => match y { true => 4, false => 5 } } }
        fn g(x: u8) -> i64 { match x { 0 => 1, 1..=127 => 2, 200..=255 => 3, _ => 4 } }
        fn h(x: i8) -> i64 { match x { -128..=-1 => 1, 0 => 2, 1..=127 => 3, _ => 4 } }
        fn i(x: i64) -> i64 { match x { -0x8000000000000000..=-5 => 1, 7..=0x7FFFFFFFFFFFFFFF => 2, _ => 3 } }
        fn j(x: u64) -> i64 { match x { 0..=9 => 1, 0xFFFFFFFFFFFFFFF0..=0xFFFFFFFFFFFFFFFF => 2, _ => 3 } }
        fn main() { print(f(Some(true), true)); print(f(Some(false), false)); print(f(None, true)); print(g(0) + g(255) + g(150)); print(h(-128) + h(0)); print(i(-9) + i(9)); print(j(5) + j(0xFFFFFFFFFFFFFFFF)); }",
        // values that are written on both sides, numbers for all lanes, a variable with the name of a function
        "enum E { A, B(i64), C(u8, f32) }
        extern fn act(x: i64) -> i64 { x + 1 }
        extern fn other(x: i64) -> i64 { x * 2 }
        static to: fn(i64) -> i64 = act;
        fn main() { let e = E::B(3); print(E::A == E::B(1)); print(E::B(3) == E::A); print(E::C(1, 2.0) == E::C(1, 2.0)); print(e == E::B(3)); print(E::A != e);
            let mut v = f32x4(1.0, 2.0, 3.0, 4.0) * 2.0; v = 1.5 + v; let w: i32x8 = 7; print(hsum(v) + 1.0); print(hsum(w << 1) - 2); print(any(v > 3.0));
            let act = other; print(act(5)); print(to(5)); let to = other; print(to(6)); }",
        // the same C function, declared with other types in the other file
        "use \"other.k\" as o;
        extern fn abs(x: i32) -> i32;
        extern fn toupper(x: u32) -> i32;
        extern fn act(x: i64) -> i64 { x + 1 }
        static to: fn(i64) -> i64 = act;
        fn main() { print(abs(-5)); print(toupper('a' as u32)); print(o::up('b')); print(o::size(-7)); let to = o::to; print(to(6)); print(o::to(7)); }",
    ];
    let gen_exe = build_with_clif("gen_more", "self/gen.k", &["--verify"]);
    let paths: Vec<String> = (0..programs.len()).map(|k| gen_exe.with_file_name(format!("p{k}.k")).to_str().unwrap().to_string()).collect();
    std::fs::write(gen_exe.with_file_name("other.k"), "extern fn abs(x: u32) -> u32; extern fn toupper(x: i32) -> i32; extern fn twice(x: i64) -> i64 { x * 2 } static to: fn(i64) -> i64 = twice; fn up(x: u8) -> i32 { toupper(x as i32) } fn size(x: i32) -> u32 { abs(x as u32) }").unwrap();
    for (path, text) in paths.iter().zip(programs) {
        std::fs::write(path, text).unwrap();
    }
    assert_eq!(compare_objects(&gen_exe, &paths), 3 * programs.len());
}
