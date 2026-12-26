// What the runtime needs of Linux: functions of the C library, which `cc` links to every program anyway. Included by
// koto_rt.rs; windows.rs has the same for Windows. There is no report of a crash (crash.rs) and no --debug (bounds.rs) yet.

use core::ffi::{CStr, c_char};
use core::sync::atomic::AtomicI32;

unsafe extern "C" {
    fn write(fd: i32, buf: *const u8, n: usize) -> isize;
    fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
    fn open(path: *const c_char, flags: i32, ...) -> i32;
    fn close(fd: i32) -> i32;
    fn getenv(name: *const c_char) -> *const c_char;
    fn malloc(size: usize) -> *mut u8;
    fn calloc(n: usize, size: usize) -> *mut u8;
    fn free(p: *mut u8);
    fn clock_gettime(clock: i32, time: *mut [i64; 2]) -> i32;
    fn exit(code: i32) -> !;
    fn __errno_location() -> *mut i32;
}

const EINTR: i32 = 4;
const O_CLOEXEC: i32 = 0o2000000;
const ZEROED: u32 = 1;

// text for the standard output or the standard error, and for the log
fn write_out(output: bool, text: &[u8]) {
    write_all(if output { 1 } else { 2 }, text);
    if let Some(fd) = log_file() {
        write_all(fd, text);
    }
}

// `write` may take only a part, and a signal may come first
fn write_all(fd: i32, mut b: &[u8]) {
    while !b.is_empty() {
        let n = unsafe { write(fd, b.as_ptr(), b.len()) };
        if n > 0 {
            b = &b[n as usize..];
        } else if n == 0 || unsafe { *__errno_location() } != EINTR {
            return; // there is nobody to tell
        }
    }
}

// the file named by KOTO_LOG, opened when something is first written
fn log_file() -> Option<i32> {
    const WRITE_NEW_APPEND: i32 = 0o1 | 0o100 | 0o1000 | 0o2000; // O_WRONLY, O_CREAT, O_TRUNC, O_APPEND
    const UNKNOWN: i32 = -2; // not looked up yet
    const NONE: i32 = -1; // also what `open` gives if it cannot
    static LOG: AtomicI32 = AtomicI32::new(UNKNOWN);
    let mut fd = LOG.load(Ordering::Relaxed);
    if fd == UNKNOWN {
        unsafe {
            let path = getenv(c"KOTO_LOG".as_ptr());
            let named = !path.is_null() && *path != 0;
            fd = if named { open(path, WRITE_NEW_APPEND | O_CLOEXEC, 0o666) } else { NONE };
            if let Err(first) = LOG.compare_exchange(UNKNOWN, fd, Ordering::Relaxed, Ordering::Relaxed) {
                if fd != NONE {
                    close(fd); // another thread was first
                }
                fd = first;
            } else if named && fd == NONE {
                let mut o = Out::new(To::Error);
                o.bytes(b"koto: cannot open the file named by KOTO_LOG\n");
                o.flush(true);
            }
        }
    }
    (fd != NONE).then_some(fd)
}

// null if there is not so much memory; `flags`: 0 or ZEROED
unsafe fn heap_alloc(flags: u32, size: usize) -> *mut u8 {
    unsafe { if flags == ZEROED { calloc(size, 1) } else { malloc(size) } }
}

unsafe fn heap_free(p: *mut u8) {
    unsafe { free(p) };
}

// a clock, and how much it counts in a second
fn ticks(now: &mut i64, freq: &mut i64) {
    const CLOCK_MONOTONIC: i32 = 1;
    let mut time = [0; 2]; // seconds, nanoseconds
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut time) };
    (*now, *freq) = (time[0] * 1_000_000_000 + time[1], 1_000_000_000);
}

unsafe fn quit(code: u32) -> ! {
    unsafe { exit(code as i32) }
}

// `koto: <text>`
fn report_here(args: core::fmt::Arguments) {
    let mut o = Out::new(To::Error);
    o.bytes(b"koto: ");
    let _ = o.write_fmt(args);
    o.bytes(b"\n");
    o.flush(true);
}

// see koto_args. The C library gives the arguments only to `main`, which is not told to hand them on, so they are read
// from the system: each with a NUL after it. They are taken as they are, UTF-8 or not: a path has to stay the same.
fn read_args(skip: usize) -> *mut [usize; 2] {
    let (all, n) = read_all(c"/proc/self/cmdline");
    let text = unsafe { core::slice::from_raw_parts(all, n) };
    let args = || text.split_inclusive(|&c| c == 0).skip(skip);
    let count = args().count();
    let size: usize = args().map(|a| a.len()).sum();
    let block = koto_alloc((16 * (1 + count) + size) as i64) as *mut [usize; 2];
    unsafe {
        *block = [block.add(1) as usize, count];
        let mut to = block.add(1 + count) as *mut u8;
        for (k, a) in args().enumerate() {
            core::ptr::copy_nonoverlapping(a.as_ptr(), to, a.len());
            *block.add(1 + k) = [to as usize, a.len() - 1];
            to = to.add(a.len());
        }
    }
    koto_free(all);
    block
}

// A file whose size is only known at its end. The bytes are followed by a NUL if they do not end with one.
fn read_all(path: &CStr) -> (*mut u8, usize) {
    let (mut size, mut n) = (4096, 0);
    let mut p = koto_alloc_as(size as i64, 0);
    unsafe {
        let fd = open(path.as_ptr(), O_CLOEXEC);
        loop {
            // (there is always room for one more)
            let got = if fd < 0 { -1 } else { read(fd, p.add(n), size - n - 1) };
            if got > 0 {
                n += got as usize;
                if n + 1 == size {
                    size *= 2;
                    p = koto_grow(p, n as i64, size as i64);
                }
            } else if got == 0 {
                break;
            } else if fd < 0 || *__errno_location() != EINTR {
                report_here(format_args!("cannot read {}", path.to_str().unwrap_or("")));
                quit(3);
            }
        }
        close(fd);
        if n > 0 && *p.add(n - 1) != 0 {
            *p.add(n) = 0;
            n += 1;
        }
    }
    (p, n)
}
