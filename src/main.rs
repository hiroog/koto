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
  koto bind <file.k>
        write the declarations that a line like  use \"decls.k\" from \"windows.h\";  in file.k asks for:
        those of the C functions, types and constants that file.k uses
  --debug: check every index of an array or an alloc block, and stop at the first bad one";

// the path of a file that `program` names in a `use`
fn beside(program: &str, file: &str) -> PathBuf {
    Path::new(program).with_file_name("").join(file)
}

// Add the declarations of the files that the program uses. They come first, so that a name
// defined twice is reported in the program. `binding`: without those that `koto bind` writes.
fn load_uses(path: &str, prog: &mut ast::Program, binding: bool) -> Result<(), lexer::CompileError> {
    let mut all = ast::Program::default();
    for (k, u) in prog.uses.iter().enumerate() {
        if binding && !u.headers.is_empty() {
            continue;
        }
        let file = beside(path, &u.path);
        let src = std::fs::read_to_string(&file).or_else(|e| {
            let hint = if u.headers.is_empty() { String::new() } else { format!(" (`koto bind {path}` writes it)") };
            lexer::err(u.pos, format!("cannot read {}: {e}{hint}", file.display()))
        })?;
        let mut p = parser::Parser::new(lexer::lex(&src, k as u32 + 1)?).program()?;
        if let Some(pos) = p.fns.first().map(|f| f.pos).or(p.uses.first().map(|u| u.pos)) {
            return lexer::err(pos, "a file that is used can only hold `struct`, `enum`, `type`, `const`, `static` and `extern .. ;`");
        }
        all.types.append(&mut p.types);
        all.consts.append(&mut p.consts);
        all.statics.append(&mut p.statics);
        all.structs.append(&mut p.structs);
        all.enums.append(&mut p.enums);
        all.externs.append(&mut p.externs);
    }
    all.types.append(&mut prog.types);
    all.consts.append(&mut prog.consts);
    all.statics.append(&mut prog.statics);
    all.structs.append(&mut prog.structs);
    all.enums.append(&mut prog.enums);
    all.externs.append(&mut prog.externs);
    all.fns = std::mem::take(&mut prog.fns);
    all.uses = std::mem::take(&mut prog.uses);
    *prog = all;
    Ok(())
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
    let opts = codegen::Options {
        opt_speed: !flag("--opt=none"),
        verify: flag("--verify"),
        print_clif: flag("--clif"),
        print_asm: flag("--asm"),
        debug: flag("--debug"),
        file: path.to_string(),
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
    let fail = |e: lexer::CompileError, used: &[String]| -> ! {
        let file = match e.pos.file {
            0 => path.to_string(),
            n => beside(path, &used[n as usize - 1]).display().to_string(),
        };
        eprintln!("{file}:{}:{}: error: {}", e.pos.line, e.pos.col, e.msg);
        std::process::exit(1);
    };
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;

    let t0 = Instant::now();
    let toks = lexer::lex(&src, 0).unwrap_or_else(|e| fail(e, &[]));
    let mut prog = parser::Parser::new(toks).program().unwrap_or_else(|e| fail(e, &[]));
    let names: Vec<String> = prog.uses.iter().map(|u| u.path.clone()).collect();
    if cmd == "bind" {
        bind::run(path, &mut prog).unwrap_or_else(|e| fail(e, &names));
        return;
    }
    load_uses(path, &mut prog, false).unwrap_or_else(|e| fail(e, &names));
    // a name that is not there may only be missing from what `koto bind` wrote
    let bound = prog.uses.iter().any(|u| !u.headers.is_empty());
    let fail = |mut e: lexer::CompileError| -> ! {
        if bound && e.msg.starts_with("unknown ") {
            e.msg += &format!(" (if a C header declares it, run `koto bind {path}`)");
        }
        fail(e, &names)
    };
    let t1 = Instant::now();

    if cmd == "build" {
        let obj = codegen::compile_object(&prog, &opts).unwrap_or_else(|e| fail(e));
        let t2 = Instant::now();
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
