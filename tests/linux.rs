// `koto build` for Linux. On Windows the object files are only looked at and linked. On Linux (where the compiler itself runs,
// `cargo test --test linux`) there are executables too, and they are run.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(not(windows))]
#[path = "linux/structs.rs"]
mod structs;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

const PROGRAM: &str = "extern fn puts(s: *u8) -> i32;
extern fn qsort(p: *i32, n: u64, size: u64, f: fn(*i32, *i32) -> i32);
struct Big { a: [i64; 12] }
static mut count: i64 = 0;
static order: fn(*i32, *i32) -> i32 = up;
extern fn up(a: *i32, b: *i32) -> i32 { count += 1; a[0] - b[0] }
fn big(x: i64) -> Big { Big { a: [x; 12] } }
fn unused() { print(\"never\"); }
fn main() -> i64 {
    let mut a: [i32; 5] = [5, 3, 9, 1, 7];
    qsort(&a[0], 5, 4, order);
    puts(\"hello\");
    let b = big(3);
    if a[0] != 1 || count == 0 { 1 } else { b.a[11] }
}";

fn build(name: &str, code: &str, flags: &[&str]) -> (PathBuf, Output) {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("linux");
    std::fs::create_dir_all(&d).unwrap();
    let (from, to) = (d.join(name).with_extension("k"), d.join(name).with_extension("o"));
    std::fs::write(&from, code).unwrap();
    let _ = std::fs::remove_file(&to);
    let o = Command::new(KOTO).args(["build", "--target=linux", "--verify"]).args(flags).arg(&from).arg("-o").arg(&to).output().unwrap();
    (to, o)
}

fn number(b: &[u8], at: usize, n: usize) -> usize {
    b[at..at + n].iter().rev().fold(0, |x, &c| x << 8 | c as usize)
}

// Of an ELF file: the symbols that its relocations use, with whether they are defined, and the kinds of those in the code.
fn used_symbols(b: &[u8]) -> (Vec<(String, bool)>, Vec<usize>) {
    let section = |k: usize| number(b, 40, 8) + 64 * k;
    let start = |k: usize| number(b, section(k) + 24, 8);
    let text = |table: usize, at: usize| {
        let s = &b[start(table) + at..];
        String::from_utf8(s[..s.iter().position(|&c| c == 0).unwrap()].to_vec()).unwrap()
    };
    let (mut symbols, mut kinds) = (Vec::new(), Vec::new());
    for k in 0..number(b, 60, 2) {
        let s = section(k);
        if number(b, s + 4, 4) != 4 {
            continue; // not RELA
        }
        let (table, of) = (number(b, s + 40, 4), number(b, s + 44, 4));
        for r in (start(k)..start(k) + number(b, s + 32, 8)).step_by(24) {
            let symbol = start(table) + 24 * number(b, r + 12, 4);
            symbols.push((text(number(b, section(table) + 40, 4), number(b, symbol, 4)), number(b, symbol + 6, 2) != 0));
            if text(number(b, 62, 2), number(b, section(of), 4)) == ".text" {
                kinds.push(number(b, r + 8, 4));
            }
        }
    }
    symbols.sort();
    symbols.dedup();
    (symbols, kinds)
}

// It can be linked as a PIE without changing the code when it is loaded.
#[cfg(windows)]
fn links_as_pie(path: &Path) {
    let root = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
    let lld = Path::new(String::from_utf8(root.stdout).unwrap().trim()).join("lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe");
    let o = Command::new(lld).args(["-flavor", "gnu", "-pie", "-z", "text", "--unresolved-symbols=ignore-all", "-e", "main"]).arg(path).arg("-o").arg(path.with_extension("out")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

#[cfg(not(windows))]
fn links_as_pie(path: &Path) {
    let exe = path.with_extension("pie");
    let o = Command::new("cc").args(["-pie", "-Wl,-z,text", "-Wl,--fatal-warnings"]).arg(path).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(exe).output().unwrap();
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(3), &b"hello\n"[..]));
}

// The programs in tests/linux/ say what is wrong with their exit code.
#[cfg(not(windows))]
mod run {
    use super::*;

    fn program(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/linux").join(name)
    }

    fn koto(program: &Path, to: &Path, flags: &[&str]) -> Output {
        let _ = std::fs::remove_file(to);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        Command::new(KOTO).args(["build", "--verify"]).args(flags).arg(program).arg("-o").arg(to).output().unwrap()
    }

    fn to(name: &str) -> PathBuf {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("linux_run").join(name)
    }

    #[test]
    fn language() {
        for (name, flags) in [("core", &[][..]), ("core_none", &["--opt=none"])] {
            let exe = to(name);
            let o = koto(&program("core.k"), &exe, flags);
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let o = Command::new(&exe).output().unwrap();
            assert_eq!((o.status.code(), &o.stdout[..]), (Some(42), &b"koto\n"[..]), "{name}");
        }
        // the object file that it was linked from is gone
        assert!(std::fs::read_dir(to("")).unwrap().all(|f| !f.unwrap().file_name().to_str().unwrap().starts_with("core.")));
    }

    #[test]
    fn name_of_the_executable() {
        let d = to("names");
        std::fs::create_dir_all(&d).unwrap();
        for (source, exe) in [("a.k", "a"), ("b", "b.out")] {
            std::fs::write(d.join(source), "fn main() -> i64 { 7 }").unwrap();
            let o = Command::new(KOTO).arg("build").arg(d.join(source)).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(Command::new(d.join(exe)).status().unwrap().code(), Some(7));
            assert_eq!(std::fs::read_to_string(d.join(source)).unwrap(), "fn main() -> i64 { 7 }");
        }
    }

    #[test]
    fn calls() {
        for (name, flags) in [("calls", &[][..]), ("calls_none", &["--opt=none"])] {
            let obj = to(name).with_extension("o");
            let o = koto(&program("calls.k"), &obj, flags);
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            for level in ["-O0", "-O2"] {
                let exe = to(&format!("{name}{level}"));
                let o = Command::new("cc").arg(level).arg(program("calls.c")).arg(&obj).arg("-o").arg(&exe).output().unwrap();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                assert_eq!(Command::new(&exe).status().unwrap().code(), Some(42), "{name} {level}");
            }
        }
    }

    fn cc(args: &[&str], from: &[&Path], to: &Path) {
        let o = Command::new("cc").args(args).args(from).arg("-o").arg(to).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }

    // Structs by value, as arguments and as return values: both sides check what they get.
    #[test]
    fn structs_by_value() {
        let (k, c) = structs::program();
        std::fs::create_dir_all(to("structs")).unwrap();
        let (from_k, from_c) = (to("structs/a.k"), to("structs/a.c"));
        std::fs::write(&from_k, k).unwrap();
        std::fs::write(&from_c, c).unwrap();
        let others: PathBuf = program("values.c");
        let objs = [("speed", "--opt=speed"), ("none", "--opt=none")].map(|(name, flag)| {
            ["structs/a.k", "values.k"].map(|p| {
                let obj = to(&format!("structs/{name}_{}.o", p.len()));
                let o = koto(&if p == "values.k" { program(p) } else { to(p) }, &obj, &[flag]);
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                obj
            })
        });
        // with AVX, C uses instructions that need vectors at a multiple of 32
        let mut levels = vec![("O0", vec!["-O0"]), ("O2", vec!["-O2"])];
        if std::arch::is_x86_feature_detected!("avx2") {
            levels.push(("avx2", vec!["-O2", "-mavx2"]));
        }
        std::thread::scope(|s| {
            for (level, flags) in &levels {
                for (n, source) in [&from_c, &others].into_iter().enumerate() {
                    let objs = &objs;
                    s.spawn(move || {
                        let c = to(&format!("structs/c{n}_{level}.o"));
                        cc(&[&flags[..], &["-c", "-Wno-psabi"]].concat(), &[source], &c);
                        for (k, of) in objs.iter().enumerate() {
                            let exe = to(&format!("structs/{n}_{level}_{k}"));
                            cc(&[], &[&c, &of[n]], &exe);
                            let o = Command::new(&exe).output().unwrap();
                            assert_eq!((o.status.code(), String::from_utf8_lossy(&o.stdout)), (Some(42), "".into()), "{}", exe.display());
                        }
                    });
                }
            }
        });
    }

    #[test]
    fn no_executable() {
        for (name, code, want) in [
            ("print", "fn f(x: i64) { print(x); }\nfn main() { f(1); }", "print.k:1:1: error: `f` needs `koto_print_i64` of the runtime, which is not there for Linux yet"),
            ("symbol", "extern fn not_there();\nfn main() { not_there(); }", "link failed:"),
            ("library", "extern \"not_there\" fn f();\nfn main() { f(); }", "-lnot_there"),
        ] {
            let k = to(name).with_extension("k");
            std::fs::create_dir_all(k.parent().unwrap()).unwrap();
            std::fs::write(&k, code).unwrap();
            let o = koto(&k, &to(name), &[]);
            let s = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.code() == Some(1) && s.contains(want), "{s}");
            assert!(!to(name).exists());
        }
    }
}

#[test]
fn object_file() {
    for (name, flags) in [("speed", &[][..]), ("none", &["--opt=none"])] {
        let (path, o) = build(name, PROGRAM, flags);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let b = std::fs::read(&path).unwrap();
        assert_eq!((&b[..6], number(&b, 16, 2), number(&b, 18, 2)), (&b"\x7fELF\x02\x01"[..], 1, 62)); // 64 bits, an object file, x86-64
        let (symbols, kinds) = used_symbols(&b);
        // nothing of the runtime, as nothing that is used needs it
        let missing: Vec<&str> = symbols.iter().filter(|s| !s.1).map(|s| s.0.as_str()).collect();
        assert_eq!(missing, ["puts", "qsort"]);
        assert!(!kinds.is_empty() && !kinds.contains(&1), "an address in the code: {kinds:?}"); // R_X86_64_64

        links_as_pie(&path);
    }
}

#[test]
fn runtime_is_missing() {
    let (path, o) = build("runtime", "fn main() { print(1); }", &[]);
    assert!(o.status.success());
    assert_eq!(used_symbols(&std::fs::read(path).unwrap()).0.iter().filter(|s| !s.1).map(|s| s.0.as_str()).collect::<Vec<_>>(), ["koto_print_i64"]);
}

#[test]
fn errors() {
    let says = |o: Output, code: i32, want: &str| {
        let s = String::from_utf8(o.stderr).unwrap();
        assert!(o.status.code() == Some(code) && s.contains(want), "{s}");
    };
    for (k, (code, want)) in [
        // only an f32x8: C has it in a register or in memory
        ("struct P { v: f32x8 } extern fn f(p: P); fn main() { }", "extern fn `f`: struct `P` by value is not supported for Linux: how C passes"),
        ("struct O { v: [i32x8; 1] } struct P { v: O } extern fn f() -> P; fn main() { }", "extern fn `f`: struct `P` by value is not supported for Linux: how C passes"),
        // on the stack at a multiple of 32
        ("struct P { v: f32x8, x: i32 } extern fn f(p: P); fn main() { }", "extern fn `f`: struct `P` as an argument by value is not supported for Linux: it has to be at a multiple of 32"),
        ("struct P { v: f32x8, x: i32 } fn main() { let f: fn(P) = null; f(P { v: splat(1.0), x: 1 }); }", "call through `f`: struct `P` as an argument by value is not supported for Linux"),
        // the other way round, as on Windows
        ("struct P { x: i32 } extern fn f(p: P) { } fn main() { }", "extern fn `f`: struct `P` by value is supported only when calling C"),
    ].into_iter().enumerate() {
        says(build(&format!("by_value{k}"), code, &[]).1, 1, want);
    }
    // declared by two files: what C gets is the same from two floats as from an array of them, but not from two integers
    build("two_floats", "struct P { x: f32, y: f32 } extern fn f(p: P); fn g() { f(P { x: 1.0, y: 2.0 }); }", &[]);
    let with = |field: &str, value: &str| build("two_files", &format!("use \"two_floats.k\" as other; struct P {{ {field} }} extern fn f(p: P); fn main() {{ other::g(); f(P {{ {value} }}); }}"), &[]).1;
    says(with("x: i32, y: i32", "x: 1, y: 2"), 1, "C would get different values from these");
    assert!(with("all: [f32; 2]", "all: [1.0, 2.0]").status.success());
    says(build("debug", "fn main() { }", &["--debug"]).1, 2, "for Linux, there is only `koto build`, without --debug");
    says(build("other", "fn main() { }", &["--target=lin"]).1, 2, "unknown target `lin`");
}
