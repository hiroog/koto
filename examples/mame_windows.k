// What mame.k needs of Windows: lines from the keyboard and the standard error. (mame_linux.k has the same for Linux.)
extern "kernel32" fn GetStdHandle(which: i32) -> *void;
extern "kernel32" fn GetConsoleMode(h: *void, mode: *u32) -> i32;
extern "kernel32" fn ReadFile(h: *void, to: *void, n: u32, done: *u32, overlapped: *void) -> i32;
extern "kernel32" fn ReadConsoleW(h: *void, to: *void, n: u32, done: *u32, control: *void) -> i32;
extern "kernel32" fn WriteFile(h: *void, from: *void, n: u32, done: *u32, overlapped: *void) -> i32;
extern "kernel32" fn WriteConsoleW(h: *void, text: *u16, n: u32, done: *u32, reserved: *void) -> i32;
extern "kernel32" fn MultiByteToWideChar(codepage: u32, flags: u32, s: *u8, n: i32, out: *u16, room: i32) -> i32;
extern "kernel32" fn WideCharToMultiByte(codepage: u32, flags: u32, s: *u16, n: i32, out: *u8, room: i32, other: *u8, used: *i32) -> i32;

// Writes text as it is, without a line end: to the standard error, or the standard output. A console gets UTF-16.
fn write_text(text: [u8], error: bool) {
    let h = GetStdHandle(if error { -12 } else { -11 });
    let mut x = 0u32;
    if text.len == 0 { return; }
    if GetConsoleMode(h, &x) == 0 { WriteFile(h, text.ptr, text.len as u32, &x, null); return; }
    let wide = alloc::<u16>(text.len);
    defer free(wide);
    let n = MultiByteToWideChar(65001, 0, text.ptr, text.len as i32, wide, text.len as i32);
    WriteConsoleW(h, wide, n as u32, &x, null);
}

// Adds what comes next from the standard input to `to`: a line from a console, or a piece of a file. false: there is no more.
fn read_more(to: *Vec<u8>) -> bool {
    let h = GetStdHandle(-10);
    let mut x = 0u32;
    let bytes = alloc::<u8>(4096);
    defer free(bytes);
    if GetConsoleMode(h, &x) == 0 {
        if ReadFile(h, bytes, 4096, &x, null) == 0 { return false; }
        to.append(bytes[0..x as i64]);
        return x > 0;
    }
    let wide = alloc::<u16>(1024);
    defer free(wide);
    if ReadConsoleW(h, wide, 1024, &x, null) == 0 || x == 0 || wide[0] == 26 { return false; }     // 26: Ctrl+Z
    let n = WideCharToMultiByte(65001, 0, wide, x as i32, bytes, 4096, null, null);
    to.append(bytes[0..n as i64]);
    true
}
