// The script language of examples/mame.k: its scripts say in `//=` comments what they print.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap().replace("\r\n", "\n")
}

fn folder() -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mame");
    std::fs::create_dir_all(&d).unwrap();
    d
}

// As it is used, and with every index checked (on Linux: without optimization).
fn programs() -> &'static [PathBuf; 2] {
    static MADE: OnceLock<[PathBuf; 2]> = OnceLock::new();
    MADE.get_or_init(|| {
        let slow = if cfg!(windows) { "--debug" } else { "--opt=none" };
        [("mame.exe", "--verify"), ("mame_slow.exe", slow)].map(|(name, flag)| {
            let exe = folder().join(name);
            let o = Command::new(KOTO).arg("build").arg(root().join("examples/mame.k")).arg("-o").arg(&exe).arg(flag).output().unwrap();
            assert!(o.status.success(), "{}", text(&o.stderr));
            exe
        })
    })
}

fn run(exe: &Path, args: &[&str], input: &str) -> Output {
    let mut c = Command::new(exe).args(args).current_dir(folder()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    c.wait_with_output().unwrap()
}

#[test]
fn scripts() {
    let mut n = 0;
    for f in std::fs::read_dir(root().join("examples/mame")).unwrap() {
        let path = f.unwrap().path();
        let code = text(&std::fs::read(&path).unwrap());
        let want: String = code.lines().filter_map(|l| l.split_once("//= ")).map(|(_, t)| format!("{t}\n")).collect();
        assert!(!want.is_empty(), "{path:?}");
        for exe in programs() {
            let o = run(exe, &[path.to_str().unwrap()], "");
            assert_eq!((text(&o.stdout), text(&o.stderr), o.status.code()), (want.clone(), String::new(), Some(0)), "{path:?} with {exe:?}");
        }
        n += 1;
    }
    assert!(n > 0);
}

// a script that stops, and what it says
fn stops(name: &str, code: &str, want: &str) {
    let file = format!("{name}.mame");
    std::fs::write(folder().join(&file), code).unwrap();
    for exe in programs() {
        let o = run(exe, &[&file], "");
        assert_eq!((text(&o.stderr), o.status.code()), (format!("{file}:{want}\n"), Some(1)), "{:.200}\nwith {exe:?}", code);
    }
}

#[test]
fn errors_in_the_text() {
    for (i, (code, want)) in [
        ("let a = 1\n  b", "2:3: there is no `b`"),
        ("1 +", "1:4: expected a value, found the end"),
        ("1 2", "1:3: expected `;` or the end of the line, found `2`"),
        ("(1 + 2", "1:7: expected `)`, found the end"),
        ("print(1 2)", "1:9: expected `)`, found `2`"),
        ("1 = 2", "1:3: only a variable can get a value"),
        ("let = 2", "1:5: expected a name, found `=`"),
        ("1 & 2", "1:3: `&` is written twice: `&&`"),
        ("1 # 2", "1:3: `#` means nothing here"),
        ("1 . 2", "1:3: `.` means nothing here"),
        ("fn f() { return g() }", "1:17: there is no `g`"),
        ("{ let a = 1 }\nprint(a)", "2:7: there is no `a`"),
        ("{ let a = a }", "1:11: there is no `a`"),
        ("while true { fn f() { break } }", "1:23: there is no loop around this"),
        ("return 1", "1:1: there is no function around this"),
        ("fn f(a b) { }", "1:8: expected `)`, found `b`"),
        ("fn f() {\n  1", "2:4: expected `}`, found the end"),
        ("if true print(1)", "1:9: expected `{`, found `print`"),
        ("for i in 5 { }", "1:12: expected `..`, found `{`"),
        ("let a = 1\na + 1 = 2", "2:7: only a variable can get a value"),
    ].iter().enumerate() {
        stops(&format!("text{i}"), code, want);
    }
    stops("deep", &"(".repeat(5000), "1:201: too many things inside of each other");
    stops("minus", &"-".repeat(5000), "1:201: too many things inside of each other");
    stops("blocks", &"{".repeat(5000), "1:202: too many things inside of each other");
    stops("functions", &"fn() {".repeat(5000), "1:601: too many things inside of each other");
    stops("else", &"if 1 { } else ".repeat(5000), "1:2804: too many things inside of each other");
    stops("long", &["1"; 5000].join("+"), "1:800: this expression is too long: give a name to a part of it");
}

#[test]
fn errors_while_running() {
    for (i, (code, want)) in [
        ("let a = 0\n\n1 / a", "3: division by 0"),
        ("1 % 0", "1: division by 0"),
        ("1 +\n nil", "1: `+` does not work with a number and a nil"),
        ("-true", "1: `-` does not work with a bool"),
        ("1 < 2 < 3", "1: `<` does not work with a bool and a number"),
        ("nil()", "1: a nil cannot be called"),
        ("sqrt(1, 2)", "1: `sqrt` takes 1 arguments, but got 2"),
        ("sqrt(nil)", "1: `sqrt` needs a number, but got a nil"),
        ("let x = x", "1: `x` has no value yet"),
        ("fn f() { return a }\nf()\nlet a = 1", "1: `a` has no value yet\n  in f at run9.mame:1\n  at run9.mame:2"),
        ("a = 1\nlet a = 2", "1: `a` has no value yet"),
        ("for i in 0..nil { }", "1: `..` needs two numbers, but got a number and a nil"),
        ("fn f(a) { }\nf()", "2: `f` takes 1 arguments, but got 0"),
        ("(fn() { })(1)", "1: a function without a name takes 0 arguments, but got 1"),
        ("fn f(x) {\n  let g = fn() { return -x }\n  return g()\n}\nprint(\n  f(nil))", "2: `-` does not work with a nil\n  in a function at run14.mame:2\n  in f at run14.mame:3\n  at run14.mame:6"),
        ("fn f(n) { return 1 + f(n + 1) }\nf(0)", &format!("1: too many calls inside of each other{}\n  .. 16373 more{}\n  at run15.mame:2", "\n  in f at run15.mame:1".repeat(9), "\n  in f at run15.mame:1".repeat(2))),
        ("max()", "1: `max` needs at least one argument"),
    ].iter().enumerate() {
        stops(&format!("run{i}"), code, want);
    }
}

// what was printed before the error comes out, too
#[test]
fn lines_from_the_input() {
    for exe in programs() {
        let o = run(exe, &[], "let a = 3\na * 2\r\nb\nprint(a); 1 / 0\na = a + 1; a\n\nnil\na == 4");
        assert_eq!(text(&o.stdout), "> > 6\n> > 3\n> 4\n> > > true\n> \n");
        assert_eq!(text(&o.stderr), "line:1:1: there is no `b`\nline:1: division by 0\n");
        assert_eq!(o.status.code(), Some(0));
    }
    let o = run(&programs()[0], &["no.mame"], "");
    assert_eq!((text(&o.stderr), o.status.code()), ("cannot read no.mame: No such file or directory\n".to_string(), Some(2)));
}
