// What the compiler needs of Windows to read a program: which paths there are, and which of them name the same file.
// (system_linux.k has the same for Linux.)
use "ast.k";
use "lexer.k";
use "../examples/arena.k";
use "../examples/file_windows.k";

extern "kernel32" fn GetFullPathNameW(path: *u16, room: u32, full: *u16, name: **u16) -> u32;
extern "kernel32" fn CompareStringOrdinal(a: *u16, a_len: i32, b: *u16, b_len: i32, ignore_case: i32) -> i32;

// where this compiler runs: what it makes code for if nothing else is said
fn host() -> Target { Target::Windows }

static SLASH: [u8] = "\\";                  // what it puts between two names
static NUL_IN_PATH: [u8] = "strings passed to WinAPI cannot contain NULs";

fn is_slash(c: u8) -> bool { c == '/' || c == '\\' }
fn is_before_name(c: u8) -> bool { is_slash(c) || c == ':' }

// How much of a path says where it starts: `C:`, `\\server\share`
fn prefix_len(path: [u8]) -> i64 {
    if path.len >= 2 && is_letter(path[0]) && path[1] == ':' { return 2; }
    if path.len < 3 || !is_slash(path[0]) || !is_slash(path[1]) || is_slash(path[2]) { return 0; }
    let mut i = 2;
    while i < path.len && !is_slash(path[i]) { i += 1; }
    if i < path.len { i += 1; }
    while i < path.len && !is_slash(path[i]) { i += 1; }
    i
}

// A file is the same file however its path is written: this one is compared without regard to case.
type FullPath = [u16];
fn full_path(a: *Arena, path: [u8]) -> FullPath {
    let name = room::<u16>(a, path.len + 1);        // (with a 0 after it)
    MultiByteToWideChar(65001, 0, path.ptr, path.len as i32, name.ptr, path.len as i32);
    let n = GetFullPathNameW(name.ptr, 0, null, null) as i64;       // with the 0
    if n == 0 { return name[..path.len]; }
    let full = room::<u16>(a, n);
    full[..GetFullPathNameW(name.ptr, n as u32, full.ptr, null) as i64]
}
fn same_file(x: FullPath, y: FullPath) -> bool { CompareStringOrdinal(x.ptr, x.len as i32, y.ptr, y.len as i32, 1) == 2 }
