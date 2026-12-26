// Reads the files that a program uses, in koto: what `load_uses` in src/main.rs does.
use "lexer.k";
use "ast.k";
use "lists.k";
use "parser.k";
use "names.k";
use "../examples/arena.k";
use "../examples/file.k";
use "../examples/file_windows.k";

extern "kernel32" fn GetFullPathNameW(path: *u16, room: u32, full: *u16, name: **u16) -> u32;
extern "kernel32" fn CompareStringOrdinal(a: *u16, a_len: i32, b: *u16, b_len: i32, ignore_case: i32) -> i32;

struct Seen { full: [u16], file: u32 }
struct Loader { a: *Arena, all: *Program, target: Target, seen: [Seen] }

fn is_slash(c: u8) -> bool { c == '/' || c == '\\' }

// Paths as std::path takes them apart. How much of one says where it starts: `C:`, `\\server\share`
fn prefix_len(path: [u8]) -> i64 {
    if path.len >= 2 && is_letter(path[0]) && path[1] == ':' { return 2; }
    if path.len < 3 || !is_slash(path[0]) || !is_slash(path[1]) || is_slash(path[2]) { return 0; }
    let mut i = 2;
    while i < path.len && !is_slash(path[i]) { i += 1; }
    if i < path.len { i += 1; }
    while i < path.len && !is_slash(path[i]) { i += 1; }
    i
}

// `path` without what says nothing at its end: `a/`, `a/.`. The first `start` bytes stay.
fn trimmed(path: [u8], start: i64) -> [u8] {
    let mut n = path.len;
    while n > start {
        if is_slash(path[n - 1]) || path[n - 1] == '.' && (n - 1 == start || is_slash(path[n - 2])) { n -= 1; } else { break; }
    }
    path[..n]
}

// the directory of a file, with a `\` at its end if there is something
fn directory(a: *Arena, path: [u8]) -> [u8] {
    let prefix = prefix_len(path);
    let mut start = prefix;                 // what is never cut off: `C:\`, or the first `.` of `.\a.k`
    if start < path.len && is_slash(path[start]) {
        start += 1;
    } else if start < path.len && path[start] == '.' && (start + 1 == path.len || is_slash(path[start + 1])) {
        start += 1;
    }
    let file = trimmed(path, start);
    let mut n = file.len;
    while n > start && !is_slash(path[n - 1]) { n -= 1; }
    let dir = trimmed(path[..n], start);
    if dir.len == 0 || is_slash(dir[dir.len - 1]) || dir.len == 2 && prefix == 2 { return dir; }
    format(room, a, "{}\\", dir)
}

// the path of a file that `program` names in a `use`
fn beside(a: *Arena, program: [u8], file: [u8]) -> [u8] {
    if prefix_len(file) > 0 { return file; }
    if file.len > 0 && is_slash(file[0]) { return format(room, a, "{}{}", program[..prefix_len(program)], file); }
    format(room, a, "{}{}", directory(a, program), file)
}

// A file is the same file however its path is written: `full_path` is compared without regard to case.
fn full_path(a: *Arena, path: [u8]) -> [u16] {
    let name = room::<u16>(a, path.len + 1);        // (with a 0 after it)
    MultiByteToWideChar(65001, 0, path.ptr, path.len as i32, name.ptr, path.len as i32);
    let n = GetFullPathNameW(name.ptr, 0, null, null) as i64;       // with the 0
    if n == 0 { return name[..path.len]; }
    let full = room::<u16>(a, n);
    full[..GetFullPathNameW(name.ptr, n as u32, full.ptr, null) as i64]
}
fn find_seen(l: *Loader, full: [u16]) -> Option<u32> {
    for s in l.seen {
        if CompareStringOrdinal(s.full.ptr, s.full.len as i32, full.ptr, full.len as i32, 1) == 2 { return Some(s.file); }
    }
    None
}

fn add_file(a: *Arena, p: *Program, path: [u8], text: [u8]) {
    let mut f = SourceFile { path: path, lines: 1, .. };
    if p.files.len > 0 { let last = p.files[p.files.len - 1]; f.before = last.before + last.lines; }
    for c in text { if c == '\n' { f.lines += 1; } }
    add(a, &p.files, f);
}

fn add_all<T>(a: *Arena, to: *[T], from: [T]) { for x in from { add(a, to, x); } }

// take over all that `p` defines
fn append(a: *Arena, all: *Program, p: *Program) {
    add_all(a, &all.types, p.types);
    add_all(a, &all.consts, p.consts);
    add_all(a, &all.statics, p.statics);
    add_all(a, &all.structs, p.structs);
    add_all(a, &all.enums, p.enums);
    add_all(a, &all.externs, p.externs);
    add_all(a, &all.fns, p.fns);
}

// All of a file. The arena gives its memory back: the names in a tree are parts of it.
fn read_text(a: *Arena, path: [u8]) -> Result<[u8], [u8]> {
    for c in path { if c == 0 { return Err("strings passed to WinAPI cannot contain NULs"); } }
    match read_file(path) {
        Ok(text) => {
            a.all.push(text.ptr);
            if is_utf8(text) { Ok(text) } else { Err("stream did not contain valid UTF-8") }
        }
        Err(why) => Err(format(room, a, "{}", why)),
    }
}

// source text -> tree
fn read_tree(a: *Arena, text: [u8], file: u32) -> Result<Program, Fault> {
    let mut tokens = Vec<Token>::with_capacity(text.len / 3);
    defer free(tokens.ptr);
    lex(a, text, file, &tokens)?;
    parse(a, tokens[..])
}

fn is_for(u: UseDef, target: Target) -> bool { u.target == None || u.target == Some(target) }

fn load(l: *Loader, uses: [UseDef], user: i64) -> Result<(), Fault> {
    let a = l.a;
    for u in uses {
        if !is_for(u, l.target) { continue; }
        let path = beside(a, l.all.files[user].path, u.path);
        let full = full_path(a, path);
        let n = l.all.files.len as u32;
        if let Some(file) = find_seen(l, full) {
            add(a, &l.all.links[user], Link { file: file, alias: u.alias });
            continue;
        }
        add(a, &l.all.links[user], Link { file: n, alias: u.alias });
        add(a, &l.seen, Seen { full: full, file: n });
        let text = match read_text(a, path) {
            Ok(text) => text,
            Err(why) => {
                let mut hint: [u8] = "";
                if u.headers.len > 0 { hint = format(room, a, " (`koto bind {}` writes it)", l.all.files[user].path); }
                return fail(u.pos, format(room, a, "cannot read {}: {}{}", path, why, hint));
            }
        };
        add_file(a, l.all, path, text);
        add(a, &l.all.links, none());
        let mut p = read_tree(a, text, n)?;
        for f in p.fns { if f.name == "main" { return fail(f.pos, "`main` belongs in the program, not in a file that it uses"); } }
        load(l, p.uses, n as i64)?;
        append(a, l.all, &p);
    }
    Ok(())
}

// Read the files that the program uses, and those that they use, each once. What they hold comes
// first, so that a name defined twice is reported in the program. A `use .. for` another target is
// not looked at, and neither is its file. `binding`: without the file that `koto bind` is about to
// write. (`p` has its own file already: `add_file`. After an error it
// has all files that were read.)
fn load_uses(a: *Arena, p: *Program, target: Target, binding: bool) -> Result<(), Fault> {
    let mut own = p[0];
    p[0] = Program { files: own.files, .. };
    add(a, &p.links, none());
    let program = own.files[0].path;
    let mut l = Loader { a: a, all: p, target: target, .. };
    add(a, &l.seen, Seen { full: full_path(a, program), file: 0 });
    if binding {
        for u in own.uses {
            if is_for(u, target) && u.headers.len > 0 { add(a, &l.seen, Seen { full: full_path(a, beside(a, program, u.path)), file: NOT_READ }); }
        }
    }
    let done = load(&l, own.uses, 0);
    append(a, p, &own);
    p.uses = own.uses;
    done?;
    resolve(a, p)
}

// a program with all its files
fn read_program(a: *Arena, path: [u8], text: [u8], target: Target, p: *Program) -> Result<(), Fault> {
    add_file(a, p, path, text);
    let files = p.files;
    p[0] = read_tree(a, text, 0)?;
    p.files = files;
    load_uses(a, p, target, false)
}
