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
            // (and with the garbage collector at every chance, which writes over what it takes)
            for args in [&[][..], &["--stress"]] {
                let o = run(exe, &[args, &[path.to_str().unwrap()]].concat(), "");
                assert_eq!((text(&o.stdout), text(&o.stderr), o.status.code()), (want.clone(), String::new(), Some(0)), "{path:?} with {exe:?} {args:?}");
            }
        }
        n += 1;
    }
    assert!(n > 0);
}

// a script that stops, and what it says (@: the name of its file)
fn stops(name: &str, code: &str, want: &str) {
    let file = format!("{name}.mame");
    std::fs::write(folder().join(&file), code).unwrap();
    for exe in programs() {
        let o = run(exe, &[&file], "");
        assert_eq!((text(&o.stderr), o.status.code()), (format!("{file}:{}\n", want.replace("@", &file)), Some(1)), "{:.200}\nwith {exe:?}", code);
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
        ("1 = 2", "1:3: only a variable or a[..] can get a value"),
        ("let = 2", "1:5: expected a name, found `=`"),
        ("1 & 2", "1:3: `&` is written twice: `&&`"),
        ("1 # 2", "1:3: `#` means nothing here"),
        ("1 . 2", "1:5: expected a name, found `2`"),
        ("print(\"a\nb\")", "1:7: this string has no end on its line"),
        ("\"ab\\q\"", "1:4: this escape means nothing: there are \\n \\t \\r \\0 \\\" \\\\ \\u{3042}"),
        ("\"\\u{D800}\"", "1:2: a character by its number is written as \\u{3042}"),
        ("[1, 2", "1:6: expected `]`, found the end"),
        ("let d = {a 1}", "1:12: expected `:`, found `1`"),
        ("let d = {a: 1", "1:14: expected `}`, found the end"),
        ("[1][0..1] = 2", "1:11: only a variable or a[..] can get a value"),
        ("fn f() { return g() }", "1:17: there is no `g`"),
        ("{ let a = 1 }\nprint(a)", "2:7: there is no `a`"),
        ("{ let a = a }", "1:11: there is no `a`"),
        ("while true { fn f() { break } }", "1:23: there is no loop around this"),
        ("return 1", "1:1: there is no function around this"),
        ("fn f(a b) { }", "1:8: expected `)`, found `b`"),
        ("fn f() {\n  1", "2:4: expected `}`, found the end"),
        ("if true print(1)", "1:9: expected `{`, found `print`"),
        ("for i j in 5 { }", "1:7: expected `in`, found `j`"),
        ("let a = 1\na + 1 = 2", "2:7: only a variable or a[..] can get a value"),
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
        ("fn f() { return a }\nf()\nlet a = 1", "1: `a` has no value yet\n  in f at @:1\n  at @:2"),
        ("a = 1\nlet a = 2", "1: `a` has no value yet"),
        ("for i in 0..nil { }", "1: `..` needs two numbers, but got a number and a nil"),
        ("fn f(a) { }\nf()", "2: `f` takes 1 arguments, but got 0"),
        ("(fn() { })(1)", "1: a function without a name takes 0 arguments, but got 1"),
        ("fn f(x) {\n  let g = fn() { return -x }\n  return g()\n}\nprint(\n  f(nil))", "2: `-` does not work with a nil\n  in a function at @:2\n  in f at @:3\n  at @:6"),
        ("fn f(n) { return 1 + f(n + 1) }\nf(0)", &format!("1: too many calls inside of each other{}\n  .. 16373 more{}\n  at @:2", "\n  in f at @:1".repeat(9), "\n  in f at @:1".repeat(2))),
        ("max()", "1: `max` needs at least 1 arguments, but got 0"),
        ("for i in 5 { }", "1: `for` cannot go over a number"),
        ("[1][1]", "1: there is no place 1 in a list of length 1"),
        ("let a = [1]\na[-2] = 1", "2: there is no place -2 in a list of length 1"),
        ("[1][0.5]", "1: a place in a list is a whole number, but this is 0.5"),
        ("[1][\"a\"]", "1: a place in a list is a number, but this is a string"),
        ("\"ab\"[2]", "1: there is no place 2 in a string of length 2"),
        ("\"ab\"[0] = 1", "1: nothing can be put into a string"),
        ("let d = {}\nd[nil] = 1", "2: a nil cannot be a key"),
        ("let d = {([]): 1}", "1: a list cannot be a key"),
        ("nil.x", "1: a nil has nothing in it"),
        ("1[0..]", "1: a number has no parts"),
        ("[1][nil..\"a\"]", "1: `..` needs numbers, but got a string"),
        ("1 + \"a\"", "1: `+` does not work with a number and a string"),
        ("sort([1, \"a\"])", "1: `<` does not work with a string and a number"),
        ("fn f(a, b) { return a + b }\nsort([1, nil], f)", "1: `+` does not work with a nil and a number\n  in f at @:1\n  at @:2"),
        ("sort([1, 2], 3)", "1: a number cannot be called here"),
        ("fn f(a, b) { return sort([1, 2], f) }\nf(1, 2)", &format!("1: too many calls inside of each other{}\n  .. 90 more{}\n  at @:2", "\n  in f at @:1".repeat(9), "\n  in f at @:1".repeat(2))),
        ("len(1)", "1: `len` needs a string, list or dict, but got a number"),
        ("split(\"a\", \"\")", "1: `split` cannot split at nothing (`chars` gives the characters)"),
        ("char(55296)", "1: there is no character 55296"),
        ("print(\"x\")\nerror(\"my \" + str(1))", "2: my 1"),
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
    // a script can read, too, and it gets the arguments after its name
    let code = "let n = 0\nwhile true {\n  let l = input()\n  if l == nil { break }\n  n += len(l)\n}\nprint(n, args())\nprint(write_file(\"made.txt\", \"豆\\n\"), [read_file(\"made.txt\"), read_file(\"none.txt\")], write_file(\"no/x\", \"\"))";
    std::fs::write(folder().join("input.mame"), code).unwrap();
    for exe in programs() {
        let o = run(exe, &["input.mame", "a", "b c"], &format!("one\r\n\n{}\nend", "long".repeat(5000)));
        assert_eq!((text(&o.stdout), text(&o.stderr)), ("20006 [\"a\", \"b c\"]\ntrue [\"豆\\n\", nil] false\n".to_string(), String::new()));
    }
    let o = run(&programs()[0], &["no.mame"], "");
    assert_eq!((text(&o.stderr), o.status.code()), ("cannot read no.mame: No such file or directory\n".to_string(), Some(2)));
}

// What is not used any more makes room: 300 MB go through 10.
#[test]
fn memory_is_used_again() {
    let code = "let s = \"\"\nfor i in 0..1000 { s = s + \"x\" }\nfor i in 0..1500000 { let l = [i, {}] }\nfor i in 0..100000 { let t = s + \"y\" }\nprint(len(s))";
    std::fs::write(folder().join("much.mame"), code).unwrap();
    let o = run(&programs()[0], &["--stats", "much.mame"], "");
    assert_eq!(text(&o.stdout), "1000\n");
    let said = text(&o.stderr);
    let numbers: Vec<f64> = said.split(|c: char| !c.is_ascii_digit() && c != '.').filter_map(|w| w.parse().ok()).collect();
    assert!(said.contains(" KB in blocks") && numbers[0] > 20.0 && *numbers.last().unwrap() < 10240.0, "{said}");
}
