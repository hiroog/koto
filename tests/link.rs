// The compiler in koto (self/koto.k) makes the same executables as `koto build`, but for the time in them, and says the same
// where it cannot. (That the object files are the same is in gen.rs and check.rs.)
#![cfg(windows)] // it runs programs that need the runtime
#![allow(dead_code)]
include!("../src/main.rs");
include!("shared/clif.rs");

use codegen::trace;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

// self/koto.k as an exe. The tests here share it, and its folder, which has koto_clif.lib.
fn koto_exe() -> &'static Path {
    static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    EXE.get_or_init(|| build_with_clif("link", "self/koto.k", &["--verify"]))
}

fn number(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

// An executable with zeros for the time when it was linked: in its header, and in each entry of the debug directory.
fn without_time(mut b: Vec<u8>) -> Vec<u8> {
    let pe = number(&b, 0x3C);
    assert_eq!(&b[pe..pe + 4], b"PE\0\0");
    b[pe + 8..pe + 12].fill(0);
    let sections = pe + 24 + (b[pe + 20] as usize | (b[pe + 21] as usize) << 8);
    let (at, size) = (number(&b, pe + 24 + 160), number(&b, pe + 24 + 164));
    for k in 0..b[pe + 6] as usize {
        let s = sections + 40 * k;
        let (start, len, raw) = (number(&b, s + 12), number(&b, s + 16), number(&b, s + 20));
        if size > 0 && (start..start + len).contains(&at) {
            for entry in (0..size).step_by(28) {
                let t = at - start + raw + entry + 4;
                b[t..t + 4].fill(0);
            }
        }
    }
    b
}

fn shown(o: &Output) -> String {
    format!("{}\n{}\n{}", o.status, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

// Why a file cannot be read or written: Windows says it with a number, the C runtime in words. All else has to be the same.
fn same_reason(s: String) -> String {
    let c = [("No such file or directory", "2"), ("Permission denied", "5")];
    let about_file = |s: &str| s.contains("cannot read ") || s.contains("cannot write ");
    let Some(end) = s.find("(os error ").filter(|_| about_file(&s)) else {
        return c.iter().fold(s, |s, (words, n)| if about_file(&s) { s.replace(words, &format!("reason {n}")) } else { s });
    };
    let n: String = s[end + 10..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let from = s[..end].rfind(": ").unwrap() + 2;
    let n2 = if n == "3" { "2" } else { &n };
    format!("{}reason {n2}{}", &s[..from], &s[end + 10 + n.len() + 1..])
}

// The linker names the object file, which has the number of the process in its name, and the exe, which is in the folder `who`.
fn same_names(s: String, who: &str) -> String {
    let mut s = s.replace(&format!("\\link\\{who}\\"), "\\link\\_\\");
    let mut from = 0;
    while let Some(at) = s[from..].find("koto-").map(|at| from + at + 5) {
        let n = s[at..].bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 && s[at + n..].starts_with(".obj") {
            s.replace_range(at..at + n, "_");
        }
        from = at;
    }
    s
}

// Both compilers with these arguments, in the folder with koto_clif.lib; the exe goes to another place for each.
fn both(name: &str, args: &[&str]) -> ([PathBuf; 2], [Output; 2]) {
    let d = koto_exe().parent().unwrap();
    let to = ["rust", "koto"].map(|who| {
        let to = d.join(who);
        std::fs::create_dir_all(&to).unwrap();
        // the programs that need it find it beside them
        let dll = to.join("koto_clif.dll");
        if !dll.exists() {
            let _ = std::fs::copy(d.join("koto_clif.dll"), dll);
        }
        to.join(format!("{name}.exe"))
    });
    let done = [Path::new(KOTO), koto_exe()].into_iter().zip(&to).map(|(koto, to)| {
        let _ = std::fs::remove_file(to);
        Command::new(koto).current_dir(d).env_remove("KOTO_LOG").arg("build").args(args).arg("-o").arg(to).output().unwrap()
    });
    let done: Vec<Output> = done.collect();
    (to, done.try_into().unwrap())
}

fn in_parallel<T: Sync>(jobs: &[T], f: impl Fn(&T) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = f(job) {
                        bad.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} of {} differ\n{}", bad.len(), jobs.len(), bad.join("\n"));
}

// what a program prints, and how it ends; a benchmark has how long it took in its second line
fn run(exe: &Path, name: &str) -> String {
    let o = Command::new(exe).current_dir(exe.parent().unwrap()).env_remove("KOTO_LOG").stdin(std::process::Stdio::null()).output().unwrap();
    let s = shown(&o);
    if !["nbody", "particles_", "vec3_", "vec_math"].iter().any(|b| name.starts_with(b)) {
        return s;
    }
    s.lines().enumerate().filter(|l| l.0 != 2).map(|l| l.1).collect::<Vec<_>>().join("\n")
}

#[test]
fn all_examples() {
    let mut programs = Vec::new();
    for dir in ["examples", "self"] {
        for f in std::fs::read_dir(root().join(dir)).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_some_and(|e| e == "k") && std::fs::read_to_string(&path).unwrap().lines().any(|l| l.starts_with("fn main(")) {
                programs.push(path);
            }
        }
    }
    assert!(programs.len() > 50);
    let ways: [(&str, &[&str]); 5] = [("speed", &[]), ("debug", &["--debug"]), ("none", &["--opt=none"]), ("gui", &["--gui"]), ("lld", &["--linker=lld"])];
    let jobs: Vec<_> = ways.iter().flat_map(|w| programs.iter().map(move |p| (p, w))).collect();
    let (ran, windows) = (AtomicUsize::new(0), AtomicUsize::new(0));
    in_parallel(&jobs, |(path, (way, flags))| {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let mut args = vec![path.to_str().unwrap()];
        args.extend(*flags);
        let (exes, [want, got]) = both(&format!("{name}-{way}"), &args);
        if !want.status.success() || shown(&want) != shown(&got) {
            return Err(format!("{name} {way}: {}\nkoto: {}", shown(&want), shown(&got)));
        }
        let [w, g] = exes.each_ref().map(|e| without_time(std::fs::read(e).unwrap()));
        if w != g {
            let at = w.iter().zip(&g).take_while(|(w, g)| w == g).count();
            return Err(format!("{name} {way}: {} bytes, want {}; they differ from byte {at} on", g.len(), w.len()));
        }
        // (a program with a window waits for somebody to close it)
        if *way == "speed" && std::fs::read_to_string(path).unwrap().contains("CreateWindow") {
            windows.fetch_add(1, Ordering::Relaxed);
        } else if *way == "speed" {
            let [w, g] = exes.each_ref().map(|e| run(e, name));
            if w != g {
                return Err(format!("{name} prints {g}\nwant {w}"));
            }
            ran.fetch_add(1, Ordering::Relaxed);
        }
        for e in exes {
            let _ = std::fs::remove_file(e);
        }
        Ok(())
    });
    assert_eq!((ran.into_inner(), windows.into_inner()), (programs.len() - 3, 3));
}

// The compiler in koto makes itself, and that one makes itself again.
#[test]
fn compiled_by_itself() {
    let d = koto_exe().parent().unwrap().join("itself");
    std::fs::create_dir_all(&d).unwrap();
    for f in ["koto_clif.dll", "koto_clif.lib"] {
        std::fs::copy(koto_exe().with_file_name(f), d.join(f)).unwrap();
    }
    let mut last = koto_exe().to_path_buf();
    let mut made = Vec::new();
    for name in ["second.exe", "third.exe"] {
        let o = Command::new(&last).current_dir(&d).arg("build").arg(root().join("self/koto.k")).args(["-o", name]).output().unwrap();
        assert!(o.status.success(), "{}", shown(&o));
        last = d.join(name);
        made.push(without_time(std::fs::read(&last).unwrap()));
    }
    assert!(made[0] == made[1] && made[0] == without_time(std::fs::read(koto_exe()).unwrap()));
}

// the errors, and how the arguments are read
#[test]
fn the_same_words() {
    let d = koto_exe().parent().unwrap();
    let write = |name: &str, text: &[u8]| {
        std::fs::write(d.join(name), text).unwrap();
        name.to_string()
    };
    let good = write("good.k", b"fn main() { print(1); }");
    let syntax = write("syntax.k", b"fn main() { let = 1; }");
    let types = write("types.k", b"fn main() { let x: u8 = 1.5; }");
    let hint = write("hint.k", b"use \"good2.k\" from \"windows.h\"; fn main() { Sleep(1); }");
    write("good2.k", b"fn two() -> i64 { 2 }");
    let hint2 = write("hint2.k", b"use \"none.k\" from \"windows.h\"; fn main() { Sleep(1); }");
    let not_utf8 = write("not_utf8.k", b"fn main() { print(\"\xFF\"); }");
    // the linker prints the name of the library in the system's code page
    let library = write("library.k", "extern \"日本語 é\" fn f(); fn main() { f(); }".as_bytes());
    let symbol = write("symbol.k", b"extern \"user32\" fn NoSuchFunction(); fn main() { NoSuchFunction(); }");
    let spaces = write("a b 日本.x.k", b"fn main() { print(2); }");
    let jobs: Vec<Vec<&str>> = vec![
        vec![&good], vec![&syntax], vec![&types], vec![&hint], vec![&hint2], vec![&not_utf8], vec![&library], vec![&library, "--linker=lld"], vec![&symbol],
        vec![&symbol, "--linker=lld"], vec![&spaces], vec!["not there.k"], vec!["no directory/a.k"], vec![&good, "--unknown", "--linker=msvc"],
        vec![&good, "-o", "x.exe"], vec![&good, "--opt=speed"],
    ];
    in_parallel(&jobs, |args| {
        let name = format!("words {}", jobs.iter().position(|j| j == args).unwrap());
        let (_, [want, got]) = both(&name, args);
        let [want, got] = [(want, "rust"), (got, "koto")].map(|(o, who)| same_names(same_reason(shown(&o)), who));
        if want == got { Ok(()) } else { Err(format!("{args:?}\n{want}\nkoto: {got}")) }
    });

    // without `-o`, and with a place that cannot be written
    for args in [vec![spaces.as_str()], vec![&good, "-o"], vec![&good, "-o", "no such directory\\x.exe"], vec![&good, "-o", "with space.exe"], vec!["./good.k/."]] {
        let made = [KOTO, koto_exe().to_str().unwrap()].map(|koto| {
            let files = ["a b 日本.x.exe", "good.exe", "with space.exe"].map(|f| d.join(f));
            for f in &files {
                let _ = std::fs::remove_file(f);
            }
            let o = Command::new(koto).current_dir(d).arg("build").args(&args).output().unwrap();
            (shown(&o), files.map(|f| std::fs::read(f).ok().map(without_time)))
        });
        assert_eq!(made[0].0, made[1].0, "{args:?}");
        assert!(made[0].1 == made[1].1, "{args:?}");
        assert_eq!(made[0].1.iter().flatten().count(), !args.iter().any(|a| a.contains("no such")) as usize, "{args:?}");
    }
    // how it is used: only the words after `usage:` are other ones, `run` and `bind` are missing (so is `koto build`, which runs a file `build`)
    for args in [vec![], vec!["build", &good, "x"], vec!["build", &good, "--", "x"]] {
        let [w, g] = [KOTO, koto_exe().to_str().unwrap()].map(|koto| Command::new(koto).current_dir(d).args(&args).output().unwrap());
        assert_eq!((w.status.code(), g.status.code()), (Some(2), Some(2)), "{args:?}");
        assert!(w.stderr.starts_with(b"usage:\n") && g.stderr.starts_with(b"usage:\n"));
    }
    // `--time`: all but the times
    let times = |o: &Output| -> Vec<String> {
        String::from_utf8_lossy(&o.stderr).split(' ').map(|w| if w.contains('.') && w.parse::<f64>().is_ok() { "_".into() } else { w.to_string() }).collect()
    };
    for args in [vec![good.as_str(), "--time"], vec![&good, "--time", "--linker=lld"]] {
        let (_, [want, got]) = both("time", &args);
        assert_eq!(times(&want), times(&got));
        assert!(times(&got).len() > 30);
    }
}

// `--target=linux`: the object file, where it goes, and the errors. (More object files are compared in gen.rs.)
#[test]
fn for_linux() {
    let d = koto_exe().with_file_name("for_linux");
    let _ = std::fs::remove_dir_all(&d);
    let names = ["a.k", "a", "b.c.k", "日本 x.k", "bad.k", "lib.k", "p.k"];
    for who in ["rust", "koto"] {
        std::fs::create_dir_all(d.join(who)).unwrap();
        for name in names {
            let text = match name {
                "bad.k" => "struct P { v: f32x8 } extern fn f(p: P); fn main() { }",
                "lib.k" => "extern \"m\" fn cos(x: f64) -> f64; fn main() -> i64 { cos(0.0) as i64 }",
                "p.k" => "fn main() { print(1); }",
                _ => "struct P { x: f32, y: i64 } extern fn f(p: P) -> P; fn main() -> i64 { f(P { x: 1.0, y: 2 }).y }",
            };
            std::fs::write(d.join(who).join(name), text).unwrap();
        }
    }
    let linux = "--target=linux";
    let jobs: [&[&str]; 21] = [
        &["build", "a.k", linux], &["build", "a", linux, "--verify"], &["build", "b.c.k", linux, "--opt=none"], &["build", "日本 x.k", linux], &["build", "lib.k", linux, "-o", "l"], &["build", linux, "p.k", "-o", "p.o"],
        &["build", "a.k", linux, "-o", "sub.exe"], &["build", "a.k", linux, "-o"], &["build", "a.k", linux, "--gui", "--linker=lld", "-o", "gui.o"], &["build", "./a.k/.", linux],
        &["build", "a.k", "--target=windows", linux, "-o", "last.o"], &["build", "a.k", linux, "--target=windows", "-o", "last.exe"], &["build", "a.k", linux, "-o", "none/x.o"],
        &["build", "bad.k", linux], &["build", "a.k", "--target=lin"], &["build", "a.k", "--target="], &["build", "a.k", linux, "--debug"], &["build", "a.k", "--target=linux", "--target=x", "--debug"],
        &["build", "not there.k", linux], &["build", "a.k", "--target", "-o", "win.exe"], &["build", "a.k", linux, "--time", "-o", "time.o"],
    ];
    for args in jobs {
        let said = [("rust", Path::new(KOTO)), ("koto", koto_exe())].map(|(who, koto)| {
            let o = Command::new(koto).current_dir(d.join(who)).args(args).output().unwrap();
            // (`f` is nowhere: a Windows executable cannot be linked, and the object file has another name for each)
            let mut s = same_reason(shown(&o));
            if let Some(at) = s.find("link failed:") {
                s.truncate(at);
            }
            s.split(' ').map(|w| if args.contains(&"--time") && w.contains('.') && w.parse::<f64>().is_ok() { "_" } else { w }).collect::<Vec<_>>().join(" ")
        });
        assert_eq!(said[0], said[1], "{args:?}");
    }
    let made = ["rust", "koto"].map(|who| {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(d.join(who)).unwrap().map(|f| f.unwrap()).map(|f| (f.file_name().into_string().unwrap(), std::fs::read(f.path()).unwrap())).collect();
        files.sort();
        files
    });
    let files: Vec<&str> = made[0].iter().map(|f| f.0.as_str()).filter(|f| !names.contains(f)).collect();
    assert_eq!(files, ["a.o", "b.c.o", "gui.o", "l", "last.o", "p.o", "sub.exe", "time.o", "日本 x.o"]);
    assert!(made[0].iter().filter(|f| files.contains(&f.0.as_str())).all(|f| f.1.starts_with(b"\x7fELF")));
    assert!(made[0] == made[1], "{:?}", made[1].iter().map(|f| (&f.0, f.1.len())).collect::<Vec<_>>());
}

// Without what is kept in %TEMP%\koto: both find the same linker, write the same there, and make the same exe with it.
#[test]
fn search() {
    let d = koto_exe().with_file_name("search");
    let _ = std::fs::remove_dir_all(&d);
    let program = root().join("examples/ffi.k");
    let none: &[(&str, &str)] = &[];
    // (the last ones: what a developer command prompt sets, and paths with `;` and `"`)
    let studio = link::c_compiler().unwrap();
    let bin = studio.0.parent().unwrap().to_str().unwrap().to_string();
    let install = bin[..bin.find("\\VC\\Tools\\").unwrap()].to_string();
    let path = format!("{bin};{}", std::env::var("PATH").unwrap());
    let of = |name: &str| studio.1.iter().find(|v| v.0 == name).unwrap().1.clone();
    let (lib, include) = (of("LIB"), of("INCLUDE"));
    let prompt = [("VCINSTALLDIR", "x"), ("VSCMD_ARG_TGT_ARCH", "x64"), ("PATH", &path), ("LIB", &lib), ("INCLUDE", &include)];
    let asks_cl = [prompt[0], prompt[2], prompt[3], prompt[4]];
    let other = [("VCINSTALLDIR", "x"), ("VSCMD_ARG_TGT_ARCH", "x86"), ("VSINSTALLDIR", &install)];
    let quotes = [("LIB", "C:\\a;\"C:\\b;c\";;C:\\d"), ("INCLUDE", "")];
    let missing = [("VCToolsVersion", "1.2.3")];
    let sets: [(&str, &[(&str, &str)], bool); 6] = [("plain", none, true), ("prompt", &prompt, true), ("asks_cl", &asks_cl, true), ("other", &other, true), ("quotes", &quotes, true), ("missing", &missing, false)];
    for (name, vars, found) in sets {
        for lld in [false, true] {
            let made = [("rust", Path::new(KOTO)), ("koto", koto_exe())].map(|(who, koto)| {
                let temp = d.join(format!("{name}-{lld}-{who}"));
                std::fs::create_dir_all(&temp).unwrap();
                let run = || {
                    let mut c = Command::new(koto);
                    for v in ["VCINSTALLDIR", "VSTEL_MSBuildProjectFullPath", "VSCMD_ARG_TGT_ARCH", "VCToolsVersion", "WindowsSdkDir", "WindowsSDKVersion"] {
                        c.env_remove(v);
                    }
                    c.envs(vars.iter().copied()).env("TMP", &temp).env("TEMP", &temp).arg("build").arg(&program).arg("-o").arg(temp.join("a.exe"));
                    c.args(lld.then_some("--linker=lld"));
                    c.output().unwrap()
                };
                let first = run();
                let kept = std::fs::read_to_string(temp.join("koto/toolchain.txt")).unwrap_or_default();
                let exe = std::fs::read(temp.join("a.exe")).ok().map(without_time);
                let again = run(); // with what is kept
                let mut files: Vec<_> = temp.join("koto").read_dir().into_iter().flatten().chain(temp.read_dir().unwrap()).map(|f| f.unwrap().file_name()).collect();
                files.sort();
                (shown(&first), shown(&again), kept, exe, files)
            });
            assert_eq!(made[0].0, made[1].0, "{name}");
            assert_eq!(made[0].1, made[1].1, "{name}");
            assert_eq!(made[0].2, made[1].2, "{name}");
            assert!(made[0].3 == made[1].3, "{name}");
            // `koto` itself is there, and in it koto_rt-..lib and toolchain.txt; no .obj is left
            let mut files = made.each_ref().map(|m| m.4.clone());
            files[1].retain(|f| f != "koto" || found);
            files[0].retain(|f| f != "koto" || found);
            assert_eq!(files[0], files[1], "{name}");
            assert_eq!(made[0].3.is_some(), found, "{name}: {}", made[0].0);
            assert_eq!(made[0].2.contains("link="), found, "{name}");
        }
    }
}
