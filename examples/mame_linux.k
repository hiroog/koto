// What mame.k needs of Linux: lines from the keyboard and the standard error. (mame_windows.k has the same for Windows.)
extern fn write(fd: i32, from: *void, n: i64) -> i64;
extern fn read(fd: i32, to: *void, n: i64) -> i64;

// Writes text as it is, without a line end: to the standard error, or the standard output.
fn write_text(text: [u8], error: bool) {
    let mut rest = text;
    while rest.len > 0 {
        let n = write(if error { 2 } else { 1 }, rest.ptr, rest.len);
        if n <= 0 { return; }
        rest = rest[n..];
    }
}

// Adds what comes next from the standard input to `to`. false: there is no more.
fn read_more(to: *Vec<u8>) -> bool {
    let bytes = alloc::<u8>(4096);
    defer free(bytes);
    let n = read(0, bytes, 4096);
    if n > 0 { to.append(bytes[0..n]); }
    n > 0
}
