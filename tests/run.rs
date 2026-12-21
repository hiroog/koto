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
