mod ast;
mod bind;
mod bind_libs;
mod bind_names;
mod codegen;
mod cparse;
mod debug;
mod format;
mod lexer;
mod link;
mod names;
mod parser;
pub mod rt {
    // the runtime, compiled into the compiler for JIT runs (same source as koto_rt.lib)
    include!("../rt/koto_rt.rs");
}

use std::path::{Path, PathBuf};
use std::time::Instant;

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
    let key = |p: &Path| std::path::absolute(p).unwrap_or(p.into()).to_string_lossy().to_lowercase();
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
        None | Some("windows") => codegen::Target::Windows,
        Some("linux") => codegen::Target::Linux,
        Some(t) => {
            eprintln!("unknown target `{t}`: there are `windows` and `linux`");
            std::process::exit(2);
        }
    };
    let linux = target == codegen::Target::Linux;
    if linux && (cmd != "build" || flag("--debug")) {
        eprintln!("--target=linux is only for `koto build`, without --debug: the runtime is not there for Linux yet");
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
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;

    let t0 = Instant::now();
    let toks = lexer::lex(&src, 0).unwrap_or_else(|e| fail(e, &[]));
    let mut prog = parser::Parser::new(toks).program().unwrap_or_else(|e| fail(e, &[]));
    prog.add_file(path.to_string(), &src);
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
            // not linked yet: `cc a.o` does that on Linux
            let to = out.unwrap_or_else(|| PathBuf::from(path).with_extension("o"));
            if let Err(e) = std::fs::write(&to, &obj.bytes) {
                eprintln!("cannot write {}: {e}", to.display());
                std::process::exit(1);
            }
            if time {
                eprintln!(
                    "[koto build] {} fns, {} bytes machine code, object file {} bytes | parse {:.3} ms, codegen {:.3} ms, write {:.3} ms",
                    obj.stats.num_fns, obj.stats.code_bytes, obj.bytes.len(), ms(t1 - t0), ms(t2 - t1), ms(t2.elapsed())
                );
            }
            return;
        }
        let exe = out.unwrap_or_else(|| PathBuf::from(path).with_extension("exe"));
        let obj_path = std::env::temp_dir().join(format!("koto-{}.obj", std::process::id()));
        if let Err(e) = std::fs::write(&obj_path, &obj.bytes) {
            eprintln!("cannot write {}: {e}", obj_path.display());
            std::process::exit(1);
        }
        let t3 = Instant::now();
        let lt = link::link(&obj_path, &exe, &obj.libs, linker, flag("--gui"));
        let _ = std::fs::remove_file(&obj_path);
        let lt = lt.unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
        let t4 = Instant::now();
        if time {
            let size = std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
            eprintln!(
                "[koto build] {} fns, {} bytes machine code, exe {} bytes | parse {:.3} ms, codegen {:.3} ms, write obj {:.3} ms, find linker {:.3} ms, link {:.3} ms ({}) | total {:.3} ms",
                obj.stats.num_fns, obj.stats.code_bytes, size, ms(t1 - t0), ms(t2 - t1), ms(t3 - t2),
                ms(lt.find), ms(lt.link), if linker == link::Linker::Lld { "rust-lld" } else { "link.exe" }, ms(t4 - t0)
            );
        }
        return;
    }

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
