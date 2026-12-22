// Reading and writing whole files, for programs that say `use "file.k";` (files.k, count_names.k).
//   let s = read_file(path)?;              // free(s.ptr) when done
//   write_file(path, text)?;
// A path is UTF-8, like string literals and `args()`. An `Err` says why, in the words of the C runtime
// ("No such file or directory"); that text is good until the next one is made.

extern "kernel32" fn MultiByteToWideChar(codepage: u32, flags: u32, s: *u8, n: i32, out: *u16, room: i32) -> i32;
extern fn _wfopen(path: *u16, mode: *u16) -> *void;
extern fn fread(to: *void, size: i64, n: i64, f: *void) -> i64;
extern fn fwrite(from: *void, size: i64, n: i64, f: *void) -> i64;
extern fn fclose(f: *void) -> i32;
extern fn _fseeki64(f: *void, at: i64, from: i32) -> i32;
extern fn _ftelli64(f: *void) -> i64;
extern fn _errno() -> *i32;
extern fn strerror(number: i32) -> *u8;

fn why_not() -> *u8 { strerror(_errno()[0]) }

// null if it cannot be opened; `mode` is 'r' or 'w'
fn open_file(path: [u8], mode: u16) -> *void {
    let name = alloc::<u16>(path.len + 1);      // never more units than bytes, and a 0 after them
    defer free(name);
    let n = MultiByteToWideChar(65001, 8, path.ptr, path.len as i32, name, path.len as i32);
    name[n] = 0;                                // not UTF-8: an empty name ("Invalid argument")
    let how = [mode, 'b', 0];
    _wfopen(name, &how[0])
}

// All of a file. There is a 0 after it, which does not count.
fn read_file(path: [u8]) -> Result<[u8], *u8> {
    let f = open_file(path, 'r');
    if f == null { return Err(why_not()); }
    defer fclose(f);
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

// A new file, or in the place of the old one.
fn write_file(path: [u8], text: [u8]) -> Result<(), *u8> {
    let f = open_file(path, 'w');
    if f == null { return Err(why_not()); }
    let n = fwrite(text.ptr, 1, text.len, f);
    // what is still in the buffer is written by `fclose`: it can fail, too
    if fclose(f) != 0 || n != text.len { Err(why_not()) } else { Ok(()) }
}
