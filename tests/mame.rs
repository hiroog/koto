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
        assert_eq!((text(&o.stderr), o.status.code()), (format!("{file}:{want}\n"), Some(1)), "{code}\nwith {exe:?}");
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
    ].iter().enumerate() {
        stops(&format!("text{i}"), code, want);
    }
    stops("deep", &"(".repeat(5000), "1:201: too many things inside of each other");
    stops("minus", &"-".repeat(5000), "1:201: too many things inside of each other");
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
