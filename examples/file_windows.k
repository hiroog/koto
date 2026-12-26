// What file.k needs of Windows: the C runtime there has names in UTF-16, and sizes of 64 bits only in functions of its own.
use "file.k";

extern "kernel32" fn MultiByteToWideChar(codepage: u32, flags: u32, s: *u8, n: i32, out: *u16, room: i32) -> i32;
extern fn _wfopen(path: *u16, mode: *u16) -> *void;
extern fn fread(to: *void, size: i64, n: i64, f: *void) -> i64;
extern fn _fseeki64(f: *void, at: i64, from: i32) -> i32;
extern fn _ftelli64(f: *void) -> i64;
extern fn _errno() -> *i32;

inline fn error_number() -> i32 { _errno()[0] }

// null if it cannot be opened; `mode` is 'r' or 'w'
fn open_file(path: [u8], mode: u16) -> *void {
    let name = alloc::<u16>(path.len + 1);      // never more units than bytes, and a 0 after them
    defer free(name);
    let n = MultiByteToWideChar(65001, 8, path.ptr, path.len as i32, name, path.len as i32);
    name[n] = 0;                                // not UTF-8: an empty name ("Invalid argument")
    let how = [mode, 'b', 0];
    _wfopen(name, &how[0])
}

// all of an open file, with a 0 after it
inline fn read_open(f: *void) -> Result<[u8], *u8> {
    if _fseeki64(f, 0, 2) != 0 { return Err(why_not()); }
    let size = _ftelli64(f);
    if size < 0 || _fseeki64(f, 0, 0) != 0 { return Err(why_not()); }
    let text = alloc::<u8>(size + 1);
    if fread(text, 1, size, f) != size {
        free(text);
        return Err(why_not());
    }
    Ok(text[0..size])
}
