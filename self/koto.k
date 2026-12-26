// The compiler: from a koto program to an executable, for the system that it runs on, in koto. It is used like `koto build`:
//   koto self\koto.k -- build examples\ffi.k -o ffi.exe --time
// and gives the same executable, or the same error (tests/link.rs, tests/self_linux.rs). `koto run` and `koto bind` are only
// in the compiler in Rust yet. On Windows, --target=linux writes an object file for Linux. What each system has of its own
// is in the files that say so. It needs koto_clif.dll (libkoto_clif.so), see clif.k.
use "lexer.k";
use "ast.k";
use "lists.k";
use "parser.k";
use "load.k";
use "types.k";
use "check.k";
use "object.k";
use "clif.k";
use "text.k";
use "system_windows.k" for windows;
use "system_linux.k" for linux;
use "process_windows.k" for windows;
use "process_linux.k" for linux;
use "link_windows.k" for windows;
use "link_linux.k" for linux;
use "../examples/arena.k";
use "../examples/file.k";

// a line for the standard error
fn complain(a: *Arena, text: Format) { write_error(a, format(room, a, "{}\n", text)); }

// Where the ending of a file's name starts, with its `.`. The length of `file`, if it has none.
fn ending_at(file: [u8]) -> i64 {
    let mut name = file.len;
    while name > prefix_len(file) && !is_slash(file[name - 1]) { name -= 1; }
    let mut n = file.len;
    for i in name + 1..file.len { if file[i] == '.' { n = i; } }
    n
}
fn is_object(path: [u8]) -> bool { let file = trimmed(path, prefix_len(path)); file[ending_at(file)..] == ".o" }

// where it goes if nobody says it: `a\b.k` -> `a\b.exe`
fn beside_it(a: *Arena, path: [u8], linux: bool) -> [u8] {
    let file = trimmed(path, prefix_len(path));
    let n = ending_at(file);
    if !linux { return format(room, a, "{}.exe", file[..n]); }
    if host() != Target::Linux { return format(room, a, "{}.o", file[..n]); }
    // (`prog` without an ending must not write over itself)
    if n < file.len { file[..n] } else { format(room, a, "{}.out", file) }
}

struct Todo { path: [u8], to: [u8], linux: bool, speed: bool, debug: bool, lld: bool, gui: bool, time: bool, s: Settings }

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut words: [[u8]] = none();
    let mut out: Option<[u8]> = None;
    let mut t = Todo { speed: true, .. };
    let mut named: Option<[u8]> = None;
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
            _ => { if let Some(name) = after(x, "--target=") { named = Some(name); } else if after(x, "--") == None { add(&a, &words, x); } }
        }
    }
    if !good || words.len != 2 || words[0] != "build" { complain(&a, "{}", USAGE); return 2; }
    let mut target = host();
    if let Some(name) = named {
        let Some(x) = target_named(name) else { complain(&a, "unknown target `{}`: there are `windows` and `linux`", name); return 2; };
        target = x;
    }
    t.linux = target == Target::Linux;
    if !t.linux && host() != Target::Windows { complain(&a, "--target=windows is only there on Windows"); return 2; }
    if t.linux && t.debug { complain(&a, "for Linux, there is only `koto build`, without --debug"); return 2; }
    t.path = words[1];
    t.to = if let Some(x) = out { x } else { beside_it(&a, t.path, t.linux) };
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
    // An object file if `-o` says so (`a.o`), and always for Linux on Windows, where nothing can link it.
    let mut steps: [u8] = "";
    if t.linux && (host() != Target::Linux || is_object(t.to)) {
        if let Err(why) = write_file(t.to, bytes) { complain(a, "cannot write {}: {}", t.to, why); return 1; }
        steps = format(room, a, "write and link {:.3} ms", (clock() - made) * 1000.0);
    } else {
        let mut libs: [[u8]] = none();
        for e in p.externs { if let Some(l) = e.lib && !holds(libs, l) { add(a, &libs, l); } }
        match link(a, bytes, t.to, libs, t.lld, t.gui) { Ok(all) => steps = all, Err(why) => { complain(a, "{}", why); return 1; } }
    }
    if t.time {
        let end = clock();
        let what = if t.linux { t.to } else { "exe" };
        complain(a, "[koto build] {} fns, {} bytes machine code, {} {} bytes | parse {:.3} ms, codegen {:.3} ms, {} | total {:.3} ms",
            n.fns, n.bytes, what, size_of_file(t.to), (read - start) * 1000.0, (made - read) * 1000.0, steps, (end - start) * 1000.0);
    }
    0
}

fn report(a: *Arena, p: Program, e: Fault, hint: [u8]) {
    complain(a, "{}:{}:{}: error: {}{}", p.files[e.pos.file].path, e.pos.line, e.pos.col, e.why, hint);
}

fn size_of_file(path: [u8]) -> i64 {
    let Ok(all) = read_file(path) else { return 0; };
    defer free(all.ptr);
    all.len
}
