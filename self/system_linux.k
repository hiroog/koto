// What the compiler needs of Linux to read a program: which paths there are, and which of them name the same file.
// (system_windows.k has the same for Windows.)
use "ast.k";
use "../examples/arena.k";

extern fn realpath(path: *u8, full: *u8) -> *u8;
extern fn strlen(s: *u8) -> i64;

// where this compiler runs: what it makes code for if nothing else is said
fn host() -> Target { Target::Linux }

static SLASH: [u8] = "/";
static NUL_IN_PATH: [u8] = "file name contained an unexpected NUL byte";

fn is_slash(c: u8) -> bool { c == '/' }
fn is_before_name(c: u8) -> bool { is_slash(c) }
fn prefix_len(path: [u8]) -> i64 { 0 }

// for a function of C: with a 0 after it
fn with_zero(a: *Arena, s: [u8]) -> *u8 {
    let to = room::<u8>(a, s.len + 1);
    memcpy(to.ptr, s.ptr, s.len);
    to.ptr
}

// A file is the same file however its path is written: this one has no links in it. (The path as it is, if there is no such file.)
type FullPath = [u8];
fn full_path(a: *Arena, path: [u8]) -> FullPath {
    for c in path { if c == 0 { return path; } }
    let mut full: [u8; 4096] = [0; 4096];           // as long as `realpath` can make it
    if realpath(with_zero(a, path), &full[0]) == null { return path; }
    keep(a, full[..strlen(&full[0])])
}
fn same_file(x: FullPath, y: FullPath) -> bool { x == y }
