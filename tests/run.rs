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
    let exe = build(src, dir, &[]);
    [output(command(Path::new(KOTO)).arg(src)), output(&mut command(&exe))]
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
    let src = example("print.k");
    let code = text(&std::fs::read(&src).unwrap());
    let want: String = code.lines().filter(|l| !l.starts_with("//")).filter_map(|l| l.split_once("//=")).map(|(_, t)| format!("{}\n", t.strip_prefix(' ').unwrap_or(t))).collect();
    for o in both(&src, &dir("print")) {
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
        (r#"format("x", 1, 2)"#, "the third argument is a string literal"),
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
    let d = dir(test);
    let src = source(&d, "t.k", code);
    let file = src.to_str().unwrap();
    for (o, how) in both(&src, &d).iter().zip(["JIT", "exe"]) {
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
