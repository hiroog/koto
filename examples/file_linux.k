// What file.k needs of Linux. A path is the bytes that it is: it does not have to be UTF-8.
use "file.k";

extern fn fopen(path: *u8, mode: *u8) -> *void;
extern fn fread(to: *void, size: i64, n: i64, f: *void) -> i64;
extern fn ferror(f: *void) -> i32;
extern fn memcpy(to: *void, from: *void, n: i64) -> *void;
extern fn __errno_location() -> *i32;

inline fn error_number() -> i32 { __errno_location()[0] }

// null if it cannot be opened; `mode` is 'r' or 'w'
fn open_file(path: [u8], mode: u8) -> *void {
    let name = alloc::<u8>(path.len + 1);       // with a 0 after it
    defer free(name);
    memcpy(name, path.ptr, path.len);
    let how = [mode, 'e', 0];                   // e: other programs that are started do not get it
    fopen(name, &how[0])
}

// All of an open file, with a 0 after it. How much there is shows only at its end: a pipe or a file in /proc has no size,
// and a directory can be opened, too, but not read.
fn read_open(f: *void) -> Result<[u8], *u8> {
    let mut room = 1 << 16;
    let mut text = alloc::<u8>(room);
    let mut n = 0;
    loop {
        n += fread(&text[n], 1, room - 1 - n, f);
        if n < room - 1 { break; }
        let more = alloc::<u8>(2 * room);
        memcpy(more, text, n);
        free(text);
        text = more;
        room *= 2;
    }
    if ferror(f) != 0 {
        let why = why_not();
        free(text);
        return Err(why);
    }
    Ok(text[0..n])
}
