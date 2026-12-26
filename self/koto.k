// The compiler: from a koto program to a Windows executable, in koto. It is used like `koto build`:
//   koto self\koto.k -- build examples\ffi.k -o ffi.exe --time
// and gives the same executable, or the same error (tests/link.rs). `koto run` and `koto bind` are only in the compiler in Rust yet.
// With --target=linux it writes an object file for Linux. The compiler itself runs only on Windows, as it uses
// functions of Windows (process.k): linking for Linux (src/link_linux.rs) is not here. It needs koto_clif.dll, see clif.k.
use "lexer.k";
use "ast.k";
use "lists.k";
use "load.k";
use "types.k";
use "check.k";
use "object.k";
use "clif.k";
use "process.k";
use "link.k";
use "../examples/arena.k";
use "../examples/file.k";
use "../examples/file_windows.k";

static USAGE: [u8] = """
usage:
  koto build <file.k> [-o out.exe] [--gui] [--linker=msvc|lld] [--time] [--opt=..] [--debug] [--verify]
        write a Windows executable (--gui: Windows subsystem, no console window)
  koto build <file.k> --target=linux [-o out.o] [--time] [--opt=..] [--verify]
        write an object file for Linux (x86-64, ELF); `koto build` on Linux makes executables
  --debug: check every index of an array or an alloc block, and stop at the first bad one
""";

extern "kernel32" fn DeleteFileW(path: *u16) -> i32;

// a line for the standard error
fn complain(a: *Arena, text: Format) { write_error(a, format(room, a, "{}\n", text)); }

// `a\b.k` -> `a\b.exe`, or another ending
fn beside_it(a: *Arena, path: [u8], ending: [u8]) -> [u8] {
    let start = prefix_len(path);
    let file = trimmed(path, start);
    let mut name = file.len;
    while name > start && !is_slash(file[name - 1]) { name -= 1; }
    let mut n = file.len;
    for i in name + 1..file.len { if file[i] == '.' { n = i; } }
    format(room, a, "{}.{}", file[..n], ending)
}

struct Todo { path: [u8], to: [u8], linux: bool, speed: bool, debug: bool, lld: bool, gui: bool, time: bool, s: Settings }

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut words: [[u8]] = none();
    let mut out: Option<[u8]> = None;
    let mut t = Todo { speed: true, .. };
    let mut target: [u8] = "windows";
    let mut rest = args();
    let mut good = true;
    while rest.len > 0 {
        let x = rest[0];
        rest = rest[1..];
        match x {
            "-o" => { out = None; if rest.len > 0 { out = Some(rest[0]); rest = rest[1..]; } }
            "--" => { good = false; break; }        // (arguments for the program: only `koto run` has them)
            "--opt=none" => t.speed = false,
            "--debug" => t.debug = true,
            "--linker=lld" => t.lld = true,
            "--gui" => t.gui = true,
            "--time" => t.time = true,
            "--verify" => t.s.verify = true,
            "--clif" => t.s.show = t.s.show | 1,
            "--asm" => t.s.show = t.s.show | 2,
            _ => { if let Some(name) = after(x, "--target=") { target = name; } else if after(x, "--") == None { add(&a, &words, x); } }
        }
    }
    if !good || words.len != 2 || words[0] != "build" { complain(&a, "{}", USAGE); return 2; }
    match target {
        "windows" => {}
        "linux" => t.linux = true,
        _ => { complain(&a, "unknown target `{}`: there are `windows` and `linux`", target); return 2; }
    }
    if t.linux && t.debug { complain(&a, "for Linux, there is only `koto build`, without --debug"); return 2; }
    t.path = words[1];
    t.to = if let Some(x) = out { x } else { beside_it(&a, t.path, if t.linux { "o" } else { "exe" }) };
    build(&a, t)
}

// gives the exit code
fn build(a: *Arena, t: Todo) -> i64 {
    let text = match read_text(a, t.path) {
        Ok(text) => text,
        Err(why) => { complain(a, "cannot read {}: {}", t.path, why); return 2; }
    };
    let target = if t.linux { Target::Linux } else { Target::Windows };
    let start = clock();
    let mut p = Program { .. };
    if let Err(e) = read_program(a, t.path, text, target, &p) { report(a, p, e, ""); return 1; }
    let read = clock();

    let mut c = Check { a: a, p: &p, linux: t.linux, debug: t.debug, b: cl_open(t.linux, t.speed, t.s.verify), .. };
    defer cl_close(c.b);
    c.t = new_types(a);
    defer release_check(&c);
    if let Err(e) = check(&c) {
        // a name that is not there may only be missing from what `koto bind` wrote
        let mut bound = false;
        for u in p.uses { if is_for(u, target) && u.headers.len > 0 { bound = true; } }
        report(a, p, e, if bound && after(e.why, "unknown ") != None { format(room, a, " (if a C header declares it, run `koto bind {}`)", t.path) } else { "" });
        return 1;
    }
    let mut n = Counts { .. };
    let bytes = make_object(&c, t.s, &n);
    let made = clock();
    if t.linux {
        if let Err(why) = write_file(t.to, bytes) { complain(a, "cannot write {}: {}", t.to, why); return 1; }
        let end = clock();
        if t.time {
            complain(a, "[koto build] {} fns, {} bytes machine code, {} {} bytes | parse {:.3} ms, codegen {:.3} ms, write and link {:.3} ms | total {:.3} ms",
                n.fns, n.bytes, t.to, size_of_file(t.to), (read - start) * 1000.0, (made - read) * 1000.0, (end - made) * 1000.0, (end - start) * 1000.0);
        }
        return 0;
    }

    let obj = join(a, temp_dir(a), format(room, a, "koto-{}.obj", GetCurrentProcessId()));
    if let Err(why) = write_file(obj, bytes) { complain(a, "cannot write {}: {}", obj, why); return 1; }
    let written = clock();
    let mut libs: [[u8]] = none();
    for e in p.externs { if let Some(l) = e.lib && !holds(libs, l) { add(a, &libs, l); } }
    let done = link(a, obj, t.to, libs, t.lld, t.gui);
    DeleteFileW(wide(a, obj));
    let times = match done { Ok(times) => times, Err(why) => { complain(a, "{}", why); return 1; } };
    if t.time {
        let end = clock();
        complain(a, "[koto build] {} fns, {} bytes machine code, exe {} bytes | parse {:.3} ms, codegen {:.3} ms, write obj {:.3} ms, find linker {:.3} ms, link {:.3} ms ({}) | total {:.3} ms",
            n.fns, n.bytes, size_of_file(t.to), (read - start) * 1000.0, (made - read) * 1000.0, (written - made) * 1000.0,
            times.find * 1000.0, times.link * 1000.0, if t.lld { "rust-lld" } else { "link.exe" }, (end - start) * 1000.0);
    }
    0
}

fn report(a: *Arena, p: Program, e: Fault, hint: [u8]) {
    complain(a, "{}:{}:{}: error: {}{}", p.files[e.pos.file].path, e.pos.line, e.pos.col, e.why, hint);
}

fn size_of_file(path: [u8]) -> i64 {
    let f = open_file(path, 'r');
    if f == null { return 0; }
    defer fclose(f);
    if _fseeki64(f, 0, 2) != 0 { 0 } else { _ftelli64(f) }
}
