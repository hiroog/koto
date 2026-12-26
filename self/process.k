// Windows, for msvc.k, link.k and koto.k: names in UTF-16, variables of the environment, what is in a directory, and
// other programs, with all that they print. (The declarations of C that `koto bind` could make are written by hand, as in load.k.)
use "lists.k";
use "parser.k";
use "../examples/arena.k";
use "../examples/file.k";
use "../examples/file_windows.k";

extern "kernel32" fn WideCharToMultiByte(codepage: u32, flags: u32, s: *u16, n: i32, out: *u8, room: i32, other: *u8, used: *i32) -> i32;
extern "kernel32" fn GetLastError() -> u32;
extern "kernel32" fn SetLastError(code: u32);
extern "kernel32" fn FormatMessageW(flags: u32, from: *void, code: u32, language: u32, out: *u16, room: u32, args: *void) -> u32;
extern "kernel32" fn GetEnvironmentVariableW(name: *u16, out: *u16, room: u32) -> u32;
extern "kernel32" fn SetEnvironmentVariableW(name: *u16, value: *u16) -> i32;
extern "kernel32" fn GetFileAttributesW(path: *u16) -> u32;
extern "kernel32" fn FindFirstFileW(pattern: *u16, out: *FindData) -> *void;
extern "kernel32" fn FindNextFileW(h: *void, out: *FindData) -> i32;
extern "kernel32" fn FindClose(h: *void) -> i32;
extern "kernel32" fn CreateFileW(path: *u16, access: u32, share: u32, security: *Security, how: u32, flags: u32, like: *void) -> *void;
extern "kernel32" fn ReadFile(h: *void, to: *void, n: u32, done: *u32, overlapped: *void) -> i32;
extern "kernel32" fn WriteFile(h: *void, from: *void, n: u32, done: *u32, overlapped: *void) -> i32;
extern "kernel32" fn CloseHandle(h: *void) -> i32;
extern "kernel32" fn GetStdHandle(which: i32) -> *void;
extern "kernel32" fn GetConsoleMode(h: *void, mode: *u32) -> i32;
extern "kernel32" fn WriteConsoleW(h: *void, text: *u16, n: u32, done: *u32, reserved: *void) -> i32;
extern "kernel32" fn CreatePipe(from: **void, to: **void, security: *Security, size: u32) -> i32;
extern "kernel32" fn SetHandleInformation(h: *void, mask: u32, flags: u32) -> i32;
extern "kernel32" fn CreateProcessW(program: *u16, line: *u16, process: *Security, thread: *Security, inherit: i32, flags: u32, env: *void, dir: *u16, start: *StartupInfo, out: *ProcessInfo) -> i32;
extern "kernel32" fn CreateThread(security: *Security, stack: i64, f: fn(*void) -> u32, x: *void, flags: u32, id: *u32) -> *void;
extern "kernel32" fn WaitForSingleObject(h: *void, ms: u32) -> u32;
extern "kernel32" fn GetExitCodeProcess(h: *void, code: *u32) -> i32;

struct Security { size: u32, descriptor: *void, inherit: i32 }
struct FindData { attributes: u32, times: [u32; 6], size: [u32; 2], reserved: [u32; 2], name: [u16; 260], short: [u16; 14] }
struct StartupInfo {
    size: u32, reserved: *u16, desktop: *u16, title: *u16,
    place: [u32; 7], flags: u32, show: u16, more: u16, more_at: *u8,
    input: *void, output: *void, error: *void,
}
struct ProcessInfo { process: *void, thread: *void, process_id: u32, thread_id: u32 }

const NO_FILE: u32 = 0xFFFF_FFFF;           // of GetFileAttributesW
const DIRECTORY: u32 = 16;

// ---- text

// UTF-16 with a 0 after it, for a `..W` function
fn wide(a: *Arena, s: [u8]) -> *u16 {
    let to = room::<u16>(a, s.len + 1);         // never more units than bytes
    MultiByteToWideChar(65001, 0, s.ptr, s.len as i32, to.ptr, s.len as i32);
    to.ptr
}

fn narrow(a: *Arena, s: [u16]) -> [u8] {
    let to = room::<u8>(a, 3 * s.len);
    to[..WideCharToMultiByte(65001, 0, s.ptr, s.len as i32, to.ptr, to.len as i32, null, null) as i64]
}

// up to the 0
fn narrow_at(a: *Arena, s: *u16) -> [u8] {
    let mut n = 0;
    while s[n] != 0 { n += 1; }
    narrow(a, s[0..n])
}

// Text that may not be UTF-8 (a program prints a name in the system's code page): what cannot be a character is U+FFFD,
// once for each start of one that breaks off, as `String::from_utf8_lossy` does it.
fn lossy(a: *Arena, s: [u8]) -> [u8] {
    if is_utf8(s) { return s; }
    let to = room::<u8>(a, 3 * s.len);
    let mut n = 0;
    let mut i = 0;
    while i < s.len {
        let mut more = 0;                       // so many bytes follow the first
        match s[i] { 0xC2..=0xDF => more = 1, 0xE0..=0xEF => more = 2, 0xF0..=0xF4 => more = 3, _ => {} }
        let mut low = 0x80u8;                   // the next one lies between these
        let mut high = 0xBFu8;
        match s[i] { 0xE0 => low = 0xA0, 0xED => high = 0x9F, 0xF0 => low = 0x90, 0xF4 => high = 0x8F, _ => {} }
        let from = i;
        i += 1;
        while i - from <= more && i < s.len && s[i] >= low && s[i] <= high { i += 1; low = 0x80; high = 0xBF; }
        let whole = i - from == more + 1 && (more > 0 || s[from] < 0x80);
        let c: [u8] = if whole { s[from..i] } else { "\xEF\xBF\xBD" };
        for x in c { to[n] = x; n += 1; }
    }
    to[..n]
}

// what is after `start`, if `s` begins with it
fn after(s: [u8], start: [u8]) -> Option<[u8]> {
    if s.len >= start.len && s[..start.len] == start { Some(s[start.len..]) } else { None }
}
fn before(s: [u8], end: [u8]) -> Option<[u8]> {
    if s.len >= end.len && s[s.len - end.len..] == end { Some(s[..s.len - end.len]) } else { None }
}

// The next line of `rest`, without its end. None: there is no more.
fn next_line(rest: *[u8]) -> Option<[u8]> {
    let s = rest[0];
    if s.len == 0 { return None; }
    let mut n = 0;
    while n < s.len && s[n] != '\n' { n += 1; }
    rest[0] = s[min(n + 1, s.len)..];
    if n < s.len && n > 0 && s[n - 1] == '\r' { n -= 1; }
    Some(s[..n])
}

// why the last function of Windows failed, in its words: "The system cannot find the file specified. (os error 2)"
fn last_error(a: *Arena) -> [u8] {
    let code = GetLastError();
    let text = room::<u16>(a, 2048);
    let mut n = FormatMessageW(0x1000 | 0x200, null, code, 0, text.ptr, 2048, null) as i64;
    while n > 0 && text[n - 1] <= ' ' as u16 { n -= 1; }
    format(room, a, "{} (os error {})", narrow(a, text[..n]), code)
}

// ---- the environment and files

fn variable(a: *Arena, name: [u8]) -> Option<[u8]> {
    let name = wide(a, name);
    SetLastError(0);
    let size = GetEnvironmentVariableW(name, null, 0);      // with the 0
    if size == 0 { return if GetLastError() == 0 { Some("") } else { None }; }
    let to = room::<u16>(a, size as i64);
    Some(narrow(a, to[..GetEnvironmentVariableW(name, to.ptr, size) as i64]))
}

fn exists(a: *Arena, path: [u8]) -> bool { GetFileAttributesW(wide(a, path)) != NO_FILE }
fn is_directory(a: *Arena, path: [u8]) -> bool {
    let x = GetFileAttributesW(wide(a, path));
    x != NO_FILE && x & DIRECTORY != 0
}

fn join(a: *Arena, dir: [u8], name: [u8]) -> [u8] {
    if dir.len == 0 || dir[dir.len - 1] == '\\' || dir[dir.len - 1] == '/' { return format(room, a, "{}{}", dir, name); }
    format(room, a, "{}\\{}", dir, name)
}

// the names in a directory; none if it is not there
fn names_in(a: *Arena, dir: [u8]) -> [[u8]] {
    let mut all: [[u8]] = none();
    let x = room::<FindData>(a, 1).ptr;
    let h = FindFirstFileW(wide(a, join(a, dir, "*")), x);
    if h as i64 == -1 { return all; }
    defer FindClose(h);
    loop {
        let name = narrow_at(a, &x.name[0]);
        if name != "." && name != ".." { add(a, &all, name); }
        if FindNextFileW(h, x) == 0 { break; }
    }
    all
}

// The directories of PATH and its like. A `"` is no part of them, and a `;` between two of these does not part them.
// (An empty text has one, which is empty.)
fn paths_of(a: *Arena, list: [u8]) -> [[u8]] {
    let mut all: [[u8]] = none();
    let mut one: [u8] = none();
    let mut quoted = false;
    for c in list {
        if c == '"' { quoted = !quoted; } else if c == ';' && !quoted { add(a, &all, one); one = none(); } else { add(a, &one, c); }
    }
    add(a, &all, one);
    all
}

// a program that is in one of the directories of PATH
fn in_path(a: *Arena, program: [u8]) -> Option<[u8]> {
    for dir in paths_of(a, variable(a, "PATH")?) {
        let path = join(a, dir, program);
        if dir.len > 0 && exists(a, path) { return Some(path); }
    }
    None
}

// To the standard error: UTF-16 to a console, the bytes themselves to a file or pipe. (`print` has only the standard output.)
fn write_error(a: *Arena, text: [u8]) {
    let h = GetStdHandle(-12);
    let mut x = 0u32;
    if GetConsoleMode(h, &x) == 0 { WriteFile(h, text.ptr, text.len as u32, &x, null); return; }
    let w = wide(a, text);
    let mut n = 0;
    while w[n] != 0 { n += 1; }
    WriteConsoleW(h, w, n as u32, &x, null);
}

// ---- other programs

struct Ran { code: u32, out: [u8], error: [u8] }

struct Pipe { from: *void, text: Vec<u8> }

// all that comes out of a pipe, until the other end is closed
extern fn read_pipe(x: *void) -> u32 {
    let p = x as *Pipe;
    let part = alloc::<u8>(4096);
    defer free(part);
    let mut n = 0u32;
    while ReadFile(p.from, part, 4096, &n, null) != 0 { p.text.append(part[0..n as i64]); }
    0
}

// An argument as the C runtime takes it apart again: in quotes if there is a space in it; then a `\` before a quote is two.
fn quote(line: *Vec<u8>, arg: [u8], always: bool) {
    let mut quoted = always || arg.len == 0;
    for c in arg { if c == ' ' || c == '\t' { quoted = true; } }
    if quoted { line.push('"'); }
    let mut slashes = 0;
    for c in arg {
        if c == '\\' { slashes += 1; } else {
            if c == '"' { for _ in 0..slashes + 1 { line.push('\\'); } }
            slashes = 0;
        }
        line.push(c);
    }
    if quoted { for _ in 0..slashes { line.push('\\'); } line.push('"'); }
}

// Runs `program` (a path), without input, until it ends. Err: why it does not start.
fn run_program(a: *Arena, program: [u8], args: [[u8]]) -> Result<Ran, [u8]> {
    let mut line = Vec<u8>::new();
    defer free(line.ptr);
    quote(&line, program, true);
    for x in args { line.push(' '); quote(&line, x, false); }

    let shared = Security { size: size_of::<Security>() as u32, descriptor: null, inherit: 1 };
    let mut start = StartupInfo { size: size_of::<StartupInfo>() as u32, flags: 0x100, .. };      // with the three handles
    let mut out = Pipe { .. };
    let mut error = Pipe { .. };
    let nothing = wide(a, "NUL");
    start.input = CreateFileW(nothing, 0x8000_0000, 3, &shared, 3, 0, null);
    if CreatePipe(&out.from, &start.output, &shared, 0) == 0 { return Err(last_error(a)); }
    if CreatePipe(&error.from, &start.error, &shared, 0) == 0 { return Err(last_error(a)); }
    // our ends are not for the program: it would keep them open
    SetHandleInformation(out.from, 1, 0);
    SetHandleInformation(error.from, 1, 0);

    let mut p = ProcessInfo { .. };
    let started = CreateProcessW(null, wide(a, line[..]), null, null, 1, 0, null, null, &start, &p) != 0;
    let why: [u8] = if started { "" } else { last_error(a) };
    CloseHandle(start.input);
    CloseHandle(start.output);
    CloseHandle(start.error);
    defer { CloseHandle(out.from); CloseHandle(error.from); }
    if !started { return Err(why); }
    // both at once: the program waits when one of them is full
    let other = CreateThread(null, 0, read_pipe, &error as *void, 0, null);
    read_pipe(&out as *void);
    if other == null { read_pipe(&error as *void); } else { WaitForSingleObject(other, NO_FILE); CloseHandle(other); }
    WaitForSingleObject(p.process, NO_FILE);
    let mut code = 0u32;
    GetExitCodeProcess(p.process, &code);
    CloseHandle(p.process);
    CloseHandle(p.thread);
    defer { free(out.text.ptr); free(error.text.ptr); }
    Ok(Ran { code: code, out: keep(a, out.text[..]), error: keep(a, error.text[..]) })
}
