// The compiler in koto (self/gen.k) makes the same object files as the compiler in Rust, byte for byte: machine code,
// data, symbols, the line table and the unwind information. It is the compiler itself with other functions around it.
#![cfg(windows)] // it runs programs that need the runtime
#![allow(dead_code)]
include!("../src/main.rs");
include!("shared/clif.rs");
#[path = "linux/errors.rs"]
mod errors;
#[path = "linux/structs.rs"]
mod structs;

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
    assert!(programs.len() > 50 && count == (WAYS.len() * programs.len(), 0), "{count:?}");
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
    assert_eq!(count, (3 * WAYS.len(), 0));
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
        // numbers beside vectors
        "const HALF: f32 = 0.5;
        const N: i32 = 3;
        const FREE = 4;
        struct P { v: f32x8, k: f32 }
        fn f(x: f32) -> f32 { x + 1.0 }
        inline fn mul<T>(a: T, b: f32) -> T { a * b }
        fn sum(v: f32x8) { print(hsum(v)); }
        fn later(v: f32x8, w: i32x4) {
            let k = 2.0;
            let mut n = 0;
            sum(v * k);
            sum(k - v);
            n += 1;
            print(hsum(w + n));
            let j = 0.25;
            sum(max(v, j));
            let t = v * (j * 2.0);
            sum(t);
            let mut o = v;
            let q = 3.0;
            o += q;
            sum(o);
        }
        fn main() {
            let v = f32x8(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0);
            let w = i32x4(1, 2, 3, 4);
            let x = 2.5f32;
            let i = 2i32;
            let xs = [1.0f32, 2.0];
            sum(v + HALF); sum(HALF - v); sum(v - x); sum(x / v); sum(v * (x * x)); sum(v + x * 2.0); sum(v + 2.0 * x);
            sum(x * 2.0 + v); sum(x * v * x); sum(v * xs[1]); sum(v * f(x)); sum(v * -x); sum(v / v.y);
            sum(min(v, x)); sum(min(x, v)); sum(max(max(x, 1.0), v)); sum(max(v, HALF * 2.0));
            sum(select(v < x, x, v)); sum(select(x < v, v, HALF)); sum(select(v >= HALF, 0.0, v));
            print(any(v > x)); print(all(HALF < v)); print(any(v == x));
            print(hsum(w << i)); print(hsum(i << w)); print(hsum(w * N + FREE)); print(hsum(w & i)); print(hsum(max(w, i)));
            let mut a = v; a += x; a *= HALF; a -= x * x; a /= x; sum(a);
            let mut m = w; m += i; m *= N; print(hsum(m));
            let mut p = P { v: v, k: x }; p.v += p.k; p.v *= p.k * p.k; sum(p.v);
            let c = x > 1.0;
            sum(v * if c { 1.5 } else { x }); sum(v * if c { x } else { 1.5 });
            let d: f32x8 = if c { 1.5 } else { x } * v; sum(d);
            let e: f32x8 = x * v + min(1.0, x); sum(e);
            let g: f32x8 = select(v < x, if c { 1.0 } else { x }, v); sum(g);
            sum(match i { 2 => 1.0, _ => x } * v);
            sum(sqrt(x * v)); sum(1.0 / sqrt(x * x + v * v)); sum((1.0 + 2.0) * (x * v)); sum(2.0 * (x - v));
            sum(mul(v, x)); print(mul(x, 2.0));
            sum((v * 2.0 - x) * (x - v) + x);
            later(v, w);
            print(hsum((w + i) as f32x4 * x));
            let r = match i { 2 => x * v, _ => v }; sum(r);
        }",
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
    assert_eq!(compare_objects(&gen_exe, &paths), (WAYS.len() * programs.len(), 0));
}

// For Linux, C functions get structs by other rules (self/sysv.k).
#[test]
fn linux() {
    std::env::set_current_dir(root()).unwrap();
    let gen_exe = build_with_clif("gen_linux", "self/gen.k", &["--verify", "--debug"]);
    let write = |name: String, text: &str| {
        let to = gen_exe.with_file_name(name);
        std::fs::write(&to, text).unwrap();
        to.to_str().unwrap().to_string()
    };
    let mut good = programs_in("tests/linux");
    good.retain(|p| std::fs::read_to_string(p).unwrap().contains("fn main("));
    assert_eq!(good.len(), 3);
    good.push(write("structs.k".into(), &structs::program().0));
    write("two.k".into(), "struct P { x: f32, y: f32 } struct Q { x: i32, y: f32 } extern fn f(p: P); extern fn g(p: Q) -> P; struct R { a: [i64; 3] } extern fn h(p: R); fn a() { f(P { x: 1.0, y: 2.0 }); }");
    let more = [
        // declared by two files: what C gets is the same, but for how numbers are extended
        "use \"two.k\" as t; struct P { all: [f32; 2] } struct Q { x: i64 } extern fn f(p: P); extern fn g(p: Q) -> f64; fn main() { t::a(); f(P { all: [1.0, 2.0] }); g(Q { x: 1 }); }",
        // a function that no C function can be: only for Linux
        "struct W { v: f32x8 } fn on(f: fn(W) -> i64, w: W) -> i64 { f(w) } fn one(w: W) -> i64 { hsum(w.v) as i64 } fn main() -> i64 { on(one, W { v: 2.0 }) }",
        "struct W { v: f32x8, x: i32 } fn on(f: fn(W), w: W) { f(w); } fn made(f: fn() -> W) -> W { f() } fn one(w: W) { } fn main() { on(one, W { v: 2.0, x: 1 }); }",
        // what is in the second 8 bytes is not the same in all variants
        "enum N { F(f64), I(i64) } struct S { n: N } extern fn f(s: S) -> S; fn main() { f(S { n: N::F(1.0) }); f(S { n: N::I(1) }); }",
        "struct W { v: f32x8 } fn unused(f: fn() -> W) -> W { f() } fn main() { }",
    ];
    let more: Vec<String> = more.iter().enumerate().map(|(k, text)| write(format!("more{k}.k"), text)).collect();
    // (not for Windows, where these are no errors, or others)
    let bad = [
        "use \"two.k\" as t; struct P { x: i32, y: i32 } extern fn f(p: P); fn main() { }",
        "use \"two.k\" as t; struct P { x: f32, y: f32, z: f32 } extern fn f(p: P); fn main() { }",
        "use \"two.k\" as t; struct R { a: [i64; 4] } extern fn h(p: R); fn main() { }",
        "struct V { v: f32x8 } struct W { v: i32x8 } extern fn f(x: V, y: W) -> W; extern fn g() -> V; fn main() { }",
        "struct V { v: f32x8 } struct W { v: i32x8 } extern fn f(x: V) -> W; fn main() { }",
        "struct S { x: i32 } struct W { v: f32x8 } extern fn f(w: W, s: S) -> S { s } fn main() { }",
        "struct W { v: f32x8, x: i32 } struct V { v: f32x8 } extern fn f(x: [u8], w: W) -> V; fn main() { }",
        "struct W { v: f32x8, x: i32 } extern fn f(x: [u8], w: W) -> [u8]; fn main() { }",
        "struct W { x: i32 } extern fn f(x: [u8], w: W) -> [u8]; fn main() { }",
    ];
    let bad: Vec<String> = errors::BY_VALUE.iter().map(|e| e.0).chain(bad).enumerate().map(|(k, text)| write(format!("bad{k}.k"), text)).collect();
    let n = good.len() + more.len();
    good.extend(more);
    let (_, linux) = WAYS.split_at(3);
    assert!(linux.iter().all(|w| w.linux));
    assert_eq!(compare_ways(&gen_exe, &good, linux), (2 * n, 0));
    assert_eq!(compare_ways(&gen_exe, &bad, linux), (0, 2 * bad.len()));
}

// The object files of the compiler in koto, linked by gcc with the C halves of tests/linux/, and run.
#[test]
#[ignore = "needs WSL with gcc: cargo test --release --test gen -- --ignored"]
fn runs_on_linux() {
    let gen_exe = build_with_clif("gen_wsl", "self/gen.k", &[]);
    let d = gen_exe.parent().unwrap();
    let (k, c) = structs::program();
    std::fs::write(d.join("structs.k"), k).unwrap();
    std::fs::write(d.join("structs.c"), c).unwrap();
    let from = |name: &str| if name.starts_with("structs") { d.join(name) } else { root().join("tests/linux").join(name) };
    for c in ["calls.c", "values.c"] {
        std::fs::copy(from(c), d.join(c)).unwrap();
    }
    for (way, flags) in [("speed", &[][..]), ("none", &["--opt=none"])] {
        let mut gen_k = Command::new(&gen_exe);
        gen_k.args(["--target=linux", "--verify"]).args(flags);
        for name in ["core", "calls", "values", "structs"] {
            gen_k.arg(from(&format!("{name}.k"))).arg(d.join(format!("{name}_{way}.o")));
        }
        let o = gen_k.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }
    // each program ends with 42; `wsl` starts in the current directory
    let script = r#"
        set -e
        to=$(mktemp -d); trap 'rm -rf $to' EXIT
        avx=; if grep -q avx2 /proc/cpuinfo; then avx='-O2_-mavx2'; fi
        run() { set +e; out=$("$1"); code=$?; set -e; echo "$(basename $1) $code $out"; }
        one() {
            cc ${2//_/ } -Wno-psabi -c $1.c -o $to/$1$2.o
            for way in speed none; do cc $to/$1$2.o $1_$way.o -lm -o $to/$1$2_$way; run $to/$1$2_$way; done
        }
        for way in speed none; do cc -pie -Wl,-z,text -Wl,--fatal-warnings core_$way.o -lm -o $to/core_$way; run $to/core_$way; done
        for flags in -O0 -O2 $avx; do for name in calls values structs; do one $name $flags & done; done
        for job in $(jobs -p); do wait $job; done
        echo done"#;
    std::fs::write(d.join("run.sh"), script.replace('\r', "")).unwrap();
    let o = Command::new("wsl").current_dir(d).args(["-e", "bash", "run.sh"]).output().unwrap();
    let said = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = said.lines().collect();
    assert!(o.status.success() && lines.last() == Some(&"done"), "{said}{}", String::from_utf8_lossy(&o.stderr));
    let ran = &lines[..lines.len() - 1];
    println!("{said}");
    assert!(ran.len() == 2 + 3 * 3 * 2 || ran.len() == 2 + 2 * 3 * 2, "{said}");
    assert!(ran.iter().all(|l| l.trim_end().ends_with(if l.starts_with("core") { " 42 koto" } else { " 42" })), "{said}");
}
