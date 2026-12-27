// Runs koto programs, as `koto run` and as an .exe, and checks what they print. On Linux, where there is no `koto run` and no
// --debug yet, as two executables, one of them with --opt=none. The tests of what only Windows has are left out there.
#![cfg_attr(not(windows), allow(dead_code))]
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(name)
}

// a directory of its own for each test (they run at the same time)
fn dir(test: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env_remove("KOTO_LOG");
    c
}

fn output(c: &mut Command) -> Output {
    c.output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap().replace("\r\n", "\n")
}

fn build(src: &Path, dir: &Path, flags: &[&str]) -> PathBuf {
    let exe = dir.join(src.with_extension("exe").file_name().unwrap());
    let o = output(command(Path::new(KOTO)).arg("build").arg(src).arg("-o").arg(&exe).args(flags));
    assert!(o.status.success(), "{}", text(&o.stderr));
    exe
}

// `koto run`, or what is nearest to it on Linux: `koto build`, and the executable if there is one
fn run(src: &Path, flags: &[&str]) -> Output {
    if cfg!(windows) {
        return output(command(Path::new(KOTO)).arg(src).args(flags));
    }
    let exe = src.with_extension("run");
    let o = output(command(Path::new(KOTO)).arg("build").arg(src).arg("-o").arg(&exe).args(flags));
    if o.status.success() { output(&mut command(&exe)) } else { o }
}

// without --debug, which is not there on Linux yet
fn known<'a>(flags: &[&'a str]) -> Vec<&'a str> {
    flags.iter().copied().filter(|&f| cfg!(windows) || f != "--debug").collect()
}

// the program run by the JIT and as an .exe
fn both(src: &Path, dir: &Path) -> [Output; 2] {
    both_with(src, dir, &[])
}

fn both_with(src: &Path, dir: &Path, flags: &[&str]) -> [Output; 2] {
    let flags = known(flags);
    let exe = build(src, dir, &flags);
    if cfg!(windows) {
        return [run(src, &flags), output(&mut command(&exe))];
    }
    let first = output(&mut command(&exe));
    let other = build(src, dir, &[&flags[..], &["--opt=none"]].concat());
    [first, output(&mut command(&other))]
}

// the same for a program that crashes, or that --debug stops: on Linux it does not say where yet
fn crashes(src: &Path, dir: &Path, flags: &[&str]) -> Vec<Output> {
    if cfg!(windows) { both_with(src, dir, flags).into() } else { Vec::new() }
}

fn source(dir: &Path, name: &str, code: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, code).unwrap();
    p
}

fn compile_error(dir: &Path, code: &str) -> String {
    let o = run(&source(dir, "error.k", code), &[]);
    assert_eq!(o.status.code(), Some(1), "should not compile: {code}");
    text(&o.stderr)
}

#[test]
fn print_and_format() {
    expected_output("print.k", &[]);
}

// each target has a file of its own, with the same names in it
#[test]
fn files_for_a_target() {
    let d = dir("files_for_a_target");
    source(&d, "os_windows.k", "extern \"kernel32\" fn GetCurrentProcessId() -> u32;\nfn number() -> i64 { GetCurrentProcessId() as i64 }\nfn name() -> [u8] { \"windows\" }");
    source(&d, "os_linux.k", "extern fn getpid() -> i32;\nfn number() -> i64 { getpid() as i64 }\nfn name() -> [u8] { \"linux\" }");
    source(&d, "os.k", "use \"os_windows.k\" as os for windows;\nuse \"os_linux.k\" as os for linux;\nfn there() -> bool { os::number() > 0 }");
    let src = source(&d, "main.k", "use \"os.k\";\nuse \"os_windows.k\" for windows;\nuse \"os_linux.k\" for linux;\nfn main() { print(\"{} {}\", name(), there()); }");
    for o in both(&src, &d) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), (format!("{} 1\n", std::env::consts::OS), String::new()));
    }
    let other = if cfg!(windows) { "linux" } else { "windows" };
    let e = compile_error(&d, &format!("use \"os_{other}.k\" for {other};\nfn main() {{ name(); }}"));
    assert!(e.contains("error.k:2:13: error: unknown function `name`"), "{e}");
}

#[test]
fn slices() {
    expected_output("slices.k", &[]);
    expected_output("slices.k", &["--debug", "--verify"]);
}

// runs an example that has its output in `//=` comments
fn expected_output(name: &str, flags: &[&str]) {
    let src = example(name);
    let code = text(&std::fs::read(&src).unwrap());
    let want: String = code.lines().filter(|l| !l.starts_with("//")).filter_map(|l| l.split_once("//=")).map(|(_, t)| format!("{}\n", t.strip_prefix(' ').unwrap_or(t))).collect();
    for o in both_with(&src, &dir(name), flags) {
        assert_eq!(text(&o.stdout), want);
        assert_eq!(text(&o.stderr), "");
        assert_eq!(o.status.code(), Some(0));
    }
}

// a number beside a vector is in all lanes: a variable, an argument, a value that is calculated
#[test]
fn numbers_with_vectors() {
    let d = dir("numbers_with_vectors");
    let code = r##"
const HALF: f32 = 0.5;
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
}
"##;
    let want = "40 -32 16 6.794642925262451 225 76 76 76 225 72 126 -90 18 18 18 38 36 38 34 0 1 1 0 40 60 46 4 11 -8.800000190734863 54 350 54 90 54 98 35 36 25.78205108642578 1.7383877038955688 270 -32 90 5 -168 72 -20 14 36 18 60 45 90";
    let src = source(&d, "t.k", code);
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" "), want, "{flags:?} {}", text(&o.stderr));
        }
    }
    // only the type of the lanes, and only beside a vector
    for (line, want) in [
        ("v * n;", "operands of Mul differ: `f32x8` vs `i64`"),
        ("v * 1.5f64;", "operands of Mul differ: `f32x8` vs `f64`"),
        ("w * x;", "operands of Mul differ: `i32x4` vs `f32`"),
        ("(v < x) & (n as i32);", "operands of BitAnd differ: `m32x8` vs `i32`"),
        ("g(x);", "argument of `g`: expected `f32x8`, found `f32`"),
        ("let y: f32x8 = x;", "initializer of `y`: expected `f32x8`, found `f32`"),
        ("let mut y = v; y = x;", "assignment: expected `f32x8`, found `f32`"),
        ("let mut y = x; y += v;", "operands of Add differ: `f32` vs `f32x8`"),
        ("select(v < x, x, 1.0);", "select works on vectors"),
        ("let k = 1.5; let y = [k, 2.0f64]; v * k;", "expected `f32`, found `f64` (the number has the type `f32` because of its use on line 5)"),
    ] {
        let code = format!("fn g(v: f32x8) {{ }}\nfn main() {{\n    let v = splat::<f32x8>(1.0); let w = splat::<i32x4>(1);\n    let x = 1.5f32; let n = 1i64;\n    {line}\n}}\n");
        let said = compile_error(&d, &code);
        assert!(said.contains(want), "{line}: {said}");
    }
}

// which lanes of a mask are true
#[test]
fn lanes_of_a_mask() {
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        expected_output("mask_lanes.k", flags);
    }
    let d = dir("lanes_of_a_mask");
    // every mask of 8 lanes and of 4, against one lane at a time; and a function of the program with the same name
    let code = r#"
fn lowest(k: i32, n: i64) -> Option<i64> { for i in 0..n { if k >> i as i32 & 1 == 1 { return Some(i); } } None }
fn main() {
    let mut wrong = 0;
    let by = i32x8(1, 2, 4, 8, 16, 32, 64, 128);
    let by4 = i32x4(1, 2, 4, 8);
    for k in 0..256i32 {
        let m = (by & k) != 0;
        if bits(m) != k as u32 || first(m) != lowest(k, 8) { wrong += 1; }
        if any(m) != (first(m) != None) || all(m) != (bits(m) == 255) { wrong += 1; }
        let m = (by4 & k) != 0;
        if bits(m) != (k & 15) as u32 || first(m) != lowest(k & 15, 4) { wrong += 1; }
    }
    print(wrong);
}
"#;
    let own = "fn first(s: [u8]) -> u8 { s[0] }\nfn bits(x: i64) -> i64 { x * 2 }\nfn main() { print(first(\"a\")); print(bits(4)); }";
    for (name, code, want) in [("all.k", code, "0\n"), ("own.k", own, "97\n8\n")] {
        let src = source(&d, name, code);
        for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
            for o in both_with(&src, &d, flags) {
                assert_eq!(text(&o.stdout), want, "{flags:?} {}", text(&o.stderr));
            }
        }
    }
    for (line, want) in [
        ("first(v);", "`first` needs a mask, found `f32x8`"),
        ("bits(true);", "`bits` needs a mask, found `bool`"),
        ("first(v < 1.0, 2);", "`first` takes 1 argument(s), 2 given"),
        ("let k: i64 = bits(v < 1.0);", "expected `i64`, found `u32`"),
        ("let k: i64 = first(v < 1.0);", "expected `i64`, found `Option<i64>`"),
    ] {
        let said = compile_error(&d, &format!("fn main() {{\n    let v = splat::<f32x8>(1.0);\n    {line}\n}}\n"));
        assert!(said.contains(want), "{line}: {said}");
    }
    let said = compile_error(&d, "enum Option { A }\nfn main() { first(splat::<f32x4>(1.0) < 2.0); }");
    assert!(said.contains("`first` gives the `Option<T>` that every program has"), "{said}");
}

// the CPU takes numbers below the smallest normal one for 0, where the program says so
#[test]
fn numbers_near_zero() {
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        expected_output("denormals.k", flags);
    }
    let d = dir("numbers_near_zero");
    // operands as well as results; f64; and other settings of the CPU stay (1/3 is rounded as before)
    let code = r#"
fn half(x: *f32) { x[0] = x[0] * 0.5; }
fn twice(x: *f64) { x[0] = x[0] * 2.0; }
fn main() {
    let old = flush_denormals(1 < 2);
    let mut a = 2e-38f32; half(&a); print(a == 0.0);
    let mut b = 1e-310; twice(&b); print(b == 0.0);
    let mut c = 1.0f32; half(&c); print(c / 3.0);
    if flush_denormals(old) { print("was on"); }
    let mut a = 2e-38f32; half(&a); print(a == 0.0);
    let mut b = 1e-310; twice(&b); print(b == 0.0);
}
"#;
    let src = source(&d, "t.k", code);
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stdout), "1\n1\n0.1666666716337204\nwas on\n0\n0\n", "{flags:?} {}", text(&o.stderr));
        }
    }
    for (line, want) in [
        ("flush_denormals();", "`flush_denormals` takes 1 argument(s), 0 given"),
        ("flush_denormals(1);", "argument of `flush_denormals`: expected `bool`, found `i64`"),
        ("flush_denormals::<f32>(true);", "`flush_denormals` takes no type argument"),
    ] {
        let said = compile_error(&d, &format!("fn main() {{ {line} }}"));
        assert!(said.contains(want), "{line}: {said}");
    }
}

// a number with a point or an exponent is never an integer
#[test]
fn float_literals_with_an_integer_type() {
    let d = dir("float_literals_with_an_integer_type");
    for (line, at, num, ty) in [
        ("let x = 9.0i32;", "2:13", "9.0", "i32"),
        ("let x: f32 = 1.5u8;", "2:18", "1.5", "u8"),
        ("let x: i64 = 1_0.0_i64;", "2:18", "10.0", "i64"),
        ("print(1e5u64);", "2:11", "1e5", "u64"),
        ("let x = [0; 2.0i32];", "2:17", "2.0", "i32"),
    ] {
        let said = compile_error(&d, &format!("fn main() {{\n    {line}\n}}\n"));
        assert!(said.contains(&format!(":{at}: ")) && said.contains(&format!("`{num}` is a float literal, which cannot have the type `{ty}`")), "{line}: {said}");
    }
    let src = source(&d, "t.k", "fn main() { let n = 9i32; for i in 0..2i32 { print(\"{} {} {} {}\", 9.5f32, 9f64, 1e2f32, n + i); } }");
    for o in both_with(&src, &d, &["--verify"]) {
        assert_eq!(text(&o.stdout), "9.5 9 100 9\n9.5 9 100 10\n", "{}", text(&o.stderr));
    }
}

// from the last one to the first, and binary literals
#[test]
fn loops_from_the_end() {
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        expected_output("for_rev.k", flags);
    }
    let d = dir("loops_from_the_end");
    // against the same loop forwards: the bounds are evaluated once and in the same order, in all types
    let mut code = String::from("fn at(n: *i64, x: i64) -> i64 { n[0] = n[0] * 10 + x; x }\nfn main() {\n    let mut wrong = 0; let mut seen = [0i64; 600];\n");
    for (t, from, to) in [("i8", -128i64, 127i64), ("u8", 0, 255), ("i16", -5, 300), ("u16", 65000, 65535), ("i32", -2147483648, -2147483600), ("u32", 4294967290, 4294967295), ("i64", -3, 3), ("u64", 0, 9)] {
        code += &format!("    let mut n = 0; for i in {from}{t}..{to} {{ seen[n] = i as i64; n += 1; }} for rev i in {from}{t}..{to} {{ n -= 1; if seen[n] != i as i64 {{ wrong += 1; }} }} if n != 0 {{ wrong += 1; }}\n");
    }
    code += "    let mut n = 0; for rev i in at(&n, 1)..at(&n, 4) { at(&n, i); }\n    print(\"{} {}\", wrong, n);\n}\n";
    let src = source(&d, "t.k", &code);
    for flags in [&["--verify"][..], &["--debug"], &["--opt=none"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stdout), "0 14321\n", "{flags:?} {}", text(&o.stderr));
        }
    }
    for (line, want) in [
        ("for x in a, rev y in a { }", "`rev` turns all of the loop around: write it once, after `for`"),
        ("for rev i in 0.. { }", "this `for` has no end"),
        ("for rev x in a { x = 1; }", "cannot assign to `x`"),
        ("0b12;", "a binary literal has only the digits 0 and 1, found `2`"),
        ("let x: u8 = 0b1_0000_0000;", "256 does not fit in u8"),
    ] {
        let said = compile_error(&d, &format!("fn main() {{\n    let mut a = [1, 2];\n    {line}\n}}\n"));
        assert!(said.contains(want), "{line}: {said}");
    }
}

// the crowd of the game in swarm.k: what the grid says is what loops over all enemies say
#[test]
fn swarm() {
    expected_output("swarm_bench.k", &["--verify"]);
    expected_output("swarm_bench.k", &["--debug"]);
}

#[test]
fn format_string_errors() {
    let d = dir("format_errors");
    for (call, want) in [
        (r#"print("{}")"#, "has 1 `{}`, but 0 value(s)"),
        (r#"print("a", 1)"#, "has 0 `{}`, but 1 value(s)"),
        (r#"print("{", 1)"#, "a `{` without `}`"),
        (r#"print("}")"#, "a `}` without `{`"),
        (r#"print("{:q}", 1)"#, "cannot read `{:q}`"),
        (r#"print("{:.}", 1.0)"#, "cannot read `{:.}`"),
        (r#"print("{:300}", 1)"#, "cannot read `{:300}`"),
        (r#"print("{:.2}", 1)"#, "cannot print `i64` with a number of decimals"),
        (r#"print("{:x}", 1.5)"#, "cannot print `f64` in hexadecimal"),
        (r#"print("{}", P { x: 1 })"#, "cannot print `P`"),
        (r#"print(1, 2)"#, "start with a format string"),
        (r#"format("x", 1, 2)"#, "the text is a string literal"),
    ] {
        let e = compile_error(&d, &format!("struct P {{ x: i32 }}\nfn main() {{\n    {call};\n}}\n"));
        assert!(e.contains("error.k:3:") && e.contains(want), "{call}: {e}");
    }
}

// a --gui program has no console: its output goes to KOTO_LOG, or where it is redirected
#[test]
fn log_file() {
    let d = dir("log_file");
    let src = source(&d, "gui.k", "fn main() -> i64 { print(\"value {}\", 1.5); print(7); 3 }");
    let exe = build(&src, &d, &["--gui"]);
    let log = d.join("out 日本.log");
    for _ in 0..2 {
        // started anew by each run
        let o = output(command(&exe).env("KOTO_LOG", &log));
        assert_eq!(o.status.code(), Some(3));
        assert_eq!(text(&o.stdout), "value 1.5\n7\n");
        assert_eq!(text(&std::fs::read(&log).unwrap()), "value 1.5\n7\n");
    }
    let o = output(command(&exe).env("KOTO_LOG", d.join("no such directory").join("x.log")));
    assert_eq!(text(&o.stdout), "value 1.5\n7\n");
    assert_eq!(text(&o.stderr), "koto: cannot open the file named by KOTO_LOG\n");
}

const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;

// Runs `code` both ways; it must end with `status` and this report on standard error.
fn crash(test: &str, code: &str, status: i32, report: &str) {
    crash_with(test, code, &[], status, report);
}

fn crash_with(test: &str, code: &str, flags: &[&str], status: i32, report: &str) {
    let d = dir(test);
    let src = source(&d, "t.k", code);
    let file = src.to_str().unwrap();
    for (o, how) in both_with(&src, &d, flags).iter().zip(["JIT", "exe"]) {
        // the Rust runtime around the JIT adds its own line about a stack overflow
        let e: String = text(&o.stderr).replace(file, "t.k").lines().filter(|l| l.starts_with("koto:") || l.starts_with("  ")).map(|l| format!("{l}\n")).collect();
        assert_eq!(e, report, "{how}");
        assert_eq!(o.status.code(), Some(status), "{how}");
    }
}

#[cfg(windows)]
#[test]
fn crash_line_and_callers() {
    crash("crash_lines", "\
fn store(p: *i32, i: i32) {
    let x = i * 2;
    p[i] = x;
}
fn twice(p: *i32) { store(p, 0); store(p,
    1); }
fn main() {
    let ok = alloc::<i32>(4);
    twice(ok);
    twice(null);
}
", ACCESS_VIOLATION, "\
koto: crashed: access violation writing address 0x0 (null pointer)
  at store (t.k:3)
  at twice (t.k:5)
  at main (t.k:10)
");
}

#[cfg(windows)]
#[test]
fn crash_in_inline_fn() {
    let d = dir("crash_inline");
    let src = example("crash.k");
    let file = src.to_str().unwrap().to_string();
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "the first two: 3\n"); // what was printed before is not lost
        assert_eq!(text(&o.stderr).replace(&file, "crash.k"), "\
koto: crashed: access violation reading address 0x0 (null pointer)
  at value (crash.k:5, inline in sum)
  at main (crash.k:23)
");
    }
}

#[cfg(windows)]
#[test]
fn crash_division() {
    let illegal = 0xC000_001Du32 as i32;
    crash("crash_div", "fn div(a: i32, b: i32) -> i32 {\n    a / b }\nfn main() { print(div(6, 3)); print(div(6, 0)); }\n",
        illegal, "koto: crashed: integer division by zero\n  at div (t.k:2)\n  at main (t.k:3)\n");
}

#[cfg(windows)]
#[test]
fn crash_stack_overflow() {
    let d = dir("crash_stack");
    let src = source(&d, "t.k", "fn down(n: i64) -> i64 {\n    down(n + 1) + n\n}\nfn main() -> i64 {\n    down(0)\n}\n");
    for o in both(&src, &d) {
        let e = text(&o.stderr);
        assert!(e.contains("koto: crashed: stack overflow\n  at down ("), "{e}");
        assert!(e.contains(" more times\n  at main (") && e.contains("t.k:5)\n"), "{e}");
        assert_eq!(o.status.code(), Some(0xC000_00FDu32 as i32));
    }
}

// C code between koto functions, and at the top
#[cfg(windows)]
#[test]
fn crash_through_c() {
    crash("crash_callback", "\
extern fn qsort(base: *i32, n: i64, size: i64, cmp: fn(*i32, *i32) -> i32);
extern fn compare(a: *i32, b: *i32) -> i32 {
    let bad: *i32 = null;
    a[0] - bad[4]
}
fn main() {
    let mut v = [3i32, 1];
    qsort(&v[0], 2, 4, compare);
}
", ACCESS_VIOLATION, "\
koto: crashed: access violation reading address 0x10 (close to a null pointer)
  at compare (t.k:4)
  in ucrtbase.dll
  at main (t.k:8)
");
    crash("crash_in_c", "\
extern \"kernel32\" fn lstrcpyA(to: *u8, from: *u8) -> *u8;
extern \"kernel32\" fn RtlFillMemory(to: *u8, n: u64, v: u8);
fn fill(p: *u8) { RtlFillMemory(p, 100, 1); }
fn main() {
    lstrcpyA(null, \"handled inside Windows, no crash\");
    print(\"still here\");
    fill(null);
}
", ACCESS_VIOLATION, &{
        "koto: crashed: access violation writing address 0x0 (null pointer)\n  in ntdll.dll\n  at fill (t.k:3)\n  at main (t.k:7)\n"
    });
    crash("crash_call_null", "fn main() {\n    let f: fn(i32) -> i32 = null;\n    print(f(1));\n}\n", ACCESS_VIOLATION,
        "koto: crashed: access violation calling address 0x0 (null pointer)\n  at main (t.k:3)\n");
}

// a window procedure is called from the kernel; the report has to come out all the same
#[cfg(windows)]
#[test]
fn crash_in_window_procedure() {
    let d = dir("crash_wndproc");
    let code = "\
extern \"user32\" fn RegisterClassExA(wc: *WNDCLASSEXA) -> u16;
extern \"user32\" fn CreateWindowExA(ex: u32, class: *u8, title: *u8, style: u32, x: i32, y: i32, w: i32, h: i32, parent: i64, menu: i64, inst: i64, param: i64) -> i64;
extern \"user32\" fn DefWindowProcA(hwnd: i64, msg: u32, w: u64, l: i64) -> i64;
extern \"user32\" fn SendMessageA(hwnd: i64, msg: u32, w: u64, l: i64) -> i64;
struct WNDCLASSEXA { cbSize: u32, style: u32, lpfnWndProc: fn(i64, u32, u64, i64) -> i64, cbClsExtra: i32, cbWndExtra: i32,
    hInstance: i64, hIcon: i64, hCursor: i64, hbrBackground: i64, lpszMenuName: *u8, lpszClassName: *u8, hIconSm: i64 }
fn paint(p: *i32) { p[1] = 5; }
extern fn wndproc(hwnd: i64, msg: u32, w: u64, l: i64) -> i64 {
    if msg == 0x401 {
        paint(null);
    }
    DefWindowProcA(hwnd, msg, w, l)
}
fn main() -> i64 {
    let wc = WNDCLASSEXA { cbSize: size_of::<WNDCLASSEXA>(), lpfnWndProc: wndproc, lpszClassName: \"koto_crash_test\", .. };
    RegisterClassExA(&wc);
    let hwnd = CreateWindowExA(0, \"koto_crash_test\", \"t\", 0, 0, 0, 100, 100, 0, 0, 0, 0);
    print(\"window {}\", hwnd != 0);
    SendMessageA(hwnd, 0x401, 0, 0);
    0
}
extern \"kernel32\" fn RtlFillMemory(to: *u8, n: u64, v: u8);
";
    // in koto code, and in a library it calls
    let in_library = code.replace("p[1] = 5;", "RtlFillMemory(&(p as *u8)[4], 100, 1);");
    assert_ne!(in_library, code);
    for (name, code, library) in [("own.k", code, ""), ("library.k", &in_library, "  in ntdll.dll\n")] {
        crash_in_window(&d, name, code, library);
    }
}

fn crash_in_window(d: &Path, name: &str, code: &str, library: &str) {
    let src = source(d, name, code);
    let exe = build(&src, d, &["--gui"]);
    let log = src.with_extension("log");
    let o = output(command(&exe).env("KOTO_LOG", &log));
    let want = format!("window 1\nkoto: crashed: access violation writing address 0x4 (close to a null pointer)\n{library}  at paint ({0}:7)\n  at wndproc ({0}:10)\n", src.display());
    let got = text(&std::fs::read(&log).unwrap());
    assert!(got.starts_with(&want), "{got}");
    assert!(got.ends_with(&format!("  at main ({}:19)\n", src.display())), "{got}");
    assert_eq!(o.status.code(), Some(ACCESS_VIOLATION));
}

#[cfg(windows)]
#[test]
fn out_of_memory() {
    crash("out_of_memory", "fn get(n: i64) -> *u8 {\n    alloc::<u8>(n) }\nfn main() {\n    get(1 << 60);\n}\n", 3,
        "koto: out of memory (alloc of 1152921504606846976 bytes)\n  at get (t.k:2)\n  at main (t.k:4)\n");
}

// frames far larger than a page work, and an overflow with them is still called that
#[cfg(windows)]
#[test]
fn large_frames() {
    let d = dir("large_frames");
    let code = "\
fn f(n: i64) -> i64 {
    let mut a = [0; 5000];
    a[n % 5000] = n;
    if n == 0 { 0 } else { f(n - 1) + a[n % 5000] }
}
fn main() { print(f(10)); print(f(1000)); }
";
    for o in both(&source(&d, "t.k", code), &d) {
        assert_eq!(text(&o.stdout), "55\n");
        assert!(text(&o.stderr).contains("koto: crashed: stack overflow\n  at f ("), "{}", text(&o.stderr));
        assert_eq!(o.status.code(), Some(0xC000_00FDu32 as i32));
    }
}

// ---------------------------------------------------------------- --debug

// Each line of `cases` is run on its own as line 5 of a program, compiled with --debug
// (every second one also without optimizing); it must stop there with this message.
fn stops(test: &str, cases: &[(&str, &str)]) {
    std::thread::scope(|s| {
        for (k, (line, message)) in cases.iter().enumerate() {
            s.spawn(move || {
                let code = format!("\
struct S {{ n: i32, a: [i32; 4], next: *S }}
static table: [i32; 3] = [1, 2, 3];
static mut grid: [[i16; 5]; 4];
fn run(i: i32) {{
    {line}
}}
fn main() {{
    run(10);
}}
");
                let flags: &[&str] = if k % 2 == 0 { &["--debug"] } else { &["--debug", "--opt=none"] };
                let report = format!("koto: {message}\n  at run (t.k:5)\n  at main (t.k:8)\n");
                crash_with(&format!("{test}_{k}"), &code, flags, 3, &report);
            });
        }
    });
}

#[cfg(windows)]
#[test]
fn debug_arrays() {
    stops("debug_arrays", &[
        ("let mut a = [0; 10]; a[i] = 1;", "index 10 is out of bounds: the length is 10"),
        ("let a = [0; 10]; print(a[i - 11]);", "index -1 is out of bounds: the length is 10"),
        ("print(table[i]);", "index 10 is out of bounds: the length is 3"),
        ("let a = [0u8; 4]; print(a[(i as u64) - 11]);", "index 18446744073709551615 is out of bounds: the length is 4"),
        ("let a = [0u8; 4]; print(a[(i as u8) - 11]);", "index 255 is out of bounds: the length is 4"),
        ("grid[i - 6][0] += 1;", "index 4 is out of bounds: the length is 4"),
        ("grid[3][i - 5] = 1;", "index 5 is out of bounds: the length is 5"),
        ("let s = S { .. }; print(s.a[i]);", "index 10 is out of bounds: the length is 4"),
        ("let a = [0; 10]; let p = &a[i + 1];", "index 11 is out of bounds: the length is 10"),
        ("let p = alloc::<S>(2); p[1].a[i] = 1;", "index 10 is out of bounds: the length is 4"),
        // only the first of two is reported
        ("let a = [0; 5]; print(a[i] + a[i + 1]);", "index 10 is out of bounds: the length is 5"),
    ]);
}

#[test]
fn for_each() {
    expected_output("for_each.k", &[]);
    expected_output("for_each.k", &["--debug", "--verify"]);
}

#[test]
fn for_each_errors() {
    let d = dir("for_each_errors");
    for (line, message) in [
        ("for x in s { x = 1; }", "cannot assign to `x`: declare it with `for mut`"),
        ("for mut x in a { }", "`x` cannot be `mut`: declare `a` with `let mut`"),
        ("for mut x in table { }", "`x` cannot be `mut`: declare `table` with `static mut`"),
        ("for row in grid { for mut x in row { } }", "`x` cannot be `mut`: declare `row` with `for mut`"),
        ("for x in a, y in table { }", "this `for` goes over 4 elements, but here the length is 3"),
        ("for x in &a[0] { }", "a pointer does not know how many elements there are: go over a slice of it (`p[0..n]`)"),
        ("for x in 5 { }", "a `for` goes over arrays, slices and ranges (`a..b`), found `i64`"),
        ("for i in 0.. { }", "this `for` has no end: write `a..b`, or go over a slice or an array as well"),
        ("for i in 0..4, x in a { }", "next to other names, a range has no end: `i in a..` (the elements decide how many there are)"),
        ("for x in a, i in 0..4 { }", "next to other names, a range has no end: `i in a..` (the elements decide how many there are)"),
        ("for x in a, mut i in 0.. { }", "`i` counts the elements and cannot be `mut`"),
        ("for x in a, i in 0.. { i = 2; }", "cannot assign to `i`: declare it with `let mut`"),
        ("for x in a, i in 0.5.. { }", "for-range must be over integers, found `f64`"),
        ("for x in a, x in s { }", "`x` is there twice in this `for`"),
        ("for mut x in [s[0], 2] { }", "`x` cannot be `mut`: the array has no name, so nothing could read what is stored in it"),
        ("for x in [1, 2], y in [1, 2, 3] { }", "this `for` goes over 2 elements, but here the length is 3"),
        ("for x in [1, 2][..] { }", "cannot take a slice of a temporary array, except as an argument (store it in a variable first)"),
    ] {
        let e = compile_error(&d, &format!("static table: [i32; 3] = [1, 2, 3];\nstatic mut grid: [[i32; 2]; 2];\nfn main() {{ let a = [1i32, 2, 3, 4]; let s = a[..]; {line} }}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

// `for x in [a, b]`: an array without a name
#[test]
fn for_each_of_unnamed() {
    let d = dir("for_each_of_unnamed");
    let src = source(&d, "t.k", r#"
struct P { x: i32, y: f64 }
struct Q { at: [P; 2], n: i64 }
static mut calls: i64 = 0;
fn note(x: i64) -> i64 { calls = calls * 10 + x; x }
fn three() -> [i64; 3] { calls += 1; [7, 8, 9] }
fn make() -> Q { Q { at: [P { x: 1, y: 0.5 }, P { x: 2, y: 1.5 }], n: 3 } }
inline fn sum(a: i64, b: i64) -> i64 { let mut t = 0; for x in [a, b] { if x == 100 { return -1; } t += x; } t }
fn first(k: i64) -> Option<i64> { for x in [half(k)?, 5] { return Some(x); } None }
fn half(k: i64) -> Option<i64> { if k % 2 == 0 { Some(k / 2) } else { None } }
fn never() -> i64 { for x in [1, { return 5; }] { print(x); } 0 }
fn main() {
    for x in [note(1), note(2), note(3)], i in 0.. { print("{} {} {}", i, x, calls); }
    let l: [[u8]; 3] = ["ab", "", "cde"]; for s in l { print("{} {}", s, s.len); }
    let t: [u8] = "text"; for s in [t, "x"] { print("{}", s.len); }
    for x in three() { print(x); } print(calls);
    for p in make().at { print("{} {}", p.x, p.y); }
    for p in [P { x: 5, y: 2.5 }, P { x: 6, y: 3.5 }], z in [0; 2] { print("{} {}", p.x, p.y + z as f64); }
    let mut a = 1; let mut b = 2; for p in [&a, &b] { p[0] += 10; } print(a + b);
    for i in 0..3 { for x in [i, i * i] { if x == 4 { break; } if x == 1 { continue; } print(x); } }
    for row in [[1, 2], [3, 4]] { for x in row { print(x); } }
    for x in [[1, 2], [3, 4]][1] { print(x); }
    print(sum(3, 4)); print(sum(100, 1)); print(sum(sum(1, 2), sum(3, 4)));
    print(match first(8) { Some(x) => x, None => -1 }); print(match first(7) { Some(x) => x, None => -1 }); print(never());
    for x in if a > 0 { [1.5, 2.5] } else { [0.0, 0.0] } { print(x); }
    let mut keep: *i32 = null; for x in [4i32, 5, 6] { if x == 5 { keep = &x; } } print(keep[0]);
}
"#);
    let want = "0 1 123|1 2 123|2 3 123|ab 2| 0|cde 3|4|1|7|8|9|124|1 0.5|2 1.5|5 2.5|6 3.5|23|0|0|2|1|2|3|4|3|4|7|-1|10|4|-1|5|1.5|2.5|5|";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout).replace('\n', "|"), text(&o.stderr)), (want.into(), String::new()));
        }
    }
    // the elements have the type that they have in a `let`: string literals are `*u8`
    numbers("unnamed_texts", "fn main() { let p: *u8 = \"abc\"; for x in [\"b\", p] { print(x[0]); } for x in [\"c\", \"d\"] { print(x[0]); } let t: [u8] = \"ab\"; for x in [t, \"a\"] { print(x.len); } }", "98 97 99 100 2 1");
    for (line, want) in [("for x in [\"a\", \"b\"] { print(x.len); }", "`*u8` has no field `len`"), ("let t: [u8] = \"a\"; for x in [\"b\", t] { }", "array element: expected `*u8`, found `[u8]`")] {
        let e = compile_error(&d, &format!("fn main() {{ {line} }}"));
        assert!(e.contains(want), "{line}: {e}");
    }
    // the same machine code as with a name
    let asm = |name: &str, line: &str| {
        let src = source(&d, name, &format!("fn f(a: i64, b: i64) -> i64 {{ let mut t = 0; {line} {{ t += x; }} t }}\nfn main() {{ print(f(1, 2)); }}"));
        text(&output(command(Path::new(KOTO)).arg(&src).args(["--clif", "--asm"])).stdout)
    };
    assert_eq!(asm("named.k", "let s = [a, b, 3]; for x in s"), asm("unnamed.k", "for x in [a, b, 3]"));
}

#[cfg(windows)]
#[test]
fn debug_for_each() {
    stops("debug_for_each", &[
        ("let a = [0; 10]; for x in a, y in a[i - 9..] { }", "this `for` goes over 10 elements, but here the length is 9"),
        ("for x in table[..], y in table[..2], z in table { }", "this `for` goes over 3 elements, but here the length is 2"),
        ("let s = table[..2]; for x in table, y in s { }", "this `for` goes over 3 elements, but here the length is 2"),
        // what the body does with other indices is still checked
        ("let a = [0; 3]; for x in a, k in 1.. { print(table[k]); if k == 9 { return; } }", "index 3 is out of bounds: the length is 3"),
    ]);
}

#[test]
fn slice_errors() {
    let d = dir("slice_errors");
    for (line, message) in [
        ("take(a);", "argument of `take`: expected `[i32]`, found `[i32; 4]` (`x[..]` is a slice of the whole array `x`)"),
        ("take(&a[0]);", "argument of `take`: expected `[i32]`, found `*i32` (`p[0..n]` is a slice of `n` elements)"),
        ("let p: *i32 = a[..];", "initializer of `p`: expected `*i32`, found `[i32]` (`s.ptr` is the pointer in a slice `s`)"),
        ("take(&a[..]);", "a slice is written without `&`: `x[..]`"),
        ("take(a[1..5]);", "range 1..5 is out of bounds for `[i32; 4]`"),
        ("take(a[FIVE..]);", "range 5..4 is out of bounds for `[i32; 4]`"),
        ("take(a[..][3..2]);", "range 3..2 is out of bounds"),
        ("take((&a[0])[1..]);", "a pointer does not know how many elements there are: write where the slice ends (`p[0..n]`)"),
        ("let t = [1i32, 2][..];", "cannot take a slice of a temporary array, except as an argument (store it in a variable first)"),
        ("take(7[..]);", "only arrays, slices and pointers have slices, found `i64`"),
        ("take(a[0.5..]);", "the ends of a slice must be integers, found `f64`"),
        ("let mut s = a[..]; s.len = 9;", "cannot assign to a temporary value"),
        ("print(a[..].size);", "a slice has `.ptr` and `.len`, no `size`"),
        ("print(a[..] < a[..]);", "Lt is not defined for `[i32]` (write a function)"),
        ("print(a[..]);", "cannot print `[i32]` (print its parts)"),
        ("abs_c(a[..]);", "argument of `abs_c`: expected `*i32`, found `[i32]` (`s.ptr` is the pointer in a slice `s`)"),
    ] {
        let e = compile_error(&d, &format!("const FIVE: i64 = 5;\nextern fn abs_c(p: *i32) -> i32;\nfn take(s: [i32]) {{}}\nfn main() {{ let a = [1i32, 2, 3, 4]; {line} }}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
    let e = compile_error(&d, "extern fn puts(s: [u8]) -> i32;\nfn main() {}");
    assert!(e.contains("`[u8]` cannot cross the C calling convention"), "{e}");
}

#[cfg(windows)]
#[test]
fn debug_slices() {
    stops("debug_slices", &[
        ("let a = [0; 10]; let s = a[..]; print(s[i]);", "index 10 is out of bounds: the length is 10"),
        ("let a = [0; 10]; let s = a[2..5]; s[i - 7] = 1;", "index 3 is out of bounds: the length is 3"),
        ("print(table[1..][i - 11]);", "index -1 is out of bounds: the length is 2"),
        ("let s = table[1..1]; print(s[0]);", "index 0 is out of bounds: the length is 0"),
        ("let a = [0; 10]; let s = a[..i + 1];", "range 0..11 is out of bounds: the length is 10"),
        ("let a = [0; 10]; let s = a[i..5];", "range 10..5 is out of bounds: the length is 10"),
        ("let a = [0; 10]; let s = a[2..5][..4];", "range 0..4 is out of bounds: the length is 3"),
        ("let a = [0; 10]; let s = a[2..5][i - 11..];", "range -1..3 is out of bounds: the length is 3"),
        ("let a = [0; 10]; let s = a[..]; let p = &s[i + 1];", "index 11 is out of bounds: the length is 10"),
        ("let s = alloc::<f32>(10)[0..i + 1];", "range 0..11 is out of bounds: the length is 10"),
        ("let s = (&alloc::<f32>(10)[7])[0..4];", "range 0..4 is out of bounds: the pointer is at element 7 of 10"),
        ("let s = alloc::<f32>(10)[-1..4];", "range -1..4 is out of bounds: the length is 10"),
        ("let s = alloc::<f32>(10)[i..4];", "range 10..4 ends before it starts"),
        ("let p = alloc::<f32>(10); free(p); let s = p[0..4];", "range 0..4 of memory that was freed (it had 10 elements)"),
        ("let s = alloc::<f32>(1)[0..1 << 62];", "range 0..4611686018427387904 is out of bounds: the length is 1"),
        ("let s = alloc::<f32>(10)[2..6]; s[4] = 1.0;", "index 4 is out of bounds: the length is 4"),
        // memory that --debug knows nothing about has the length that the slice was given
        ("let p = &table[0]; let s = p[0..3]; print(s[i]);", "index 10 is out of bounds: the length is 3"),
        ("let m = S { .. }; let l = &m; print(l.a[1..][i - 7]);", "index 3 is out of bounds: the length is 3"),
        ("print(format(grid[0][..].ptr as *u8, i - 20, \"x\") + table[..][3] as i64);", "index 3 is out of bounds: the length is 3"),
    ]);
}

// an array passed to a function: the reason that slices exist
#[cfg(windows)]
#[test]
fn debug_slice_in_function() {
    crash_with("debug_slice_fn", "\
fn sum(s: [i32]) -> i32 {
    let mut t = 0i32;
    for i in 0..s.len + 1 {
        t += s[i];
    }
    t
}
fn main() {
    let a = [1i32, 2, 3, 4];
    print(sum(a[..3]));
}
", &["--debug"], 3, "koto: index 3 is out of bounds: the length is 3\n  at sum (t.k:4)\n  at main (t.k:10)\n");
}

// `&p[i]` is the only way to write the address of an element
#[test]
fn pointers_are_not_numbers() {
    let d = dir("pointer_errors");
    for code in ["let q = p + 1;", "let q = p - i;", "let mut q = p; q += 1;", "let mut q = p; q -= i;", "print((p + i)[0]);", "take(p + 1);", "take(p as *void + 1);"] {
        let e = compile_error(&d, &format!("fn take(p: *void) {{}}\nfn main() {{ let p = alloc::<i32>(4); let i = 1i32;\n    {code}\n}}"));
        assert!(e.contains("error.k:3:") && e.contains("a pointer is not a number: the address of an element is `&p[i]`"), "{code}: {e}");
    }
    let e = compile_error(&d, "fn main() { let p = alloc::<i32>(4); print((p - p) as i64); }");
    assert!(e.contains("Sub is not defined for `*i32`"), "{e}");
}

#[cfg(windows)]
#[test]
fn debug_alloc_blocks() {
    stops("debug_blocks", &[
        ("let p = alloc::<f32>(10); p[i] = 1.0;", "index 10 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(10); print(p[i - 11]);", "index -1 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(10); print(p[1000000000]);", "index 1000000000 is out of bounds: the length is 10"),
        ("let p = &alloc::<f32>(10)[7]; print(p[3]);", "index 3 is out of bounds: the pointer is at element 7 of 10"),
        ("let p = &alloc::<f32>(10)[i]; print(p[0]);", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = alloc::<f32>(10) as *f32x8; print(hsum(p[1]));", "index 1 is out of bounds: the pointer is at byte 0 of 40"),
        ("let p = &alloc::<u8>(10)[7]; print((p as *u32)[0]);", "index 0 is out of bounds: the pointer is at byte 7 of 10"),
        ("let p = &alloc::<S>(10)[i]; p.n = 1;", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = &alloc::<S>(10)[i]; print(&p.next.n);", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = alloc::<S>(1); p.next = alloc::<S>(3); print(p.next[3].n);", "index 3 is out of bounds: the length is 3"),
        ("let p = alloc::<f32>(10); let q = &p[11];", "index 11 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(0); p[0] = 1.0;", "index 0 is out of bounds: the length is 0"),
        ("let p = alloc::<i64>(1000000); p[1000000] = 1;", "index 1000000 is out of bounds: the length is 1000000"),
        ("let p = alloc::<i32>(10); free(p); print(p[2]);", "index 2 of memory that was freed (it had 10 elements)"),
        ("let p = alloc::<i32>(10); free(p); free(p);", "free of memory that was already freed"),
        ("let p = alloc::<i32>(10); free(&p[1]);", "free of a pointer that did not come from alloc"),
    ]);
}

// what is correct must run as before, with the same output
#[test]
fn debug_does_not_stop_correct_programs() {
    let d = dir("debug_correct");
    let code = "\
struct S { n: i32, a: [i32; 4], next: *S }
static mut grid: [[i16; 5]; 4];
fn last(from: *i32, to: *i32) -> i32 { let e = to; e[-1] }
fn f() -> i64 {
    let mut a = [1i32, 2, 3];
    let n = 3;
    print(last(&a[0], &a[n]));                          // the address after the last element
    let p = alloc::<i32>(100);
    for i in 0..100 { p[i] = i as i32; }
    print(last(p, &p[100]));
    print((&p[50])[-50] + (&p[50])[49]);                // from the middle of a block
    let one = (p as i64 - 4) as *i32;
    print(one[1] + one[100]);                           // numbered from 1
    let big = alloc::<i64>(1000000);
    let far = (big as i64 - 4000000) as *i64;
    far[1499999] = 7;
    print(far[1499999] + big[0]);
    let e = &p[100];
    print(e as i64 - p as i64);
    for i in 0..4 { for j in 0..5 { grid[i][j] = (i * 10 + j) as i16; } }
    print(grid[n][4]);
    let s = alloc::<S>(2);
    s.next = &s[1];
    s.next.a[n] = 5;
    let q = &s.next.a[n];
    print(q[0] + s[1].a[3]);
    let m = 0;
    let none = &s[2].a[m];                              // still only an address
    let local = S { .. };
    let l = &local;
    print(l.a[n] + (&local.a[0])[3]);
    let text = \"abc\";
    print(text[2]);
    let v = p as *f32x8;
    let mut hot = 0;
    for i in 0..12 { if any((v[i] as i32x8) > splat::<i32x8>(-1)) { hot += 1; } }
    print(hot);
    // blocks come and go, more than there is room for at once
    let mut sum = 0;
    for i in 0..800 {
        let b = alloc::<i64>(12000000);
        sum += b[11999999];                                 // zeroed, also when used again
        b[11999999] = i;
        b[0] = b[11999999];
        sum += b[0];
        free(b);
    }
    free(null as *i32);
    free(p);
    sum
}
fn main() { print(f()); }
";
    let src = source(&d, "t.k", code);
    let want = both(&src, &d);
    for flags in [&["--debug"][..], &["--debug", "--opt=none", "--verify"]] {
        for (o, w) in both_with(&src, &d, flags).iter().zip(&want) {
            assert_eq!(text(&o.stderr), "");
            assert_eq!(text(&o.stdout), text(&w.stdout));
            assert_eq!(o.status.code(), Some(0));
        }
    }
    let lines = "3\n99\n99\n99\n7\n400\n34\n10\n0\n99\n12\n319600\n";
    assert_eq!(text(&want[0].stdout), lines);
}

// inside an `inline fn`, a callback from C and a program without a console
#[cfg(windows)]
#[test]
fn debug_callers() {
    let d = dir("debug_callers");
    let code = "\
extern fn qsort(base: *i32, n: i64, size: i64, cmp: fn(*i32, *i32) -> i32);
static rank: [i32; 4] = [3, 1, 0, 2];
inline fn rank_of(k: i32) -> i32 {
    rank[k]
}
extern fn compare(a: *i32, b: *i32) -> i32 {
    rank_of(a[0]) - rank_of(b[0])
}
fn main() {
    let v = alloc::<i32>(2);
    v[0] = 1;
    v[1] = 4;
    qsort(v, 2, 4, compare);
}
";
    let src = source(&d, "t.k", code);
    let want = "koto: index 4 is out of bounds: the length is 4\n  at rank_of (t.k:4, inline in compare)\n  in ucrtbase.dll\n  at main (t.k:13)\n";
    let of = |b: &[u8]| text(b).replace(src.to_str().unwrap(), "t.k");
    for o in both_with(&src, &d, &["--debug"]) {
        assert_eq!(of(&o.stderr), want);
    }
    let log = d.join("gui.log");
    let exe = build(&src, &d, &["--debug", "--gui"]);
    assert_eq!(output(command(&exe).env("KOTO_LOG", &log)).status.code(), Some(3));
    assert_eq!(of(&std::fs::read(&log).unwrap()), want);
}

// ---------------------------------------------------------------- C headers (v0.18)

#[test]
fn untyped_consts_and_type_names() {
    let d = dir("untyped_consts");
    source(&d, "decls.k", "struct X;\ntype P = Pair;\ntype H = *X;\nstruct Pair { a: u8, b: i32 }\nconst SEVEN = 7;\nextern fn llabs(x: i64) -> i64;\n");
    let src = source(
        &d,
        "main.k",
        r#"use "decls.k";
const HIGH = 0x80000000;
const SUM = SEVEN * 2 + 1;
const HALF = 0.5;
fn handle(h: H) -> bool { h == null }
fn main() {
    let a: i32 = HIGH;
    let b: u32 = HIGH;
    let c: u8 = SEVEN;
    let e: f32 = HALF;
    let p = P { b: SUM, .. };
    let q: *Pair = &p;
    let xs = [0i32; SEVEN];
    let SEVEN = 1i64;
    print("{} {} {} {} {} {} {} {} {}", a, b, c, e, q.b, xs[..].len, SEVEN, handle(null), llabs(-3));
}
"#,
    );
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "-2147483648 2147483648 7 0.5 15 7 1 1 3\n", "{}", text(&o.stderr));
    }
}

#[test]
fn declaration_errors() {
    let d = dir("declaration_errors");
    source(&d, "broken.k", "const A = 1;\nstruct S { x: Nothing }\n");
    source(&d, "function.k", "fn f() {}\n");
    source(&d, "wrong.k", "fn g() -> i32 {\n    1.5 }\n");
    source(&d, "has_main.k", "fn main() {}\n");
    source(&d, "uses_missing.k", "\nuse \"missing.k\";\n");
    for (code, message) in [
        ("struct X;\nfn main() { let x = X { .. }; }", "X"),
        ("struct X;\nfn f(x: X) {}\nfn main() {}", "only the name of `X` is known"),
        ("struct X;\nfn f(x: *X) -> *X { &x[1] }\nfn main() {}", "the size of `X` is not known"),
        ("struct X;\nfn f(x: *X) -> i32 { x.a }\nfn main() {}", "the fields of `X` are not known"),
        ("type A = *B;\ntype B = A;\nfn main() {}", "is defined by itself"),
        ("static a: Vec<u8> = Vec::new();\nfn main() {}", "error.k:1:21: error: a `Vec` in a `static` is made by `Vec<T>::new()`"),
        ("static a: Vec<u8> = Vec<i64>::new();\nfn main() {}", "static initializer: expected `Vec<u8>`, found `Vec<i64>`"),
        ("type A = i32;\ntype A = i64;\nfn main() {}", "defined twice"),
        ("const T = true;\nfn main() {}", "write the type: `const T: bool = ..`"),
        ("const BIG = 300;\nfn main() { let x: u8 = BIG; }", "error.k:2:"),
        ("use \"broken.k\";\nfn main() {}", "broken.k:2:"),
        ("use \"function.k\";\nfn f() {}\nfn g() {}\nfn f() {}\nfn main() {}", "error.k:4:1: error: function `f` defined twice"),
        ("use \"function.k\";\nfn main() { f(1); }", "error.k:2:"),
        ("use \"wrong.k\";\nfn main() {}", "wrong.k:2:"),
        ("use \"has_main.k\";\nfn main() {}", "has_main.k:1:1: error: `main` belongs in the program"),
        ("use \"uses_missing.k\";\nfn main() {}", "uses_missing.k:2:"),
        ("use \"missing.k\";\nfn main() {}", "error.k:1:"),
        ("use \"missing.k\" from \"a.h\";\nfn main() {}", "koto bind"),
    ] {
        let e = compile_error(&d, code);
        assert!(e.contains(message), "{code}\n{e}");
    }
}

const HEADER: &str = r#"
#include <stdlib.h>
#include <stdio.h>
typedef struct tagPAIR { char a; int b; } PAIR, *PPAIR;
struct node {
    struct node *next; PAIR pair; union { int i; double d; } u;
    unsigned low : 3, high : 5; short last, in; PAIR many[2];
};
#pragma pack(push, 1)
typedef struct { char a; int b; } PACKED;
#pragma pack(pop)
enum color { RED, GREEN = 5, BLUE };
#define FLAGS (0x10L | 0x80000000UL)
#define NAME "koto"
#define RATIO (3.0 / 2)
#define MINUS (-1000)
#define ALIAS labs
#define TWICE(x) ((x) * 2)
struct handle__ { int unused; }; typedef struct handle__ *HANDLE_T;
HANDLE_T __stdcall not_in_a_library(HANDLE_T from);
struct IThing;
typedef struct IThingVtbl {
    int (__stdcall *First)(struct IThing *This);
    int (__stdcall *Second)(struct IThing *This, const PAIR *p);
    HANDLE_T (__stdcall *Third)(struct IThing *This);
} IThingVtbl;
struct IThing { struct IThingVtbl *lpVtbl; };
typedef struct { unsigned long Data1; unsigned short Data2, Data3; unsigned char Data4[8]; } GUID;
extern const GUID __declspec(selectany) IID_Thing = { 0x89abcdef, 0x12, 0x34, { 1, 2, 3, 4, 5, 6, 7, 0xff } };
"#;

fn bind(src: &Path) -> Output {
    output(command(Path::new(KOTO)).arg("bind").arg(src))
}

#[cfg(windows)]
#[test]
fn bind_header() {
    let d = dir("bind_header");
    source(&d, "test.h", HEADER);
    let src = source(
        &d,
        "main.k",
        r#"use "decls.k" from "test.h";
static mut h: HANDLE_T;
extern fn second(this: *IThing, p: *PAIR) -> i32 { p.b + 1 }
fn main() {
    let n = node { pair: PAIR { b: 4, .. }, last: 9, in_: 8, .. };
    let at = &n as i64;
    print("{} {} {} {}", size_of::<node>(), &n.pair.b as i64 - at, &n.last as i64 - at, &n.many[1].b as i64 - at);
    let table = IThingVtbl { Second: second, .. };
    let t = IThing { lpVtbl: &table };
    print("{} {}", size_of::<IThingVtbl>(), t.lpVtbl.Second(&t, &n.pair));
    let flags: u32 = FLAGS;
    let same: i32 = FLAGS;
    let ratio: f32 = RATIO;
    print("{} {} {} {} {} {}", flags, same, ratio, MINUS as i64, BLUE as i32, NAME);
    print("{:x} {} {}", IID_Thing.Data1, IID_Thing.Data4[7], div(17, 5).rem);
    print(h == null);
}
"#,
    );
    let o = bind(&src);
    let decls = std::fs::read_to_string(d.join("decls.k")).unwrap();
    assert!(o.status.success(), "{}{decls}", text(&o.stderr));
    for line in ["type HANDLE_T = *handle__;", "struct handle__;", "    _0: i64,", "    _2: i64,", "const BLUE = 6;", "extern fn div("] {
        assert!(decls.contains(line), "{line}\n{decls}");
    }
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "48 12 28 44\n24 5\n2147483664 -2147483632 1.5 -1000 6 koto\n89abcdef 255 2\n1\n", "{}{decls}", text(&o.stderr));
    }
    // the same again: nothing depends on what was written before
    assert!(bind(&src).status.success());
    assert_eq!(std::fs::read_to_string(d.join("decls.k")).unwrap(), decls);
    // a constant of the header is found inside a pattern too: there it is an error, not a new name
    let src = source(&d, "pattern.k", "use \"blue.k\" from \"test.h\";\nfn main() { match Some(6) { Some(BLUE) => {} Some(N) => print(N), None => {} } }\n");
    let o = bind(&src);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let e = text(&run(&src, &[]).stderr);
    assert!(e.contains("pattern.k:2:34: error: `BLUE` is a constant, but a name in here is a new variable"), "{e}");
}

#[cfg(windows)]
#[test]
fn bind_errors() {
    let d = dir("bind_errors");
    source(&d, "test.h", HEADER);
    let src = source(
        &d,
        "main.k",
        "use \"decls.k\" from \"test.h\";\nfn main() {\n    let p: *PACKED = null;\n    ALIAS(1);\n    printf(\"\");\n    not_in_a_library(null);\n    TWICE(2);\n    missing();\n    labs(-1);\n}\n",
    );
    let o = bind(&src);
    let e = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{e}");
    for (line, message) in [
        (3, "`PACKED` needs `PACKED`, which is packed"),
        (4, "`ALIAS` is a macro for `labs`"),
        (5, "`printf` takes any number of arguments"),
        (6, "`not_in_a_library` is a function that no import library has"),
        (7, "`TWICE` is not in these headers"),
        (8, "`missing` is not in these headers"),
    ] {
        assert!(e.lines().any(|l| l.contains(&format!("main.k:{line}:")) && l.contains(message)), "{message}\n{e}");
    }
    assert!(std::fs::read_to_string(d.join("decls.k")).unwrap().contains("extern fn labs("));
    let e = compile_error(&d, "use \"decls.k\" from \"test.h\";\nfn main() { labs(1); llabs(1); }");
    assert!(e.contains("koto bind"), "{e}");
    let e = text(&bind(&source(&d, "none.k", "fn main() {}")).stderr);
    assert!(e.contains("nothing to bind"), "{e}");
    let e = text(&bind(&source(&d, "header.k", "use \"d.k\" from \"no_such.h\";\nfn main() {}")).stderr);
    assert!(e.contains("no_such.h"), "{e}");
}

// the declarations in examples\ are what the headers give today
#[cfg(windows)]
#[test]
fn bound_examples() {
    let d = dir("bound_examples");
    std::thread::scope(|s| {
        // each with the files that it uses
        for (name, others) in [("scene", &[][..]), ("triangle", &[]), ("window", &[]), ("swarm", &["swarm_world.k", "swarm_crowd.k", "swarm_text.k", "swarm_draw.k"])] {
            let d = &d;
            s.spawn(move || {
                let src = d.join(format!("{name}.k"));
                std::fs::copy(example(&format!("{name}.k")), &src).unwrap();
                for other in others {
                    std::fs::copy(example(other), d.join(other)).unwrap();
                }
                let o = bind(&src);
                assert!(o.status.success(), "{}", text(&o.stderr));
                let read = |p: PathBuf| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n").split_once('\n').unwrap().1.to_string();
                let file = format!("{name}_win32.k");
                assert_eq!(read(d.join(&file)), read(example(&file)), "{file}");
            });
        }
    });
}

#[test]
fn enums() {
    for name in ["enums.k", "expr_tree.k", "tokens.k"] {
        expected_output(name, &[]);
        expected_output(name, &["--debug", "--verify"]);
    }
}

// the numbers that a program prints, in one line
fn numbers(test: &str, code: &str, want: &str) {
    let d = dir(test);
    let src = source(&d, "t.k", code);
    for flags in [&["--verify"][..], &["--opt=none"], &["--debug"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stderr), "");
            assert_eq!(text(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" "), want, "{flags:?}");
        }
    }
}

// `{}` shows the name of a variant, and that it has values
#[test]
fn enum_names() {
    let d = dir("enum_names");
    let code = r#"
enum Num { I8, F64 }
enum Key: i32 { Left = 37, Up, Neg = -5 }
enum Big: u64 { A = 0xFFFF_FFFF_FFFF_FFFF, B = 3 }
enum Tok { Ident([u8]), Int(i64, Option<Num>), Rect { a: f32, b: f64 }, Semi }
struct Token { tok: Tok, line: i32 }
static mut none: Key;
fn show<T>(x: T) { print("[{}] [{:8}]", x, x); }
fn log(text: Format) { print("log {}", text); }
fn main() {
    print(Num::F64);
    print(Tok::Semi);
    print("{} {} {} {} {}", Key::Up, Key::Neg, Key::Left, Big::A, Big::B);
    show(Tok::Rect { .. });
    show(Tok::Semi);
    show(Some(3));
    let n: Option<i32> = None;
    show(n);
    let t = [Token { tok: Tok::Int(3, None), line: 4 }];
    log("expected {}, found {} in {}", Tok::Semi, t[0].tok, t[0].line);
    let mut b = [0u8; 20];
    let n = format(b[..], "{}", t[0].tok);
    print("{} {}", n, b[..n]);
    let mut out = Vec<u8>::new();
    out.format("{}{}", Tok::Ident("a"), Num::I8);
    print(out[..]);
    free(out.ptr);
    let r: Result<(), Num> = Err(Num::I8);
    print(r);
    print(none);
}
"#;
    let want = "F64\nSemi\nUp Neg Left A B\n[Rect { .. }] [Rect { .. }]\n[Semi] [Semi    ]\n[Some(..)] [Some(..)]\n[None] [None    ]\nlog expected Semi, found Int(..) in 4\n7 Int(..)\nIdent(..)I8\nErr(..)\n?\n";
    let src = source(&d, "t.k", code);
    for flags in [&["--verify"][..], &["--opt=none"], &["--debug"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stderr), "");
            assert_eq!(text(&o.stdout), want, "{flags:?}");
        }
    }
}

// `==` of enums with values: the same variant with the same values. Compared with a `match`-like
// check in the program itself, for all pairs
#[test]
fn enum_equality() {
    let d = dir("enum_equality");
    let code = r#"
enum Num { I8, F64 }
enum Tok { Ident([u8]), Int(i64, Option<Num>, bool), Float(f64), Pair { a: f32, b: i16, c: *i32 }, V(Option<Option<i8>>), Unit(Result<(), i32>), Semi, Eof }
enum Far: i64 { A(i32) = -5, B(i32) = 7000000000, C = 1 }
struct P { x: i32 }
enum Has { P(P), Name(*u8), N(i32), No }
struct Token { tok: Tok, line: i32 }
static end: Tok = Tok::Eof;

fn index<T>(s: [T], x: T) -> i64 { for y in s, i in 0.. { if y == x { return i; } } -1 }
fn calls(n: *i32) -> Option<i32> { n[0] += 1; Some(n[0]) }

fn main() {
    let mut n = 1i32;
    let word = "let it be";
    let text: [u8] = "it";
    let all = [
        Tok::Ident("it"), Tok::Ident("be"), Tok::Ident(""),
        Tok::Int(1, None, true), Tok::Int(1, None, false), Tok::Int(2, None, true), Tok::Int(1, Some(Num::I8), true), Tok::Int(1, Some(Num::F64), true),
        Tok::Float(1.5), Tok::Float(-1.5),
        Tok::Pair { a: 1.0, b: 2, c: &n }, Tok::Pair { a: 1.0, b: 3, c: &n }, Tok::Pair { a: 1.5, b: 2, c: &n }, Tok::Pair { a: 1.0, b: 2, c: null },
        Tok::V(None), Tok::V(Some(None)), Tok::V(Some(Some(0))), Tok::V(Some(Some(1))),
        Tok::Unit(Ok(())), Tok::Unit(Err(0)), Tok::Unit(Err(1)),
        Tok::Semi, Tok::Eof,
    ];
    // each is the same as itself only
    let mut wrong = 0;
    for x in all, i in 0.. { for y in all, j in 0.. { if (x == y) != (i == j) || (x != y) != (i != j) { wrong += 1; } } }
    for x in all, i in 0.. { if index(all[..], x) != i { wrong += 1; } }
    print("wrong {}", wrong);

    // the text counts, not where it is
    print("{} {}", all[0] == Tok::Ident(word[4..6]), Tok::Ident(text) == all[0]);
    let nan = 0.0 / 0.0;
    print("{} {} {}", Tok::Float(nan) == Tok::Float(nan), Tok::Float(0.0) == Tok::Float(-0.0), Tok::Float(1.5) != all[8]);

    // one that is written there: on either side, in a field, behind a pointer, from a static
    let t = Token { tok: Tok::Eof, line: 3 };
    let p = &t;
    print("{} {} {} {}", t.tok == Tok::Eof, Tok::Semi == p.tok, p.tok != Tok::Semi, end == t.tok);
    print("{} {}", all[3] == Tok::Int(1, None, true), all[10] == (Tok::Pair { b: 2, a: 1.0, c: &n }));

    // `None`, and a variant without values, whatever is in the others
    let mut some: Option<P> = Some(P { x: 1 });
    print("{} {}", some == None, None != some);
    some = None;
    print("{} {}", some == None, None != some);
    let mut has = Has::P(P { x: 1 });
    print("{} {}", has == Has::No, has == Has::N(1));
    has = Has::N(1);
    print("{} {} {}", has == Has::No, has == Has::N(1), has == Has::N(2));

    // each side is evaluated once
    let mut count = 0;
    print("{} {}", calls(&count) == Some(1), count);
    print("{} {}", calls(&count) == calls(&count), count);
    let mut v = Vec<i32>::new();
    v.push(4);
    print("{} {} {}", v.pop() == Some(4), v.pop() == None, v.len);
    free(v.ptr);

    print("{} {} {}", Far::A(1) == Far::A(1), Far::B(1) == Far::A(1), Far::C == Far::C);
    let mut a = Some(1);
    let b: Option<u8> = Some(1);
    print("{} {}", a == b, index([None, a, Some(3)][..], Some(3)));
}
"#;
    let want = "wrong 0\n1 1\n0 1 0\n1 0 1 1\n1 1\n0 1\n1 0\n0 0\n0 1 0\n1 1\n0 3\n1 1 0\n1 0 1\n1 2\n";
    let src = source(&d, "t.k", code);
    for flags in [&["--verify"][..], &["--opt=none"], &["--debug"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stderr), "");
            assert_eq!(text(&o.stdout), want, "{flags:?}");
        }
    }
    for (line, message) in [
        ("h == h", "`==` cannot compare all values: `Has::P` has a `P` (use `match`)"),
        ("Has::P(P { x: 1 }) != h", "`==` cannot compare all values: `Has::P` has a `P` (use `match`)"),
        ("p == p", "`==` cannot compare all values: `Some` has a `P` (use `match`)"),
        ("h == Has::Name(\"a\")", "this would compare addresses, not text: `Has::Name` has a `*u8` (use `match`)"),
        ("t == Some(\"a\")", "this would compare addresses, not text: `Some` has a `*u8` (use `match`)"),
        ("h == p", "operands of Eq differ: `Has` vs `Option<P>` (use `as` to convert)"),
        ("p < p", "Lt is not defined for `Option<P>`, which has values (use `match`)"),
    ] {
        let e = compile_error(&d, &format!("struct P {{ x: i32 }} enum Has {{ P(P), Name(*u8), N(i32), No }} fn f(h: Has, p: Option<P>, t: Option<*u8>) -> bool {{ {line} }} fn main() {{}}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

// statics, elements, numbers of variants, tables of jumps at the ends of the types
#[test]
fn enum_values() {
    numbers("enum_values", r#"
enum E { A(i32), B(f32, i64), C }
enum K { X, Y, Z, W }
enum Big: i64 { P = -5, Q = 7000000000 }
enum U: u64 { P = 0xFFFFFFFFFFFFFFFF, Q = 1 }
struct Holder { k: K, e: E, arr: [E; 3] }
enum V { A(f32x4), B(i32, f32x4), C(f64, f32), N(E) }
static mut h: Holder;
static table: [K; 3] = [K::Z, K::X, K::W];
static es: [E; 2] = [E::B(1.5, 9), E::A(4)];
fn k(x: K) -> i32 { match x { K::X => 10, K::Y | K::Z => 20, K::W => return 30 } }
fn sum(s: [E]) -> i64 { let mut t = 0; for x in s { t += match x { E::A(a) => a as i64, E::B(_, n) => n, E::C => 100 }; } t }
fn v(x: V) -> f32 { match x { V::A(q) => q.x + q.w, V::B(i, q) => (i as f32) + q.y, V::C(d, f) => (d as f32) + f, V::N(e) => match e { E::B(f, ..) => f, _ => -1.0 } } }
fn bump(s: [E]) { for mut x in s { match x { E::A(mut a) => a += 1, E::B(mut f, mut n) => { f = 0.5; n *= 2; } _ => x = E::A(7), } } }
fn big(b: Big) -> i64 { match b { Big::P => 1, Big::Q => 2 } }
fn u(b: U) -> i64 { match b { U::P => 1, U::Q => 2 } }
fn dense(x: i64) -> i64 { match x { -2 => 1, -1 => 2, 0 => 3, 1 => 4, 5..8 => 5, _ => 0 } }
fn dense8(x: i8) -> i64 { match x { -128 => 1, -127 => 2, -126 => 3, -125 => 4, 127 => 9, _ => 0 } }
fn dense64(x: u64) -> i64 { match x { 0xFFFFFFFFFFFFFFFF => 1, 0xFFFFFFFFFFFFFFFE => 2, 0xFFFFFFFFFFFFFFFD => 3, 0xFFFFFFFFFFFFFFFC => 4, _ => 0 } }
fn main() {
    print(k(K::Y)); print(k(table[2])); print(k(h.k)); print(sum(es[..]));
    let mut a = [E::A(1), E::B(2.0, 3), E::C];
    print(sum(a[..])); bump(a[..]); print(sum(a[..]));
    match a[1] { E::B(f, _) => print(f), _ => {} }
    print(v(V::A(f32x4(1.0, 2.0, 3.0, 4.0)))); print(v(V::B(3, f32x4(1.0, 2.0, 3.0, 4.0)))); print(v(V::C(1.0, 0.5))); print(v(V::N(E::B(6.5, 1)))); print(v(V::N(E::C)));
    print(big(Big::P)); print(big(Big::Q)); print(u(U::P)); print(u(U::Q)); print(Big::Q as i64); print(u({ U::P }));
    let mut i = -3; while i < 10 { print(dense(i)); i += 1; }
    print(dense(4294967296)); print(dense(-4294967298));
    print(dense8(-128)); print(dense8(-125)); print(dense8(127)); print(dense8(0));
    print(dense64(0xFFFFFFFFFFFFFFFC)); print(dense64(0xFFFFFFFFFFFFFFFF)); print(dense64(3));
    h.e = E::B(1.0, 77); h.arr[1] = h.e; h.k = K::W;
    match h.arr[1] { E::B(_, n) => print(n), _ => print(0) }
    let mut j = 1; h.arr[j] = E::C; print(sum(h.arr[..]));
    let b = true; print(match b { true => 1, false => 0 });
    let x = match 3 { 0..=5 => 1.5f32, _ => 2.0 }; print(x);
    print(size_of::<E>()); print(size_of::<V>()); print(size_of::<K>());
}
"#, "20 30 10 13 104 15 0.5 5 5 1.5 6.5 -1 1 2 1 2 7000000000 1 0 1 2 3 4 0 0 0 5 5 5 0 0 0 0 1 4 9 0 4 1 0 77 100 1 1.5 16 32 1");
}

// values of different types in the same registers, `inline fn`, pointers to enums
#[test]
fn enum_layouts() {
    numbers("enum_layouts", r#"
enum E { A(i32), B(f32, i64), C }
enum V { A(f32x4), B(i32, f32x4), C(f64, f32), N(E) }
enum K { X, Y }
enum Deep { L([i32; 3]), S { a: E, b: [u8; 5] }, P(fn(i32) -> i32) }
extern fn abs(k: i32) -> i32;
type Alias = E;
inline fn pick(e: E) -> i32 { match e { E::A(x) => { if x > 5 { return 100; } x } E::B(..) => return -1, _ => 0 } }
fn mk(i: i32) -> V { match i { 0 => V::A(f32x4(1.0, 2.0, 3.0, 4.0)), 1 => V::B(7, f32x4(5.0, 6.0, 7.0, 8.0)), 2 => V::C(2.5, 0.5), _ => V::N(E::B(9.0, 10)) } }
fn show(v: V) { match v { V::A(q) => print(q.w), V::B(i, q) => { print(i); print(q.z); } V::C(a, b) => { print(a); print(b); } V::N(Unused) => print(pick(Unused)) } }
extern fn twice(x: i32) -> i32 { x * 2 }
fn deep(d: Deep) -> i32 { match d { Deep::L(a) => a[0] + a[2], Deep::S { b, .. } => b[4] as i32, Deep::P(f) => f(21) } }
fn swap(k: K) -> K { match k { K::X => K::Y, K::Y => K::X } }
fn main() {
    for i in 0..4 { show(mk(i as i32)); }
    print(pick(Alias::A(3))); print(pick(E::A(6))); print(pick(E::C));
    print(deep(Deep::L([1, 2, 3]))); print(deep(Deep::S { b: [1, 2, 3, 4, 5], .. })); print(deep(Deep::P(twice)));
    print(swap(K::X) as i32);
    let ps = alloc::<E>(3); ps[1] = E::B(2.0, 3);
    match &ps[1] { E::B(x, y) => print(y), _ => {} }
    let p = &ps[1]; match p { E::B(mut x, _) => x = 4.0, _ => {} } match ps[1] { E::B(x, _) => print(x), _ => {} }
    let x = match ps[0] { E::A(n) => { let y = n + 1; y * 2 } _ => 0 }; print(x);
}
"#, "4 7 7 2.5 0.5 -1 3 100 0 4 5 42 1 3 4 2");
}

// patterns inside patterns, through pointers and in registers, and character literals
#[test]
fn nested_patterns() {
    numbers("nested_patterns", r##"
enum Op { Add, Mul }
enum E { Num(i64), X, Neg(*E), Bin(Op, *E, *E) }
enum K { A, B(i32), C { x: u8, y: bool } }
enum W { P(K, K), Q(f32), R(i64) }
const NL = '\n';
fn n(e: E) -> *E { let p = alloc::<E>(1); p[0] = e; p }
fn f(e: *E) -> i64 {
    match e {
        E::Neg(E::Neg(a)) => 100 + f(a),
        E::Neg(E::Num(7 | 1..=3)) => 1,
        E::Neg(_) => 2,
        E::Bin(Op::Mul, E::Num(0), _) | E::Bin(Op::Mul, _, E::Num(0)) => 3,
        E::Bin(Op::Add, E::Num(a), E::Num(b)) => a * 10 + b,
        E::Bin(_, a, E::X) => 1000 + f(a),
        E::Bin(..) => 4,
        E::Num(-5) => 5,
        E::Num(x) => x,
        E::X => 6,
    }
}
fn g(w: W) -> i64 {
    match w {
        W::P(K::A, K::A) => 1,
        W::P(K::B(x), K::B(y)) => (x + y) as i64,
        W::P(K::C { x: 'a'..='z', y: true }, _) => 3,
        W::P(_, K::C { x, .. }) => x as i64,
        W::P(..) => 5,
        W::Q(f) => f as i64,
        W::R(r) => r,
    }
}
fn neg(w: *W) { match w { W::P(K::B(mut x), K::A) => x = -x, W::P(_, K::C { mut x, y: false }) => x += 1, _ => {} } }
fn h(c: u8) -> i32 { match c { ' ' | '\t' | NL => 1, '0'..='9' => 2, 'a'..='z' | 'A'..='Z' | '_' => 3, '\'' => 4, '"' => 5, _ => 0 } }
fn main() {
    print(f(n(E::Neg(n(E::Neg(n(E::X)))))));
    print(f(n(E::Neg(n(E::Num(7)))))); print(f(n(E::Neg(n(E::Num(2)))))); print(f(n(E::Neg(n(E::Num(4)))))); print(f(n(E::Neg(n(E::X)))));
    let z = n(E::Num(0)); let x = n(E::X); let t = n(E::Num(3));
    print(f(n(E::Bin(Op::Mul, z, x)))); print(f(n(E::Bin(Op::Mul, x, z)))); print(f(n(E::Bin(Op::Mul, t, z)))); print(f(n(E::Bin(Op::Add, t, t)))); print(f(n(E::Bin(Op::Add, t, x)))); print(f(n(E::Bin(Op::Add, x, t))));
    print(f(n(E::Num(-5)))); print(f(t)); print(f(x));
    print(g(W::P(K::A, K::A))); print(g(W::P(K::B(4), K::B(5)))); print(g(W::P(K::C { x: 'b', y: true }, K::A))); print(g(W::P(K::C { x: 'b', y: false }, K::C { x: 'c', y: true }))); print(g(W::P(K::A, K::B(1)))); print(g(W::Q(2.0))); print(g(W::R(9)));
    let mut w = W::P(K::B(8), K::A); neg(&w); match w { W::P(K::B(mut v), _) => { print(v); v = 11; } _ => {} } match w { W::P(K::B(v), _) => print(v), _ => print(0) }
    w = W::P(K::A, K::C { x: 'x', y: false }); neg(&w); print(g(w));
    for c in " \t\n5fZ_'\"+"[0..10] { print(h(c)); }
    let c = 'a'; print(size_of::<u8>()); print(c + 1); let k: i32 = 'W'; print(k); print('A' as i64); print('\x41' == 65); let m = [0u8, 'b']; print(m[1]);
    let mut keys: [bool; 256] = [false; 256]; keys['W'] = true; print(keys[87]);
}
"##, "106 1 1 2 2 3 3 3 33 1003 4 5 3 6 1 9 3 99 5 2 9 -8 11 121 1 1 1 2 3 3 3 4 5 0 1 98 87 65 1 98 1");
}

// `Vec<T>`, and text compared with `==` and `match`
#[test]
fn vec_and_text() {
    numbers("vec_and_text", r##"
struct P { x: f32, y: i64 }
struct Lex { out: Vec<P>, names: Vec<[u8]>, n: i32 }
enum Tree { Leaf(i64), Node(Vec<Tree>), Word([u8]) }
static mut all: Vec<i32>;
static mut made: Vec<u8> = Vec<u8>::new();
static title: [u8] = "title";
static words: [[u8]; 3] = ["a", "", "ccc"];
fn fill(v: *Vec<i64>, n: i64) { for i in 0..n { v.push(i * i); } }
fn total(s: [i64]) -> i64 { let mut t = 0; for x in s { t += x; } t }
fn sum(t: *Tree) -> i64 { match t { Tree::Leaf(n) => n, Tree::Word("ten") => 10, Tree::Word(w) => w.len, Tree::Node(ts) => { let mut n = 0; for x in ts { n += sum(&x); } n } } }
fn kind(s: [u8]) -> i32 {
    match s {
        "" => 0, "fn" => 1, "let" => 2, "if" => 3, "else" => 4, "while" => 5, "return" => 6, "continue" => 7, "constant1" => 8,
        "a text that is longer than thirty-two bytes" => 9, "in" | "as" => 10, _ => -1,
    }
}
fn cut(s: [u8]) -> i32 { kind(s[0..s.len - 1]) }
fn make() -> Vec<i64> { let mut v = Vec<i64>::with_capacity(3); v.push(5); v }
fn main() {
    let mut v = Vec<i64>::new();
    print(v.len); print(v.cap); print(v.ptr as i64);
    for i in 0..100 { v.push(i); }
    print("{} {} {}", v.len, v.cap, total(v[..]));
    let mut r = Vec<i64>::new(); fill(&r, 1000); print(total(r[..])); print(r[999]); print(r[10..13].len);
    if let Some(x) = r.pop() { print(x); } while r.len > 997 { r.pop(); } print(r.len); r[0] = 7; print(r[0]); r.len = 0; print(total(r[..])); r.push(r.cap); print(r[0]); free(r.ptr);
    let mut l = Lex { .. };
    for i in 0..9 { l.out.push(P { x: 1.5, y: i }); l.names.push("n"); } l.names.push("last");
    let q = &l; q.out.push(P { x: 0.25, y: -1 }); print(q.out.len); print(l.out[9].x); print(l.names[9]); print("[{:6}] [{}]", l.names[0], l.names[9]);
    l.out[2].y += 40; print(l.out[2].y);
    for i in 0..20 { all.push(i as i32); made.push('a' + (i as u8)); } print(all[19]); print(made[..]); print(made[..] == "abcdefghijklmnopqrst");
    let mut ts = Vec<Tree>::new(); ts.push(Tree::Leaf(5)); ts.push(Tree::Word("ten")); ts.push(Tree::Word("seven")); let mut top = Vec<Tree>::new(); top.push(Tree::Node(ts)); top.push(Tree::Leaf(1)); let t = Tree::Node(top); print(sum(&t));
    let mut nested = Vec<Vec<i32>>::new(); for i in 0..3 { nested.push(Vec<i32>::new()); nested[i].push(i as i32); nested[i].push(3); } print(nested[2][0] + nested[1][1]);
    let mut w = make(); w.push(w[0]); w.push(w.len); print(w[1] + w[2]); for mut x in w { x += 1; } print(w[0]);
    let all_words: [[u8]; 18] = ["", "fn", "let", "if", "else", "while", "return", "continue", "constant1", "a text that is longer than thirty-two bytes", "in", "as", "ax", "whilf", "xhile", "constant2", "donstant1", "a text that is longer than thirty-two bytez"]; for s in all_words { print(kind(s)); }
    print(cut("fnx")); print(title == "title"); print("titlf" == title); print(title != "titl"); print(words[2] == "ccc"); print(words[1] == words[1]); print(words[0] == words[2]);
    let a = [1, 2, 3]; let b = [1, 2, 3]; print(a[..] == b[..]); print(a[0..2] == b[1..3]); print(a[..] != b[0..2]);
    let s: [u8] = if a[0] == 1 { "yes" } else { "no" }; print(s); print("{}|{}|", s[1..3], words[1]);
}
"##, "0 0 0 100 128 4950 332833500 998001 3 998001 997 7 0 1024 10 0.25 last [n ] [last] 42 19 abcdefghijklmnopqrst 1 21 5 7 6 0 1 2 3 4 5 6 7 8 9 10 10 -1 -1 -1 -1 -1 -1 1 1 0 1 1 1 0 1 0 1 yes es||");
}

#[test]
fn vec_and_text_errors() {
    let d = dir("vec_and_text_errors");
    for (line, message) in [
        ("v.push(1);", "cannot assign to `v`: declare it with `let mut`"),
        ("w[0].push(1.5);", "argument of `push`: expected `i32`, found `f64`"),
        ("w.insert(1);", "a `Vec` has `.push(x)`, `.append(s)`, `.format(\"..\", ..)` and `.pop()`, no `.insert()`"),
        ("let x: Vec<i32> = Vec::new();", "a `Vec` is made by `Vec<T>::new()` or `Vec<T>::with_capacity(n)`"),
        ("let x = Vec::with_capacity(3);", "a `Vec` is made by `Vec<T>::new()` or `Vec<T>::with_capacity(n)`"),
        ("let x = Vec<i32>::with(3);", "a `Vec` is made by `Vec<T>::new()` or `Vec<T>::with_capacity(n)`"),
        ("let x: Vec<i32> = Vec<i64>::new();", "initializer of `x`: expected `Vec<i32>`, found `Vec<i64>`"),
        ("w.cap = 3;", "cannot assign to a temporary value"),
        ("let a = v.size;", "a `Vec` has `.ptr`, `.len` and `.cap`, no `size`"),
        ("let a: [i32] = v;", "initializer of `a`: expected `[i32]`, found `Vec<i32>` (`v[..]` is a slice of the elements of a `Vec`)"),
        ("if v == v {}", "Eq is not defined for `Vec<i32>` (write a function)"),
        ("if p == \"a\" {}", "this would compare addresses, not text: compare a `[u8]` (`p[0..n] == \"..\"`)"),
        ("let a = [1.5]; if a[..] == a[..] {}", "slices of `f64` cannot be compared with `==` (write a function)"),
        ("if v < v {}", "Lt is not defined for `Vec<i32>` (write a function)"),
        ("match s { \"a\" => {} }", "a `match` on `[u8]` needs an arm `_ => ..` for all other values"),
        ("match s { \"a\" => {} \"a\" => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match s { 3 => {} _ => {} }", "a pattern cannot compare a `[u8]`: give it a name, and look at it in the arm"),
    ] {
        let e = compile_error(&d, &format!("fn f(p: *u8, s: [u8], v: Vec<i32>, w: *Vec<i32>) {{ {line} }} fn main() {{}}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

#[cfg(windows)]
#[test]
fn debug_vec() {
    for (k, (line, message)) in [
        ("print(v[1]);", "index 1 is out of bounds: the length is 1"),
        ("v.pop(); v.pop(); print(v[v.len - 1]);", "index -1 is out of bounds: the length is 0"),
        ("let p = &v[0]; for i in 0..20 { v.push(i); } print(p[0]);", "index 0 of memory that was freed (it had 8 elements)"),
    ].into_iter().enumerate() {
        let code = format!("fn main() {{\n    let mut v = Vec<i64>::new(); v.push(5);\n    {line}\n}}\n");
        crash_with(&format!("debug_vec{k}"), &code, &["--debug"], 3, &format!("koto: {message}\n  at main (t.k:3)\n"));
    }
}

// `v.pop()` gives an `Option`: looked at by patterns and `?`, and as a value
#[test]
fn vec_pop() {
    let code = r##"
enum T { A(i64), B([u8]), C, D { x: f32, y: i32 } }
struct P { x: f32, y: i64, on: bool }
struct S { k: i32, stack: Vec<P>, ways: Vec<*T> }
static mut all: Vec<u8>;
fn sum(v: *Vec<i64>) -> i64 { let mut t = 0; while let Some(x) = v.pop() { if x == 2 { continue; } if x == 100 { break; } t += x; } t }
fn less(v: *Vec<i64>) -> Option<i64> { Some(v.pop()? - v.pop()?) }
fn or(v: *Vec<i64>, other: i64) -> i64 { let Some(x) = v.pop() else { return other; }; x }
fn whole(v: *Vec<i64>) -> Option<i64> { v.pop() }
inline fn top(v: *Vec<i64>) -> Option<i64> { let x = v.pop()?; v.push(x); Some(x) }
fn show(v: *Vec<T>) {
    loop {
        match v.pop() {
            Some(T::A(1..=3)) => print("small"),
            Some(T::A(n)) => print("{}", n),
            Some(T::B("ten" | "zehn")) => print("10"),
            Some(T::B(s)) => print("{}", s),
            Some(T::D { x, y: mut n }) => { n += 1; print("{} {}", x, n); }
            None => break,
            _ => print("other"),
        }
    }
    print("end {}", v.len);
}
fn grow(v: *Vec<i64>) -> i64 {      // changes the `Vec` while the element is in use
    let mut n = 0;
    while let Some(x) = v.pop() { n += 1; if x > 0 { v.push(x - 1); v.push(x - 1); v.len -= 1; } }
    n
}
fn main() {
    let mut v = Vec<i64>::new();
    print("{} {}", or(&v, -1), v.len);
    for i in 0..5 { v.push(i); }
    print("{} {}", sum(&v), v.len);
    v.push(5); v.push(100); v.push(7);
    print("{} {}", sum(&v), v.len);
    v.push(11); print(match less(&v) { Some(x) => x, None => 0 }); print(match less(&v) { Some(x) => x, None => -7 });
    v.push(3); print(match less(&v) { Some(x) => x, None => -8 }); print(v.len);
    v.push(6); v.push(8);
    if let Some(x) = top(&v) { print("{} {}", x, v.len); }
    let a = v.pop(); let b: Option<i64> = whole(&v); let mut c = v.pop();
    match a { Some(x) => print(x), None => print("-") } match b { Some(x) => print(x), None => print("-") } match c { Some(x) => print(x), None => print("-") }
    v.push(1); c = v.pop(); if let Some(mut x) = c { x += 1; } if let Some(x) = c { print(x); }
    v.push(20); v.push(30); if let Some(mut x) = v.pop() { x += 1; print(x); } print(v[0]);
    print(match v.pop() { None => 1, Some(20) => 2, Some(_) => 3 });
    v.push(40); match v.pop() { _ => print(v.len) } match v.pop() { None | Some(_) => print(v.len) } v.push(50); match v.pop() { Some(1) | None => print("no"), _ => print(v.len) }
    v.push(9); let n = 1 + match v.pop() { Some(x) => x, None => 0 } * 2; print(n);
    v.push(4); print(grow(&v)); free(v.ptr);

    let mut t = Vec<T>::new();
    t.push(T::A(2)); t.push(T::A(44)); t.push(T::B("ten")); t.push(T::B("word")); t.push(T::C); t.push(T::D { x: 0.5, y: 6 });
    show(&t);
    let mut s = S { k: 1, .. };
    let q = &s; let mut leaf = T::A(5);
    q.ways.push(&leaf); q.stack.push(P { x: 1.5, y: 2, on: true }); s.stack.push(P { x: 2.5, y: 3, on: false });
    while let Some(p) = q.stack.pop() { print("{} {} {}", p.x, p.y, p.on); }
    if let Some(T::A(mut n)) = s.ways.pop() { n = 77; }         // through the pointer: `leaf` itself
    match &leaf { T::A(n) => print(n), _ => {} }
    all.push('a'); all.push('b'); while let Some(c) = all.pop() { print(c); } print(all.len);
    let mut o = Vec<Option<i32>>::new(); o.push(None); o.push(Some(3));
    while let Some(x) = o.pop() { print(match x { Some(n) => n, None => -1 }); }
    let mut w = Vec<f32x4>::new(); w.push(f32x4(1.0, 2.0, 3.0, 4.0)); if let Some(x) = w.pop() { print(hsum(x)); }
    let mut nested = Vec<Vec<i64>>::new(); nested.push(Vec<i64>::new()); nested[0].push(12); nested[0].push(13);
    print(match nested[0].pop() { Some(x) => x, None => 0 }); if let Some(mut inner) = nested.pop() { inner.push(1); print(inner.len); } print(nested.len);
}
"##;
    let want = "-1 0\n8 0\n7 1\n6\n-7\n-8\n0\n8 2\n8\n6\n-\n2\n31\n20\n2\n0\n0\n0\n19\n5\n0.5 7\nother\nword\n10\n44\nsmall\nend 0\n2.5 3 0\n1.5 2 1\n77\n98\n97\n0\n3\n-1\n10\n13\n2\n0\n";
    let d = dir("vec_pop");
    let src = source(&d, "pop.k", code);
    for flags in [&["--verify"][..], &["--debug", "--verify"], &["--opt=none", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr), o.status.code()), (want.to_string(), String::new(), Some(0)));
        }
    }
    for (code, want) in [
        ("fn f(v: *Vec<i32>) -> i32 { v.pop() }", "must return `i32`, but its body ends with `Option<i32>`"),
        ("fn f(v: *Vec<i32>) { let x: i32 = v.pop(); }", "initializer of `x`: expected `i32`, found `Option<i32>` (get the value out with `?`, `let .. else` or `match`)"),
        ("fn f(v: *Vec<i32>) { v.pop()?; }", "`?` on `Option` needs a function that returns `Option`, this one returns nothing"),
        ("fn f(v: *Vec<i32>) { v.pop(1); }", "`pop` takes 0 argument(s), 1 given"),
        ("fn f(v: Vec<i32>) { while let Some(x) = v.pop() { } }", "cannot assign to `v`"),
        ("fn f(v: *Vec<i32>) { match v.pop() { Some(0) => {} None => {} } }", "does not handle `Some("),
        ("fn f(v: *Vec<i32>) { match v.pop() { Some(_) => {} } }", "does not handle `None`"),
        ("fn f(v: *Vec<i32>) { match v.pop() { Some(_) => {} Some(_) => {} None => {} } }", "never reached"),
        ("fn f(v: *Vec<Result<i32, i32>>) -> Option<()> { v.pop()?; None }", "nothing looks at it"),
        ("enum Option { A } fn f(v: *Vec<i32>) { v.pop(); }", "this one defines an `Option` of its own"),
    ] {
        let e = compile_error(&d, &format!("{code}\nfn main() {{}}"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// memory may hold a number that no variant has (zeroed memory: if none is 0)
#[cfg(windows)]
#[test]
fn debug_match() {
    crash_with("debug_match", "\
enum K { X = 1, Y }
fn f(p: *K) -> i32 {
    match p { K::X => 1, K::Y => 2 }
}
fn main() {
    f(alloc::<K>(1));
}
", &["--debug"], 3, "koto: this `match` got an enum that is no variant: its number is 0\n  at f (t.k:3)\n  at main (t.k:6)\n");
}

// names in patterns joined by `|`
#[test]
fn names_in_joined_patterns() {
    numbers("names_in_joined_patterns", r##"
enum T { Ptr(*T), Slice(*T), Arr(*T, i64), Leaf(i64) }
enum E { A(i32), B(f32, i32), C { y: i64, x: i32 }, D(i32, f32), N(*E), Z }
enum W { P(E, i64), Q(i64, E), R([u8]), S { n: i64, t: [u8] } }
fn depth(t: *T) -> i64 { match t { T::Ptr(x) | T::Slice(x) | T::Arr(x, _) => 1 + depth(x), T::Leaf(n) => n } }
fn x(e: E) -> i32 { match e { E::A(x) | E::B(_, x) | E::C { x, .. } | E::D(x, _) => x, E::N(E::A(x) | E::B(_, x)) => x * 100, _ => -1 } }
fn xp(e: *E) -> i32 { match e { E::A(x) | E::B(_, x) | E::C { x, .. } | E::D(x, _) => x, E::N(E::A(x) | E::B(_, x)) => x * 100, _ => -1 } }
fn bump(e: *E) { match e { E::A(mut x) | E::B(_, mut x) | E::C { mut x, .. } | E::N(E::A(mut x) | E::B(_, mut x)) => x += 1, _ => {} } }
fn w(v: W) -> i64 { match v { W::P(E::A(a) | E::B(_, a), n) | W::Q(n, E::A(a) | E::B(_, a)) => (a as i64) * 1000 + n, W::R(s) | W::S { t: s, .. } => s.len, _ => 0 } }
fn le(e: E) -> i32 { let E::A(x) | E::B(_, x) = e else { return -7; }; x + 1 }
fn il(e: E) -> i32 { if let E::B(_, x) | E::A(x) = e { x } else { 0 } }
fn tmp(e: E) -> E { e }
fn own(e: E) -> i32 { match tmp(e) { E::A(mut x) | E::B(_, mut x) => { x += 5; x } _ => 0 } }
fn mix(e: E) -> i32 { match tmp(e) { E::A(mut x) | E::N(E::A(mut x)) => { x += 5; x } _ => 0 } }
fn both<T>(r: Result<T, T>) -> T { match r { Ok(x) | Err(x) => x } }
fn addr(e: E) -> i32 { match e { E::A(x) | E::B(_, x) => { let p = &x; p[0] } _ => 0 } }
enum P { L(f32x4), M(i32, f32x4), O([i64; 3], *P), Q { at: *P, of: [i64; 3] } }
fn lane(p: P) -> f32 { match p { P::L(v) | P::M(_, v) | P::O(_, P::L(v)) => v.z, P::O(a, _) | P::Q { of: a, .. } => a[1] as f32, _ => 0.0 } }
fn pop(v: *Vec<E>) -> i32 { let mut t = 0; while let Some(E::A(x) | E::B(_, x)) = v.pop() { t = t * 10 + x; } t }
fn first(k: K, m: K) -> i64 { match J::P(k, m) { J::P(a, K::X) | J::P(K::X, a) => a as i64, J::P(a, _) => 10 + (a as i64) } }
enum K { X, Y, Z }
enum J { P(K, K) }
fn i(n: i32) -> i32 { n }
fn main() {
    let mut l = T::Leaf(5); let mut a = T::Arr(&l, 2); let mut s = T::Slice(&a); let p = T::Ptr(&s);
    print(depth(&p));
    let mut inner = E::B(1.0, 9);
    let mut all = [E::A(1), E::B(0.5, 2), E::C { y: 7, x: 3 }, E::D(4, 1.0), E::N(&inner), E::Z];
    for mut e in all { print("{} {} {} {} {} {} {}", x(e), xp(&e), le(e), il(e), own(e), mix(e), addr(e)); bump(&e); print(xp(&e)); }
    inner = E::A(3); print(mix(E::N(&inner))); print(inner);
    print("{} {} {} {}", w(W::P(E::A(1), 2)), w(W::P(E::B(0.0, 3), 4)), w(W::Q(5, E::A(6))), w(W::Q(7, E::B(0.0, 8))));
    print("{} {} {}", w(W::R("abc")), w(W::S { n: 1, t: "hello" }), w(W::P(E::Z, 1)));
    let r: Result<i32, i32> = Err(4); print(both(r)); let q: Result<[u8], [u8]> = Ok("yes"); print(both(q));
    let o = Some(3); let z = match o { Some(k) => i(k), None => 0 }; print(z);
    let l = P::L(f32x4(1.0, 2.0, 3.0, 4.0));
    print("{} {} {} {}", lane(l), lane(P::M(1, splat(7.0))), lane(P::O([1, 2, 3], &l)), lane(P::Q { at: &l, of: [4, 5, 6] }));
    let other = P::M(1, splat(7.0)); print(lane(P::O([1, 2, 3], &other)));
    let mut v = Vec<E>::new(); v.push(E::A(9)); v.push(E::Z); v.push(E::A(1)); v.push(E::B(0.5, 2)); print("{} {}", pop(&v), v.len); free(v.ptr);
    print("{} {} {} {}", first(K::Y, K::X), first(K::X, K::Z), first(K::Y, K::Z), first(K::X, K::X));
    let n = Some(7); let u: u8 = match n { Some(k) => k, None => 0 }; print(u);
    let w: Result<i64, i64> = Ok(1); match w { Ok(q) | Err(q) => { let q = q + 1; print(q); } }
}
"##, "8 1 1 2 1 6 6 1 2 2 2 3 2 7 0 2 3 3 3 -7 0 0 0 0 4 4 4 -7 0 0 0 0 4 900 900 -7 0 0 0 0 1000 -1 -1 -7 0 0 0 0 -1 8 A(..) 1002 3004 6005 8007 3 5 0 4 yes 3 3 7 3 5 2 21 1 1 2 11 0 7 2");
}

#[test]
fn match_errors() {
    let d = dir("match_errors");
    for (line, message) in [
        ("match e { E::A(x) => {} }", "this `match` does not handle `E::B`, `E::C` (`_ => ..` takes all others)"),
        ("match k { K::X => {}, K::Y => {} }", "this `match` does not handle `K::Z` (`_ => ..` takes all others)"),
        ("match e { E::Q => {}, _ => {} }", "enum `E` has no variant `Q`"),
        ("match k { K::X => 1, _ => true };", "the arms of this `match` differ: `i64` vs `bool`"),
        ("match n { 1 => {} }", "a `match` on `i32` needs an arm `_ => ..` for all other values"),
        ("match k { K::X | K::X => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match n { 1..5 => {} 4 => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match k { _ => {} K::X => {} }", "never reached: the patterns above take all of its values"),
        ("match e { E::A => {} _ => {} }", "write `E::A(..)`: the variant has values"),
        ("match e { E::A(x, y) => {} _ => {} }", "`E::A` has 1 value(s), 2 named (`..` leaves out the last ones)"),
        ("match e { E::C { x } => {} _ => {} }", "field `y` of `E::C` is not in the pattern (`..` leaves out the others)"),
        ("match e { E::C { z, .. } => {} _ => {} }", "`E::C` has no field `z`"),
        ("match e { E::A(mut x) => {} _ => {} }", "`x` cannot be `mut`: declare `e` with `let mut`"),
        ("match e { E::A(x) | E::B(_, x) => {} _ => {} }", "a name has one type in patterns joined by `|`: `x` is `i32`, and here `i64`"),
        ("match e { E::A(x) | E::B(..) => {} _ => {} }", "patterns joined by `|` name the same values: `x` is missing in this one"),
        ("match e { E::A(_) | E::C { x, .. } => {} _ => {} }", "patterns joined by `|` name the same values: `x` is missing in this one"),
        ("match e { E::A(x) | E::C { x, y } => {} _ => {} }", "patterns joined by `|` name the same values: `y` is missing in this one"),
        ("match e { E::A(x) | E::C { mut x, .. } => {} _ => {} }", "`x` is `mut` in only some of the patterns joined by `|`"),
        ("match e { E::A(mut x) | E::C { mut x, .. } => {} _ => {} }", "`x` cannot be `mut`: declare `e` with `let mut`"),
        ("let E::A(mut x) | E::C { mut x, .. } = e else { return; };", "no `mut` in the pattern of a `let .. else`: `x` is a copy, so write `let mut x = x;` after it"),
        ("match e { E::A(x) | E::A(x) => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match e { E::A(x | x) => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match e { E::B(_ | _, _) => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match t { T::E(E::A(x) | E::C { x, .. }) | T::P(..) => {} _ => {} }", "patterns joined by `|` name the same values: `x` is missing in this one"),
        ("match e { E::A(3) => {} E::B(..) | E::C { .. } => {} }", "this `match` does not handle `E::A(0)` (`_ => ..` takes all others)"),
        ("match e { E::A(1.5) => {} _ => {} }", "pattern: expected `i32`, found `f64`"),
        ("match e { E::B(1.5, _) => {} _ => {} }", "a pattern cannot compare a `f32`: give it a name, and look at it in the arm"),
        ("match e { E::C { x: 1, y: 2 } => {} E::C { x: 1, .. } => {} _ => {} E::C { x: 2, .. } => {} }", "never reached: the patterns above take all of its values"),
        ("match e { E::C { x: 1 | 2, .. } => {} E::C { x: 3 | 2, .. } => {} _ => {} }", "never reached: the patterns above take all of its values"),
        ("match e { E::B(x, x) => {} _ => {} }", "`x` is there twice in this pattern"),
        ("match t { T::P(K::X, _) | T::P(_, K::X) | T::E(_) => {} }", "this `match` does not handle `T::P(K::Y | K::Z, K::Y)`, `T::P(K::Y | K::Z, K::Z)` (`_ => ..` takes all others)"),
        ("match t { T::P(..) | T::E(E::A(_) | E::B(..)) => {} }", "this `match` does not handle `T::E(E::C)` (`_ => ..` takes all others)"),
        ("match t { T::P(..) | T::E(E::A(_) | E::B(..) | E::C { y: 0, .. }) => {} }", "this `match` does not handle `T::E(E::C { y: -1, .. })` (`_ => ..` takes all others)"),
        ("match t { T::P(E::A(_), _) => {} _ => {} }", "pattern: expected `K`, found `E`"),
        ("match t { T::P(a, K::X | a) => {} _ => {} }", "`a` is there twice in this pattern"),
        ("match t { T::P(a, K::X) | T::P(K::X, a) => {} }", "this `match` does not handle `T::E`, `T::P(K::Y, K::Y | K::Z)`, `T::P(K::Z, K::Y | K::Z)` (`_ => ..` takes all others)"),
        ("match n { 'ab' => {} _ => {} }", "a character literal is one character and a `'` (a string is written \"..\")"),
        ("let a = '';", "a character literal has one character"),
        ("let a = ''';", "write `'\\''` for the character `'`"),
        ("let a = 'あ';", "a character literal is one byte, and this character has more in UTF-8: write it in a string"),
        ("let a = '\\q';", "unknown escape `\\q`"),
        ("let a: i64 = b['a'];", "initializer of `a`: expected `i64`, found `u8`"),
        ("let a = 'a'; let c: i64 = a;", "initializer of `c`: expected `i64`, found `u8`"),
        ("match n { m => {} }", "`m` is not a constant (`_` takes every other value)"),
        ("match n { 5..5 => {} _ => {} }", "this range is empty"),
        ("match n { 1 if n > 2 => {} _ => {} }", "a pattern has no condition: write an `if` in the arm"),
        ("match n { K::X => {} _ => {} }", "pattern: expected `i32`, found `K`"),
        ("match k { E::A(_) => {} _ => {} }", "pattern: expected `K`, found `E`"),
        ("match 1.5 { 1.5 => {} _ => {} }", "`match` works on enums, integers, `bool` and text (`[u8]`), found `f64`"),
        ("let a = E::A(1.5);", "value of `E::A`: expected `i32`, found `f64`"),
        ("let a = E::A;", "write `E::A(..)`: the variant has values"),
        ("let a = E::A(1, 2);", "`E::A` has 1 value(s), 2 given"),
        ("let a = E::C { x: 1 };", "missing field `y` in `E::C` (end the literal with `..` to make the other fields zero)"),
        ("let a = Q::X;", "unknown enum `Q`"),
        ("if e < e {}", "Lt is not defined for `E`, which has values (use `match`)"),
        ("if k < k {}", "Lt is not defined for `K`"),
        ("print(\"{:x}\", k);", "cannot print `K` in hexadecimal"),
        ("print(\"{:c}\", k);", "cannot print `K` as a character (`{:c}` takes a `u8`)"),
        ("print(\"{:.2}\", e);", "cannot print `E` with a number of decimals (`.N`)"),
        ("print(e.x);", "`E` is an enum: get at its values with `match`"),
        ("let a: i32 = k;", "initializer of `a`: expected `i32`, found `K`"),
        ("let a = 1 as K;", "cannot cast `i64` to `K`"),
        ("let a = K::X as f32;", "cannot cast `K` to `f32`"),
    ] {
        let e = compile_error(&d, &format!("enum E {{ A(i32), B(f32, i64), C {{ x: i32, y: i32 }} }} enum K {{ X, Y, Z }} enum T {{ P(K, K), E(*E) }} fn f(e: E, k: K, n: i32, t: T, b: *u8) {{ {line} }} fn main() {{}}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

#[test]
fn enum_errors() {
    let d = dir("enum_errors");
    for (line, message) in [
        ("enum R { A(R) }", "enum `R` contains itself by value (use a pointer)"),
        ("enum R { A(S) } struct S { r: R }", "struct `S` contains itself by value (use a pointer)"),
        ("enum R { A, A }", "variant `A` defined twice"),
        ("enum R { A = 1, B = 1 }", "`A` and `B` have the same number, 1"),
        ("enum R: u8 { A = 255, B }", "the number of `B` does not fit in `u8`"),
        ("enum R {}", "enum `R` has no variants"),
        ("enum R: f32 { A }", "the tag of an enum is an integer, found `f32`"),
        ("enum R { A = n }", "the number of a variant is an integer literal"),
        ("struct R {} enum R { A }", "type `R` defined twice"),
        ("enum R { X { a: i32, a: i32 } }", "field `a` defined twice"),
        ("enum R { A(i32) } const c: R = R::A(1);", "a constant is a number, a `bool` or an enum without values (use a `static` for anything else)"),
        ("enum R { A(i32), B } extern fn abs(r: R) -> i32;", "extern fn `abs`: `R` cannot cross the C calling convention (numbers, pointers and structs only)"),
    ] {
        let e = compile_error(&d, &format!("{line} fn main() {{}}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

#[test]
fn count_names() {
    expected_output("count_names.k", &[]);
    expected_output("count_names.k", &["--debug", "--verify"]);
}

// `args()`: what follows `--` in a JIT run, the arguments of an exe
#[cfg(windows)]
#[test]
fn arguments() {
    let d = dir("arguments");
    let src = source(&d, "t.k", "fn main() { let a = args(); print(\"{}\", a.len); for s in a { print(\"[{}] {}\", s, s.len); }\n if a.len > 1 { print(\"{}\", args()[1].ptr); } }");
    let exe = build(&src, &d, &[]);
    let run = |args: &str, want: &str| {
        use std::os::windows::process::CommandExt;
        let mut jit = command(Path::new(KOTO));
        jit.arg(&src).arg("--debug").raw_arg(format!("-- {args}"));
        for mut c in [jit, { let mut c = command(&exe); c.raw_arg(args); c }] {
            let o = output(&mut c);
            assert_eq!(text(&o.stdout), want, "{args}\n{}", text(&o.stderr));
        }
    };
    run("", "0\n");
    run("a  --time \"b c\" \"\"", "4\n[a] 1\n[--time] 6\n[b c] 3\n[] 0\n--time\n");
    // backslashes are special only before a quote
    run(r#"C:\x\ "C:\p q\\" \"r\" "s""t" -- "#, "5\n[C:\\x\\] 5\n[C:\\p q\\] 7\n[\"r\"] 3\n[s\"t] 3\n[--] 2\nC:\\p q\\\n");
    run("日本 😀", "2\n[日本] 6\n[😀] 4\n😀\n");
    // without `--` there are none; only a run has them
    assert_eq!(text(&output(command(Path::new(KOTO)).arg(&src)).stdout), "0\n");
    assert_eq!(output(command(Path::new(KOTO)).arg("build").arg(&src).args(["--", "a"])).status.code(), Some(2));
    let e = compile_error(&d, "fn main() { args(1); }");
    assert!(e.trim_end().ends_with("error: `args` takes 0 argument(s), 1 given"), "{e}");
}

// functions in other files, which use files themselves: each is read once, and crash
// reports name the file and line of every function, also of an `inline fn`
#[test]
fn functions_of_used_files() {
    let d = dir("used_files");
    std::fs::create_dir_all(d.join("lib")).unwrap();
    source(&d.join("lib"), "deep.k", "use \"../base.k\";\nuse \"../t.k\";\ninline fn read(p: *i32) -> i32 { TWO *\n    p[0] }\nfn deep(p: *i32) -> i32 { read(p) + 1 }");
    source(&d, "base.k", "const TWO: i32 = 2;\nstatic mut calls: i32;\n\n\nfn called() { calls += 1; }\nfn at(s: [i32], i: i64) -> i32 { s[i] }\n");
    let other = if cfg!(windows) { "LIB" } else { "lib" }; // the same file, however it is written
    let main = |last: &str| format!("use \"lib/deep.k\"; use \"{other}/../base.k\";\nfn main() {{\n    let a = [20i32, 21];\n    called(); called(); print(calls); print(deep(&a[0]));\n    {last}\n}}\n");
    let src = source(&d, "t.k", &main("print(at(a[..], 1));"));
    for flags in [&[][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stdout), "2\n41\n21\n", "{}", text(&o.stderr));
        }
    }
    let report = |last: &str, flags: &[&str], want: &[&str]| {
        let src = source(&d, "t.k", &main(last));
        for o in crashes(&src, &d, flags) {
            let e = text(&o.stderr).replace('/', "\\").replace(&(d.display().to_string().replace('/', "\\") + "\\"), "");
            assert_eq!(e.lines().skip(1).collect::<Vec<_>>(), want, "{e}");
        }
    };
    report("print(deep(null));", &[], &["  at read (lib\\deep.k:4, inline in deep)", "  at main (t.k:5)"]);
    report("print(at(a[..], 2));", &["--debug"], &["  at at (lib\\..\\base.k:6)", "  at main (t.k:5)"]);
}

// each file has names of its own
#[test]
fn names_of_files() {
    let d = dir("names_of_files");
    source(&d, "a.k", r#"use "c.k";
const N: i64 = 100;
const LIMIT = 7;
static mut count: i64 = 5;
struct Item { a: i32 }
enum Kind { One, Two(i64) }
fn release(x: i64) -> i64 { helper(x) + N }
fn helper(x: i64) -> i64 { deep(x) * 2 }
fn min(a: i64, b: i64) -> i64 { 1000 }
fn uses_min() -> i64 { min(1, 2) }
fn item(x: i32) -> Item { Item { a: x } }
fn kind(k: Kind) -> i64 { match k { Kind::One => 1, Kind::Two(n) => n } }
fn only_a() -> i64 { count += 1; count }
fn both() -> i64 { 1 }
fn times(x: i64) -> i64 { x * 3 }
"#);
    source(&d, "b.k", r#"struct Item { b: f64 }
fn helper(x: i64) -> i64 { x - 1 }
fn both() -> i64 { 2 }
fn b(x: i64) -> i64 { helper(x) + min(x, 3) + both() }
"#);
    source(&d, "c.k", r#"fn deep(x: i64) -> i64 { x + 1 }
const HIDDEN: i64 = 9;
fn both() -> i64 { 3 }
"#);
    let src = source(&d, "t.k", r#"use "a.k";
use "b.k";
enum Kind { X, Y }
fn release(x: i64) -> i64 { x + 1 }
fn pick(o: Option<i64>) -> i64 { match o { Some(HIDDEN) => HIDDEN, None => 0 } }
fn at(v: [i64; 3]) -> i64 { let mut HIDDEN = 0; HIDDEN += 1; let v = v; v[HIDDEN] }
fn times(x: i64) -> i64 { x * 5 }
fn main() {
    print(release(1)); print(min(1, 2)); print(uses_min()); print(b(10)); print(only_a());
    let x = item(4); print(x.a);
    let k = Kind::Y; print(match k { Kind::X => 1, Kind::Y => 2 });
    print(pick(Some(42))); print(at([1, 20, 3]));
    let times = times(2); print(times); print(times(times));
    print(LIMIT + N);
}
"#);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("2\n1000\n1000\n14\n6\n4\n2\n42\n20\n10\n50\n107\n".into(), String::new()));
        }
    }
    // one name that several files have: that of the program stays as it is
    let o = output(command(Path::new(KOTO)).arg("build").arg(&src).arg("-o").arg(d.join("asm.exe")).arg("--asm"));
    let all = text(&o.stdout);
    let names: Vec<&str> = all.lines().filter_map(|l| l.strip_prefix("; ---- ")?.split_once(" (machine code")).map(|x| x.0).collect();
    assert_eq!(names, ["a::min", "uses_min", "item", "only_a", "b::helper", "b::both", "b", "release", "pick", "at", "times", "main"]);
    for (code, want) in [
        ("print(both());", "a.k and in "),
        ("let x: Item = 0;", "`Item` is in "),
        ("print(deep(1));", "c.k, which this file does not `use`"),
        ("print(HIDDEN);", "c.k, which this file does not `use`"),
        ("print(nothing());", "unknown function `nothing`"),
    ] {
        let e = compile_error(&d, &format!("use \"a.k\";\nuse \"b.k\";\nfn main() {{ {code} }}"));
        assert!(e.contains(want) && e.contains("error.k:3:"), "{code}: {e}");
    }
    // a used file does not see the names of the program
    source(&d, "back.k", "fn back() -> i64 { mine() }");
    let e = compile_error(&d, "use \"back.k\";\nfn mine() -> i64 { 1 }\nfn main() { print(back()); }");
    assert!(e.contains("back.k:1:20: error: `mine` is in ") && e.contains("which this file does not `use`"), "{e}");
}

// `use .. as`: `file::name` wherever a name can be
#[test]
fn files_with_names() {
    let d = dir("files_with_names");
    source(&d, "shapes.k", r#"
struct Point { x: i64, y: i64 }
struct Pair<T> { a: T, b: T }
enum Shape<T> { Dot(T), Line { from: T, to: T }, Nothing }
type Number = i64;
const SIZE: i64 = 3;
const PLUS = '+';
static mut calls: i64 = 0;
static table: [i64; 3] = [5, 6, 7];
extern fn twice(x: i64) -> i64 { x * 2 }
extern fn labs(x: i32) -> i32;
fn count(x: i64) -> i64 { calls += 1; x + 100 }
fn swap<T>(p: Pair<T>) -> Pair<T> { Pair { a: p.b, b: p.a } }
fn min(a: i64, b: i64) -> i64 { -1 }
inline fn less<T>(a: T, b: T) -> bool { a < b }
fn best<T>(a: T, b: T, first: fn(T, T) -> bool) -> T { if first(a, b) { a } else { b } }
"#);
    let src = source(&d, "t.k", r#"
use "shapes.k" as s;
struct Point { p: s::Point, more: [s::Number; s::SIZE] }
enum Shape { Mine(s::Shape<i64>) }
const TWO: s::Number = s::SIZE - 1;
static f: fn(i64) -> i64 = s::twice;
fn count(x: i64) -> i64 { x + 1 }
fn less(a: i64, b: i64) -> bool { a > b }
fn sign(c: u8) -> i64 { match c { s::PLUS => 1, '-' => 2, _ => 3 } }
fn size(o: Option<i64>) -> i64 { match o { Some(n) => if n == s::SIZE { 1 } else { n }, None => 0 } }
fn length(x: *Shape) -> i64 {
    match x {
        Shape::Mine(s::Shape::Dot(_)) => 0,
        Shape::Mine(s::Shape::Line { from, to }) => to - from,
        Shape::Mine(s::Shape::Nothing) => -1,
    }
}
fn main() {
    let p = Point { p: s::Point { x: 1, y: 2 }, more: [1, 2, 3] };
    print("{} {} {}", p.p.y, p.more[s::SIZE - 1], TWO);
    print("{} {} {} {}", sign('+'), sign('-'), size(Some(3)), size(Some(8)));
    let x = Shape::Mine(s::Shape::Line { from: 3, to: 9 }); print(length(&x));
    let y = Shape::Mine(s::Shape::Nothing); print(length(&y));
    let q = s::swap::<i64>(s::Pair { a: 1, b: 2 }); print("{} {}", q.a, q.b);
    let count = s::count(count(1)); print(count); print(s::count(count)); print(count(count));
    s::calls += 10; print(s::calls); print(s::table[1]);
    print("{} {} {}", f(4), s::labs(-5), min(3, 4) + s::min(3, 4));
    print("{} {}", s::best(3, 4, less), s::best(3, 4, s::less));
    let s = 7; print(s + s::SIZE); print(s as s::Number < 8); print(size_of::<s::Pair<i32>>());
    let v = alloc::<s::Pair<u8>>(2); v[1].b = 9; print(v[1].b); let w = v as *s::Pair<u8>; print(w[1].b); free(v);
}
"#);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("2 3 2\n1 2 1 8\n6\n-1\n2 1\n102\n202\n103\n12\n6\n8 5 2\n4 3\n10\n1\n8\n9\n9\n".into(), String::new()));
        }
    }
    for (code, want) in [
        ("fn main() { count(1); }", "error.k:2:13: error: unknown name `count`: write `s::count`"),
        ("fn main() { s::nothing(1); }", "error.k:2:13: error: there is no function, constant or static `nothing` in "),
        ("fn f(x: s::Nothing) {} fn main() {}", "there is no type `Nothing` in "),
        ("fn s::f() {} fn main() {}", "expected a name without a file, found `s::f`"),
        ("fn main() { let s::x = 1; }", "expected a name without a file, found `s::x`"),
        ("fn f(o: Option<i64>) { match o { Some(s::count) => {}, _ => {} } } fn main() {}", "`s::count` cannot be the name of a new variable"),
        ("fn f(o: Option<i64>) { match o { Some(s::SIZE) => {}, _ => {} } } fn main() {}", "`s::SIZE` is a constant, but a name in here is a new variable"),
        ("struct s { x: i32 } fn main() {}", "`s` is also the name of a file here"),
        ("use \"t.k\" as s; fn main() {}", "two files are called `s` here"),
        ("use \"t.k\" as min; fn main() {}", "`min` is there in every program"),
    ] {
        let e = compile_error(&d, &format!("use \"shapes.k\" as s;\n{code}"));
        assert!(e.contains(want), "{code}: {e}");
    }
    // a file can be used both ways, and by itself
    numbers("own_name", "use \"t.k\" as me; fn f() -> i64 { 4 } fn main() { let f = 1; print(f + me::f()); }", "5");
    if cfg!(not(windows)) {
        return;
    }
    // headers too
    source(&d, "test.h", "#include <stdlib.h>\n#define LIMIT 12\n");
    let src = source(&d, "bound.k", "use \"decls.k\" as c from \"test.h\";\nfn labs(x: i32) -> i32 { c::labs(x) + c::LIMIT }\nfn main() { print(labs(-3)); let atoi = c::atoi(\"5\"); print(match atoi { c::RAND_MAX => 0, _ => atoi }); }\n");
    let o = output(command(Path::new(KOTO)).arg("bind").arg(&src));
    assert!(o.status.success(), "{}", text(&o.stderr));
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "15\n5\n", "{}", text(&o.stderr));
    }
}

// `koto bind` also declares what the functions of used files need
#[cfg(windows)]
#[test]
fn bind_for_used_files() {
    let d = dir("bind_used");
    source(&d, "test.h", "#include <stdlib.h>\n");
    source(&d, "lib.k", "use \"decls.k\" from \"test.h\";\nfn size(x: i32) -> i32 { labs(x) }\n");
    let src = source(&d, "t.k", "use \"decls.k\" from \"test.h\";\nuse \"lib.k\";\nfn main() { print(size(-3) + abs_of(-4)); }\nfn abs_of(x: i32) -> i32 { atoi(\"4\") }\n");
    let o = output(command(Path::new(KOTO)).arg("bind").arg(&src));
    assert!(o.status.success(), "{}", text(&o.stderr));
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "7\n", "{}", text(&o.stderr));
    }
}

#[test]
fn option() {
    expected_output("option.k", &[]);
    expected_output("option.k", &["--debug", "--verify"]);
}

// the names of a `let .. else` are copies: in a `match`, `mut` is the place itself
#[test]
fn no_mut_in_let_else() {
    let d = dir("no_mut_in_let_else");
    for (pattern, at) in [("Some(E::P(mut n, _))", 15), ("Some(E::S { mut n })", 17), ("Some(E::S { n: mut n })", 17)] {
        let e = compile_error(&d, &format!("enum E {{ P(i64, i64), S {{ n: i64 }} }}\nfn f(o: Option<E>) {{\nlet {pattern} = o else {{ return; }}; n = 1; }}\nfn main() {{ f(None); }}"));
        assert!(e.contains(&format!("error.k:3:{at}: error: no `mut` in the pattern of a `let .. else`: `n` is a copy, so write `let mut n = n;` after it")), "{pattern}: {e}");
    }
    let src = source(&d, "t.k", "fn main() { let o = Some(0); let Some(n) = o else { return; }; let mut n = n; let x = 5i32; n += x; print(n); print(size_of::<i32>()); }");
    assert_eq!(text(&run(&src, &[]).stdout), "5\n4\n");
}

// a name inside a pattern is a new variable, so it cannot be that of a constant; outside, a
// constant is compared as before
#[test]
fn constants_in_patterns() {
    let d = dir("constants_in_patterns");
    let own = "const LIMIT = 7;\nenum E { P { w: i64 }, Q(Option<i64>) }\n";
    source(&d, "limits.k", own);
    for head in [own, "use \"limits.k\";\n\n"] {
        for code in [
            "match o { Some(LIMIT) => {} _ => {} }",
            "match o { Some(LIMIT | 3) => {} _ => {} }",
            "match o { Some(mut LIMIT) => {} _ => {} }",
            "if let Some(LIMIT) = o { }",
            "while let Some(LIMIT) = o { }",
            "let Some(LIMIT) = o else { return; };",
            "let LIMIT = 3; match o { Some(LIMIT) => {} _ => {} }",
            "match E::Q(o) { E::Q(Some(LIMIT)) => {} _ => {} }",
            "match E::Q(o) { E::P { w: LIMIT } => {} _ => {} }",
        ] {
            let e = compile_error(&d, &format!("{head}fn main() {{ let o = Some(1i64);\n{code}\n}}"));
            assert!(e.contains("error.k:4:") && e.contains("`LIMIT` is a constant, but a name in here is a new variable: write another name, and compare it in the arm (`if x == LIMIT { .. }`)"), "{code}: {e}");
        }
        let src = source(&d, "t.k", &format!("{head}fn f(o: Option<i64>) -> i64 {{ match o {{ Some(x) => if x == LIMIT {{ 1 }} else {{ x }}, None => 0 }} }}
fn g(n: i64) -> i64 {{ match n {{ LIMIT => 1, LIMIT..=9 => 2, _ => 3 }} }}
fn main() {{ print(\"{{}} {{}} {{}} {{}} {{}} {{}}\", f(Some(7)), f(Some(8)), f(None), g(7), g(8), g(10)); }}"));
        assert_eq!(text(&run(&src, &[]).stdout), "1 8 0 1 2 3\n");
    }
}

// types for the parameters of enums: from the context, from the values, inside each other, by
// value and through pointers; `let .. else` with places, pointers, constants and `mut`
#[test]
fn enums_with_types() {
    let code = r#"
enum Result<T, E> { Ok(T), Err(E) }
enum Plain { P(i32), Q }
type Found = Option<i64>;
type DW = u32;
struct S { o: Option<*S>, v: Vec<Option<[u8]>>, n: i32 }
struct Pt { x: f32, y: f32 }
static mut table: [Option<i32>; 4];
static fixed: Result<i32, [u8]> = Result::Err("bad");
static some: Option<Pt> = Some(Pt { x: 1.5, y: 2.5 });
inline fn half(n: i64) -> Option<i64> { if n % 2 != 0 { return None; } Some(n / 2) }
fn quarter(n: i64) -> Option<i64> { let Some(h) = half(n) else { return None; }; half(h) }
fn find(p: *S, n: i32) -> Option<*S> {
    let mut at = p;
    loop {
        if at.n == n { return Some(at); }
        let Some(next) = at.o else { return None; };
        at = next;
    }
}
fn cmp(a: i64, b: u32) -> bool { a as DW < b && a as u32 < b }
fn shifted(p: *Option<i64>) -> i64 { let Some(x) = (p as *Option<i64>)[1] else { return -1; }; x }
fn cast2(p: *void) -> i64 { let q = p as *Option<Option<i64>>; match q { Some(Some(x)) => x, Some(None) => -1, None => -2 } }
fn key(p: Plain) -> i32 { let Plain::P(k) = p else { return 0; }; k }
fn text(s: [u8]) -> bool { let Some("yes") = Some(s) else { return false; }; true }
fn ptr(p: *Option<i64>) { match p { Some(mut n) => n += 1, None => {} } let Some(n) = p else { return; }; let mut n = n; n += 100; }
fn addr(o: Option<Pt>) -> f32 { let Some(q) = o else { return 0.0; }; let mut q = q; let r = &q; r.x += 1.0; q.x + q.y }
fn vecs() -> Option<f32x4> { Some(f32x4(1.0, 2.0, 3.0, 4.0)) }
fn main() {
    match quarter(12) { Some(n) => print(n), None => print("none") }
    match quarter(6) { Some(n) => print(n), None => print("none") }
    let mut a = S { n: 1, .. }; let mut b = S { n: 2, .. };
    a.o = Some(&b);
    a.v.push(Some("abc")); a.v.push(None);
    for x in a.v { match x { Some(t) => print("{}", t), None => print("-") } }
    let Some(f) = find(&a, 2) else { return; };
    print(f.n);
    print(match find(&a, 3) { None => 1, Some(_) => 2 });
    print("{} {}", cmp(3, 4), cmp(5, 4));
    let mut two = [Some(1), Some(77)];
    print(shifted(&two[0]));
    let c = true;
    let i = if c { None } else { Some(2i32) };
    let j = if c { Some(two[1]) } else { None };
    print(match i { Some(n) => n, None => -9 });
    print(cast2(&j));
    let k: Option<Option<i64>> = Some(None); print(cast2(&k));
    let f2: Found = Found::Some(4); let Found::Some(q) = f2 else { return; }; print(q);
    print("{} {}", key(Plain::P(5)), key(Plain::Q));
    print("{} {}", text("yes"), text("no"));
    ptr(&two[0]); print(match two[0] { Some(n) => n, _ => 0 });
    print(addr(some));
    let Result::Err(m) = fixed else { return; }; print("{}", m);
    print(match table[2] { None => "zero", Some(_) => "?" });
    table[2] = Some(3); print(match table[2] { None => "zero", Some(_) => "set" });
    let Some(v) = vecs() else { return; }; print(v.w);
    let r: Result<i64, [u8]> = if c { Result::Ok(1) } else { Result::Err("x") };
    print(match r { Result::Ok(n) => n, Result::Err(e) => e.len });
    let Some(w) = Some(half(10)) else { return; }; print(match w { Some(n) => n, None => 0 });
    let Some(z): Option<u8> = None else { print("no"); return; };
}
"#;
    let want = "3\nnone\nabc\n-\n2\n1\n1 0\n77\n-9\n77\n-1\n4\n5 0\n1 0\n2\n5\nbad\nzero\nset\n4\n1\n5\nno\n";
    let d = dir("enums_with_types");
    let src = source(&d, "types.k", code);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), (want.to_string(), String::new()));
        }
    }
}

#[test]
fn option_errors() {
    let d = dir("option_errors");
    let known = "is not known here: write it, as in `let x:";
    for (line, want) in [
        ("let a = None;", known),
        ("let a = R::Ok(1);", known),
        ("let a: Option = None;", "write the types: `Option<T>`"),
        ("let a: Option<i32, i32> = None;", "`Option<T>` takes 1 type(s), 2 given"),
        ("let a: P<i32> = P::B;", "`P` is not a type with types as parameters"),
        ("let a: Option<i64> = Some(1u8);", "value of `Some`: expected `i64`, found `u8`"),
        ("let a: Option<i64> = o;", "expected `Option<i64>`, found `Option<i32>`"),
        ("let a = Some(1, 2);", "`Some` has 1 value(s), 2 given"),
        ("let a = o < None;", "Lt is not defined for `Option<i32>`, which has values (use `match`)"),
        ("let Some = 3;", "a `let` with a pattern needs an `else`"),
        ("let Some(a) = o;", "a `let` with a pattern needs an `else`"),
        ("let Some(a) = o else { g(); };", "this `else` must leave"),
        ("let Some(a) = o else { return a as i64; };", "unknown variable `a`"),
        ("let Some(a) = o else { return 1; }; a = 2;", "cannot assign to `a`: declare it with `let mut`"),
        ("let Some(a) = p else { return 1; };", "pattern: expected `P`, found `Option<T>`"),
        ("let P::A(a) = o else { return 1; };", "pattern: expected `Option<i32>`, found `P`"),
        ("let Some(a) = if x > 1 { o } else { o } else { return 1; };", "in parentheses"),
        ("let mut Some(a) = o else { return 1; };", "`Some` is a variant of `Option` and cannot be a name"),
        ("match o { None => {} }", "does not handle `Some`"),
        ("return Some(1);", "expected `i64`, found `Option<i64>`"),
    ] {
        let e = compile_error(&d, &format!("enum R<T, E> {{ Ok(T), Err(E) }} enum P {{ A(i32), B }} fn g() {{}}\nfn f(o: Option<i32>, p: P, x: i64) -> i64 {{\n{line}\n0 }}\nfn main() {{}}"));
        assert!(e.contains("error.k:3:") && e.contains(want), "{line}: {e}");
    }
    for (code, want) in [
        ("enum G<T> { A }", "no variant of `G<T>` uses `T`"),
        ("enum G<T, T> { A(T) }", "`T` is there twice"),
        ("enum G<T> { A(Foo) }", "unknown type `Foo`"),
        ("enum G<T> { A(G<T>) } fn f(x: G<i32>) {}", "enum `G<i32>` contains itself by value"),
        ("struct S { o: Option<S> }", "struct `S` contains itself by value"),
        ("enum G<T> { A(*G<*T>), B(T) } fn f(x: G<i32>) {}", "leads to types inside types without end"),
        ("fn Some(x: i32) {}", "cannot be a name"),
        ("type A = Option<A>;", "type `A` is defined by itself"),
        ("extern fn abs(x: Option<i32>) -> i32;", "cannot cross the C calling convention"),
        ("static s: i32 = Some(1);", "expected `i32`, found `Option<T>`"),
        ("enum G<T> { A(T) } struct G { x: i32 }", "type `G` defined twice"),
    ] {
        let e = compile_error(&d, &format!("{code}\nfn main() {{}}"));
        assert!(e.contains(want), "{code}: {e}");
    }
    // a type of one's own named `Option` replaces the one that every program has
    numbers("own_option", "enum Option { None, Some(i32) } fn f() -> Option { Some(3) } fn main() { let Some(x) = f() else { return; }; print(x); }", "3");
}

// the machine code of a program, without the names of the functions
fn machine_code(dir: &Path, name: &str, code: &str) -> Vec<String> {
    let src = source(dir, name, code);
    let o = output(command(Path::new(KOTO)).arg("build").arg(&src).arg("-o").arg(dir.join(name).with_extension("exe")).arg("--asm"));
    assert!(o.status.success(), "{}", text(&o.stderr));
    let all = text(&o.stdout);
    all.split("; ---- ").skip(1).map(|f| f.split_once("(machine code").unwrap().1.to_string()).collect()
}

// What `main` does not reach is checked, but has no code; nor have its strings and its name a place in the exe.
const UNUSED: &str = r#"
extern fn qsort(p: *void, n: u64, size: u64, cmp: fn(*void, *void) -> i32);
static table: [fn(i32) -> i32; 2] = [from_static, null];
extern fn from_static(x: i32) -> i32 { helper(x) + 1 }                  // C could call it
fn helper(x: i32) -> i32 { x * 2 }
extern fn cmp(a: *void, b: *void) -> i32 { (a as *i32)[0] - (b as *i32)[0] }
extern fn dead_c(x: i32) -> i32 { x }
fn dead_a(n: i64) -> i64 { print("dead text {}", n); if n == 0 { 0 } else { dead_b(n - 1) } }
fn dead_b(n: i64) -> i64 { dead_inline(n) + dead_a(n) + twice(n, dead_inc) }    // each other
inline fn dead_inline(n: i64) -> i64 { print("dead text"); dead_in_inline(n) }
fn dead_in_inline(n: i64) -> i64 { let v = args(); let mut t = Vec<u8>::new(); t.format("dead {}", n); n + v.len + t.len }
fn dead_inc(x: i64) -> i64 { x + 1 }
inline fn live_inline(n: i64) -> i64 { in_inline(n) + 1 }
fn in_inline(n: i64) -> i64 { n * 3 }
fn inc(x: i32) -> i32 { x + 1 }
fn twice<T>(x: T, f: fn(T) -> T) -> T { f(f(x)) }
fn apply(x: i32, f: fn(i32) -> i32) -> i32 { f(x) }                     // only `apply<inc>` is called
fn in_false() -> i64 { 5 }
fn main() {
    let f = table[0]; print(f(20));
    let mut a = [3i32, 1, 2]; qsort(&a as *void, 3, 4, cmp); print("{} {} {}", a[0], a[1], a[2]);
    print(live_inline(4)); print(twice(5i32, inc)); print(apply(7, inc));
    if false { print(in_false()); }
}
"#;

#[test]
fn unused_functions() {
    let d = dir("unused");
    let src = source(&d, "unused.k", UNUSED);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("41\n1 2 3\n13\n7\n8\n".into(), String::new()));
        }
        let exe = std::fs::read(d.join("unused.exe")).unwrap();
        let has = |s: &str| exe.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(cfg!(not(windows)) || !has("dead") && has("live_inline") && has("apply<inc>")); // (names: for the report of a crash)
        let o = output(command(Path::new(KOTO)).arg("build").arg(&src).arg("-o").arg(d.join("asm.exe")).arg("--asm").args(known(flags)));
        let all = text(&o.stdout);
        let names: Vec<&str> = all.lines().filter_map(|l| l.strip_prefix("; ---- ")?.split_once(" (machine code")).map(|x| x.0).collect();
        assert_eq!(names, ["from_static", "helper", "cmp", "in_inline", "inc", "in_false", "main", "twice<i32, inc>", "apply<inc>"]);
    }
    // a file that is used adds nothing for what is not used of it
    let main = "fn one() -> i64 { 1 }\nfn main() { print(one()); }";
    source(&d, "lib.k", &UNUSED.split_once("fn main()").unwrap().0.replace("static table", "// static table"));
    assert_eq!(machine_code(&d, "with.k", &format!("use \"lib.k\";\n{main}")), machine_code(&d, "without.k", main));
    // errors in them are found, those on the way to the unused ones too
    for (code, want) in [
        ("fn f() -> i32 { 1.5 }", "error.k:1:17: error: function `f` must return `i32`, but its body ends with `f64`"),
        ("fn f() { g(1); }\nfn g(x: i64) { h(x); }\nfn h(x: i32) {}", "error.k:2:18: error: argument of `h`: expected `i32`, found `i64`"),
        ("fn f() { g(true); }\nfn g<T>(x: T) -> T { x + x }", "in `g<bool>`, used at "),
        ("fn f() { nothing(); }", "unknown function `nothing`"),
    ] {
        let e = compile_error(&d, &format!("{code}\nfn main() {{}}"));
        assert!(e.contains(want), "{code}: {e}");
    }
    // the report of a crash names the lines after unused functions, and in an `inline fn`
    let src = source(&d, "crash.k", "fn u1() {}\ninline fn read(p: *i32) -> i32 {\n    p[0]\n}\ninline fn u2() {}\nfn get(p: *i32) -> i32 {\n    read(p)\n}\nfn u3() { u1(); }\nfn main() {\n    print(get(null));\n}");
    for o in crashes(&src, &d, &[]) {
        let e = text(&o.stderr);
        assert!(e.contains("at read (") && e.contains("crash.k:3, inline in get)") && e.contains("crash.k:11)"), "{e}");
    }
}

// structs with types as parameters: from the context, from the values, inside each other, in
// enums, statics, constants and C calls
#[test]
fn structs_with_types() {
    let code = r#"
struct Pair<A, B> { a: A, b: B }
struct Same<T> { x: T, y: T }
struct Node<T> { value: T, next: *Node<T> }
struct Few<T> { len: i64, of: [T; 3] }
struct Table<V> { keys: Vec<[u8]>, all: Vec<Pair<[u8], V>>, last: Option<V> }
struct Holder { p: Pair<i32, Same<f32>>, t: Table<u8> }
struct Color { r: u8, g: u8 }
enum Shape<T> { Dot(Same<T>), Line { from: Same<T>, to: Same<T> } }
type P = Pair<i32, i64>;
type Q = P;
const SIZE: i64 = size_of::<Pair<u8, u16>>();
static fixed: Pair<i32, [u8]> = Pair { a: 7, b: "seven" };
static mut table: [Same<i32>; 2];
static color: Same<Color> = Same { x: Color { r: 1, g: 2 }, .. };
extern fn div(a: i32, b: i32) -> Same<i32>;
fn swap(p: Pair<i32, i64>) -> Pair<i64, i32> { Pair { a: p.b, b: p.a } }
fn add(t: *Table<i64>, k: [u8], v: i64) { t.all.push(Pair { a: k, b: v }); t.last = Some(v); }
fn total(n: *Node<i32>) -> i32 { let mut at = n; let mut t = 0i32; while at != null { t += at.value; at = at.next; } t }
fn length(s: Shape<i32>) -> i32 { match s { Shape::Dot(_) => 0, Shape::Line { from, to } => to.x - from.x + to.y - from.y } }
fn unit() -> Pair<(), i32> { Pair { a: (), b: 5 } }
fn main() {
    let p = swap(Pair { a: 1, b: 2 }); print("{} {}", p.a, p.b);
    let x = 5i32;
    let s = Same { x: 0, y: x }; print(size_of::<Same<i32>>()); print(swap(P { a: s.y, b: 3 }).b);
    let q = Q { a: 3, .. }; print(q.b);
    let h = Holder { p: Pair { a: 4, b: Same { x: 0.5, y: 1.5 } }, .. }; print(h.p.b.x + h.p.b.y);
    let mut t: Table<i64> = Table { .. }; add(&t, "k", 40); add(&t, "l", 41);
    for e in t.all { print("{}={}", e.a, e.b); }
    if let Some(v) = t.last { print(v); }
    let end = Node { value: 3i32, next: null }; let mid = Node { value: 4i32, next: &end }; print(total(&mid));
    let mut f = Few { len: 3, of: [1u8, 2, 3] }; for mut x in f.of { x += 1; } print(f.of[2]);
    print(length(Shape::Line { from: Same { x: 1, y: 1 }, to: Same { x: 4, y: 5 } }));
    print("{} {} {}", SIZE, fixed.a, fixed.b);
    table[1].y = 9; print(table[1].y + table[0].x); print(color.x.g + color.y.g);
    let r = div(17, 5); print("{} {}", r.x, r.y);
    print(unit().b);
    let c = true; let w = if c { Same { x: 1, y: 2 } } else { Same { x: 1u8, y: 2 } }; print(size_of::<Same<u8>>() + w.y as i64);
    let o = Some(Pair { a: 1.5, b: true }); if let Some(m) = o { print(m.a); }
}
"#;
    let want = "2 1\n8\n5\n0\n2\nk=40\nl=41\n41\n7\n4\n7\n4 7 seven\n9\n2\n3 2\n5\n4\n1.5\n";
    let d = dir("structs_with_types");
    let src = source(&d, "types.k", code);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), (want.to_string(), String::new()));
        }
    }
    let body = |pair: &str, t: &str| format!("{pair} fn f(p: *{t}, n: i64) -> {t} {{ let q = p[n]; p[n].b += 1; Pair {{ a: q.a * 2.0, b: q.b }} }}\nfn main() {{ let mut a = [Pair {{ a: 1.5, b: 2i32 }}, Pair {{ a: 2.5, b: 3i32 }}]; print(f(&a[0], 1).b); }}");
    let by_hand = machine_code(&d, "by_hand.k", &body("struct Pair { a: f64, b: i32 }", "Pair"));
    assert_eq!(machine_code(&d, "made.k", &body("struct Pair<A, B> { a: A, b: B }", "Pair<f64, i32>")), by_hand);
}

#[test]
fn struct_type_errors() {
    let d = dir("struct_type_errors");
    for (code, want) in [
        ("fn f() { let x = Pair { .. }; }", "the type `A` in `Pair<A, B>` is not known here: write it, as in `let x: Pair<A, B> = ..`"),
        ("fn f() { let x = Pair { a: 1 }; }", "missing field `b` in `Pair<A, B>`"),
        ("fn f() { let x = Pair { a: 1, b: 2, c: 3 }; }", "`Pair<A, B>` has no field `c`"),
        ("fn f() { let x = Pair { a: 1, b: 2, b: 3 }; }", "field `b` given twice"),
        ("fn f() { let x: Pair<i32, i32> = Pair { a: 1, b: 2u8 }; }", "field `b`: expected `i32`, found `u8`"),
        ("fn f() { let x: Pair<i32, i32> = Pair { a: 1, c: 2 }; }", "struct `Pair<i32, i32>` has no field `c`"),
        ("fn f() -> i32 { Pair { a: 1, b: 2 } }", "must return `i32`, but its body ends with `Pair<i64, i64>`"),
        ("fn f(x: Pair) { }", "write the types: `Pair<A, B>`"),
        ("fn f(x: Pair<i32>) { }", "`Pair<A, B>` takes 2 type(s), 1 given"),
        ("fn f(x: Plain<i32>) { }", "`Plain` is not a type with types as parameters"),
        ("fn f() { let x = Pair::A; }", "unknown enum `Pair`"),
        ("struct S<T> { x: i32 }", "no field of `S<T>` uses `T`"),
        ("struct S<T, T> { x: T }", "`T` is there twice"),
        ("struct S<T>;", "expected LBrace"),
        ("struct S<T> { x: T, y: Foo }", "unknown type `Foo`"),
        ("struct S<T> { x: T, s: S<T> } fn f(x: S<i32>) { }", "struct `S<i32>` contains itself by value"),
        ("struct S<T> { x: T, s: *S<*T> } fn f(x: S<i32>) { }", "leads to types inside types without end"),
        ("struct S<T> { x: *T } fn f(x: S<()>) { }", "`T` in `S<T>` cannot be `()`"),
        ("enum Pair { A }", "type `Pair` defined twice"),
        ("static s: Pair<i32, i32> = Plain { x: 1 };", "expected `Pair<i32, i32>`, found `Plain`"),
    ] {
        let e = compile_error(&d, &format!("struct Pair<A, B> {{ a: A, b: B }}\nstruct Plain {{ x: i32 }}\n{code}\nfn main() {{}}"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// koto functions given to an `inline fn`: plain ones, inline ones, ones for any type, and C ones
const GIVEN: &str = r#"
// call, pass on, a parameter of the same name as a function
inline fn apply<A, B>(f: fn(A) -> B, x: A) -> B { f(x) }
inline fn twice<T>(f: fn(T) -> T, x: T) -> T { apply(f, apply(f, x)) }
inline fn plain(f: fn(i32, i32) -> i32, a: i32) -> i32 { f(a, 10) + f(1, a) }
fn inc(x: i32) -> i32 { x + 1 }
inline fn half(x: f64) -> f64 { if x < 1.0 { return 0.0; } x / 2.0 }
fn sub(a: i32, b: i32) -> i32 { a - b }
inline fn mul<T>(a: T, b: T) -> T { a * b }
fn wrap<T>(x: T) -> Option<T> { Some(x) }
extern fn c_inc(x: i32) -> i32 { x + 100 }
extern fn c_use(f: fn(i32) -> i32) -> i32 { f(1) }
inline fn unused(f: fn([u8]) -> bool, g: fn(i32) -> i32, s: [u8]) -> i32 { if f(s) { g(3) } else { c_use(g) } }

// the largest first stays below its parent: heap sort, no recursion and no memory
inline fn sift<T>(v: [T], from: i64, n: i64, less: fn(T, T) -> bool) {
    let x = v[from];
    let mut at = from;
    loop {
        let mut c = at * 2 + 1;
        if c >= n { break; }
        if c + 1 < n && less(v[c], v[c + 1]) { c += 1; }
        if !less(x, v[c]) { break; }
        v[at] = v[c];
        at = c;
    }
    v[at] = x;
}
inline fn sort<T>(v: [T], less: fn(T, T) -> bool) {
    let mut k = v.len / 2;
    while k > 0 { k -= 1; sift(v, k, v.len, less); }
    k = v.len;
    while k > 1 {
        k -= 1;
        let top = v[0];
        v[0] = v[k];
        v[k] = top;
        sift(v, 0, k, less);
    }
}
struct P { name: [u8], n: i32 }
inline fn by_n(a: P, b: P) -> bool { a.n < b.n }
fn by_name(a: P, b: P) -> bool { a.name[0] < b.name[0] }
inline fn less<T>(a: T, b: T) -> bool { a < b }
fn greater<T>(a: T, b: T) -> bool { a > b }

fn main() {
    print("{} {} {}", apply(inc, 4), twice(half, 9.0), twice(half, 1.5));   // 5 2.25 0
    print("{} {} {}", plain(sub, 3), plain(mul, 3), apply(c_inc, 1));       // -9 33 101
    let w = apply(wrap, 2.5);
    if let Some(x) = w { print(x); }                                       // 2.5
    let mut a = [5, 3, 9, -1, 3, 0, 12];
    sort(a[..], less);
    for x in a { print(x); }                                               // -1 0 3 3 5 9 12
    sort(a[..], greater);
    print("{} {}", a[0], a[6]);                                            // 12 -1
    let mut p = [P { name: "c", n: 2 }, P { name: "a", n: 3 }, P { name: "b", n: 1 }];
    sort(p[..], by_n);
    for x in p { print(x.name); }                                          // b c a
    sort(p[..], by_name);
    for x in p { print(x.n); }                                             // 3 1 2
}
"#;

#[test]
fn functions_as_arguments() {
    expected_output("functions.k", &[]);
    expected_output("functions.k", &["--debug", "--verify"]);
    let d = dir("functions_as_arguments");
    let src = source(&d, "given.k", GIVEN);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            let got = text(&o.stdout).replace(['\r', '\n'], " ");
            assert_eq!((got.trim(), text(&o.stderr)), ("5 2.25 0 -9 33 101 2.5 -1 0 3 3 5 9 12 12 -1 b c a 3 1 2", String::new()));
        }
    }
    // the same machine code as with the call written there
    let code = |f: &str, call: &str, less: &str| {
        format!("{less} fn less(a: i32, b: i32) -> bool {{ a < b }}
            inline fn best<T>(v: [T]{f}) -> T {{ let mut b = v[0]; for x in v {{ if {call} {{ b = x; }} }} b }}
            fn main() {{ let a = [3i32, 9, 4]; print(best(a[..]{})); }}", if f.is_empty() { "" } else { ", less" })
    };
    let given = ", less: fn(T, T) -> bool";
    assert_eq!(machine_code(&d, "a.k", &code(given, "less(b, x)", "inline")), machine_code(&d, "b.k", &code("", "b < x", "inline")));
    assert_eq!(machine_code(&d, "c.k", &code(given, "less(b, x)", "")), machine_code(&d, "d.k", &code("", "less(b, x)", "")));

    let ap = "inline fn ap<T>(f: fn(T) -> T, x: T) -> T { f(x) } fn inc(x: i32) -> i32 { x + 1 }";
    for (code, want) in [
        ("fn main() { ap(inc, 1.5); }", "argument of `ap`: expected `i32`, found `f64`"),
        ("extern fn g(f: fn(i32) -> i32) -> i32 { f(1) } fn main() { g(inc); }", "(an `fn` that is not `extern` can take any function as an argument)"),
        ("inline fn g(f: fn(i32) -> i32) { let h = f; } fn main() { g(inc); }", "`f` is a koto function here, not a value"),
        ("inline fn g(f: fn(i32) -> i32) { f(1, 2); } fn main() { g(inc); }", "`f` takes 1 argument(s), 2 given"),
        ("inline fn g(f: fn(i32) -> i32) { f(true); } fn main() { }", "argument of `f`: expected `i32`, found `bool`"),
        ("inline fn g(f: fn(i64) -> i32) { f(1); } fn main() { g(inc); }", "argument of `g`: expected `fn(i64) -> i32`, found `fn(i32) -> i32`"),
        ("inline fn g(f: fn(i32) -> i32) -> i32 { ap(f, 1) } inline fn k(x: i32) -> i32 { g(k) } fn main() { g(k); }", "`inline fn g` calls itself"),
        ("fn add<T>(x: T) -> T { x + 1 } fn main() { ap(add, true); }", "in `add<bool>`, used at "),
        ("fn z<T>(x: i32) -> i32 { x } fn main() { ap(z, 1); }", "the type `T` in `z<T>` is not known here"),
        ("fn main() { let inc = 3; ap(inc, 1); }", "expected `fn(i64) -> i64`, found `i64`"),
    ] {
        let e = compile_error(&d, &format!("{ap}\n{code}\n"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// koto functions given to an ordinary `fn` with types as parameters: one function is made for each
const MADE_FOR: &str = r#"
fn ap<A, B>(f: fn(A) -> B, x: A) -> B { f(x) }
fn inc(x: i32) -> i32 { x + 1 }
inline fn neg<T>(x: T) -> T { -x }
extern fn c_inc(x: i32) -> i32 { x + 100 }
fn len(s: [u8]) -> i64 { s.len }
// given on, in another order, and back
fn zig<T>(f: fn(T) -> T, g: fn(T) -> T, x: T, n: i32) -> T { if n == 0 { x } else { zag(g, n - 1, f(x), f) } }
fn zag<T>(f: fn(T) -> T, n: i32, x: T, g: fn(T) -> T) -> T { if n == 0 { x } else { zig(f, g, x, n) * (2 as T) } }
inline fn through<T>(f: fn(T) -> T, x: T) -> T { ap(f, ap(f, x)) }
// the types are functions: the address of a C function and a koto function side by side
fn both<T>(a: fn(T) -> T, b: fn(T) -> T, x: T) -> T { a(x) * (10 as T) + b(x) }
fn any<F>(f: F, g: F) -> i32 { 7 }
// used by nothing: only checked
inline fn unused(f: fn([u8]) -> i64, g: fn(i32) -> i32, s: [u8]) -> i64 { zig(g, inc, 1, 3); ap(f, s) }
fn main() {
    print("{} {} {} {}", ap(inc, 4), ap(neg, 1.5), ap(c_inc, 1), ap(len, "four"[0..4]));  // 5 -1.5 101 4
    print("{} {}", zig(inc, neg, 5, 4), through(inc, 1));                                 // 40 3 (5 * 2 * 2 * 2)
    print("{} {} {}", both(inc, c_inc, 1), both(c_inc, inc, 1), both(c_inc, c_inc, 1));   // 121 1012 1111
    print("{} {}", any(inc, c_inc), any(c_inc, inc));                                     // 7 7
    let p = c_inc; print(ap(p, 2));                                                       // 102
}
"#;

#[test]
fn functions_given_to_plain_functions() {
    let d = dir("given_to_plain");
    let src = source(&d, "made.k", MADE_FOR);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("5 -1.5 101 4\n40 3\n121 1012 1111\n7 7\n102\n".into(), String::new()));
        }
    }
    // the same machine code as with the function written there, also when it calls itself
    let code = |f: &str, given: &str, call: &str, less: &str| {
        format!("{less} fn less(a: i32, b: i32) -> bool {{ a < b }}
            fn main() {{ let a = [3i32, 9, 4]; print(best(a[..], 0{given})); }}
            fn best<T>(v: [T], n: i64{f}) -> T {{ if n + 1 == v.len {{ return v[n]; }} let r = best(v, n + 1{given}); if {call} {{ v[n] }} else {{ r }} }}")
    };
    for less in ["inline", ""] {
        let made: Vec<String> = machine_code(&d, "a.k", &code(", less: fn(T, T) -> bool", ", less", "less(r, v[n])", less)).iter().map(|l| l.replace("best<i32, less>", "best<i32>")).collect();
        assert_eq!(made, machine_code(&d, "b.k", &code("", "", "less(r, v[n])", less)));
    }
    // its name in a crash
    let src = source(&d, "crash.k", "fn at(p: *i32) -> i32 { p[0] }\nfn down<T>(f: fn(*T) -> T, n: i32) -> T { if n == 0 { f(null) } else { down(f, n - 1) } }\nfn main() { down(at, 1); }");
    for o in crashes(&src, &d, &[]) {
        let e = text(&o.stderr);
        assert!(e.contains("at down<i32, at> (") && e.contains(".. 1 more times"), "{e}");
    }
    for (code, want) in [
        ("fn g<T>(f: fn(T) -> T, x: T) { let h = f; } fn main() { g(inc, 1); }", &["`f` is a koto function here, not a value", "in `g<i32, inc>`, used at "][..]),
        ("fn g<T>(f: fn(T) -> T, x: T) -> T { f(x) } fn main() { g(inc, 1.5); }", &["argument of `g`: expected `i32`, found `f64`"]),
        ("fn g<T>(f: fn(T) -> bool, x: T) -> bool { f(x) } fn main() { g(inc, 1); }", &["argument of `g`: expected `fn(i32) -> bool`, found `fn(i32) -> i32`"]),
        ("fn add<T>(x: T) -> T { x + 1 } fn g<T>(f: fn(T) -> T, x: T) -> T { f(x) } fn main() { g(add, true); }", &["in `add<bool>`, used at "]),
    ] {
        let e = compile_error(&d, &format!("fn inc(x: i32) -> i32 {{ x + 1 }}\n{code}\n"));
        assert!(want.iter().all(|w| e.contains(w)), "{code}: {e}");
    }
}

// the same without types as parameters: it also stays what it was, for the address of a C function
const GIVEN_PLAIN: &str = r#"
fn apply(x: i32, f: fn(i32) -> i32) -> i32 { f(x) }
fn inc(x: i32) -> i32 { x + 1 }
inline fn neg<T>(x: T) -> T { -x }
extern fn c_inc(x: i32) -> i32 { x + 100 }
// given on, in another order
fn zig(f: fn(i32) -> i32, g: fn(i32) -> i32, x: i32, n: i32) -> i32 { if n == 0 { x } else { zig(g, f, f(x), n - 1) } }
fn both(f: fn(i32) -> i32, g: fn(i32) -> i32, x: i32) -> i32 { f(x) * 10 + g(x) }
// functions that take functions
fn hof(h: fn(i32, fn(i32) -> i32) -> i32, x: i32) -> i32 { h(x, c_inc) }
fn gen<T>(x: T, f: fn(T) -> T) -> T { f(f(x)) }
inline fn thru(h: fn(i32, fn(i32) -> i32) -> i32, f: fn(i32) -> i32) -> i32 { h(1, f) + apply(2, f) }
// used by nothing: only checked
inline fn unused(h: fn(i32, fn(i32) -> i32) -> i32, f: fn(i32) -> i32) -> i32 { h(1, f) + h(1, inc) + apply(2, f) }
fn main() {
    print("{} {} {}", apply(4, inc), apply(4, neg), apply(4, c_inc));                      // 5 -4 104
    print(zig(inc, neg, 5, 3));                                                            // -5
    print("{} {} {}", both(inc, c_inc, 1), both(c_inc, inc, 1), both(c_inc, c_inc, 1));    // 121 1012 1111
    print("{} {}", hof(apply, 7), hof(gen, 7));                                            // 107 207
    print("{} {} {}", thru(apply, inc), thru(gen, inc), thru(gen, neg));                   // 5 6 -1
    let p = c_inc; print(apply(1, p));                                                     // 101
}
"#;

#[test]
fn functions_given_to_functions_without_types() {
    let d = dir("given_without_types");
    let src = source(&d, "given.k", GIVEN_PLAIN);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("5 -4 104\n-5\n121 1012 1111\n107 207\n5 6 -1\n101\n".into(), String::new()));
        }
    }
    // the same machine code as with the function written there, also when it calls itself; the
    // one for the address of a C function is not made, as nothing calls it
    let code = |f: &str, given: &str, call: &str| {
        format!("inline fn less(a: i32, b: i32) -> bool {{ a < b }}
            fn main() {{ let a = [3i32, 9, 4]; print(best(a[..], 0{given})); }}
            fn best(v: [i32], n: i64{f}) -> i32 {{ if n + 1 == v.len {{ return v[n]; }} let r = best(v, n + 1{given}); if {call} {{ v[n] }} else {{ r }} }}")
    };
    let given = machine_code(&d, "a.k", &code(", less: fn(i32, i32) -> bool", ", less", "less(r, v[n])"));
    let there = machine_code(&d, "b.k", &code("", "", "less(r, v[n])"));
    assert_eq!((given.len(), there.len()), (2, 2)); // main, best<less>
    assert_eq!(given[1].replace("best<less>", "best"), there[1]);
    // both are in a crash report
    let src = source(&d, "crash.k", "fn at(p: *i32) -> i32 { p[0] }\nextern fn c_at(p: *i32) -> i32 { let mut x = 1i32; down(at, 1) + x }\nfn down(f: fn(*i32) -> i32, n: i32) -> i32 { if n == 0 { f(null) } else { down(f, n - 1) + 1 } }\nfn main() { print(down(c_at, 1)); }");
    for o in crashes(&src, &d, &[]) {
        let e = text(&o.stderr);
        assert!(e.contains("at down<at> (") && e.contains("at down ("), "{e}");
    }
    for (code, want) in [
        ("fn g(f: fn(i32) -> i32) { let h = f; } fn main() { g(inc); }", &["`f` is a koto function here, not a value", "in `g<inc>`, used at "][..]),
        ("fn g(f: fn(i32) -> bool) -> bool { f(1) } fn main() { g(inc); }", &["argument of `g`: expected `fn(i32) -> bool`, found `fn(i32) -> i32`"]),
        ("fn g(f: fn(i32) -> i32) -> i32 { f(1) } fn main() { let x = inc; }", &["only an `extern fn` can be used as a function pointer"]),
    ] {
        let e = compile_error(&d, &format!("fn inc(x: i32) -> i32 {{ x + 1 }}\n{code}\n"));
        assert!(want.iter().all(|w| e.contains(w)), "{code}: {e}");
    }
}

// functions that no C function can be: there is no pointer to one, so only what is made for a name has code
const BY_NAME: &str = r#"
fn len(s: [u8]) -> u64 { s.len as u64 }
inline fn first(s: [u8]) -> u64 { s[0] as u64 }
extern fn c_inc(x: u64) -> u64 { x + 100 }
fn inc(x: u64) -> u64 { x + 1 }
fn of(s: [u8], f: fn([u8]) -> u64) -> u64 { f(s) }
fn both(s: [u8], f: fn([u8]) -> u64, g: fn(u64) -> u64, n: i32) -> u64 { if n == 0 { g(f(s)) } else { both(s, f, g, n - 1) } }
fn gen<T>(x: T, f: fn(T) -> u64) -> u64 { f(x) }
fn hof(h: fn([u8], fn([u8]) -> u64) -> u64) -> u64 { h("abc"[0..3], len) }
fn opt(x: i32, f: fn(i32) -> Option<i32>) -> i32 { if let Some(y) = f(x) { y } else { -1 } }
fn pos(x: i32) -> Option<i32> { if x > 0 { Some(x * 2) } else { None } }
// used by nothing: only checked
inline fn unused_inline(s: [u8], f: fn([u8]) -> u64) -> u64 { of(s, f) + both(s, len, inc, 1) }
fn unused(s: [u8], f: fn([u8]) -> u64, g: fn(u64) -> u64) -> u64 { of(s, f) + gen(s, f) + g(1u64) + unused(s, f, g) + both(s, f, g, 1) }
fn main() {
    let s = "ABCD"[0..4];
    print("{} {}", of(s, len), of(s, first));                         // 4 65
    print("{} {}", both(s, len, inc, 2), both(s, first, c_inc, 2));   // 5 165
    print("{} {}", hof(of), hof(gen));                                // 3 3
    print("{} {}", opt(4, pos), opt(-4, pos));                        // 8 -1
}
"#;

#[test]
fn functions_given_only_by_name() {
    let d = dir("given_by_name");
    let src = source(&d, "by_name.k", BY_NAME);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("4 65\n5 165\n3 3\n8 -1\n".into(), String::new()));
        }
    }
    // main, len, g<len>: no code for `g` itself
    assert_eq!(machine_code(&d, "a.k", "fn len(s: [u8]) -> i64 { s.len } fn g(f: fn([u8]) -> i64) -> i64 { f(\"ab\"[0..2]) } fn main() { print(g(len)); }").len(), 3);
    let no_pointer = "argument of `g`: no `extern fn` can be a `fn([u8]) -> u64`, so there is no pointer to one";
    for (code, want) in [
        ("fn g(f: fn([u8]) -> u64) -> u64 { 1 } fn main() { g(null); }", no_pointer),
        ("fn g(f: fn([u8]) -> u64) -> u64 { 1 } fn main() { let p: fn([u8]) -> u64 = null; g(p); }", no_pointer),
        ("fn g<T>(x: T, f: fn(T) -> u64) -> u64 { f(x) } fn main() { g(\"a\"[0..1], null); }", no_pointer),
        ("fn g(f: fn([u8]) -> u64) -> u64 { f(1) } fn main() { }", "argument of `f`: expected `[u8]`, found `i64`"),
        ("fn g(f: fn([u8]) -> u64) { let h = f; } fn main() { g(len); }", "`f` is a koto function here, not a value"),
        ("extern fn g(f: fn([u8]) -> u64) -> u64 { f(\"a\"[0..1]) } fn main() { }", "cannot cross the C calling convention"),
    ] {
        let e = compile_error(&d, &format!("fn len(s: [u8]) -> u64 {{ 1u64 }}\n{code}\n"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// `append` of a `Vec`: literals (short, long, empty), slices of itself, any type, fields and statics
const APPEND: &str = r#"
struct P { a: i32, b: f64 }
struct H { n: i64, out: Vec<u8> }
static mut log: Vec<u8>;
fn add(v: *Vec<u8>, s: [u8]) { v.append(s); v.append(", "); }
fn text(n: i64) -> [u8] { if n == 0 { "" } else { "a text that is longer than thirty-two bytes, so it is copied" } }
fn local(name: [u8]) -> i64 { let mut v = Vec<u8>::new(); v.append("fn "); v.append(name); v.append("("); let n = v.len; free(v.ptr); n }
fn main() {
    let mut v = Vec<u8>::new();
    v.append(""); print("{} {}", v.len, v.cap);
    v.append(v[..]); print("{} {}", v.len, v.cap);
    v.append("let "); v.append("x"); v.append(" ="); v.append("abc"); v.append("0123456789abcdefg"); v.push(';');
    print("{} {} {}", v[..], v.len, v.cap);
    v.append("exactly thirty-two bytes long...");  print("{} {} {}", v[..], v.len, v.cap);
    v.append(v[..]); print("{} {} {}", v[..], v.len, v.cap);
    v.append(v[2..5]); print(v[v.len - 5..]);
    v.len = 0; add(&v, "one"); add(&v, text(1)); add(&v, text(0)); print(v[..]);
    let mut ps = Vec<P>::new(); let two = [P { a: 1, b: 1.5 }, P { a: 2, b: 2.5 }];
    ps.append(two[..]); ps.append(ps[..]); ps.append(ps[1..]);
    print("{} {} {} {}", ps.len, ps.cap, ps[6].a, ps[4].b);
    let mut h = H { .. }; h.out.append("in a field"); h.out.append(h.out[2..]); print(h.out[..]);
    log.append("static"); log.append(log[0..3]); print(log[..]);
    print(local("main"));
    let mut big = Vec<i64>::new(); big.push(1); for i in 0..12 { big.append(big[..]); } print("{} {}", big.len, big[4095]);
    free(v.ptr); free(ps.ptr); free(h.out.ptr); free(log.ptr); free(big.ptr);
}
"#;

#[test]
fn append() {
    let d = dir("append");
    let src = source(&d, "append.k", APPEND);
    let want = "0 0\n0 0\nlet x =abc0123456789abcdefg; 28 64\nlet x =abc0123456789abcdefg;exactly thirty-two bytes long... 60 64\n\
        let x =abc0123456789abcdefg;exactly thirty-two bytes long...let x =abc0123456789abcdefg;exactly thirty-two bytes long... 120 128\n..t x\n\
        one, a text that is longer than thirty-two bytes, so it is copied, , \n7 8 2 2.5\nin a field a field\nstaticsta\n8\n4096 1\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), (want.into(), String::new()));
        }
    }
    for (code, want) in [
        ("v.append(5);", "expected `[u8]`"),
        ("let p: *u8 = \"a\"; v.append(p);", "argument of `append`: expected `[u8]`, found `*u8` (`p[0..n]` is a slice of `n` elements)"),
        ("v.append();", "`append` takes 1 argument(s), 0 given"),
        ("let a = [1i32]; v.append(a[..]);", "argument of `append`: expected `[u8]`, found `[i32]`"),
        ("let w = v; w.append(\"a\");", "`w`"),
        ("let mut w = Vec<i32>::new(); w.append(\"a\");", "argument of `append`: expected `[i32]`"),
    ] {
        let e = compile_error(&d, &format!("fn main() {{ let mut v = Vec<u8>::new(); {code} }}\n"));
        assert!(e.contains(want), "{code}: {e}");
    }
    let src = source(&d, "freed.k", "fn main() {\n let mut v = Vec<u8>::new(); v.append(\"abc\"); let old = v[..]; free(v.ptr);\n let mut w = Vec<u8>::new();\n w.append(old); }");
    for o in crashes(&src, &d, &["--debug"]) {
        let e = text(&o.stderr);
        assert!(e.contains("of memory that was freed") && e.contains("freed.k:4"), "{e}");
    }
}

#[test]
fn building_text() {
    expected_output("text.k", &[]);
    expected_output("text.k", &["--debug", "--verify"]);
}

// `format` of a `Vec<u8>`: values of its own text, more than the runtime collects, exactly full
const APPEND_FORMAT: &str = r#"
struct H { n: i64, out: Vec<u8> }
static mut log: Vec<u8>;
fn line(v: *Vec<u8>, name: [u8], n: i64) { v.format("{:4}|{}\n", name, n); }
fn main() {
    let mut v = Vec<u8>::new();
    v.format(""); print("{} {}", v.len, v.cap);
    v.format("{} {:.2} {:04x} {{}} {}", -5, 1.5, 255, "text"); print("{} {} {}", v[..], v.len, v.cap);
    v.format("<{}>", v[..]); print("{} {} {}", v[..], v.len, v.cap);
    v.format("<{}>", v[..]); print("{} {} {}", v[..], v.len, v.cap);
    let c = '('; let d: u8 = 'z'; v.len = 0; v.format("`{:c}` {:3c}|{}", "a(b"[1], d, d); print(v[..]);
    print("{:c}{:c}", d, 65u8);
    v.len = 0; line(&v, "ab", 7); line(&v, "abcde", -7); print(v[..v.len - 1]);
    // more than the 512 bytes that the runtime collects, and exactly full
    v.len = 0; for i in 0..100 { v.format("{:06},", i); } print("{} {}", v.len, v[690..]);
    let mut w = Vec<u8>::with_capacity(4); w.format("{}", 1234); print("{} {} {}", w[..], w.len, w.cap);
    w.format("{}{}", v[..], w[..]); print("{} {} {}", w.len, w.cap, w[w.len - 8..]);
    let mut u = Vec<u8>::new(); for i in 0..300 { u.format("日本"); } print("{} {}", u.len, u[1794..]);
    let mut h = H { .. }; h.out.format("{}", h.n); h.out.push('!'); print(h.out[..]);
    log.format("{}{}", 1, 2); print(log[..]);
    free(v.ptr); free(w.ptr); free(u.ptr); free(h.out.ptr); free(log.ptr);
}
"#;

#[test]
fn append_format() {
    let d = dir("append_format");
    let src = source(&d, "format.k", APPEND_FORMAT);
    let want = "0 0\n\
        -5 1.50 00ff {} text 20 64\n\
        -5 1.50 00ff {} text<-5 1.50 00ff {} text> 42 64\n\
        -5 1.50 00ff {} text<-5 1.50 00ff {} text><-5 1.50 00ff {} text<-5 1.50 00ff {} text>> 86 128\n\
        `(` z  |122\n\
        zA\n\
        ab  |7\n\
        abcde|-7\n\
        700 98,000099,\n\
        1234 4 4\n\
        708 708 099,1234\n\
        1800 日本\n\
        0!\n\
        12\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), (want.into(), String::new()));
        }
    }
    for (code, want) in [
        ("v.format(5);", "the text is a string literal"),
        ("v.format();", "the text is a string literal"),
        ("v.format(\"{}\");", "has 1 `{}`, but 0 value(s)"),
        ("v.format(\"{:c}\", 65);", "cannot print `i64` as a character (`{:c}` takes a `u8`)"),
        ("let mut w = Vec<i32>::new(); w.format(\"a\");", "`format` writes text into a `Vec<u8>`, found `Vec<i32>`"),
        ("let w = v; w.format(\"a\");", "`w`"),
    ] {
        let e = compile_error(&d, &format!("fn main() {{ let mut v = Vec<u8>::new(); {code} }}\n"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// Several files can declare the same C function, if they agree about its types.
#[cfg(windows)]
#[test]
fn extern_declared_twice() {
    let d = dir("extern_twice");
    source(&d, "a.k", "extern fn strlen(s: *u8) -> i64;\nextern fn GetTickCount() -> u32;\nfn length(s: *u8) -> i64 { strlen(s) }");
    source(&d, "with_body.k", "extern fn strlen(s: *u8) -> i64 { 7 }\nfn seven() -> i64 { strlen(null) }");
    let code = "use \"a.k\";\ntype Text = *u8;\nextern fn strlen(text: Text) -> i64;\nextern \"kernel32\" fn GetTickCount() -> u32;\n\
        extern \"KERNEL32\" fn GetTickCount() -> u32;\nextern fn GetTickCount() -> u32;\nfn main() { print(strlen(\"abc\") + length(\"de\")); if GetTickCount() == 0 { print(0); } }";
    for o in both_with(&source(&d, "t.k", code), &d, &["--verify"]) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), ("5\n".into(), String::new()));
    }
    // a function with a body in another file is one of its own
    let code = "use \"with_body.k\";\nextern fn strlen(s: *u8) -> i64;\nfn main() { print(strlen(\"abc\")); print(seven()); }";
    for o in both_with(&source(&d, "body.k", code), &d, &["--verify"]) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), ("3\n7\n".into(), String::new()));
    }
    for (code, want) in [
        ("extern fn strlen(s: *u8) -> i64;\nextern fn strlen(s: *u8) -> u64;", "error.k:2:1: error: `strlen` is declared here as `fn(*u8) -> u64`, but as `fn(*u8) -> i64` on line 1"),
        ("use \"a.k\";\nextern fn strlen(s: *u8);", "is declared here as `fn(*u8)`, but as `fn(*u8) -> i64` in "),
        ("extern fn abs2(a: i32) -> i32;\nextern fn abs2(a: i32, b: i32) -> i32;", "`abs2` is declared here as `fn(i32, i32) -> i32`, but as `fn(i32) -> i32` on line 1"),
        ("extern \"user32\" fn f();\nextern fn f();\nextern \"gdi32\" fn f();", "error.k:3:1: error: `f` is declared here in \"gdi32\", but in \"user32\" on line 1"),
        ("extern fn f();\nextern fn f(a: Nothing);", "Nothing"),
        ("extern fn f();\nfn f() {}", "function `f` defined twice"),
    ] {
        let e = compile_error(&d, &format!("{code}\nfn main() {{}}"));
        assert!(e.contains(want), "{code}\n{e}");
    }
}

// Each file has declarations of its own, with other types, if C gets the same.
#[test]
fn externs_of_files() {
    expected_output("c_decls.k", &["--verify"]);
    expected_output("c_decls.k", &["--debug", "--verify"]);
    let d = dir("externs_of_files");
    // two examples that could not be used together: arena.k has `n: i64`, null_void.k `n: u64`
    std::fs::copy(example("arena.k"), d.join("arena.k")).unwrap();
    let alone = std::fs::read_to_string(example("null_void.k")).unwrap();
    let keeps = "use \"arena.k\";\nfn kept() { let mut a = Arena { .. }; let t: [u8] = \"kept\"; print(\"{}\", keep(&a, t)); release(&a); }\n";
    let together = format!("{keeps}{}", alone.replacen("fn main() -> i64 {", "fn main() -> i64 {\n    kept();", 1));
    let want = text(&both(&example("null_void.k"), &d)[0].stdout);
    for o in both_with(&source(&d, "together.k", &together), &d, &["--verify"]) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), (format!("kept\n{want}"), String::new()));
    }

    if cfg!(not(windows)) {
        return;
    }
    // `labs` takes and returns a `long`: 32 bits (on Linux 64), with or without a sign
    source(&d, "u.k", "struct Two { a: i32, b: i32 }\nextern fn abs(x: u32) -> u32;\nextern fn labs(x: u32) -> u32;\nextern fn strlen(s: *u8) -> u64;\nextern fn _abs64(x: Two) -> Two;\n\
        fn u(x: u32) -> u32 { labs(x) + abs(x) }\nfn two() -> i32 { _abs64(Two { a: -1, b: -1 }).a }");
    source(&d, "same.k", "type Text = *u8;\nextern fn strlen(s: Text) -> u64;\nextern fn labs(x: i32) -> i32;");
    let code = "use \"u.k\" as u;\nextern fn labs(x: i32) -> i32;\nextern fn strlen(s: *void) -> i64;\nextern fn _abs64(x: i64) -> i64;\nstatic f: fn(*void) -> i64 = strlen;\nstatic g: fn(*u8) -> u64 = u::strlen;\n\
        fn main() { print(\"{} {} {}\", labs(-5), u::u(4294967291), u::labs(4294967290)); print(\"{} {}\", _abs64(-7), u::two());\n\
        print(\"{} {} {}\", f(\"abc\"), g(\"ab\"), u::strlen(\"a\")); print(abs(-1.5)); }"; // (`abs`: not that of u.k)
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&source(&d, "t.k", code), &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("5 10 6\n7 1\n3 2 1\n1.5\n".into(), String::new()));
        }
    }
    // the same types in two files that are used: one function
    for o in both(&source(&d, "one.k", "use \"u.k\"; use \"same.k\"; fn main() { print(strlen(\"abcd\")); }"), &d) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), ("4\n".into(), String::new()));
    }
    source(&d, "narrow.k", "extern fn strlen(s: *u8) -> i32;");
    source(&d, "library.k", "extern \"msvcrt\" fn labs(x: i32) -> i32;");
    for (code, want) in [
        ("use \"u.k\"; use \"same.k\"; fn main() { labs(1); }", "error.k:1:38: error: `labs` is in "),
        ("use \"u.k\" as u; fn main() { u::strlen(1.5); }", "argument of `strlen`"),
        ("use \"u.k\" as u; extern fn strlen(s: *u8) -> i64; fn main() { u::strlen(1.5); }", "argument of `u::strlen`"),
        ("use \"u.k\"; use \"narrow.k\"; fn main() {}", "narrow.k:1:1: error: `strlen` is declared here as `fn(*u8) -> i32`, but as `fn(*u8) -> u64` in "),
        ("use \"u.k\"; extern fn strlen(s: *u8, n: i64) -> u64; fn main() {}", "C would get different values from these, so one of them is wrong"),
        ("use \"u.k\"; extern fn strlen(s: f64) -> u64; fn main() {}", "C would get different values from these"),
        ("use \"library.k\"; extern \"ucrtbase\" fn labs(x: u32) -> u32; fn main() {}", "`labs` is declared here in \"ucrtbase\", but in \"msvcrt\" in "),
    ] {
        let e = compile_error(&d, code);
        assert!(e.contains(want), "{code}: {e}");
    }

    // what `koto bind` writes, next to a file that declares the same function in another way
    source(&d, "test.h", "#include <string.h>\n");
    let src = source(&d, "bound.k", "use \"decls.k\" from \"test.h\";\nuse \"arena.k\" as arena;\nfn main() {\n    let mut a = arena::Arena { .. };\n    let x = [1i64, 2];\n\
        let y = arena::keep(&a, x[..]);\n    let n: u64 = 8;\n    memcpy(&y[0], &x[1], n);\n    print(y[0]);\n    arena::release(&a);\n}\n");
    let o = output(command(Path::new(KOTO)).arg("bind").arg(&src));
    assert!(o.status.success(), "{}", text(&o.stderr));
    for o in both(&src, &d) {
        assert_eq!((text(&o.stdout), text(&o.stderr)), ("2\n".into(), String::new()));
    }
}

// file.k: names that are not ASCII, empty and larger files, any bytes, and the reasons why not
#[test]
fn files() {
    expected_output("files.k", &[]);
    expected_output("files.k", &["--debug", "--verify"]);
    let d = dir("files");
    for lib in ["file.k", "file_windows.k", "file_linux.k"] {
        std::fs::copy(example(lib), d.join(lib)).unwrap();
    }
    let src = source(&d, "uses.k", r#"
use "file.k";
extern fn fclose(file: *void) -> i32;       // declared by file.k, too
fn tell(what: [u8], r: Result<(), *u8>) { match r { Ok(()) => print("{}: ok", what), Err(why) => print("{}: {}", what, why) } }
fn main() {
    let dir = args()[0];
    let mut name = Vec<u8>::new();
    name.format("{}/日本語 é.bin", dir);
    let mut all = Vec<u8>::new();
    for i in 0..300000 { all.push((i * 7 % 256) as u8); }
    tell("large", write_file(name[..], all[..]));
    if let Ok(s) = read_file(name[..]) { print("{} {} {}", s.len, s == all[..], s.ptr[s.len]); free(s.ptr); }
    tell("empty", write_file(name[..], ""));
    if let Ok(s) = read_file(name[..]) { print("{} {}", s.len, s.ptr[0]); free(s.ptr); }
    tell("a directory", write_file(dir, "a"));
    tell("no name", write_file("", "a"));
    tell("not UTF-8", write_file("\xff\xfe", "a"));
    let list: [[u8]; 4] = [dir, "", "\xff", "nothing here"];
    for p in list { match read_file(p) { Ok(s) => print("read {}", s.len), Err(why) => print(why) } }
}
"#);
    let want = "large: ok\n300000 1 0\nempty: ok\n0 0\na directory: Permission denied\nno name: Invalid argument\nnot UTF-8: Invalid argument\n\
        Permission denied\nInvalid argument\nInvalid argument\nNo such file or directory\n";
    if cfg!(windows) {
        for flags in [&["--verify"][..], &["--debug", "--verify"]] {
            let exe = build(&src, &d, flags);
            for o in [output(command(Path::new(KOTO)).arg(&src).args(flags).arg("--").arg(&d)), output(command(&exe).arg(&d))] {
                assert_eq!((text(&o.stdout), text(&o.stderr)), (want.into(), String::new()));
            }
        }
        return;
    }
    // On Linux, any bytes are a name, but it cannot be empty.
    let want = "large: ok\n300000 1 0\nempty: ok\n0 0\na directory: Is a directory\nno name: No such file or directory\nnot UTF-8: ok\n\
        Is a directory\nNo such file or directory\nNo such file or directory\nNo such file or directory\n";
    for flags in [&["--verify"][..], &["--opt=none", "--verify"]] {
        let exe = build(&src, &d, flags);
        let o = output(command(&exe).arg(&d).current_dir(&d));
        assert_eq!((text(&o.stdout), text(&o.stderr)), (want.into(), String::new()));
    }
    // what has no size: a pipe, and a file of the system; and sizes around that of the buffer
    let src = source(&d, "sizes.k", r#"
use "file.k";
fn main() {
    let a = args();
    for p in a { match read_file(p) { Ok(s) => { let mut sum = 0; for c in s { sum += c as i64; } print("{} {} {}", s.len, sum, s.ptr[s.len]); free(s.ptr); } Err(why) => print(why) } }
}
"#);
    let exe = build(&src, &d, &[]);
    for n in [0, 1, 65534, 65535, 65536, 131070, 131071, 131072, 1000000] {
        let file = d.join("sized");
        std::fs::write(&file, vec![3; n]).unwrap();
        let o = output(command(Path::new("sh")).args(["-c", "cat \"$1\" | \"$0\" \"$1\" /dev/stdin"]).arg(&exe).arg(&file));
        assert_eq!(text(&o.stdout), format!("{n} {} 0\n", 3 * n).repeat(2));
    }
    assert!(text(&output(command(&exe).arg("/proc/self/status")).stdout).ends_with(" 0\n"));
}

// arena.k and sort.k
#[test]
fn arena_and_sort() {
    expected_output("type_names.k", &[]);
    expected_output("type_names.k", &["--debug", "--verify"]);
    let d = dir("arena_and_sort");
    for lib in ["arena.k", "sort.k"] {
        std::fs::copy(example(lib), d.join(lib)).unwrap();
    }
    // every type is aligned, nothing overlaps, large things do not end a block, and a short sort is stable, too
    let src = source(&d, "uses.k", r#"
use "arena.k";
use "sort.k";
struct P { a: u8, b: f64, c: i32 }
struct N { key: i64, at: i64 }
inline fn by_key(a: N, b: N) -> bool { a.key < b.key }
fn main() {
    let mut a = Arena { .. };
    let mut bad = 0;
    let mut bytes = Vec<[u8]>::new();
    for i in 0..5000 {
        let p = keep_one(&a, P { a: 1, b: i as f64, c: 7 });
        let s = keep::<u8>(&a, "abc");
        let v = keep_one(&a, f32x8(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, i as f32));
        let w = room::<i16>(&a, 3);
        if p as i64 % 8 != 0 || v as i64 % 16 != 0 || w.ptr as i64 % 2 != 0 || w[0] != 0 || w[2] != 0 { bad += 1; }
        w[1] = -1;
        bytes.push(s);
        if s != "abc" || p.b != i as f64 || v[0][7] != i as f32 || p.c != 7 { bad += 1; }
    }
    for s in bytes { if s != "abc" { bad += 1; } }
    let before = a.block.ptr;
    let big = room::<i64>(&a, 1000000);
    big[999999] = 1;
    if a.block.ptr != before { bad += 1; }
    print("{} bad, {} empty", bad, room::<i64>(&a, 0).len);
    release(&a);
    print("{} blocks", a.all.len);
    print(keep::<u8>(&a, "again"));
    release(&a);
    let mut r = 1u32;
    for n in 0..200 {
        let v = alloc::<N>(n)[0..n];
        for mut x in v, i in 0.. { r = r * 1664525 + 1013904223; x = N { key: (r >> 8) as i64 % 10, at: i }; }
        sort(v, by_key);
        for i in 1..n { if v[i].key < v[i - 1].key || v[i].key == v[i - 1].key && v[i].at < v[i - 1].at { bad += 1; } }
        free(v.ptr);
    }
    print("{} bad", bad);
}
"#);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("0 bad, 0 empty\n0 blocks\nagain\n0 bad\n".into(), String::new()));
        }
    }
    let src = source(&d, "freed.k", "use \"arena.k\";\nfn main() {\n let mut a = Arena { .. }; let p = keep_one(&a, 5); release(&a);\n print(p[0]); }");
    for o in crashes(&src, &d, &["--debug"]) {
        let e = text(&o.stderr);
        assert!(e.contains("of memory that was freed") && e.contains("freed.k:4"), "{e}");
    }
}

// `<`, `<=`, `>`, `>=` of `[u8]`: by the bytes, and a text before those that start with it
const TEXT_ORDER: &str = r#"
struct W { t: [u8], n: i64 }
inline fn least<T>(a: T, b: T) -> T { if b < a { b } else { a } }
fn order(a: [u8], b: [u8]) -> i64 { if a < b { -1 } else if a > b { 1 } else { 0 } }
fn main() {
    let list: [[u8]; 14] = ["", "\0", "\0\0", "a", "aa", "ab", "abc", "abcd", "abcdefgh", "abcdefghi", "abcdefgi", "b", "z", "あ"];
    let mut wrong = 0;
    for a in list, i in 0.. {
        for b in list, k in 0.. {
            if (a < b) != (i < k) || (a <= b) != (i <= k) || (a > b) != (i > k) || (a >= b) != (i >= k) { wrong += 1; print("{} {}", i, k); }
        }
    }
    print("{} wrong", wrong);
    let w = W { t: "let", n: 1 };
    print("{} {}", w.t < "lex", "lex" <= w.t);
    print(least(w.t, "if"));
    // every length and every place of the difference, with nothing readable assumed around the texts
    let mut r = 1u32;
    let x = alloc::<u8>(40)[0..40];
    let y = alloc::<u8>(40)[0..40];
    wrong = 0;
    for _ in 0..20000 {
        for i in 0..40 { r = r * 1664525 + 1013904223; x[i] = (r >> 24) as u8; y[i] = x[i]; }
        r = r * 1664525 + 1013904223;
        let n = (r >> 8) as i64 % 41;
        let m = (r >> 16) as i64 % 41;
        y[(r >> 20) as i64 % 40] = (r >> 5) as u8;
        let mut want = 0;
        for i in 0..min(n, m) { if x[i] != y[i] { want = if x[i] < y[i] { -1 } else { 1 }; break; } }
        if want == 0 && n != m { want = if n < m { -1 } else { 1 }; }
        if order(x[..n], y[..m]) != want { wrong += 1; }
    }
    print("{} wrong", wrong);
}
"#;

#[test]
fn text_order() {
    let d = dir("text_order");
    let src = source(&d, "order.k", TEXT_ORDER);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr)), ("0 wrong\n1 0\nif\n0 wrong\n".into(), String::new()));
        }
    }
    for (code, want) in [
        ("let p: *u8 = \"a\"; print(p < \"b\");", "this would compare addresses, not text: compare a `[u8]` (`p[0..n] < \"..\"`)"),
        ("print(\"a\" >= \"b\");", "this would compare addresses, not text"),
        ("let a = [1i32]; print(a[..] < a[..]);", "Lt is not defined for `[i32]` (write a function)"),
        ("let a = [1i32]; print(a[..] < \"a\");", "operands of Lt differ: `[i32]` vs `*u8`"),
        ("let a: [u8] = \"a\"; print(a > 1);", "operands of Gt differ"),
    ] {
        let e = compile_error(&d, &format!("fn main() {{ {code} }}\n"));
        assert!(e.contains(want), "{code}: {e}");
    }
}

// a statement that starts with `if`, `match` or `{` ends after its `}`, as in Rust
#[test]
fn statement_after_block() {
    numbers(
        "statement_after_block",
        "struct P { a: i64 }
         fn neg(x: i64) -> i64 { let mut y = 1; if x > 0 { y = 2; } -y }
         fn at(p: *P, x: i64) -> *i64 { if x == 0 { print(8); }
            &p.a }
         fn both(x: i64) -> [i64; 2] { match x { 0 => {}, _ => print(7) } [x, 2] }
         fn never(x: i64) -> i64 { if x > 0 { return 4; } else { return 5; } -x }
         fn field(p: P) -> i64 { { p }.a + 1 }
         fn main() {
            print(neg(3)); let p = P { a: 5 }; print(at(&p, 0)[0]); print(both(4)[0]); print(never(1)); print(field(p));
            let k = if p.a > 0 { 1 } else { 2 } - 3; print(k);
            { print(6); } -1;
            print((if p.a > 0 { 1 } else { 2 }) + 3);
         }",
        "-2 8 5 7 4 4 6 -2 6 4",
    );
    let d = dir("statement_after_block");
    for (code, want) in [
        ("fn f(x: i64) -> i64 { if x > 0 { 1 } else { 2 } - 3 } fn main() { }", "its value (`i64`) would be lost: write `( )` around it"),
        ("fn f(x: i64) -> i64 { if x > 0 { 1 } else { 2 } + 3 } fn main() { }", "ends after its `}`: write `( )` around it"),
        ("fn f(x: i64) -> i32 { match x { 0 => 1, _ => 2 } as i32 } fn main() { }", "ends after its `}`: write `( )` around it"),
    ] {
        let e = compile_error(&d, code);
        assert!(e.contains(want), "{code}: {e}");
    }
}

// the line just above a function, where an `inline fn` may be, is one of the lines in a crash report
#[cfg(windows)]
#[test]
fn crash_in_the_line_above() {
    let d = dir("crash_in_the_line_above");
    let src = source(&d, "above.k", "inline fn at(s: [u8], i: i64) -> u8 {\n s[i] }\nfn main() { let a = [1u8, 2]; print(at(a[..], 0));\n print(5);\n print(at(a[..], 7)); }");
    for o in both_with(&src, &d, &["--debug"]) {
        let e = text(&o.stderr);
        assert!(e.contains("index 7 is out of bounds") && e.contains("at at (") && e.contains("above.k:2, inline in main)"), "{e}");
    }
}

// functions with types as parameters: from the arguments, the type that is wanted, `f::<T>(..)`,
// or a literal; inside each other, with `return` and `?`, and with `()`
const FUNCTIONS: &str = r#"
struct Pair<A, B> { a: A, b: B }
struct S { n: i32 }
struct X;
enum F { Bad(i32) }
enum G { Worse }
extern fn exit(c: i32) -> !;
inline fn or<T>(x: Option<T>, other: T) -> T { if let Some(n) = x { n } else { other } }
inline fn new<T>(x: T) -> *T { let p = alloc::<T>(1); p[0] = x; p }
inline fn pair<A, B>(a: A, b: B) -> Pair<A, B> { Pair { a: a, b: b } }
inline fn swap<A, B>(p: Pair<A, B>) -> Pair<B, A> { pair(p.b, p.a) }
inline fn first<T>(s: [T]) -> Option<T> { if s.len == 0 { return None; } Some(s[0]) }
inline fn second<T>(s: [T]) -> Option<T> { let _ = first(s)?; first(s[1..s.len]) }
inline fn zeros<T>(n: i64) -> [T] { let mut a = alloc::<T>(n); a[0..n] }
inline fn bytes<T>(x: *T) -> [u8] { let q = x as *u8; q[0..size_of::<T>()] }
inline fn same<T>(x: T) -> T { let y: T = x; let z = y; z }
inline fn fill<T>(x: T) -> [T; 2] { [x, x] }
inline fn raw<T>(x: T) -> [u8; size_of::<T>()] { let mut a: [u8; size_of::<T>()] = [0; size_of::<T>()]; let p = &a[0] as *T; p[0] = x; a }
inline fn map_err<T, E, U>(r: Result<T, E>, e: U) -> Result<T, U> { match r { Ok(x) => Ok(x), Err(_) => Err(e) } }
inline fn addr<T>(p: *T) -> i64 { p as i64 }
inline fn call<T>(f: fn(T) -> T, x: T) -> T { f(x) }
inline fn never<T>(c: bool) -> T { if c { exit(1); } let z: Option<T> = None; or(z, zeros::<T>(1)[0]) }
extern fn twice(x: i32) -> i32 { x * 2 }
fn chk(n: i32) -> Result<(), F> { if n > 3 { Err(F::Bad(n)) } else { Ok(()) } }
fn run(n: i32) -> Result<i32, G> { map_err(chk(n), G::Worse)?; Ok(same(n)) }
fn opaque(x: *X) -> i64 { addr(x) }
fn main() {
    let x: Option<u8> = Some(3); let none: Option<u8> = None;
    print(or(x, 0)); print(or(none, 7)); print(or(None, 9)); print(or(Some(1.5), 2.0));
    let y: i32 = or(None, 5); print(y);
    let p = new(S { n: 4 }); print(p.n);
    let q = swap(pair(1u8, "ab")); print("{} {}", q.a, q.b);
    let w: Pair<i32, f32> = pair(3, 0.5); print(w.b);
    let a = [10, 20, 30];
    print(or(second(a[..]), 0)); print(or(second(a[0..1]), -1));
    print(zeros::<i32>(3).len); let z: [f32] = zeros(2); print(z[1]);
    let i = 258i32; print(bytes(&i)[1]);
    print(fill(2.5)[1]); print(raw(513i32)[1]);
    match run(2) { Ok(n) => print(n), Err(G::Worse) => print("bad") }
    match run(5) { Ok(n) => print(n), Err(G::Worse) => print("bad") }
    print(call(twice, 21)); print(opaque(null)); print(never::<i32>(false));
    let v = same(f32x4(1.0, 2.0, 3.0, 4.0)); print(v.w);
    same(()); print(or(or(Some(x), None), 0) + 1);
    print(1 + or(x, 0)); print(match or(x, 0) { 3 => "three", _ => "?" });
}
"#;

#[test]
fn functions_with_types() {
    let want = "3\n7\n9\n1.5\n5\n4\nab 1\n0.5\n20\n-1\n3\n0\n1\n2.5\n2\n2\nbad\n42\n0\n0\n4\n4\n4\nthree\n";
    let d = dir("functions_with_types");
    for (name, code) in [("inline.k", FUNCTIONS.to_string()), ("plain.k", FUNCTIONS.replace("inline fn", "fn"))] {
        let src = source(&d, name, &code);
        for flags in [&["--verify"][..], &["--debug", "--verify"]] {
            for o in both_with(&src, &d, flags) {
                assert_eq!((text(&o.stdout), text(&o.stderr)), (want.to_string(), String::new()), "{name}");
            }
        }
    }
    // the same machine code as with the types written by hand
    let code = |or: &str| format!("{or}\nfn get(n: i32) -> Option<i32> {{ if n > 3 {{ None }} else {{ Some(n) }} }}\nfn main() {{ print(or(get(1), 0) + or(get(9), 5)); }}");
    let body = "{ if let Some(n) = x { n } else { other } }";
    let made = machine_code(&d, "made.k", &code(&format!("inline fn or<T>(x: Option<T>, other: T) -> T {body}")));
    assert_eq!(made, machine_code(&d, "by_hand.k", &code(&format!("inline fn or(x: Option<i32>, other: i32) -> i32 {body}"))));
    // a plain one is a function of its own, one for each list of types (those that are made
    // come after the others, so by hand it is written last)
    let code = |or: &str| format!("fn main() {{ print(or(Some(1i32), 0) + or(None, 5)); }}\n{or}");
    let made = machine_code(&d, "made2.k", &code(&format!("fn or<T>(x: Option<T>, other: T) -> T {body}")));
    let made: Vec<String> = made.iter().map(|l| l.replace("or<i32>", "or")).collect();
    assert_eq!(made, machine_code(&d, "by_hand2.k", &code(&format!("fn or(x: Option<i32>, other: i32) -> i32 {body}"))));
}

// functions made for types that call themselves and each other, and their names in a crash
#[test]
fn functions_with_types_call_each_other() {
    numbers(
        "types_mutual",
        "fn even<T>(x: T, n: i32) -> bool { if n == 0 { true } else { odd(x, n - 1) } }
         fn odd<T>(x: T, n: i32) -> bool { if n == 0 { false } else { even(x, n - 1) } }
         fn count<T>(x: T, n: i32) -> i64 { if n == 0 { size_of::<T>() } else { count(x, n - 1) + 1 } }
         fn main() { print(count(1.5, 3)); print(count(1u8, 2)); print(even(1, 0)); print(odd::<u8>(1, 0)); }",
        "11 3 1 0",
    );
    let d = dir("functions_with_types_call_each_other");
    let src = source(&d, "crash.k", "fn at<T>(p: *T,\n i: i64) -> T {\n p[i] }\nfn g<T>(x: T, n: i32) -> T { if n == 0 {\n return at(null as *T, 0); }\n g(x, n - 1) }\nfn main() { let k = 3; at(&k, 0);\n g(2.5, 2); }");
    for o in crashes(&src, &d, &[]) {
        let e = text(&o.stderr);
        let mut rest = e.as_str();
        for part in ["at at<f64> (", "crash.k:3)", "at g<f64> (", "crash.k:5)", "at g<f64> (", "crash.k:6)", "at main (", "crash.k:8)"] {
            rest = &rest[rest.find(part).unwrap_or_else(|| panic!("no `{part}`: {e}")) + part.len()..];
        }
    }
}

#[test]
fn function_type_errors() {
    let d = dir("function_type_errors");
    let or = "inline fn or<T>(x: Option<T>, other: T) -> T { if let Some(n) = x { n + 1 } else { other } }";
    for (code, want) in [
        ("fn main() { or(Some(true), false); }", &["error.k:1:", "operands of Add differ: `bool` vs `i64`", "\n  in `or<bool>`, used at ", "error.k:2\n"][..]),
        ("inline fn g<T>(x: T) -> T { or(Some(x), x) }\nfn main() { g(true); }", &["in `or<bool>`, used at ", "error.k:2\n  in `g<bool>`, used at ", "error.k:3\n"]),
        ("fn main() { or(3, 0); }", &["error.k:2:16: error: argument of `or`: expected `Option<i64>`, found `i64`"]),
        ("fn main() { or(None, None); }", &["the type `T` in `Option<T>` is not known here"]),
        ("fn main() { or::<i32, i32>(None, 1); }", &["`or<T>` takes 1 type(s), 2 given"]),
        ("fn main() { or::<i32>(None, 1.5); }", &["argument of `or`: expected `i32`, found `f64`"]),
        ("fn main() { or::<i32>(None); }", &["`or` takes 2 argument(s), 1 given"]),
        ("fn main() { let x: Option<u8> = None; let a: i32 = or(x, 1); }", &["initializer of `a`: expected `i32`, found `u8`"]),
        ("inline fn z<T>() -> *T { alloc::<T>(1) } fn main() { let a = z(); }", &["the type `T` in `z<T>` is not known here: write it, `z::<..>(..)`"]),
        ("inline fn z<T>(x: T) -> i32 { z(&x) } fn main() { z(1); }", &["`inline fn z` calls itself"]),
        ("inline fn z<T>(x: *T) { } fn g(x: *void) { z(x); } fn main() { }", &["argument of `z`: expected `*T`, found `*void`"]),
        ("inline fn z<T, T>(x: T) { } fn main() { }", &["`T` is there twice"]),
        ("fn f<T>(x: T) { f(&x); } fn main() { f(1); }", &["`f<T>` leads to types inside types without end", "\n  in `f<***"]),
        ("fn add<T>(x: T) -> T { x + 1 } fn g<T>(x: T) -> T { add(x) }\nfn main() { g(true); }", &["`bool` vs `i64`", "in `add<bool>`, used at ", "error.k:2\n  in `g<bool>`, used at ", "error.k:3\n"]),
        ("fn z<T>(x: T) { bar(x); } fn main() { }", &["error.k:2:17: error: unknown name `bar`"]),
        ("fn g(x: i32) { } fn main() { g::<i32>(1); }", &["`g` takes no type argument"]),
        ("fn main() { let x = size_of::<i32, i32>(); }", &["`size_of` takes one type at most, 2 given"]),
        ("extern fn f<T>(x: T) { } fn main() { }", &["an `extern fn` cannot have types as parameters"]),
        // never used: only the names are checked
        ("inline fn z<T>(x: Foo) -> *T { null } fn main() { }", &["unknown type `Foo`"]),
        ("inline fn z<T>(x: T) { let y: Foo = x; } fn main() { }", &["unknown name `Foo`"]),
        ("inline fn z<T>(x: T) { bar(x); } fn main() { }", &["error.k:2:24: error: unknown name `bar`"]),
    ] {
        let e = compile_error(&d, &format!("{or}\n{code}\n"));
        assert!(want.iter().all(|w| e.contains(w)), "{code}: {e}");
    }
    numbers("unused_with_types", "const A: i32 = 1; inline fn z<T>(x: T, y: Option<i32>) -> i64 { let n = match y { Some(A) => 1, Some(N) => N, _ => 0 }; for i in 0..3 { print(i); } size_of::<T>() } fn main() { print(5); }", "5");
}

// `?` on both enums, in loops, in `inline fn` and on places; `Ok(())`; functions that do not
// return; `if let` and `while let`
#[test]
fn results() {
    let code = r#"
extern fn exit(code: i32) -> !;
enum Fault { Empty, NoDigit(u8) }
struct Pt { x: f32, y: f32 }
type Res = Result<i64, Fault>;
static mut counter: i32;
static mut table: [Option<i64>; 3];
static ok: Result<i32, [u8]> = Ok(4);
fn digit(c: u8) -> Result<i64, Fault> { if c < '0' || c > '9' { Err(Fault::NoDigit(c)) } else { Ok((c - '0') as i64) } }
fn number(s: [u8]) -> Res {
    if s.len == 0 { return Err(Fault::Empty); }
    let mut n = 0;
    for c in s { n = n * 10 + digit(c)?; }
    Ok(n)
}
fn twice(s: [u8]) -> Result<Pt, Fault> { let x = number(s)? as f32; Ok(Pt { x: x, y: x * 2.0 }) }
inline fn first(s: [u8]) -> Option<u8> { if s.len == 0 { None } else { Some(s[0]) } }
fn both(a: [u8], b: [u8]) -> Option<i32> { Some(first(a)? as i32 + first(b)? as i32) }
inline fn pair(a: [u8], b: [u8]) -> Option<i32> { let x = first(a)?; let y = first(b)?; Some(x as i32 * 1000 + y as i32) }
fn check(n: i64) -> Result<(), [u8]> { if n > 5 { return Err("too big"); } counter += 1; Ok(()) }
fn all_ok(a: [i64]) -> Result<(), [u8]> { for x in a { check(x)?; } Ok(()) }
fn last(a: [i64]) -> Result<(), [u8]> { check(a[0])?; check(a[1]) }
fn from_table(k: i64) -> Option<i64> { let n = table[k]?; Some(n + 1) }
fn through(p: *Option<i64>) -> Option<i64> { Some(p[0]? * 2) }
fn die(code: i32) -> ! { print("die {}", code); exit(code) }
inline fn fail(m: [u8]) -> ! { print("fail {}", m); exit(3); }
fn need(o: Option<i32>) -> i32 { let Some(x) = o else { fail("need"); }; x }
fn pick(n: i32) -> i32 { match n { 1 => 10, 2 => 20, _ => die(n) } }
fn pick2(n: i32) -> i32 { let x = if n < 0 { die(1) } else { 7i32 }; x + n }
fn forever() -> ! { loop { die(4); } }
fn show(s: [u8]) {
    match number(s) { Ok(n) => print("{}", n), Err(Fault::Empty) => print("empty"), Err(Fault::NoDigit(c)) => print("no digit {}", c) }
}
fn sum(l: *Vec<i64>) -> i64 {
    let mut i = 0; let mut n = 0;
    while let Some(x) = get(l, i) { i += 1; if x == 3 { continue; } if x > 100 { break; } n += x; }
    n
}
fn get(l: *Vec<i64>, i: i64) -> Option<i64> { if i < l.len { Some(l[0][i]) } else { None } }
fn main() -> i64 {
    let a1 = [1, 2, 3]; let a2 = [1, 9, 3]; let a3 = [1, 2];
    show("123"); show(""); show("1x");
    match twice("21") { Ok(p) => print("{} {}", p.x, p.y), Err(_) => print("?") }
    if let Ok(p) = twice("2z") { print(p.x); } else { print("not"); }
    if let Some(n) = both("a", "b") { print(n); }
    if let Some(n) = both("a", "") { print(n); }
    let q = if let Some(n) = pair("a", "b") { n } else { -1 }; print(q);
    print(if let Some(n) = pair("", "b") { n } else if let Some(m) = first("c") { m as i32 } else { 0 });
    let r = all_ok(a1[..]);
    if let Err(m) = r { print("{}", m); } else { print("fine {}", counter); }
    if let Err(m) = all_ok(a2[..]) { print("{} {}", m, counter); }
    match last(a3[..]) { Ok(()) => print("ok"), Err(_) => {} }
    table[1] = Some(41);
    print("{} {}", match from_table(1) { Some(n) => n, None => 0 }, match from_table(2) { Some(n) => n, None => 0 });
    if let Some(mut c) = first("abc") { c += 1; print(c); }
    let mut o = Some(4);
    if let Some(mut n) = o { n += 1; }
    if let Some(n) = through(&o) { print(n); }
    let mut v = Vec<i64>::new();
    for x in 1..6 { v.push(x); } v.push(200); v.push(7);
    print(sum(&v));
    if let 1..=3 = v[1] { print("range"); }
    if let Ok(n) = ok { print(n); }
    print("{} {} {}", size_of::<Result<(), i32>>(), size_of::<Result<(), ()>>(), size_of::<Option<()>>());
    print(pick(2) + pick2(1) + need(Some(5)));
    let f: fn(i32) -> ! = exit;
    if counter == 77 { f(9); }
    if counter == 78 { forever(); }
    need(None) as i64
}
"#;
    let want = "123\nempty\nno digit 120\n21 42\nnot\n195\n97098\n99\nfine 3\ntoo big 4\nok\n42 0\n98\n10\n12\nrange\n4\n8 1 1\n33\nfail need\n";
    let d = dir("results");
    let src = source(&d, "results.k", code);
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr), o.status.code()), (want.to_string(), String::new(), Some(3)));
        }
    }
}

// `if let P = a && x > 0 { .. }`, `while i < n && let P = f(i) { .. }`: the conditions from left to right, up to the first
// that is not met; then the `else`, which is there once
#[test]
fn conditions_with_let() {
    let code = r#"
enum One { A(i64) }
enum Shape { Dot, Pair(i64, i64), Rect { w: i64, h: i64 } }
fn get(n: i64) -> Option<i64> { print("get {}", n); if n > 0 { Some(n) } else { None } }
fn yes(n: i64, b: bool) -> bool { print("yes {}", n); b }
fn pick(n: i64, m: i64) -> i64 {
    if let Some(x) = get(n) && x > 2 && let Some(y) = get(m) && y > x { x * 100 + y } else if n == 1 { -1 } else { -2 }
}
fn only(n: i64) -> i64 { if yes(n, n > 4) && let One::A(x) = One::A(n) { x } else { 7 } }
fn both(a: bool, b: bool, o: Option<i64>) -> i64 { if yes(1, a) && yes(2, b) && let Some(x) = o && yes(3, x > 1) && yes(4, x > 2) { return x; } 0 }
fn first(all: [i64]) -> i64 {
    let mut i = 0;
    while i < all.len && let Some(x) = get(all[i]) && x != 9 { i += 1; defer print("-"); if x == 4 { continue; } if x == 5 { break; } print("+"); }
    i
}
fn nest(a: Option<i64>, b: Option<i64>) -> i64 {
    let x = 1000;
    if let Some(x) = a && x > 1 { if let Some(y) = b && y > x { y } else { x } } else { x }
}
fn risky(o: Option<i64>, p: Option<Option<i64>>) -> Option<i64> { if let Some(x) = o && let Some(y) = p? && y > x { return Some(y); } Some(0) }
fn area(s: Shape) -> i64 { if let Shape::Rect { w, h } | Shape::Pair(h, w) = s && w > h { w * h } else { 0 } }
inline fn bigger(o: Option<i64>, n: i64) -> bool { if let Some(x) = o && x > n { return true; } false }
fn last(v: *Vec<i64>) -> i64 { let mut t = 0; while t < 10 && let Some(x) = v.pop() { t += x; } t }
fn text(s: [u8], o: Option<[u8]>) -> [u8] { if let "a" | "b" = s && let Some(t) = o && t.len > 1 { t } else { "none" } }
fn main() {
    print(pick(3, 4)); print(pick(3, 2)); print(pick(1, 4)); print(pick(0, 4));
    print(only(5)); print(only(4));
    print(both(true, true, Some(3))); print(both(true, false, Some(3))); print(both(true, true, Some(2))); print(both(true, true, None));
    print(first([1, 4, 2, 9, 3][..])); print(first([1, 5, 2][..])); print(first([1][..]));
    print("{} {} {}", nest(Some(3), Some(4)), nest(Some(3), None), nest(Some(1), None));
    print("{} {} {}", risky(Some(1), Some(Some(2))) == Some(2), risky(Some(1), None) == None, risky(None, None) == Some(0));
    print("{} {} {}", area(Shape::Rect { w: 4, h: 3 }), area(Shape::Pair(2, 3)), area(Shape::Dot));
    if bigger(Some(3), 2) && !bigger(Some(3), 3) && let None = get(0) { print("bigger"); }
    let mut v = Vec<i64>::new(); v.push(1); v.push(7); v.push(4); print(last(&v)); print(v.len);
    print("{} {} {}", text("b", Some("xy")), text("b", Some("x")), text("c", Some("xy")));
    let mut o = Some(5);
    if let Some(mut n) = o && n > 4 { n += 10; }
    if o == Some(15) && let Some(n) = o { print(n); }
    let small: i32 = 3;
    let mut a = if small > 2 && let Some(_) = o { 1 } else { small };           // the type comes from the `else`
    let two = Some(2); let mut b = if let Some(n) = two && n > 1 { n } else { 0 }; b = small;   // or from a later use
    print("{} {}", a, b);
    if let true = small == 3 && let Some(1..=20) = o { print("range"); } else { print("no"); }
    let c = (if small > 2 && let Some(n) = o { n } else { 0 }) + 1; print(c);
    if small > 2 && let Some(n) = o { }
    -c;
}
"#;
    let want = "get 3\nget 4\n304\nget 3\nget 2\n-2\nget 1\n-1\nget 0\n-2\nyes 5\n5\nyes 4\n7\n\
        yes 1\nyes 2\nyes 3\nyes 4\n3\nyes 1\nyes 2\n0\nyes 1\nyes 2\nyes 3\nyes 4\n0\nyes 1\nyes 2\n0\n\
        get 1\n+\n-\nget 4\n-\nget 2\n+\n-\nget 9\n3\nget 1\n+\n-\nget 5\n-\n2\nget 1\n+\n-\n1\n\
        4 3 1000\n1 1 1\n12 6 0\nget 0\nbigger\n11\n1\nxy none none\n15\n1 3\nrange\n16\n";
    let d = dir("conditions_with_let");
    let src = source(&d, "conditions.k", code);
    for flags in [&["--verify"][..], &["--debug", "--verify"], &["--opt=none", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout), text(&o.stderr), o.status.code()), (want.to_string(), String::new(), Some(0)));
        }
    }
    let only = "a `let` in a condition is only for `if` and `while`";
    for (code, want) in [
        ("if let Some(x) = o() || true { }", only),
        ("if true || let Some(x) = o() { }", only),
        ("if true || true && let Some(x) = o() { }", only),
        ("if true && let Some(x) = o() || true { }", only),
        ("if (let Some(x) = o()) { }", only),
        ("if true && (let Some(x) = o() && x > 1) { }", only),
        ("if !let Some(x) = o() { }", only),
        ("while true || let Some(x) = o() { }", only),
        ("let b = true && let Some(x) = o();", only),
        ("if x > 1 && let Some(x) = o() { }", "unknown variable `x`"),
        ("if let Some(x) = o() && x > 1 { } else { print(x); }", "unknown variable `x`"),
        ("if let Some(x) = o() && x > 1 { } print(x);", "unknown variable `x`"),
        ("if let Some(x) = o() && x { }", "if condition: expected `bool`, found `i32`"),
        ("while let Some(x) = o() && x { }", "if condition: expected `bool`, found `i32`"),
        ("if true && let Some(x) = o() { x }", "`if` without `else` must have type `()`, found `i32`"),
        ("let y = if true && let Some(x) = o() { x } else { true };", "`if` branches differ: `i32` vs `bool`"),
        ("if true && let 1 = o() { }", "a pattern cannot compare a `Option<i32>`"),
        ("if true && let Some(x) = o() { r() } else { r() } o();", "nothing looks at it"),
        ("while true && let Some(x) = o() { r() }", "nothing looks at it"),
        ("if true && let Some(x) = o() { 1 } else { 2 } - 1;", "would be lost"),
        ("if true && let Some(x) = o() { 1 } else { 2 } + 1;", "ends after its `}`"),
    ] {
        let e = compile_error(&d, &format!("fn o() -> Option<i32> {{ None }} fn r() -> Result<i32, i32> {{ Ok(1) }}\nfn main() {{ {code} }}"));
        assert!(e.contains(want), "{code}\n{e}");
    }
}

#[test]
fn result_errors() {
    let d = dir("result_errors");
    for (code, want) in [
        ("fn f() { o()?; }", "`?` on `Option` needs a function that returns `Option`, this one returns nothing"),
        ("fn f() -> Option<i32> { r()?; None }", "`?` on `Result` needs a function that returns `Result`, this one returns `Option<i32>`"),
        ("fn f() -> Result<i32, i32> { Ok(r()?) }", "`?` returns the error as it is: it is `F`, and the function returns `i32`"),
        ("fn f() -> Option<i32> { Some(3?) }", "`?` works on `Option<T>` and `Result<T, E>`, found `i64`"),
        ("fn f() -> Option<i32> { o()? }", "must return `Option<i32>`, but its body ends with `i32`"),
        ("fn f() -> ! { }", "must not return"),
        ("fn f() -> ! { return; }", "return value: expected `!`, found `()`"),
        ("inline fn f() -> ! { g(); } fn h() { f(); }", "must not return"),
        ("fn f(x: !) { }", "expected identifier"),
        ("fn f(x: ()) { }", "expected identifier"),
        ("enum L<T> { E, I(T, *T) } fn f(x: L<()>) { }", "`T` in `L<T>` cannot be `()`"),
        ("fn f() { let p: fn(i32) = exit; }", "expected `fn(i32)`, found `fn(i32) -> !`"),
        ("fn f() { if let Some(x) = o() { x } }", "`if` without `else` must have type `()`, found `i32`"),
        ("fn f() -> i32 { if let Some(x) = o() { x } else { true } }", "`if` branches differ: `i32` vs `bool`"),
        ("fn f() { if let x = o() { } }", "`x` is not a constant"),
        ("fn f() { if let Ok(x) = o() { } }", "pattern: expected `Option<i32>`, found `Result<T, E>`"),
        ("fn f() { match o() { Some(()) => {} None => {} } }", "a constant is needed here"),
        ("fn f() { match r() { Ok(_) => {} Err(F::A) => {} } }", "does not handle `Err(F::B)`"),
        ("fn f() { let x = Ok(3); }", "the type `E` in `Result<T, E>` is not known here"),
        ("fn f() { r(); }", "this `Result<i32, F>` may be an `Err`, and nothing looks at it"),
        ("fn f() { let x = r(); x; }", "nothing looks at it"),
        ("fn f() { if true { r() } else { Err(F::A) } }", "must return `()`"),
        ("fn f() { if true { r() } else { Err(F::A) } g(); }", "nothing looks at it"),
        ("fn f() { match 3 { 1 => return, _ => { g(); r() } } g(); }", "nothing looks at it"),
        ("fn f() { while true { r() } }", "nothing looks at it"),
        ("fn f() { loop { r() } }", "nothing looks at it"),
        ("fn f() { for i in 0..3 { r() } }", "nothing looks at it"),
        ("fn f() { while let Some(x) = o() { r() } }", "nothing looks at it"),
        ("inline fn f() -> Result<(), F> { r()?; Ok(()) } fn h() { f(); }", "this `Result<(), F>` may be an `Err`"),
        ("fn Ok() { }", "`Ok` is a variant of `Result` and cannot be a name"),
    ] {
        let e = compile_error(&d, &format!("extern fn exit(c: i32) -> !; enum F {{ A, B(i32) }} fn g() {{}}\nfn o() -> Option<i32> {{ None }} fn r() -> Result<i32, F> {{ Ok(1) }}\n{code}\nfn main() {{}}"));
        assert!(e.contains("error.k:3:") && e.contains(want), "{code}: {e}");
    }
    // what may be dropped: an `Option`, the value of `?`, and a `Result` with `let _`
    numbers("dropped", "fn o() -> Option<i32> { print(1); None } fn r() -> Result<i32, i32> { print(2); Err(5) } fn f() -> Result<(), i32> { o(); let _ = r(); let _ = r(); for i in 0..2 { o() } r()?; print(3); Ok(()) } fn main() { if let Err(e) = f() { print(e); } }", "1 2 2 1 1 2 5");
    numbers("own_result_dropped", "enum Result<T, E> { Ok(T), Err(E) } fn f() -> Result<i32, i32> { print(4); Result::Ok(3) } fn main() { f(); }", "4");
    // types of one's own by these names, and patterns that take everything
    numbers("own_result", "enum Result { A(i32) } fn f() -> Result { Result::A(3) } fn main() { if let Result::A(x) = f() { print(x); } else { print(0); } }", "3");
}

#[test]
fn defer_example() {
    expected_output("defer.k", &[]);
    expected_output("defer.k", &["--debug", "--verify"]);
}

// every way to leave a block: its end, `return`, `?`, `break`, `continue`; in loops, in values, in an
// `inline fn`, inside another `defer`; before a call that does not return, nothing runs
#[test]
fn defer_exits() {
    let code = r#"enum F { Bad(i64) }
static mut log: i64 = 0;
fn say(s: [u8]) { print("{}", s); }
fn order() { defer say("a"); defer { say("b"); say("c"); } say("body"); }
fn early(n: i64) -> i64 {
    defer print("one {}", n);
    if n == 0 { return 10; }
    let m = n * 2;
    defer print("two {}", m);
    if n == 1 { return 11; }
    m
}
fn chk(n: i64) -> Result<i64, F> { if n > 3 { Err(F::Bad(n)) } else { Ok(n) } }
fn tries(n: i64) -> Result<i64, F> {
    let mut v = Vec<i64>::new();
    defer free(v.ptr);
    for i in 0..100 { v.push(i); }
    defer print("len {}", v.len);
    let a = chk(n)?;
    v.push(a);
    let b = chk(n + 1)?;
    v.push(b);
    Ok(v[100] + v[101])
}
fn loops() {
    for i in 0..6 {
        defer print("end {}", i);
        if i == 1 { continue; }
        if i == 4 { break; }
        defer { for k in 0..5 { if k == 1 { break; } print("  k {}", k); } }
        if i == 2 { continue; }
        print("round {}", i);
    }
    let mut n = 0;
    while n < 3 { defer n += 1; if n == 1 { continue; } print("n {}", n); }
    loop { defer n -= 1; if n == 0 { break; } }
    print(n);
}
// the value is read before the `defer` runs; a later variable of the same name is another one
fn value() -> i64 { let mut x = 5; defer { x = 7; log = x; } x }
fn shadow() { let x = 1; defer print("x {}", x); let x = 2; print("x {}", x); }
inline fn inl(n: i64) -> i64 { defer print("inl {}", n); if n > 2 { return n; } n * 100 }
inline fn inl2(n: i64) -> i64 { defer print("inl2 {}", n); n + 1 }
fn uses() -> i64 { defer print("uses {}", inl(9)); let a = inl(1) + inl(3) + inl2(4); if a > 5 { return a; } 0 }
fn blk(c: bool) -> i64 { let r = { defer say("inner"); if c { return 1; } 5 }; say("after"); r }
fn both(c: bool) -> [u8] { defer say("x"); match c { true => return "yes", false => { defer say("in"); "no" } } }
fn nest() { defer { defer say("n2"); say("n1"); } defer { let _ = chk(9); } say("n0"); }
extern fn exit(code: i32) -> !;
fn forever() -> ! { defer say("never"); let mut i = 0; loop { i += 1; if i > 3 { exit(0); } } }
fn main() {
    order();
    print("= {}", early(0)); print("= {}", early(1)); print("= {}", early(2));
    for n in 1..5 { match tries(n) { Ok(x) => print("ok {}", x), Err(F::Bad(x)) => print("bad {}", x) } }
    loops();
    print("{} {}", value(), log);
    shadow();
    print(uses());
    print("{} {}", blk(true), blk(false));
    print("{} {}", both(true), both(false));
    nest();
    forever();
}
"#;
    let want = r#"body
b
c
a
one 0
= 10
two 2
one 1
= 11
two 4
one 2
= 4
len 102
ok 3
len 102
ok 5
len 101
bad 4
len 100
bad 4
round 0
  k 0
end 0
end 1
  k 0
end 2
round 3
  k 0
end 3
end 4
n 0
n 2
-1
5 7
x 2
x 1
inl 1
inl 3
inl2 4
inl 9
uses 9
108
inner
inner
after
1 5
x
in
x
yes no
n0
n1
n2
"#;
    let d = dir("defer_exits");
    let src = source(&d, "t.k", code);
    std::thread::scope(|s| {
        for flags in [&["--verify"][..], &["--debug", "--verify"], &["--opt=none", "--verify"]] {
            let (src, d) = (&src, d.join(flags[0]));
            std::fs::create_dir_all(&d).unwrap();
            s.spawn(move || {
                let d = d.join(flags.len().to_string());
                std::fs::create_dir_all(&d).unwrap();
                for o in both_with(src, &d, flags) {
                    assert_eq!(text(&o.stdout), want, "{flags:?} {}", text(&o.stderr));
                    assert_eq!(o.status.code(), Some(0));
                }
            });
        }
    });
}

// With one way out the code is that of a `free` written by hand. With more, the body is there once
// (written by hand it is there for each).
#[test]
fn defer_machine_code() {
    let d = dir("defer_machine_code");
    let hand = r#"static mut t: i64 = 3;
fn get(k: i64) -> Option<i64> { if t > k { Some(t * k) } else { None } }
fn f(n: i64) -> Option<i64> { let a = alloc::<i64>(n); a[0] = n; let r = a[0] + t; free(a); Some(r) }
fn main() { if let Some(x) = f(2) { print(x); } }
"#;
    let with = r#"static mut t: i64 = 3;
fn get(k: i64) -> Option<i64> { if t > k { Some(t * k) } else { None } }
fn f(n: i64) -> Option<i64> { let a = alloc::<i64>(n); defer free(a); a[0] = n; Some(a[0] + t) }
fn main() { if let Some(x) = f(2) { print(x); } }
"#;
    assert_eq!(machine_code(&d, "hand.k", hand), machine_code(&d, "with.k", with));
    let code = machine_code(&d, "exits.k", r#"static mut t: i64 = 3;
fn get(k: i64) -> Option<i64> { if t > k { Some(t * k) } else { None } }
fn f(n: i64) -> Option<i64> {
    let a = alloc::<i64>(n);
    defer free(a);
    let b = alloc::<i64>(n);
    defer free(b);
    a[0] = get(n)?;
    b[0] = get(n + 1)?;
    let z = get(n - 1)?;
    Some(a[0] + b[0] + z)
}
fn main() { if let Some(x) = f(2) { print(x); } }
"#);
    assert_eq!(code[1].matches("call    *").count(), 4, "2 alloc, 2 free: {}", code[1]);
}

#[test]
fn defer_errors() {
    let d = dir("defer_errors");
    let leave = "cannot leave a `defer`: it runs when its block is already being left";
    let cases = [
        ("let p = alloc::<i32>(1); if p != null { defer free(p); } p[0] = 1;", "nothing follows this `defer` in its block, so it would run right here: a `defer` waits for the end of the `{ }` that it is in".to_string()),
        ("defer return; print(1);", format!("`return` {leave}")),
        ("defer { let x: Option<i32> = None; x?; } print(1);", format!("`?` {leave}")),
        ("for i in 0..3 { defer { if i == 1 { break; } } print(i); }", format!("`break` {leave}")),
        ("for i in 0..3 { defer continue; print(i); }", format!("`continue` {leave}")),
        ("for i in 0..3 { defer { for k in 0..2 { defer break; print(k); } } print(i); }", format!("`break` {leave}")),
        ("defer print(x); let x = 1; print(x);", "unknown variable `x`".to_string()),
        ("defer fre(1); loop {}", "unknown function `fre`".to_string()),
        ("defer r(); print(1);", "this `Result<(), i32>` may be an `Err`, and nothing looks at it: hand it on with `?`, use `match` or `if let`, or write `let _ = ..;` to ignore it".to_string()),
    ];
    for (code, want) in cases {
        let e = compile_error(&d, &format!("fn r() -> Result<(), i32> {{ Ok(()) }} fn main() {{ {code} }}"));
        assert!(e.trim_end().ends_with(&format!("error: {want}")), "{code}\n{e}");
    }
}

// a string literal for `[T]` does not tell what `T` is: it is written, or something else tells it
#[test]
fn text_does_not_tell_the_type() {
    let d = dir("text_does_not_tell_the_type");
    std::fs::copy(example("arena.k"), d.join("arena.k")).unwrap();
    let src = source(&d, "uses.k", r#"
use "arena.k";
struct Span<T> { s: [T], n: i64 }
struct One<T> { s: [T] }
enum E<T> { A([T]), B }
fn has<T>(s: [T], x: T) -> bool { for y in s { if y == x { return true; } } false }
fn count<T>(x: T, s: [T]) -> i64 { let mut n = 0; for y in s { if y == x { n += 1; } } n }
inline fn len<T>(s: [T]) -> i64 { s.len }
fn both<T>(a: [T], b: [T]) -> i64 { a.len + b.len }
fn ptr<T>(x: T) -> i64 { size_of::<T>() }
fn main() {
    let mut a = Arena { .. }; defer release(&a);
    let s = keep::<u8>(&a, "abc"); print(s);
    let t: [u8] = "whole";
    for b in [true, false] { print(keep::<u8>(&a, if b { "yes" } else { t })); print(keep(&a, if b { t } else { "no" })); }
    print(keep::<u8>(&a, match s.len { 3 => "three", _ => { let q = 1; "other" } }));
    print(has::<u8>("abc", 98)); print(has("abc", 'x')); print(count('a', "banana")); print(count::<u8>(97, "banana"));
    print(len::<u8>("hello")); print(both("ab", s)); print(both(s, "")); print(ptr("abc"));
    let x: Span<u8> = Span { s: "span", n: 3 }; print(x.s);
    let y: One<u8> = One { s: "one" }; print(y.s);
    let e: E<u8> = E::A("enum"); if let E::A(z) = e { print(z); }
    print(keep_one(&a, "ptr")[0]);
    print(keep::<u8>(&a, "old"));
}
"#);
    let want = "abc yes whole whole no three 1 0 3 3 5 5 3 8 span one enum ptr old";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" "), want, "{}", text(&o.stderr));
        }
    }
    for (line, want) in [
        ("both(\"ab\", v[..]);", "argument of `both`: expected `[i64]`, found `*u8`"),
        ("has::<u8>(\"abc\", 300);", "300 does not fit in u8"),
        ("has(\"abc\", 98);", "argument of `has`: expected `[i64]`, found `*u8`"),
        ("both(\"ab\", \"c\");", "argument of `both`: expected `[T]`, found `*u8` (a string literal is a `[u8]` only where that type is known: write the types, `both::<..>(..)`)"),
        ("let o = One { s: \"one\" };", "the type `T` in `One<T>` is not known here: write it, as in `let x: One<T> = ..`"),
        ("both(p, p);", "argument of `both`: expected `[T]`, found `*u8`"),
    ] {
        let e = compile_error(&d, &format!("fn has<T>(s: [T], x: T) {{ }}\nfn both<T>(a: [T], b: [T]) {{ }}\nstruct One<T> {{ s: [T] }}\nfn main() {{ let v = [1i64, 2]; let p = \"abc\"; {line} }}"));
        assert!(e.contains(want), "{line}: {e}");
    }
}

// where `T` was found to be `*u8`, comparing two of them would compare addresses: an error
#[test]
fn texts_are_not_compared_by_address() {
    let d = dir("texts_are_not_compared_by_address");
    let fns = r#"
fn has<T>(s: [T], x: T) -> bool { for y in s { if y == x { return true; } } false }
fn same<T>(a: [T], b: [T]) -> bool { a == b }
inline fn less<T>(a: T, b: T) -> bool { a < b }
fn least<T>(s: [T], f: fn(T, T) -> bool) -> T { let mut m = s[0]; for x in s { if f(x, m) { m = x; } } m }
fn find<K, V>(k: K, v: V, x: V) -> bool { v != x }
fn is_null<T>(x: *T) -> bool { x == null }
fn at<T>(x: T, p: *u8, q: *u8) -> bool { p != null && p == q as *void }
"#;
    for (line, op, call) in [
        ("has([\"a\", \"b\"][..], \"b\");", "`T` is `*u8`", "has::<[u8]>(..)"),
        ("let l = [\"a\", \"b\"]; has(l[..], \"b\");", "`T` is `*u8`", "has::<[u8]>(..)"),
        ("same([\"a\"][..], [\"a\"][..]);", "`T` is `*u8`", "same::<[u8]>(..)"),
        ("let l = [\"a\"]; has([l[..]][..], l[..]);", "`T` is `[*u8]`", "has::<[[u8]]>(..)"),
        ("less(\"a\", \"b\");", "`T` is `*u8`", "less::<[u8]>(..)"),
        ("least([\"b\", \"a\"][..], less);", "`T` is `*u8`", "less::<[u8]>(..)"),
        ("find(1, \"a\", \"b\");", "`V` is `*u8`", "find::<.., [u8]>(..)"),
    ] {
        let e = compile_error(&d, &format!("{fns}fn main() {{ {line} }}"));
        let want = format!("this would compare addresses, not text: {op} here. Write the type in the call that decides it: `{call}`");
        assert!(e.contains(&want), "{line}: {e}");
    }
    let src = source(&d, "uses.k", &format!(r#"{fns}
fn main() {{
    let p = "x"; let q = p;
    print("{{}} {{}}", has::<[u8]>(["a", "b"][..], "b"), has::<[u8]>(["a", "b"][..], "c"));
    print("{{}} {{}}", less::<[u8]>("a", "b"), least::<[u8]>(["b", "a"][..], less));
    print("{{}} {{}} {{}}", is_null(&p), at("a", p, q), p == q);
}}
"#));
    for o in both_with(&src, &d, &["--debug", "--verify"]) {
        assert_eq!((text(&o.stdout).as_str(), text(&o.stderr).as_str()), ("1 0
1 a
0 1 1
", ""));
    }
}

// `format(f, x, "..", ..)`: `f(x, length)` gives the memory
#[test]
fn format_where_a_function_says() {
    let d = dir("format_where_a_function_says");
    std::fs::copy(example("arena.k"), d.join("arena.k")).unwrap();
    let src = source(&d, "uses.k", r#"
use "arena.k" as arena;
struct Fixed { at: *u8, used: i64, size: i64, calls: i64 }
fn from(f: *Fixed, n: i64) -> [u8] {
    f.calls += 1;
    let start = f.used;
    f.used = min(start + n, f.size);
    f.at[start..f.used]
}
fn long(p: *u8, n: i64) -> [u8] { p[0..n + 5] }
inline fn at_end(v: *Vec<u8>, n: i64) -> [u8] {
    let from = v.len;
    for i in 0..n { v.push(0); }
    return v[0][from..];
}
fn line<A>(room: fn(A, i64) -> [u8], to: A, n: i64) -> [u8] { format(room, to, "line {}", n) }
inline fn show<A>(room: fn(A, i64) -> [u8], to: A, n: i64) -> [u8] { format(room, to, "show {}", n) }
fn next(n: *i64) -> i64 { n[0] += 1; n[0] }
fn find(a: *arena::Arena, n: i64) -> Option<[u8]> {
    if n == 0 { return None; }
    Some(format(arena::room, a, "found {}", n))
}
fn main() {
    more();
    let mut a = arena::Arena { .. }; defer arena::release(&a);
    let s = format(arena::room, &a, "{}<{}>", "Map", 5u8);
    let t = format(arena::room, &a, "{:.2} {:c} {:08x} {}", 1.5, 'x', 255, s);
    print("{}|{}|{}", s, t, t.ptr as i64 - s.ptr as i64 - s.len);
    print("[{}] [{}]", format(arena::room, &a, ""), format(arena::room, &a, "plain {{}}"));
    let mut all = Vec<[u8]>::new(); defer free(all.ptr);
    for i in 0..3000 { all.push(format(arena::room, &a, "name {}", i)); }
    let mut bad = 0;
    for x in all, i in 0.. { let mut b = [0u8; 32]; let n = format(b[..], "name {}", i); if x != b[..n] { bad += 1; } }
    print("{} bad, {}", bad, all[2999]);
    let mut b = [7u8; 10];
    let mut f = Fixed { at: &b[0], size: 9, .. };
    print("{}|{}|{}|{}", format(from, &f, "ab{}", "cd"), format(from, &f, "1234あ{}", "い"), format(from, &f, "{}", 5), f.calls);
    print("{} {}", f.used, b[9]);
    let mut c = [0u8; 20];
    print("{}", format(long, &c[0], "{}!", "long"));
    let mut v = Vec<u8>::new(); defer free(v.ptr);
    v.append("first ");
    print("{}|{}", format(at_end, &v, "{}.", 1), v[..]);
    print("{} {}", line(arena::room, &a, 3), show(arena::room, &a, 4)); let mut n = 0;
    print("{} {}", format(arena::room, &a, "{} {} {}", next(&n), next(&n), n), n);
    if let Some(x) = find(&a, 7) { print(x); }
}
fn more() {
    let mut a = arena::Arena { .. }; defer arena::release(&a);
    let mut v = Vec<u8>::new(); defer free(v.ptr);
    let mut bad = 0;
    for i in 0..300 {
        let t = format(arena::room, &a, "{}é", v[..]);
        if t[..i] != v[..] || t.len != i + 2 || t[i] != 0xC3 || t[i + 1] != 0xA9 { bad += 1; }
        let mut b = [0u8; 200];
        let mut f = Fixed { at: &b[0], size: 150, .. };
        let u = format(from, &f, "{}é", v[..]);
        if u.len != (if i <= 148 { i + 2 } else if i <= 150 { i } else { 150 }) || b[150] != 0 { bad += 1; }
        v.push('a');
    }
    print("{} bad", bad);
}
"#);
    let want = "0 bad\nMap<5>|1.50 x 000000ff Map<5>|0\n[] [plain {}]\n0 bad, name 2999\nabcd|1234||3\n9 7\nlong!\n1.|first 1.\nline 3 show 4\n1 2 2 2\nfound 7\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout).as_str(), text(&o.stderr).as_str()), (want, ""));
        }
    }
    for (line, want) in [
        ("format(bad, &a, \"x\");", "`bad`, which gives `format` its memory: expected `fn(*Arena, i64) -> [u8]`, found `fn(*Arena, i32) -> [u8]`"),
        ("format(room, &a.used, \"x\");", "expected `fn(*i64, i64) -> [u8]`, found `fn(*Arena, i64) -> [u8]`"),
        ("format(room, &a, \"{}\");", "the format string has 1 `{}`, but 0 value(s) are given"),
        ("format(room, &a, a.block);", "write `format(buffer, size,"),
    ] {
        let e = compile_error(&d, &format!("use \"arena.k\";\nfn bad(a: *Arena, n: i32) -> [u8] {{ room(a, 3) }}\nfn main() {{ let mut a = Arena {{ .. }}; {line} }}"));
        assert!(e.contains(want), "{line}: {e}");
    }
}

// `f([a, b][..])`: an argument can be a slice of an array that has no name
#[test]
fn slices_of_arrays_without_names() {
    let d = dir("slices_of_arrays_without_names");
    let src = source(&d, "uses.k", r#"
struct P { a: [i32; 3], n: i64 }
struct G { t: [u8], k: i32 }
fn show(l: [[u8]]) -> i64 { for x in l { print(x); } l.len }
fn sum<T>(l: [T]) -> T { let mut s = l[0]; for x in l[1..] { s += x; } s }
inline fn twice<T>(l: [T]) -> T { sum(l) + sum(l) }
inline fn first(l: [i32]) -> i32 { return l[0]; }
fn has<T>(l: [T], x: T) -> bool { for y in l { if y == x { return true; } } false }
fn table(k: i32) -> [i32; 4] { [k, k + 1, k + 2, k + 3] }
fn make() -> P { P { a: [7, 8, 9], n: 1 } }
fn same<T>(l: [T]) -> [T] { l }
fn names<T>(l: [T]) -> i64 { size_of::<T>() }
fn down(n: i32) -> i32 { if n == 0 { 0 } else { sum([n, down(n - 1)][..]) } }
fn total(l: [G]) -> i64 { let mut n = 0; for g in l { n += g.t.len + g.k as i64; } n }
fn next(n: *i32) -> i32 { n[0] += 1; n[0] }
fn main() {
    let w: [u8] = "word"; let p = "ptr";
    print(show(["a", w][..])); print(show(["x", "y", "z"][1..]));
    let x = 2.5f32;
    print("{} {} {}", sum([1, 2, 3][..]), sum([1.0, x][..]), twice([1.5, 2.0][..]));
    print("{} {}", first([4, 5][..]), first([4, 5][1..]));
    print("{} {}", has([1, 2, 3][..], 3u8), has::<[u8]>(["a", "b"][..], "b"));
    print("{} {} {}", sum(table(3)[..]), sum(table(3)[1..3]), sum(make().a[..]));
    print("{} {} {} {}", names(["a", p][..]), names(["a", "b"][..]), names::<[u8]>(["a", "b"][..]), sum([5i16; 4][..]));
    print("{} {}", first([0; 3][..]), down(10));
    print(total([G { t: "ab", k: 1 }, G { t: "c", k: 2 }][..]));
    let mut v = Vec<u8>::new(); defer free(v.ptr);
    v.append(['a', 'b', 'c'][..]); v.append([100, 101][1..]); print(v[..]);
    let mut t = 0;
    for i in 0..1000 { let s = same([i, i * 2][..]); t += s[0] + s[1]; }
    print(t);
    let mut n = 0i32;
    let a = same([next(&n), next(&n)][..]); let b = same([next(&n), next(&n)][..]);
    print("{} {} {} {}", a[0], a[1], b[0], b[1]);
}
"#);
    let want = "a\nword\n2\ny\nz\n2\n6 3.5 7\n4 5\n1 1\n18 9 24\n8 8 16 20\n0 55\n6\nabce\n1498500\n1 2 3 4\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout).as_str(), text(&o.stderr).as_str()), (want, ""));
        }
    }
    let temporary = "cannot take a slice of a temporary array, except as an argument (store it in a variable first)";
    for (line, want) in [
        ("let s = [1, 2][..];", temporary),
        ("f(if true { [1, 2][..] } else { [3][..] });", temporary),
        ("f([1, 2.5][..]);", "array element: expected `i32`, found `f64`"),
        ("f([1, 2][1..3]);", "range 1..3 is out of bounds for `[i32; 2]`"),
    ] {
        let e = compile_error(&d, &format!("fn f(l: [i32]) {{ }}\nfn main() {{ {line} }}"));
        assert!(e.contains(want), "{line}: {e}");
    }
    let e = compile_error(&d, "fn f() -> [i32] { return [1, 2][..]; }\nfn main() { f(); }");
    assert!(e.contains(temporary), "{e}");
}

// `text: Format`: a function that takes a format string and its values
#[test]
fn functions_that_take_a_format() {
    let d = dir("functions_that_take_a_format");
    std::fs::copy(example("arena.k"), d.join("arena.k")).unwrap();
    let src = source(&d, "uses.k", r#"
use "arena.k" as arena;
extern fn exit(code: i32) -> !;
struct Log { out: Vec<u8>, n: i64 }
fn note(l: *Log, text: Format) { l.n += 1; l.out.format("{}: {}\n", l.n, text); }
fn plain(text: Format) { print(text); }
fn wrap(depth: i32, text: Format) { if depth == 0 { print("({})", text); } else { wrap(depth - 1, "<{} {}>", depth, text); } }
fn two(a: i32, text: Format) { print("{} {} {}", text, a, text); }
inline fn quick(k: i32, text: Format) { if k > 0 { print("quick {}: {}", k, text); } }
inline fn early(k: i32, text: Format) -> i32 { if k > 0 { plain(text); return k; } plain("none of {}", text); 0 }
fn pass(text: Format) { quick(1, text); plain(text); note_all(text); }
fn note_all(text: Format) { print("[{}]", text); }
fn say<T>(x: T, text: Format) -> T { print("{} = {}", text, x); x }
inline fn sayi<T>(x: T, text: Format) -> T { print("{} = {}", text, x); x }
fn made(a: *arena::Arena, text: Format) -> [u8] { format(arena::room, a, text) }
fn into(b: [u8], text: Format) -> i64 { format(b, text) + format(&b[0], b.len, "{}!", text) }
fn unused<T>(x: T, text: Format) { print(text); }
fn next(n: *i32) -> i32 { n[0] += 1; n[0] }
fn count(v: *Vec<u8>, text: Format) -> i64 { let n = v.len; v.format(text); v.len - n }
fn fail(at: i64, text: Format) -> ! { print("line {}: {}", at, text); exit(0) }
fn need(x: Option<i32>, name: [u8]) -> i32 { let Some(n) = x else { fail(7, "{}: no such name", name) }; n }
fn main() {
    let name: [u8] = "name"; let p = "ptr";
    plain("no values {{}}"); plain("{} {} {:.2} {:c} {:04x} {}", name, 5u8, 1.5, 'x', 255, p);
    wrap(0, "a"); wrap(3, "{}", name);
    two(4, "{}", 1); quick(2, "{}{}", name, 3); quick(0, "never");
    print("{} {}", early(3, "early {}", 1), early(0, "early {}", 2));
    pass("{:6}|", 1);
    say(2.5, "{} {}", name, 1); say(name, "s"); print(sayi(3u8, "i {}", 1));
    let mut n = 0i32; two(next(&n), "{} {}", next(&n), next(&n)); print(n);
    let mut l = Log { .. }; defer free(l.out.ptr);
    for i in 0..200 { note(&l, "{} of {}", i, "é"); }
    print("{} {}", l.out.len, l.out[l.out.len - 14..]);
    let mut a = arena::Arena { .. }; defer arena::release(&a);
    let s = made(&a, "{}-{}", name, 12); let long = made(&a, "{}{}{}", l.out[..100], s, l.out[..100]);
    print("{} {} {}", s, long.len, long[100..107]);
    let mut b = [0u8; 12]; print("{} {}", into(b[..], "{}", "0123456789"), b[..]);
    let mut v = Vec<u8>::new(); defer free(v.ptr);
    print(count(&v, "{}", 123)); print(count(&v, "{}{}", v[..], v[..])); print(v[..]);
    print(need(Some(4), "x")); need(None, "y");
}
"#);
    let want = "no values {}\nname 5 1.50 x 00ff ptr\n(a)\n(<1 <2 <3 name>>>)\n1 4 1\nquick 2: name3\nearly 1\nnone of early 2\n3 0\nquick 1:      1|\n     1|\n[     1|]\nname 1 = 2.5\ns = name\ni 1 = 3\n3\n2 3 1 2 3\n3\n2782 00: 199 of é\n\nname-12 207 name-12\n21 0123456789! \n3\n6\n123123123\n4\nline 7: y: no such name\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout).as_str(), text(&o.stderr).as_str()), (want, ""));
        }
    }
    let only = "`text` is a `Format`: it can only stand where a format string does, for a `{}`, or as the argument for another `Format`";
    let last = "a `Format` can only be the last parameter of an `fn` that is not `extern`";
    // in a function that has one, in `main`, and beside them
    for (inside, main, beside, want) in [
        ("let t = text;", "", "", only),
        ("let p = &text; print(text);", "", "", only),
        ("let g = [text];", "", "", only),
        ("for x in text { }", "", "", only),
        ("print(\"{:20}\", text);", "", "", "cannot print `Format` in a width or in hexadecimal"),
        ("print(text, a);", "", "", "a `Format` has its values already"),
        ("", "f(1);", "", "`f` takes 1 argument(s) and then a format string with its values, 1 given"),
        ("", "f(1, \"{}\");", "", "the format string has 1 `{}`, but 0 value(s) are given"),
        ("", "f(1, \"x\", 2);", "", "the format string has 0 `{}`, but 1 value(s) are given"),
        ("", "let s: [u8] = \"x\"; f(1, s);", "", "argument of `f`: a `Format` starts with a string literal"),
        ("", "let x: Format = \"x\";", "", last),
        ("", "", "fn g(t: Format, b: i32) { }", last),
        ("", "", "fn g<T>(t: Format, b: T) { }", last),
        ("", "", "fn g() -> Format { }", last),
        ("", "", "struct S { t: Format }", last),
        ("", "", "extern fn g(t: Format) { }", last),
        ("", "", "fn g(h: fn(Format)) { }", last),
    ] {
        let e = compile_error(&d, &format!("fn f(a: i32, text: Format) {{ {inside} }}\nfn main() {{ {main} }}\n{beside}"));
        assert!(e.contains(want), "{inside}{main}{beside}: {e}");
    }
    // a type of the program with that name
    let src = source(&d, "own.k", "struct Format { a: i32 }\nfn f(x: Format) { print(x.a); }\nfn main() { f(Format { a: 5 }); }");
    for o in both(&src, &d) {
        assert_eq!(text(&o.stdout), "5\n");
    }
}

// `v[..]`, `v[from..]` and `for x in v`, where `v` points to a `Vec`, a slice or an array
#[test]
fn elements_behind_a_pointer() {
    expected_output("errors.k", &[]);
    expected_output("errors.k", &["--debug", "--verify"]);
    let d = dir("elements_behind_a_pointer");
    let src = source(&d, "uses.k", r#"
struct B { all: *Vec<i32>, s: *[u8] }
fn tail(v: *Vec<u8>, from: i64) -> [u8] { v[0][from..] }
fn sum<T>(l: [T], none: T) -> T { let mut n = none; for x in l { n += x; } n }
fn all(v: *Vec<i32>) -> i32 { let mut n = 0i32; for x in v[0] { n += x; } for x in v[0][1..] { n += x * 100; } n }
fn grow(v: *Vec<i32>) { for mut x in v[0] { x += 1; } v.append(v[0][..]); }
fn main() {
    let mut v = Vec<u8>::new(); defer free(v.ptr);
    v.append("some text"); let p = &v;
    print("{}|{}|{}", tail(p, 5), p[0][..], p[0][4..].len);
    let mut n = Vec<i32>::new(); defer free(n.ptr);
    n.append([1, 2, 3][..]); print(all(&n)); grow(&n); print("{} {}", n.len, sum(n[..], 0));
    print(sum((&n)[0][3..], 0));
    let mut s = v[..4]; let b = B { all: &n, s: &s };
    print("{} {}", b.s[0][1..], sum(b.all[0][4..], 0));
    let mut a = [5i32, 6, 7]; let q = &a;
    for mut x in q[0], i in 0i32.. { x = x * i; } print("{} {}", sum(q[0][1..], 0), a[2]);
    let many = alloc::<Vec<u8>>(3); defer free(many);
    many[1].append("one"); let m = many[1..3]; print("{} {}", m.len, m[0][..]); free(many[1].ptr);
    print(many[0..2][1].len);
}
"#);
    let want = "text|some text|5\n506\n6 18\n9\nome 7\n20 14\n2 one\n3\n";
    for flags in [&["--verify"][..], &["--debug", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!((text(&o.stdout).as_str(), text(&o.stderr).as_str()), (want, ""));
        }
    }
    for (line, want) in [
        ("let p = &n[0]; print(p[1..].len);", "a pointer does not know how many elements there are"),
        ("let v = &n; let s: [i32] = v[0..1];", "expected `[i32]`, found `[Vec<i32>]` (of a pointer to a `Vec`, `v[0][a..b]` is a slice of the elements)"),
        ("let v = &a; print(v[0][4..].len);", "range 4..3 is out of bounds for `[i64; 3]`"),
        // a pointer does not stand for the elements of what it points to
        ("let v = &n; print(v[1..].len);", "this is a pointer to a `Vec<i32>`: take the slice of what it points to (`p[0][a..]`)"),
        ("let v = &n; let s: [i32] = v[..];", "this is a pointer to a `Vec<i32>`: take the slice"),
        ("let v = &a; print(v[..].len);", "this is a pointer to a `[i64; 3]`: take the slice"),
        ("let s = n[..]; let v = &s; print(v[1..].len);", "this is a pointer to a `[i32]`: take the slice"),
        ("let v = &n; for x in v { }", "this is a pointer to a `Vec<i32>`: go over what it points to (`p[0]`)"),
        ("let v = &a; for x in v { }", "this is a pointer to a `[i64; 3]`: go over"),
    ] {
        let e = compile_error(&d, &format!("fn main() {{ let mut a = [1, 2, 3]; let mut n = Vec<i32>::new(); {line} }}"));
        assert!(e.contains(want), "{line}: {e}");
    }
    let src = source(&d, "range.k", "fn main() { let mut n = Vec<i32>::new(); n.push(1);\n let v = &n; print(v[0][9..].len); }");
    for o in crashes(&src, &d, &["--debug"]) {
        let e = text(&o.stderr);
        assert!(e.contains("range 9..1 is out of bounds") && e.contains("range.k:2"), "{e}");
    }
}

// numbers without a type (see src/codegen/later.rs)
#[test]
fn number_types() {
    expected_output("number_types.k", &[]);
    expected_output("number_types.k", &["--debug", "--verify"]);
}

#[test]
fn number_type_errors() {
    let d = dir("number_type_errors");
    for (code, line, want) in [
        ("let n = 0;\na(n);\nb(n);", 6, "expected `i64`, found `i32` (the number has the type `i32` because of its use on line 5)"),
        ("let n = 0;\nb(n);\na(n);", 5, "expected `i64`, found `i32` (the number has the type `i32` because of its use on line 6)"),
        ("let n = 300;\nc(n);", 4, "300 does not fit in u8 (the number has the type `u8` because of its use on line 5)"),
        ("let mut n = 0; let x = 1i32; let y = 2i64;\nn += x;\nn += y;", 6, "operands of Add differ: `i32` vs `i64` (use `as` to convert) (the number has the type `i32` because of its use on line 5)"),
        ("let v = [0; 2];\nlet p = &v[0]; let q: *i32 = p;\nlet r: *i64 = p;", 6, "expected `*i64`, found `*i32` (the number has the type `i32` because of its use on line 5)"),
        ("for i in 0..300 {\nc(i); }", 4, "300 does not fit in u8 (the number has the type `u8` because of its use on line 5)"),
        ("let v = [0, 1];\nlet n = v[..].len; a(n);", 5, "expected `i32`, found `i64`"),
        ("let v = Some(0);\noa(v);\nob(v);", 6, "expected `Option<i64>`, found `Option<i32>` (the number has the type `i32` because of its use on line 5)"),
        ("let v = P { a: 1, b: 300 };\npc(v);", 4, "300 does not fit in u8 (the number has the type `u8` because of its use on line 5)"),
        ("let v = Some(0);\nif let Some(n) = v { c(n); }\nif let Some(n) = v { b(n); }", 6, "expected `i64`, found `u8` (the number has the type `u8` because of its use on line 5)"),
        ("let v = P { a: 1, b: 2 };\na(v.a);\na(v.b); c(v.b);", 6, "expected `u8`, found `i32` (the number has the type `i32` because of its use on line 6)"),
        ("let v = Some(0i64);\noa(v);", 5, "expected `Option<i32>`, found `Option<i64>`"),
        ("let v = Some(0.5);\noa(v);", 5, "expected `Option<i32>`, found `Option<f64>`"),
        ("let v = P { a: 1, b: 2i64 };\npc(v);", 5, "expected `P<i32, u8>`, found `P<i64, i64>`"),
        ("let v = None;", 4, "the type `T` in `Option<T>` is not known here"),
        ("let n = 0;\nf(n);", 5, "expected `f32`, found `i64`"),
        ("let n = 0i64;\na(n);", 5, "expected `i32`, found `i64`"),
        ("let n = 'a';\na(n);", 5, "expected `i32`, found `u8`"),
    ] {
        let e = compile_error(&d, &format!("fn a(x: i32) {{}} fn b(x: i64) {{}}\nfn c(x: u8) {{}} fn f(x: f32) {{}} fn oa(x: Option<i32>) {{}} fn ob(x: Option<i64>) {{}} struct P<A, B> {{ a: A, b: B }} fn pc(x: P<i32, u8>) {{}}\nfn main() {{\n{code}\n}}\n"));
        assert!(e.contains(&format!("error.k:{line}:")) && e.contains(want), "{code}: {e}");
    }
}

// What does not fit in 8 registers for integers and 8 for floats is returned in memory. (The numbers
// were worked out by another program.)
#[test]
fn large_values() {
    let d = dir("large_values");
    let code = r#"
struct I8 { a: [i64; 8] }
struct I9 { a: [i64; 9] }
struct Mix { a: [i64; 8], x: [f64; 8] }              // 8 of each kind: the most that fits in registers
struct F9 { x: [f32; 9] }
struct Odd { a: u8, b: i16, x: f64, c: [i32; 7], p: *i64, y: f32, s: [u8] }
struct V { m: [f32x8; 5], n: u8 }
enum Shape { Nothing, Big(I9), Pair { a: I8, b: f64 }, Word([u8]) }
enum Bad { Small(i64), Long(I9) }

fn i8s(n: i64) -> I8 { let mut r = I8 { .. }; for i in 0..8 { r.a[i] = n + i; } r }
fn i9s(n: i64) -> I9 { let mut r = I9 { .. }; for i in 0..9 { r.a[i] = n + i; } r }
fn mix(n: i64) -> Mix { let mut r = Mix { a: i8s(n).a, .. }; for i in 0..8 { r.x[i] = (n + i) as f64 * 0.5; } r }
fn f9(n: f32) -> F9 { F9 { x: [n, n + 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, n * 2.0] } }
fn odd(a: u8, s: [u8], p: *i64) -> Odd { Odd { a: a, b: -3, x: 1.25, c: [1, 2, 3, 4, 5, 6, a as i32], p: p, y: 0.5, s: s } }
fn vecs(x: f32) -> V { V { m: [splat::<f32x8>(x), splat::<f32x8>(1.0), splat::<f32x8>(2.0), splat::<f32x8>(3.0), splat::<f32x8>(x + 4.0)], n: 7 } }
fn sum(s: [i64]) -> i64 { let mut t = 0; for x in s { t = t * 3 + x; } t }
fn total(a: I9, b: I9) -> i64 { sum(a.a[..]) - 2 * sum(b.a[..]) }
fn twice(a: I9) -> I9 { let mut r = a; for mut x in r.a { x *= 2; } r }
fn table() -> [i64; 40] { let mut t = [0; 40]; for i in 0..40 { t[i] = i * i; } t }

// `return`, `?` and the end of the body, with and without a `defer`
fn checked(n: i64) -> Result<I8, Bad> {
    if n < 0 { return Err(Bad::Small(n)); }
    if n > 100 { return Err(Bad::Long(i9s(n))); }
    Ok(i8s(n))
}
fn through(n: i64, log: *i64) -> Result<I9, Bad> {
    defer log[0] += 1;
    if n == 7 { return Ok(i9s(700)); }
    let a = checked(n)?;
    defer log[0] += 10;
    let b = checked(n + 50)?;
    Ok(I9 { a: [a.a[0], b.a[0], a.a[7], b.a[7], 0, 0, 0, 0, 1] })
}
fn show(r: Result<I9, Bad>) {
    match r {
        Ok(v) => print("ok {}", sum(v.a[..])),
        Err(Bad::Small(n)) => print("small {}", n),
        Err(Bad::Long(v)) => print("long {}", sum(v.a[..])),
    }
}
fn shape(k: i64) -> Shape {
    match k { 0 => Shape::Nothing, 1 => Shape::Big(i9s(5)), 2 => Shape::Pair { a: i8s(2), b: 0.75 }, _ => Shape::Word("word") }
}
// each call has a place of its own while others are active
fn down(n: i64) -> I9 {
    if n == 0 { return i9s(0); }
    let a = down(n - 1);
    let b = down(n - 1);
    let mut r = a;
    for mut x in r.a, y in b.a, i in 0.. { x += y + i * n; }
    r
}
inline fn larger(a: I9, b: I9) -> I9 { if a.a[0] > b.a[0] { return a; } b }
fn both(x: i64) -> I9 { larger(i9s(x), i9s(10)) }
fn made<T>(x: T, n: i64) -> Option<[T; 12]> { if n == 0 { None } else { Some([x; 12]) } }
fn apply(f: fn(I9) -> I9, x: I9) -> I9 { f(f(x)) }

// What a C function does that returns a large struct: it gets the address first, and gives it back.
extern fn c_i9(to: *I9, n: i32, x: f64) -> *I9 { to[0] = i9s(n as i64 + x as i64); to }
struct Small3 { a: u8, b: u8, c: u8 }
extern fn c_small(to: *Small3, n: i64) -> *Small3 { to[0] = Small3 { a: n as u8, b: 2, c: 3 }; to }

fn main() -> i64 {
    print("{} {}", sum(i8s(1).a[..]), sum(i9s(1).a[..]));
    let m = mix(3);
    print("{} {} {}", sum(m.a[..]), m.x[0], m.x[7]);
    let f = f9(1.5);
    print("{} {} {}", f.x[0], f.x[1], f.x[8]);
    let mut n = 42;
    let o = odd(200, "text", &n);
    print("{} {} {} {} {} {} {} {}", o.a, o.b, o.x, o.c[0], o.c[6], o.p[0], o.y, o.s);
    let v = vecs(0.5);
    print("{} {} {}", hsum(v.m[0]), hsum(v.m[4]), v.n);
    print(total(i9s(1), i9s(100)));
    let mut x = i9s(1);
    x = twice(twice(x));
    print(sum(x.a[..]));
    let p = alloc::<I9>(3);
    defer free(p);
    p[1] = i9s(4);
    p[1] = twice(p[1]);
    p[2] = twice(p[1]);
    print("{} {} {} {}", p[0].a[8], sum(p[1].a[..]), sum(p[2].a[..]), twice(p[1]).a[8]);
    print("{} {}", table()[39], table()[2]);
    let mut log = 0;
    for k in [1, 60, -1, 7, 200] { show(through(k, &log)); }
    print(log);
    for k in 0..4 {
        match shape(k) {
            Shape::Nothing => print("nothing"),
            Shape::Big(b) => print(sum(b.a[..])),
            Shape::Pair { a, b } => print("{} {}", sum(a.a[..]), b),
            Shape::Word(w) => print(w),
        }
    }
    print(sum(down(6).a[..]));
    print("{} {}", both(3).a[8], both(30).a[8]);
    let Some(w) = made("ab", 1) else { return 1; };
    print("{} {}", w[11], made(1.5, 0) == None);
    print(sum(apply(twice, i9s(1)).a[..]));
    i9s(1);
    let g = c_i9 as fn(i32, f64) -> I9;
    print("{} {}", sum(g(3, 4.5).a[..]), total(g(1, 0.0), g(99, 1.0)));
    let h = c_small as fn(i64) -> Small3;
    print("{} {}", h(300).a, h(5).c);
    0
}
"#;
    let want = "\
4916 14757
11476 1.5 5
1.5 2.5 3
200 -3 1.25 1 200 42 0.5 text
4 36 7
-1963275
59028
0 88560 177120 48
1521 4
ok 138025
long 1087426
small -1
ok 6893616
long 1973116
25
nothing
54121
8196 0.75
word
904544
18 38
ab 1
59028
73803 -1963275
44 3
";
    // `c_small` gets the place for its result as Windows gives it; on Linux 3 bytes are returned in a register
    let (code, want) = if cfg!(windows) { (code.to_string(), want) } else { (code.replace("    print(\"{} {}\", h(300).a, h(5).c);\n", ""), want.strip_suffix("44 3\n").unwrap()) };
    let src = source(&d, "large_values.k", &code);
    for flags in [&["--verify"][..], &["--debug", "--verify"], &["--opt=none", "--verify"]] {
        for o in both_with(&src, &d, flags) {
            assert_eq!(text(&o.stderr), "");
            assert_eq!(text(&o.stdout), want);
            assert_eq!(o.status.code(), Some(0));
        }
    }
}

// An `f32x8` in memory is at a multiple of 32, also on the stack, which is only aligned to 16. (`low`: what is left of
// an address after that.)
#[cfg(windows)]
#[test]
fn f32x8_on_the_stack() {
    let code = r#"
struct V { a: [f32x8; 2], n: u8 }
enum E { A(f32x8), B(i64) }
fn low(p: *void) -> i64 { let mut a = p; let q = &a as *u8; q[0] as i64 % 32 }
fn lane(v: f32x8) -> f32 { let mut v = v; v[2] += 0.5; v[2] }
fn pick(v: [f32x8; 3], i: i64) -> f32 { hsum(v[i]) }
fn set(p: *f32x8, x: f32) { p[0] = p[0] * splat::<f32x8>(x); }
fn all_of(s: [f32x8]) -> f32 { let mut t = 0.0f32; for x in s { t += hsum(x); } t }
fn down(n: i64, x: f32) -> i64 {
    let mut v = splat::<f32x8>(x);
    let mut odd = [n as u8; 5];
    odd[n % 5] = 1;
    set(&v, 2.0);
    let bad = low(&v);
    if n == 0 { return bad + hsum(v) as i64 + odd[0] as i64 - 1; }
    bad + down(n - 1, x)
}
// what a C function does that takes and returns such a struct: it gets addresses
extern fn c_v(to: *V, v: *V, n: i32) -> *V { print(low(to) + low(v)); to[0] = v[0]; to[0].n = n as u8; to[0].a[1] = v[0].a[0] + 1.0; to }
fn main() {
    let x = f32x8(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0);
    print(lane(x));
    let mut a = [x, x * 2.0, splat::<f32x8>(1.0)];
    for i in 0..3 { a[i] = a[i] + 1.0; print(hsum(a[i])); print(low(&a[i])); }
    print(pick(a, 1));
    let mut s = V { a: [x, x], .. };
    for i in 0..2 { s.a[i] = splat::<f32x8>(i as f32); }
    set(&s.a[1], 3.0);
    print(hsum(s.a[0]) + hsum(s.a[1]));
    print(low(&s));
    print(all_of([x, x + 1.0][..]));
    print(down(9, 1.5));
    let m = x > 4.0; let mut w: i32x8 = 3; w[2] = 7; set(&a[2], 2.0);
    print(hsum(a[2])); print(w[2] + w[3]); print(any(m));
    let mut e = E::A(x); let p = &e;
    match p { E::A(mut v) => { v[2] = 10.0; print(hsum(v)); print(low(&v)); } _ => {} }
    let f = c_v as fn(V, i32) -> V;
    let r = f(V { a: [x, x], n: 1 }, 5);
    print("{} {} {}", r.n, hsum(r.a[0]), hsum(r.a[1]));
}
"#;
    numbers("f32x8_on_the_stack", code, "3.5 44 0 80 0 16 0 80 24 0 80 24 32 10 1 43 0 0 5 36 44");
}
