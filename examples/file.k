// Reading and writing whole files, for programs that say `use "file.k";` (files.k, count_names.k).
//   let s = read_file(path)?;              // free(s.ptr) when done
//   write_file(path, text)?;
// A path is UTF-8, like string literals and `args()`. An `Err` says why, in the words of the C runtime
// ("No such file or directory"); that text is good until the next one is made.
// How a file is opened, and how much is in it, is another matter on each system:
use "file_windows.k" for windows;
use "file_linux.k" for linux;

extern fn fwrite(from: *void, size: i64, n: i64, f: *void) -> i64;
extern fn fclose(f: *void) -> i32;
extern fn strerror(number: i32) -> *u8;

fn why_not() -> *u8 { strerror(error_number()) }

// All of a file. There is a 0 after it, which does not count.
fn read_file(path: [u8]) -> Result<[u8], *u8> {
    let f = open_file(path, 'r');
    if f == null { return Err(why_not()); }
    defer fclose(f);
    read_open(f)
}

// A new file, or in the place of the old one.
fn write_file(path: [u8], text: [u8]) -> Result<(), *u8> {
    let f = open_file(path, 'w');
    if f == null { return Err(why_not()); }
    let n = fwrite(text.ptr, 1, text.len, f);
    // what is still in the buffer is written by `fclose`: it can fail, too
    if fclose(f) != 0 || n != text.len { Err(why_not()) } else { Ok(()) }
}
