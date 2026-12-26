mod ast;
#[cfg(windows)]
mod bind;
#[cfg(windows)]
mod bind_libs;
mod bind_names;
mod codegen;
#[cfg(windows)]
mod cparse;
mod debug;
mod format;
mod lexer;
#[cfg(windows)]
mod link;
#[cfg(not(windows))]
mod link_linux;
mod names;
mod parser;
#[cfg(windows)]
pub mod rt {
    // the runtime, compiled into the compiler for JIT runs (same source as koto_rt.lib)
    include!("../rt/koto_rt.rs");
}

use std::path::{Path, PathBuf};
use std::time::Instant;

// The compiler itself also runs on Linux: `koto build` for Linux. All else needs the runtime or Windows.
#[cfg(not(windows))]
const USAGE: &str = "usage:
  koto build <file.k> [-o out] [--time] [--opt=none|speed] [--clif] [--asm] [--verify]
        write an executable for Linux (x86-64), linked with `cc`; with `-o out.o` an object file
        the runtime (print, format, alloc, Vec, clock, args) is not there for Linux yet";
#[cfg(windows)]
const USAGE: &str = "usage:
  koto [run] <file.k> [--time] [--opt=none|speed] [--debug] [--clif] [--asm] [--verify] [-- arguments..]
        compile in memory (JIT) and run; what follows `--` is what `args()` gives the program
  koto build <file.k> [-o out.exe] [--gui] [--linker=msvc|lld] [--time] [--opt=..] [--debug] [--verify]
        write a Windows executable (--gui: Windows subsystem, no console window)
  koto build <file.k> --target=linux [-o out.o] [--time] [--opt=..] [--verify]
        write an object file for Linux (x86-64, ELF); the runtime (print, alloc, ..) is not there for it yet
  koto bind <file.k>
        write the declarations that a line like  use \"decls.k\" from \"windows.h\";  in file.k asks for:
        those of the C functions, types and constants that file.k uses
  --debug: check every index of an array or an alloc block, and stop at the first bad one";

// the path of a file that `program` names in a `use`
fn beside(program: &str, file: &str) -> PathBuf {
    Path::new(program).with_file_name("").join(file)
}

// Read the files that the program uses, and those that they use, each once. What they hold
// comes first, so that a name defined twice is reported in the program. `binding`: without
// the file that `koto bind` is about to write.
fn load_uses(prog: &mut ast::Program, binding: bool) -> Result<(), lexer::CompileError> {
    // a file is the same file however its path is written
    let key = |p: &Path| std::path::absolute(p).unwrap_or(p.into()).to_string_lossy().into_owned();
    let key = |p: &Path| if cfg!(windows) { key(p).to_lowercase() } else { key(p) };
    let mut seen = vec![(key(Path::new(&prog.files[0].path)), 0)];
    if binding {
        seen.extend(prog.uses.iter().filter(|u| !u.headers.is_empty()).map(|u| (key(&beside(&prog.files[0].path, &u.path)), names::NOT_READ)));
    }

    fn load(uses: &[ast::UseDef], user: usize, all: &mut ast::Program, seen: &mut Vec<(String, u32)>, key: &dyn Fn(&Path) -> String) -> Result<(), lexer::CompileError> {
        for u in uses {
            let file = beside(&all.files[user].path, &u.path);
            let known = seen.iter().find(|s| s.0 == key(&file)).map(|s| s.1);
            all.links[user].push(names::Link { file: known.unwrap_or(all.files.len() as u32), alias: u.alias.clone() });
            if known.is_some() {
                continue;
            }
            seen.push((key(&file), all.files.len() as u32));
            let src = std::fs::read_to_string(&file).or_else(|e| {
                let hint = if u.headers.is_empty() { String::new() } else { format!(" (`koto bind {}` writes it)", all.files[user].path) };
                lexer::err(u.pos, format!("cannot read {}: {e}{hint}", file.display()))
            })?;
            let n = all.files.len() as u32;
            all.add_file(file.display().to_string(), &src);
            all.links.push(Vec::new());
            let mut p = parser::Parser::new(lexer::lex(&src, n)?).program()?;
            if let Some(f) = p.fns.iter().find(|f| f.name == "main") {
                return lexer::err(f.pos, "`main` belongs in the program, not in a file that it uses");
            }
            load(&p.uses, n as usize, all, seen, key)?;
            all.append(&mut p);
        }
        Ok(())
    }
    let mut all = ast::Program { files: std::mem::take(&mut prog.files), links: vec![Vec::new()], ..Default::default() };
    let done = load(&prog.uses, 0, &mut all, &mut seen, &key);
    all.append(prog);
    all.uses = std::mem::take(&mut prog.uses);
    *prog = all;
    done.and_then(|_| names::resolve(prog))
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// `times`: when parsing and code generation started and ended, for --time
#[cfg(windows)]
fn write_for_windows(path: &str, out: Option<PathBuf>, obj: codegen::Object, linker: link::Linker, gui: bool, times: Option<[Instant; 3]>) {
    let exe = out.unwrap_or_else(|| PathBuf::from(path).with_extension("exe"));
    let obj_path = std::env::temp_dir().join(format!("koto-{}.obj", std::process::id()));
    if let Err(e) = std::fs::write(&obj_path, &obj.bytes) {
        eprintln!("cannot write {}: {e}", obj_path.display());
        std::process::exit(1);
    }
    let t3 = Instant::now();
    let lt = link::link(&obj_path, &exe, &obj.libs, linker, gui);
    let _ = std::fs::remove_file(&obj_path);
    let lt = lt.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let t4 = Instant::now();
    if let Some([t0, t1, t2]) = times {
        let size = std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
        eprintln!(
            "[koto build] {} fns, {} bytes machine code, exe {} bytes | parse {:.3} ms, codegen {:.3} ms, write obj {:.3} ms, find linker {:.3} ms, link {:.3} ms ({}) | total {:.3} ms",
            obj.stats.num_fns, obj.stats.code_bytes, size, ms(t1 - t0), ms(t2 - t1), ms(t3 - t2),
            ms(lt.find), ms(lt.link), if linker == link::Linker::Lld { "rust-lld" } else { "link.exe" }, ms(t4 - t0)
        );
    }
}

// An object file if `out` says so (`a.o`), and always on Windows, where nothing can link it. Otherwise an executable. The
// outer error is one in the program, the inner one is not.
fn write_for_linux(path: &str, out: Option<PathBuf>, obj: codegen::Object, times: Option<[Instant; 3]>) -> Result<Result<(), String>, lexer::CompileError> {
    let start = Instant::now();
    let to = out.unwrap_or_else(|| {
        let named = Path::new(path).extension().is_some();
        // (`prog` without an extension must not write over itself)
        PathBuf::from(path).with_extension(if cfg!(windows) { "o" } else if named { "" } else { "out" })
    });
    let write = |p: &Path| std::fs::write(p, &obj.bytes).map_err(|e| format!("cannot write {}: {e}", p.display()));
    let done = if cfg!(windows) || to.extension().is_some_and(|e| e == "o") {
        write(&to)
    } else if let Some(e) = obj.needs_runtime {
        return Err(e);
    } else {
        link_for_linux(&to, &obj.libs, write)
    };
    if let (Ok(()), Some([t0, t1, t2])) = (&done, times) {
        eprintln!(
            "[koto build] {} fns, {} bytes machine code, {} {} bytes | parse {:.3} ms, codegen {:.3} ms, write and link {:.3} ms | total {:.3} ms",
            obj.stats.num_fns, obj.stats.code_bytes, to.display(), std::fs::metadata(&to).map_or(0, |m| m.len()), ms(t1 - t0), ms(t2 - t1), ms(start.elapsed()), ms(t0.elapsed())
        );
    }
    Ok(done)
}

#[cfg(windows)]
fn link_for_linux(_: &Path, _: &[String], _: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    unreachable!("only the object file is written on Windows")
}

#[cfg(not(windows))]
fn link_for_linux(exe: &Path, libs: &[String], write: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    // beside the executable
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.o", std::process::id()));
    let obj = exe.with_file_name(name);
    let done = write(&obj).and_then(|_| link_linux::link(&obj, exe, libs));
    let _ = std::fs::remove_file(&obj);
    done
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // after `--`: the arguments of the program
    let ours = args.iter().position(|a| a == "--");
    args.truncate(ours.unwrap_or(args.len()));
    let mut pos: Vec<&String> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-o" {
            out = it.next().map(PathBuf::from);
        } else if !a.starts_with("--") {
            pos.push(a);
        }
    }
    let (cmd, path) = match pos.as_slice() {
        [c, p] if c.as_str() == "run" || matches!(c.as_str(), "build" | "bind") && ours.is_none() => (c.as_str(), p.as_str()),
        [p] => ("run", p.as_str()),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let flag = |f: &str| args.iter().any(|a| a == f);
    let target = match args.iter().rev().find_map(|a| a.strip_prefix("--target=")) {
        None if cfg!(not(windows)) => codegen::Target::Linux,
        Some("windows") if cfg!(not(windows)) => {
            eprintln!("--target=windows is only there on Windows");
            std::process::exit(2);
        }
        None | Some("windows") => codegen::Target::Windows,
        Some("linux") => codegen::Target::Linux,
        Some(t) => {
            eprintln!("unknown target `{t}`: there are `windows` and `linux`");
            std::process::exit(2);
        }
    };
    let linux = target == codegen::Target::Linux;
    if linux && (cmd != "build" || flag("--debug")) {
        eprintln!("for Linux, there is only `koto build`, without --debug: the runtime is not there for it yet");
        std::process::exit(2);
    }
    let opts = codegen::Options {
        target,
        opt_speed: !flag("--opt=none"),
        verify: flag("--verify"),
        print_clif: flag("--clif"),
        print_asm: flag("--asm"),
        debug: flag("--debug"),
    };
    let time = flag("--time");
    #[cfg(windows)]
    let linker = if flag("--linker=lld") { link::Linker::Lld } else { link::Linker::Msvc };

    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            std::process::exit(2);
        }
    };
    let fail = |e: lexer::CompileError, files: &[ast::SourceFile]| -> ! {
        let file = files.get(e.pos.file as usize).map_or(path, |f| &f.path);
        eprintln!("{file}:{}:{}: error: {}", e.pos.line, e.pos.col, e.msg);
        std::process::exit(1);
    };

    let t0 = Instant::now();
    let toks = lexer::lex(&src, 0).unwrap_or_else(|e| fail(e, &[]));
    let mut prog = parser::Parser::new(toks).program().unwrap_or_else(|e| fail(e, &[]));
    prog.add_file(path.to_string(), &src);
    #[cfg(windows)]
    if cmd == "bind" {
        bind::run(path, &mut prog).unwrap_or_else(|e| fail(e, &prog.files));
        return;
    }
    load_uses(&mut prog, false).unwrap_or_else(|e| fail(e, &prog.files));
    // a name that is not there may only be missing from what `koto bind` wrote
    let bound = prog.uses.iter().any(|u| !u.headers.is_empty());
    let fail = |mut e: lexer::CompileError| -> ! {
        if bound && e.msg.starts_with("unknown ") {
            e.msg += &format!(" (if a C header declares it, run `koto bind {path}`)");
        }
        fail(e, &prog.files)
    };
    let t1 = Instant::now();

    if cmd == "build" {
        let obj = codegen::compile_object(&prog, &opts).unwrap_or_else(|e| fail(e));
        let t2 = Instant::now();
        if linux {
            if let Err(e) = write_for_linux(path, out, obj, time.then_some([t0, t1, t2])).unwrap_or_else(|e| fail(e)) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        #[cfg(windows)]
        write_for_windows(path, out, obj, linker, flag("--gui"), time.then_some([t0, t1, t2]));
        return;
    }

    #[cfg(windows)]
    {
        let compiled = codegen::compile_jit(&prog, &opts).unwrap_or_else(|e| fail(e));
        let t2 = Instant::now();
        let ret = unsafe {
            rt::koto_start(compiled.debug);
            // the name of the compiler, its arguments and `--`
            rt::ARGS_SKIP.store(ours.map_or(usize::MAX, |n| n + 2), std::sync::atomic::Ordering::Relaxed);
            if opts.debug {
                rt::koto_debug_start();
            }
            if compiled.main_returns_i64 {
                let f: extern "C" fn() -> i64 = std::mem::transmute(compiled.main);
                f()
            } else {
                let f: extern "C" fn() = std::mem::transmute(compiled.main);
                f();
                0
            }
        };
        let t3 = Instant::now();
        if time {
            eprintln!(
                "[koto] {} lines, {} fns, {} bytes machine code | parse {:.3} ms, codegen+jit {:.3} ms, build total {:.3} ms | run {:.3} ms",
                src.lines().count(), compiled.stats.num_fns, compiled.stats.code_bytes,
                ms(t1 - t0), ms(t2 - t1), ms(t2 - t0), ms(t3 - t2)
            );
        }
        drop(compiled.module);
        std::process::exit(ret as i32);
    }
}
