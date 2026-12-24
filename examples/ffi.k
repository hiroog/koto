// Calling C and Windows API functions directly. Expected output in comments.
// `extern "lib"` names a DLL / import library; without it, the function comes from the C runtime.
extern "kernel32" fn GetStdHandle(which: i32) -> i64;
extern "kernel32" fn WriteFile(h: i64, buf: *u8, len: i32, written: *i32, overlapped: i64) -> i32;
extern "kernel32" fn QueryPerformanceCounter(out: *i64) -> i32;
extern "kernel32" fn QueryPerformanceFrequency(out: *i64) -> i32;
extern "kernel32" fn Sleep(ms: i32);
extern "user32" fn GetSystemMetrics(index: i32) -> i32;
extern fn strlen(s: *u8) -> i64;
extern fn cos(x: f64) -> f64;
extern fn atan2(y: f64, x: f64) -> f64;

fn write(s: *u8) {
    let written = alloc::<i32>(1);
    WriteFile(GetStdHandle(-11), s, strlen(s) as i32, written, 0);
    free(written);
}

fn main() -> i64 {
    write("hello from koto via WriteFile\n");   // hello from koto via WriteFile
    print(cos(0.0));                            // 1
    print(atan2(1.0, 1.0) * 4.0);               // 3.141592653589793
    let name = "koto";
    print(strlen(name));                        // 4
    print(name[1] as i64);                      // 111 (the byte 'o')

    // build a string byte by byte (u8 values, zero-filled so it ends in NUL)
    let buf = alloc::<u8>(8);
    buf[0] = 79; buf[1] = 75; buf[2] = 10;      // "OK\n"
    write(buf);                                 // OK
    free(buf);

    // the OS high-resolution counter, through out-parameters (&c[i] is the address of c[i])
    let c = alloc::<i64>(3);
    QueryPerformanceFrequency(c);
    QueryPerformanceCounter(&c[1]);
    Sleep(20);
    QueryPerformanceCounter(&c[2]);
    let ms = (c[2] - c[1]) as f64 * 1000.0 / c[0] as f64;
    print(ms >= 15.0 && ms < 1000.0);           // 1 (Sleep(20) took about 20 ms)
    free(c);

    print(GetSystemMetrics(0) > 0);             // 1 (primary screen width is positive, user32.dll)
    7
}
