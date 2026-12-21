// Runs koto programs, as `koto run` and as an .exe, and checks what they print.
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

// the program run by the JIT and as an .exe
fn both(src: &Path, dir: &Path) -> [Output; 2] {
    both_with(src, dir, &[])
}

fn both_with(src: &Path, dir: &Path, flags: &[&str]) -> [Output; 2] {
    let exe = build(src, dir, flags);
    [output(command(Path::new(KOTO)).arg(src).args(flags)), output(&mut command(&exe))]
}

fn source(dir: &Path, name: &str, code: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, code).unwrap();
    p
}

fn compile_error(dir: &Path, code: &str) -> String {
    let o = output(command(Path::new(KOTO)).arg(source(dir, "error.k", code)));
    assert_eq!(o.status.code(), Some(1), "should not compile: {code}");
    text(&o.stderr)
}

#[test]
fn print_and_format() {
    expected_output("print.k", &[]);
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

#[test]
fn crash_division() {
    let illegal = 0xC000_001Du32 as i32;
    crash("crash_div", "fn div(a: i32, b: i32) -> i32 {\n    a / b }\nfn main() { print(div(6, 3)); print(div(6, 0)); }\n",
        illegal, "koto: crashed: integer division by zero\n  at div (t.k:2)\n  at main (t.k:3)\n");
}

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
    let in_library = code.replace("p[1] = 5;", "RtlFillMemory(p as *u8 + 4, 100, 1);");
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

#[test]
fn out_of_memory() {
    crash("out_of_memory", "fn get(n: i64) -> *u8 {\n    alloc::<u8>(n) }\nfn main() {\n    get(1 << 60);\n}\n", 3,
        "koto: out of memory (alloc of 1152921504606846976 bytes)\n  at get (t.k:2)\n  at main (t.k:4)\n");
}

// frames far larger than a page work, and an overflow with them is still called that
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
    ] {
        let e = compile_error(&d, &format!("static table: [i32; 3] = [1, 2, 3];\nstatic mut grid: [[i32; 2]; 2];\nfn main() {{ let a = [1i32, 2, 3, 4]; let s = a[..]; {line} }}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
}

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
        ("take([1i32, 2][..]);", "cannot take a slice of a temporary array (store it in a variable first)"),
        ("take(7[..]);", "only arrays, slices and pointers have slices, found `i64`"),
        ("take(a[0.5..]);", "the ends of a slice must be integers, found `f64`"),
        ("let mut s = a[..]; s.len = 9;", "cannot assign to a temporary value"),
        ("print(a[..].size);", "a slice has `.ptr` and `.len`, no `size`"),
        ("print(a[..] == a[..]);", "Eq is not defined for `[i32]` (write a function)"),
        ("print(a[..]);", "cannot print `[i32]`"),
        ("abs_c(a[..]);", "argument of `abs_c`: expected `*i32`, found `[i32]` (`s.ptr` is the pointer in a slice `s`)"),
    ] {
        let e = compile_error(&d, &format!("const FIVE: i64 = 5;\nextern fn abs_c(p: *i32) -> i32;\nfn take(s: [i32]) {{}}\nfn main() {{ let a = [1i32, 2, 3, 4]; {line} }}"));
        assert!(e.trim_end().ends_with(&format!("error: {message}")), "{line}\n{e}");
    }
    let e = compile_error(&d, "extern fn puts(s: [u8]) -> i32;\nfn main() {}");
    assert!(e.contains("`[u8]` cannot cross the C calling convention"), "{e}");
}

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
        ("let s = (alloc::<f32>(10) + 7)[0..4];", "range 0..4 is out of bounds: the pointer is at element 7 of 10"),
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

#[test]
fn debug_alloc_blocks() {
    stops("debug_blocks", &[
        ("let p = alloc::<f32>(10); p[i] = 1.0;", "index 10 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(10); print(p[i - 11]);", "index -1 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(10); print(p[1000000000]);", "index 1000000000 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(10) + 7; print(p[3]);", "index 3 is out of bounds: the pointer is at element 7 of 10"),
        ("let p = alloc::<f32>(10) + i; print(p[0]);", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = alloc::<f32>(10) as *f32x8; print(hsum(p[1]));", "index 1 is out of bounds: the pointer is at byte 0 of 40"),
        ("let p = alloc::<u8>(10) + 7; print((p as *u32)[0]);", "index 0 is out of bounds: the pointer is at byte 7 of 10"),
        ("let p = alloc::<S>(10) + i; p.n = 1;", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = alloc::<S>(10) + i; print(&p.next.n);", "index 0 is out of bounds: the pointer is at element 10 of 10"),
        ("let p = alloc::<S>(1); p.next = alloc::<S>(3); print(p.next[3].n);", "index 3 is out of bounds: the length is 3"),
        ("let p = alloc::<f32>(10); let q = &p[11];", "index 11 is out of bounds: the length is 10"),
        ("let p = alloc::<f32>(0); p[0] = 1.0;", "index 0 is out of bounds: the length is 0"),
        ("let p = alloc::<i64>(1000000); p[1000000] = 1;", "index 1000000 is out of bounds: the length is 1000000"),
        ("let p = alloc::<i32>(10); free(p); print(p[2]);", "index 2 of memory that was freed (it had 10 elements)"),
        ("let p = alloc::<i32>(10); free(p); free(p);", "free of memory that was already freed"),
        ("let p = alloc::<i32>(10); free(p + 1);", "free of a pointer that did not come from alloc"),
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
    print((p + 50)[-50] + (p + 50)[49]);                // from the middle of a block
    let one = p - 1;
    print(one[1] + one[100]);                           // numbered from 1
    let big = alloc::<i64>(1000000);
    let far = big - 500000;
    far[1499999] = 7;
    print(far[1499999] + big[0]);
    let e = p + 100;
    print(e as i64 - p as i64);
    for i in 0..4 { for j in 0..5 { grid[i][j] = (i * 10 + j) as i16; } }
    print(grid[n][4]);
    let s = alloc::<S>(2);
    s.next = s + 1;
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
