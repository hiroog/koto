// Makes a Windows executable of an object file with link.exe, in koto: src/link.rs. It asks link.exe for the same, so the
// executable is the same as that of the compiler in Rust (tests/link.rs). What is kept in %TEMP%\koto is shared with it.
use "lists.k";
use "parser.k";
use "process.k";
use "msvc.k";
use "clif.k";
use "../examples/arena.k";
use "../examples/file.k";

extern "kernel32" fn GetTempPathW(room: u32, out: *u16) -> u32;
extern "kernel32" fn GetCurrentProcessId() -> u32;
extern "kernel32" fn CreateDirectoryW(path: *u16, security: *Security) -> i32;
extern "kernel32" fn MoveFileExW(from: *u16, to: *u16, flags: u32) -> i32;

struct LinkTimes { find: f64, link: f64 }

fn temp_dir(a: *Arena) -> [u8] {
    let to = room::<u16>(a, 32768);
    narrow(a, to[..GetTempPathW(32768, to.ptr) as i64])
}
// our part of it; it is made if it is not there
fn cache_dir(a: *Arena) -> [u8] {
    let dir = join(a, temp_dir(a), "koto");
    CreateDirectoryW(wide(a, dir), null);
    dir
}

// The runtime (rt/) as a file: it is in koto_clif.dll, and is written once. Its name has a number made from what is in it.
fn runtime_lib(a: *Arena) -> Result<[u8], [u8]> {
    let mut bytes: [u8] = none();
    let hash = cl_runtime(&bytes);
    let dir = cache_dir(a);
    let path = join(a, dir, format(room, a, "koto_rt-{:016x}.lib", hash));
    if exists(a, path) { return Ok(path); }
    // under another name first: a second compiler must not find the half of it
    let new = join(a, dir, format(room, a, "koto_rt-{:016x}.{}.tmp", hash, GetCurrentProcessId()));
    if let Err(why) = write_file(new, bytes) { return Err(format(room, a, "cannot write runtime library: {}", why)); }
    MoveFileExW(wide(a, new), wide(a, path), 1);
    Ok(path)
}

fn rust_lld(a: *Arena) -> Result<[u8], [u8]> {
    let Some(rustc) = in_path(a, "rustc.exe") else { return Err("--linker=lld needs rustc on PATH: program not found"); };
    let mut ran = match run_program(a, rustc, ["--print", "sysroot"][..]) {
        Ok(ran) => ran,
        Err(why) => return Err(format(room, a, "--linker=lld needs rustc on PATH: {}", why)),
    };
    let root: [u8] = if let Some(line) = next_line(&ran.out) { line } else { "" };
    let path = join(a, root, "lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe");
    if exists(a, path) { Ok(path) } else { Err(format(room, a, "rust-lld not found at {}", path)) }
}

// Finding the linker takes a while, so the answer is kept in a file, and it is searched again only when a path in there
// no longer exists.
fn load_cached(a: *Arena) -> Option<Toolchain> {
    let Ok(text) = read_file(join(a, cache_dir(a), "toolchain.txt")) else { return None; };
    a.all.push(text.ptr);
    if !is_utf8(text) { return None; }
    let mut t = Toolchain { .. };
    let mut rest = text;
    while let Some(line) = next_line(&rest) {
        if let Some(path) = after(line, "link=") { t.link = path; }
        if let Some(path) = after(line, "lld=") { t.lld = path; }
        if let Some(x) = after(line, "env:") {
            for c in x, i in 0.. { if c == '=' { add(a, &t.env, Variable { name: x[..i], value: x[i + 1..] }); break; } }
        }
    }
    if exists(a, t.link) { Some(t) } else { None }
}

fn save_cached(a: *Arena, t: Toolchain) {
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    out.format("link={}\n", t.link);
    if t.lld.len > 0 { out.format("lld={}\n", t.lld); }
    for v in t.env { out.format("env:{}={}\n", v.name, v.value); }
    let _ = write_file(join(a, cache_dir(a), "toolchain.txt"), out[..]);        // (the next one searches again)
}

fn toolchain(a: *Arena, need_lld: bool) -> Result<Toolchain, [u8]> {
    let old = load_cached(a);
    if let Some(t) = old && (!need_lld || t.lld.len > 0 && exists(a, t.lld)) { return Ok(t); }
    let Some(found) = find_msvc(a) else { return Err("MSVC link.exe not found: install Visual Studio (Build Tools) with the C++ workload"); };
    let mut t = found;
    if need_lld { t.lld = rust_lld(a)?; } else if let Some(x) = old { t.lld = x.lld; }
    save_cached(a, t);
    Ok(t)
}

// `libs`: those that the program names (`extern "user32" fn ..`). lld: with rust-lld instead of link.exe. gui: a program
// without a console window; the C runtime still starts at `main`. Err: all that the linker said.
fn link(a: *Arena, obj: [u8], exe: [u8], libs: [[u8]], lld: bool, gui: bool) -> Result<LinkTimes, [u8]> {
    let start = clock();
    let t = toolchain(a, lld)?;
    // (ours, which the linker gets as well)
    for v in t.env { SetEnvironmentVariableW(wide(a, v.name), wide(a, v.value)); }
    SetEnvironmentVariableW(wide(a, "VSLANG"), wide(a, "1033"));        // what it says in English
    let runtime = runtime_lib(a)?;
    let found = clock();

    let mut args: [[u8]] = none();
    if lld { add(a, &args, "-flavor"); add(a, &args, "link"); }
    if gui { add(a, &args, "/SUBSYSTEM:WINDOWS"); add(a, &args, "/ENTRY:mainCRTStartup"); } else { add(a, &args, "/SUBSYSTEM:CONSOLE"); }
    let always: [[u8]; 4] = ["/NOLOGO", "/INCREMENTAL:NO", "/OPT:REF", "/OPT:ICF"];
    for x in always { add(a, &args, x); }
    add(a, &args, format(room, a, "/OUT:{}", exe));
    add(a, &args, obj);
    add(a, &args, runtime);
    // the C runtime (the DLL): it has what starts our `main`
    let runtimes: [[u8]; 4] = ["msvcrt.lib", "vcruntime.lib", "ucrt.lib", "kernel32.lib"];
    for x in runtimes { add(a, &args, x); }
    for x in libs { add(a, &args, format(room, a, "{}.lib", x)); }
    match run_program(a, if lld { t.lld } else { t.link }, args) {
        Err(why) => Err(format(room, a, "cannot run the linker: {}", why)),
        Ok(ran) => {
            if ran.code != 0 { return Err(format(room, a, "link failed:\n{}{}", lossy(a, ran.out), lossy(a, ran.error))); }
            Ok(LinkTimes { find: found - start, link: clock() - found })
        }
    }
}
