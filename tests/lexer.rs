// The lexer in koto (self/lexer.k) gives what that of the compiler gives: the same tokens at the
// same places with the same values, or the same error.
#![cfg(windows)] // it runs programs that need the runtime
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../src/lexer.rs"]
#[allow(dead_code)]
mod lexer;
use lexer::Tok;

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

// what self/lex.k prints for it
fn shown(src: &str) -> String {
    let mut out = String::new();
    let suffix = |s: &Option<String>| s.as_ref().map_or("-".into(), |s| s.to_uppercase()); // as the variants of Num
    match lexer::lex(src, 0) {
        Ok(all) => {
            for (t, p) in all {
                write!(out, "{}:{} ", p.line, p.col).unwrap();
                match t {
                    Tok::Ident(s) => writeln!(out, "Ident {s}"),
                    Tok::Int(n, s, how) => writeln!(out, "Int {n} {} {how:?}", suffix(&s)),
                    Tok::Float(x, s) => writeln!(out, "Float {:016x} {}", x.to_bits(), suffix(&s)),
                    Tok::Str(s) => writeln!(out, "Str {}", s.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                    t => writeln!(out, "{t:?}"),
                }
                .unwrap();
            }
        }
        Err(e) => writeln!(out, "error {}:{} {}", e.pos.line, e.pos.col, e.msg).unwrap(),
    }
    out
}

fn exe(test: &str, flags: &[&str]) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    let exe = d.join("lex.exe");
    let o = Command::new(KOTO).arg("build").arg(root().join("self/lex.k")).arg("-o").arg(&exe).args(flags).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

// `all`: names of files in `dir`, and what is in them
fn compare(exe: &Path, dir: &Path, all: &[(String, String)]) {
    for part in all.chunks(500) {
        let o = Command::new(exe).current_dir(dir).args(part.iter().map(|f| &f.0)).output().unwrap();
        assert!(o.status.success(), "{:?} {}", o.status, String::from_utf8_lossy(&o.stderr));
        // (the C runtime writes \n as \r\n; a \r of the text itself can only be in an error)
        let clean = |s: &str| s.replace('\r', "");
        let got = clean(&String::from_utf8(o.stdout).unwrap());
        let mut got = got.split("file ").skip(1);
        for (name, src) in part {
            let want = format!("{name}\n{}", clean(&shown(src)));
            let got = got.next().unwrap_or("").trim_end_matches('\n');
            let want = want.trim_end_matches('\n');
            if got != want {
                let line = got.lines().zip(want.lines()).find(|(g, w)| g != w);
                panic!("{name}: (koto, rust) {line:?}\n{src:?}");
            }
        }
    }
}

fn koto_files() -> Vec<(String, String)> {
    let mut all = Vec::new();
    for d in ["examples", "self"] {
        for f in std::fs::read_dir(root().join(d)).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "k") {
                all.push((format!("{d}/{}", p.file_name().unwrap().to_str().unwrap()), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    all.sort();
    assert!(all.len() > 50);
    all
}

#[test]
fn all_examples() {
    let all = koto_files();
    compare(&exe("lexer_examples", &["--verify"]), root(), &all);
    // and by the JIT, where every index is checked
    let o = Command::new(KOTO).current_dir(root()).args(["self/lex.k", "--debug", "--"]).args(all.iter().map(|f| &f.0)).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let want: String = all.iter().map(|(name, src)| format!("file {name}\n{}", shown(src))).collect();
    assert!(String::from_utf8(o.stdout).unwrap().replace('\r', "").trim_end() == want.trim_end());
}

#[test]
fn edges_and_errors() {
    let mut all: Vec<String> = [
        "", "\n", " ", "x", "// end", "a // end", "a /", "a\x0C\x0Bb", "\0", "a\0", "\u{FEFF}a", "あ", "é", "a\r\nb\r\n",
        "0", "00012", "1_000", "1_", "_1", "9223372036854775807", "9223372036854775808", "99999999999999999999999", "1_0__0u8", "1u9", "1u", "1f", "1f32", "1_f64", "1i32x", "1i128", "300u8",
        "0x", "0xg", "0x_1", "0xF", "0XfF", "0xFFFF_FFFF_FFFF_FFFF", "0x1_0000_0000_0000_0000", "0x00000000000000000000001", "0xFFu8", "0xFFu8x", "0xFFu8_", "0xFFu", "0x1f32", "0x1i", "0x8000_0000u32", "0x1i64i64",
        "0b", "0b_1", "0b2", "0b1", "0B10", "0b1010_0000u8", "0b102", "0b1_2", "0b1__0_", "0b1u8x", "0b1u8_", "0b1u81", "0b1f32", "0b1f64x", "0b1i", "0b1e5", "0b1.5", "0b1..0b11", "0bx", "0xb1", "00b1", "0b101x", "0b0012u8",
        "0b1111111111111111111111111111111111111111111111111111111111111111", "0b10000000000000000000000000000000000000000000000000000000000000000", "0b00000000000000000000000000000000000000000000000000000000000000000001", "0b1_0000000000000000000000000000000000000000000000000000000000000000u8",
        "1.5", "1.", "1..2", "1..=2", "a.0.1", "1.5.2", "1._5", "1.5_5", "1.5_", "1e5", "1e", "1e+", "1E-3", "1e5_0", "1.5e+10f32", "1e5i32", "1.5i32", "9.0u8", "1_0.5_0i64", "1.5_i32", "1.5u16x", "1.5i3", "1.5i128", "2E-3u64", "x = 1e999i8;", "1e+i32", "0..9i32", "1.5f64", "1e999", "1e-999", "0.1", "4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324",
        "2.2250738585072011e-308", "1.7976931348623157e308", "1.7976931348623159e308", "9007199254740993.0", "9007199254740992.99999999999999999999", "123456789012345678901234567890.0", "0.000000000000000000000000000000000001", "3.14159265358979323846f32",
        "\"", "\"a", "\"a\nb\"", "\"a\"", "\"\"", "\"\"a", "\"a\\n\\t\\r\\0\\\\\\\"\\'\\x41\\xfF\"", "\"\\", "\"\\\"", "\"\\q\"", "\"\\あ\"", "\"\\é\"", "\"\\x4\"", "\"\\x\"", "\"\\x", "\"\\xg0\"", "\"\\x+f\"", "\"\\x-0\"", "\"\\x++\"", "\"\\x4あ\"", "\"\\\n\"", "\"あ\\n\" a",
        "'a'", "'ab'", "'", "'a", "''", "'''", "'\\''", "'\\", "'\\x41'", "'\\x4'", "'\\q'", "'\n'", "'\r'", "'あ'", "'\"'", "'\\n", "'\0'",
        "\"\"\"", "\"\"\"\"", "\"\"\"a\n\"\"\"", "\"\"\"\n\"\"\"", "\"\"\"\n\"\"\" x", "\"\"\"\na\n\"\"\" x", "\"\"\" \t\r\n  a\r\n    b\r\n\r\n  \"\"\" x\r\ny", "\"\"\"\n  a\n b\n  \"\"\"", "\"\"\"\n\ta\n  \"\"\"", "\"\"\"\n  a\n \n\n  b\n  \"\"\"",
        "\"\"\"\n  a\\n\\\"\"\"\n  \"\"\"", "\"\"\"\n  a \"\"\"\n  \"\"\"", "\"\"\"\n  a\\\n  \"\"\"", "\"\"\"\n  a\\\r\n  \"\"\"", "\"\"\"\n  a\\x4\n  \"\"\"", "\"\"\"\n  a", "\"\"\"\n  a\n", "\"\"\"\n  a\n  ", "\"\"\"\n  a\n  \"\"", "\"\"\"\n\u{3000}\n    \"\"\"", "\"\"\"\u{A0}\u{85}\u{2003}\u{1680}\n  a\n  \"\"\"", "\"\"\"\u{200B}\n  a\n  \"\"\"", "\"\"\"\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{200A}\x0B\n  \"\"\"",
        "::=->=>..=...==!==<=>=&&&|||<<=>>=+=-=*=/=%=^=", "(){}[],;:.+-*/%=<>!?&|^", "#", "$", "@", "~", "`", "\\", "\x7F", "\u{80}", "\u{FF}",
    ]
    .map(String::from)
    .to_vec();
    for digits in ["+f", "-0", "f+", "4", "g0", " 1"] {
        assert_eq!(shown(&format!("\"\\x{digits}\"")), "error 1:1 bad \\x escape (need two hex digits)\n");
        all.push(format!("\"\\x{digits}\""));
        all.push(format!("'\\x{digits}'"));
    }
    // keywords, and names that are almost keywords
    for k in "fn inline extern const static let mut struct enum match if else while loop for in break continue return defer as true false null".split(' ') {
        all.push(format!("{k} {k}s _{k} {} {k}1 {k}(", &k[1..]));
    }

    // pieces of the examples, broken in up to three places
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let files: Vec<Vec<char>> = koto_files().iter().map(|f| f.1.chars().collect()).collect();
    let odd: Vec<char> = "\"\"\"\"\\\\'''\n\n\r\t  //__..==xXeEfiu+-0123456789<>&|:{}#あé\u{3000}\0".chars().collect();
    for _ in 0..3000 {
        let f = &files[random(files.len())];
        let from = random(f.len());
        let mut part = f[from..(from + 1 + random(400)).min(f.len())].to_vec();
        for _ in 0..random(4) {
            let at = random(part.len() + 1);
            match random(3) {
                0 => part.insert(at, odd[random(odd.len())]),
                1 if at < part.len() => part[at] = odd[random(odd.len())],
                _ => part.truncate(at.max(1)),
            }
        }
        all.push(part.into_iter().collect());
    }
    // numbers with a fraction: every bit has to be right
    for _ in 0..300 {
        let line: Vec<String> = (0..10).map(|_| format!("{}.{}e{}", random(1 << 40) >> random(40), random(1 << 60), random(600) as i64 - 300)).collect();
        all.push(line.join(" "));
    }

    let exe = exe("lexer_edges", &["--debug", "--verify"]);
    let d = exe.parent().unwrap();
    let all: Vec<(String, String)> = all.into_iter().enumerate().map(|(k, src)| (format!("{k}.k"), src)).collect();
    for (name, src) in &all {
        std::fs::write(d.join(name), src).unwrap();
    }
    compare(&exe, d, &all);
}
