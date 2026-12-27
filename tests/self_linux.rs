// The compiler in koto (self/koto.k) on Linux: it makes the same executables and object files as `koto build` there, says the
// same where it cannot, and makes itself. (link.rs has the same for Windows.)
#![cfg(not(windows))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const KOTO: &str = env!("CARGO_BIN_EXE_koto");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn folder() -> &'static Path {
    static DONE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DONE.get_or_init(|| {
        let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("self_linux");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // the library as clif/lib.rs is now: `cargo test` alone does not make it
        let release = Path::new(KOTO).parent().unwrap();
        let mut c = Command::new(env!("CARGO"));
        c.current_dir(root()).args(["build", "--lib", "--target-dir"]).arg(release.parent().unwrap());
        if !cfg!(debug_assertions) {
            c.arg("--release");
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", shown(&o));
        std::fs::copy(release.join("libkoto_clif.so"), d.join("libkoto_clif.so")).unwrap();
        d
    })
}

// a compiler that finds libkoto_clif.so when it links, and whose programs find it beside them or in `folder`
fn compiler(koto: &Path) -> Command {
    let mut c = Command::new(koto);
    c.env_remove("KOTO_LOG").env("LIBRARY_PATH", folder()).env("LD_RUN_PATH", "$ORIGIN").env("LD_LIBRARY_PATH", folder());
    c
}

// self/koto.k, made by the compiler in Rust
fn koto_exe() -> &'static Path {
    static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        let exe = folder().join("first");
        let o = compiler(Path::new(KOTO)).args(["build", "--verify"]).arg(root().join("self/koto.k")).arg("-o").arg(&exe).output().unwrap();
        assert!(o.status.success(), "{}", shown(&o));
        exe
    })
}

fn shown(o: &Output) -> String {
    format!("{}\n{}\n{}", o.status, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

// What both have to say. The files that `cc` gets have the number of the process in their names, and the reasons of the
// compiler in Rust have a number behind them.
fn same_words(o: &Output) -> String {
    let mut s = shown(o);
    while let Some(at) = s.find(" (os error ") {
        let end = at + s[at..].find(')').unwrap() + 1;
        s.replace_range(at..end, "");
    }
    for ending in [".rt.o", ".o"] {
        let parts: Vec<&str> = s.split(ending).collect();
        let last = parts.len() - 1;
        s = parts.iter().enumerate().map(|(k, p)| {
            let name = p.trim_end_matches(|c: char| c.is_ascii_digit());
            if k < last && name.len() < p.len() && name.ends_with('.') { format!("{name}_{ending}") } else if k < last { format!("{p}{ending}") } else { p.to_string() }
        }).collect();
    }
    s
}

fn in_parallel<T: Sync>(jobs: &[T], f: impl Fn(&T) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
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

// Each compiler has a folder of its own, so that the executables can have the same name.
fn both(test: &str, args: &[&str]) -> [Output; 2] {
    [("rust", Path::new(KOTO)), ("koto", koto_exe())].map(|(who, koto)| {
        let d = folder().join(test).join(who);
        std::fs::create_dir_all(&d).unwrap();
        compiler(koto).current_dir(d).args(args).output().unwrap()
    })
}

fn files(test: &str) -> [Vec<(String, Vec<u8>)>; 2] {
    ["rust", "koto"].map(|who| {
        let d = folder().join(test).join(who);
        let mut all: Vec<_> = std::fs::read_dir(d).unwrap().map(|f| f.unwrap()).filter(|f| f.file_type().unwrap().is_file()).map(|f| (f.file_name().to_string_lossy().into_owned(), std::fs::read(f.path()).unwrap())).collect();
        all.sort();
        all
    })
}

#[test]
fn all_programs() {
    let mut programs = Vec::new();
    for dir in ["examples", "self", "tests/linux"] {
        for f in std::fs::read_dir(root().join(dir)).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_some_and(|e| e == "k") && std::fs::read_to_string(&path).unwrap().lines().any(|l| l.starts_with("fn main(")) {
                programs.push(path);
            }
        }
    }
    assert!(programs.len() > 50);
    let ways: [(&str, &[&str]); 4] = [("", &[]), ("_none", &["--opt=none"]), (".o", &[]), ("_none.o", &["--opt=none"])];
    let jobs: Vec<_> = ways.iter().flat_map(|w| programs.iter().map(move |p| (p, w))).collect();
    let good = AtomicUsize::new(0);
    in_parallel(&jobs, |(path, (way, flags))| {
        let name = format!("{}{way}", path.file_stem().unwrap().to_str().unwrap());
        let mut args = vec!["build", path.to_str().unwrap(), "-o", &name];
        args.extend(*flags);
        let [want, got] = both("programs", &args);
        if same_words(&want) != same_words(&got) {
            return Err(format!("{name}: {}\nkoto: {}", shown(&want), shown(&got)));
        }
        let made = ["rust", "koto"].map(|who| std::fs::read(folder().join("programs").join(who).join(&name)).ok());
        if made[0] != made[1] || made[0].is_some() != want.status.success() {
            return Err(format!("{name}: not the same file"));
        }
        if want.status.success() {
            good.fetch_add(1, Ordering::Relaxed);
        } else if way.ends_with(".o") || !String::from_utf8_lossy(&want.stderr).starts_with("link failed:") {
            return Err(format!("{name}: {}", shown(&want)));
        }
        Ok(())
    });
    // as executables, 7 examples need functions of Windows, and calls.k and values.k those of a C file
    let good = good.into_inner();
    assert_eq!(good, jobs.len() - 2 * 9);
    let [rust, koto] = files("programs");
    assert!(rust.len() == good && rust.iter().map(|f| &f.0).eq(koto.iter().map(|f| &f.0)), "a file is left");
}

// The compiler in koto makes itself, and that one makes itself again.
#[test]
fn compiled_by_itself() {
    let mut last = koto_exe().to_path_buf();
    let first = std::fs::read(&last).unwrap();
    for name in ["second", "third"] {
        let to = folder().join(name);
        // (the library is found beside it)
        let o = compiler(&last).env_remove("LD_LIBRARY_PATH").arg("build").arg(root().join("self/koto.k")).arg("-o").arg(&to).output().unwrap();
        assert!(o.status.success(), "{}", shown(&o));
        assert!(std::fs::read(&to).unwrap() == first, "{name} is not the same");
        last = to;
    }
}

#[test]
fn the_same_words() {
    let test = "words";
    let sources: [(&str, &[u8]); 15] = [
        ("a.k", b"fn main() -> i64 { print(1); 7 }"), ("b", b"fn main() { }"), ("b.c.k", b"fn main() { }"), ("\u{65e5}\u{672c} x.k", b"fn main() { }"), ("back\\slash.k", b"use \"n\\\\m.k\"; use \"n:m.k\"; fn main() { print(N + M); }"),
        ("n\\m.k", b"const N = 1; fn f() { }"), ("n:m.k", b"const M = 2; fn f() { }"), ("syntax.k", b"fn main() { let = 1; }"), ("symbol.k", b"extern fn not_there(); fn main() { not_there(); }"),
        ("library.k", "extern \"not there \u{e9}\" fn f(); fn main() { f(); }".as_bytes()), ("not_utf8.k", b"fn main() { print(\"\xff\"); }"), ("hint.k", b"use \"none.k\" from \"a.h\"; fn main() { }"),
        ("nul.k", b"use \"a.k\\0b\"; fn main() { }"), ("directory.k", b"use \"sub\"; fn main() { }"), ("links.k", b"use \"sub/../n.k\" as a; use \"link.k\" as b; use \"./sub/to/n.k\" as c; use \"N.k\" as d; fn main() { a::f(); b::f(); c::f(); }"),
    ];
    for who in ["rust", "koto"] {
        let d = folder().join(test).join(who);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        sources.iter().for_each(|(name, text)| std::fs::write(d.join(name), text).unwrap());
        std::fs::write(d.join("n.k"), "fn f() { }").unwrap();
        std::os::unix::fs::symlink("n.k", d.join("link.k")).unwrap();
        std::os::unix::fs::symlink("..", d.join("sub/to")).unwrap();
        std::fs::write(d.join("links2.k"), "use \"sub/../n.k\" as a; use \"link.k\" as b; use \"./sub/to/n.k\" as c; fn main() { a::f(); b::f(); c::f(); }").unwrap();
    }
    let linux = "--target=linux";
    let jobs: &[&[&str]] = &[
        &["build", "a.k"], &["build", "b"], &["build", "b.c.k", "--opt=none", "--verify"], &["build", "\u{65e5}\u{672c} x.k"], &["build", "back\\slash.k"], &["build", "links2.k"], &["build", "./sub/../a.k", "-o", "dots"],
        &["build", "a.k", "-o", "x.o"], &["build", "a.k", linux, "-o", "y.o"], &["build", "a.k", linux, "-o", "y"], &["build", "a.k", "-o", ".o"], &["build", "a.k", "-o", "z.exe", "--gui", "--linker=lld", "--unknown"], &["build", "a.k", "-o", "sub/x"],
        &["build", "syntax.k"], &["build", "symbol.k"], &["build", "library.k"], &["build", "not_utf8.k"], &["build", "hint.k"], &["build", "nul.k"], &["build", "directory.k"], &["build", "links.k"], &["build", "not there.k"], &["build", "sub"], &["build", ""],
        &["build", "a.k", "-o", "none/x"], &["build", "a.k", "-o", "none/x.o"], &["build", "a.k", "-o", "sub"], &["build", "a.k", "-o", "/proc/x"], &["build", "a.k", "-o"],
        &["build", "a.k", "--target=windows"], &["build", "a.k", "--target=windows", linux, "-o", "last"], &["build", "a.k", linux, "--target=windows"], &["build", "a.k", "--target=mac"], &["build", "a.k", "--target="], &["build", "a.k", "--debug"], &["build", "a.k", "--target=windows", "--debug"],
        // (`koto build` alone runs a file `build`, which the one in koto cannot)
        &[], &["build", "a.k", "b"], &["build", "a.k", "--", "x"],
    ];
    for args in jobs {
        let [want, got] = both(test, args);
        assert_eq!(same_words(&want), same_words(&got), "{args:?}");
    }
    let [rust, koto] = files(test);
    let names: Vec<&str> = rust.iter().map(|f| f.0.as_str()).filter(|n| !n.ends_with(".k") && *n != "b").collect();
    assert_eq!(names, [".o", "a", "b.c", "b.out", "back\\slash", "dots", "last", "links2", "x.o", "y", "y.o", "z.exe", "\u{65e5}\u{672c} x"]);
    assert!(rust == koto, "{:?}", koto.iter().map(|f| (&f.0, f.1.len())).collect::<Vec<_>>());
    let o = Command::new(folder().join(test).join("koto/a")).output().unwrap();
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(7), &b"1\n"[..]));

    // `--time`: all but the times
    for args in [&["build", "a.k", "--time"][..], &["build", "a.k", "--time", "-o", "t.o"]] {
        let times = both(test, args).map(|o| String::from_utf8(o.stderr).unwrap().split(' ').map(|w| if w.contains('.') && w.parse::<f64>().is_ok() { "_" } else { w }).collect::<Vec<_>>().join(" "));
        assert_eq!(times[0], times[1]);
        assert!(times[0].contains("write and link _ ms | total _ ms\n"));
    }
}

// How `cc` is started: without one, with one that says much on both of its outputs, that is killed, or that wants input
#[test]
fn another_cc() {
    let d = folder().join("another_cc");
    let said = |name: &str, script: Option<&str>| {
        let bin = d.join(name);
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(d.join("a.k"), "fn main() { }").unwrap();
        if let Some(s) = script {
            std::fs::write(bin.join("cc"), format!("#!/bin/sh\n{s}\n")).unwrap();
            std::fs::set_permissions(bin.join("cc"), std::fs::Permissions::from_mode(if name == "forbidden" { 0o644 } else { 0o755 })).unwrap();
        }
        let [want, got] = [Path::new(KOTO), koto_exe()].map(|koto| {
            compiler(koto).current_dir(&d).env("PATH", &bin).args(["build", "a.k", "-o", "a"]).stdin(Stdio::piped()).output().unwrap()
        });
        assert!(same_words(&want) == same_words(&got), "{name}: {}\nkoto: {}", &shown(&want)[..300.min(shown(&want).len())], &shown(&got)[..300.min(shown(&got).len())]);
        assert!(!std::fs::read_dir(&d).unwrap().any(|f| f.unwrap().file_name().as_bytes().ends_with(b".o")), "{name}: a file is left");
        (got.status.code(), String::from_utf8_lossy(&got.stderr).into_owned())
    };
    assert_eq!(said("none", None), (Some(1), "cannot run `cc`: No such file or directory (install gcc or clang)\n".into()));
    assert_eq!(said("forbidden", Some("")).1, "cannot run `cc`: Permission denied (install gcc or clang)\n");
    let much = said("much", Some("i=0; while [ $i -lt 20000 ]; do echo \"out $i\"; echo \"error $i\" >&2; i=$((i+1)); done; exit 3"));
    assert!(much.0 == Some(1) && much.1.len() > 400_000);
    assert_eq!(said("killed", Some("echo x; kill -9 $$")), (Some(1), "link failed:\nx\n\n".into()));
    assert_eq!(said("input", Some("read x; echo \"[$x]\"; exit 1")).1, "link failed:\n[]\n\n");
    assert_eq!(said("bytes", Some("printf 'a\\377b' >&2; exit 1")).1, "link failed:\na\u{fffd}b\n");
    assert_eq!(said("good", Some("echo warning >&2")), (Some(0), String::new()));
    // all three closed: what is opened then gets their numbers
    for koto in [Path::new(KOTO), koto_exe()] {
        let to = d.join("closed");
        let _ = std::fs::remove_file(&to);
        let o = compiler(Path::new("sh")).current_dir(&d).args(["-c", "\"$0\" build a.k -o closed <&- >&- 2>&-"]).arg(koto).output().unwrap();
        assert!(o.status.success() && Command::new(&to).status().unwrap().success(), "{}", shown(&o));
    }
}
