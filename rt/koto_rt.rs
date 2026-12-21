// koto runtime: the few services the language's builtins need.
//
// This one file is used twice, so JIT runs and .exe files behave identically:
//  * compiled into the koto compiler (JIT: generated code calls these functions directly)
//  * built by build.rs into a `no_std` static library that is linked into every .exe
// It uses only `core` and Win32 (kernel32): no Rust std, no C runtime calls.

use core::fmt::Write;
use core::sync::atomic::{AtomicI64, Ordering};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(n: u32) -> *mut u8;
    fn WriteFile(h: *mut u8, buf: *const u8, n: u32, written: *mut u32, overlapped: *mut u8) -> i32;
    fn GetProcessHeap() -> *mut u8;
    fn HeapAlloc(heap: *mut u8, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: *mut u8, flags: u32, p: *mut u8) -> i32;
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    fn ExitProcess(code: u32) -> !;
}

const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const HEAP_ZERO_MEMORY: u32 = 8;
const ALLOC_ALIGN: usize = 64; // cache-line aligned allocations

// a line of text on the stack (an f64 printed with `{}` can be ~330 characters)
struct Line {
    buf: [u8; 512],
    len: usize,
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.len + b.len() > self.buf.len() - 1 {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
        Ok(())
    }
}

fn print_line(args: core::fmt::Arguments) {
    let mut l = Line { buf: [0; 512], len: 0 };
    let _ = l.write_fmt(args);
    l.buf[l.len] = b'\n';
    l.len += 1;
    let mut written = 0u32;
    unsafe {
        WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), l.buf.as_ptr(), l.len as u32, &mut written, core::ptr::null_mut());
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn koto_print_i64(v: i64) {
    print_line(format_args!("{v}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn koto_print_u64(v: u64) {
    print_line(format_args!("{v}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn koto_print_f64(v: f64) {
    print_line(format_args!("{v}"));
}

// zeroed, 64-byte aligned; the pointer HeapAlloc returned is kept just below the block
#[unsafe(no_mangle)]
pub extern "C" fn koto_alloc(bytes: i64) -> *mut u8 {
    let size = (bytes.max(0) as usize).saturating_add(ALLOC_ALIGN);
    unsafe {
        let raw = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, size);
        if raw.is_null() {
            print_line(format_args!("koto: out of memory ({bytes} bytes)"));
            ExitProcess(3);
        }
        let p = ((raw as usize + ALLOC_ALIGN) & !(ALLOC_ALIGN - 1)) as *mut u8;
        (p as *mut *mut u8).sub(1).write(raw);
        p
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn koto_free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    unsafe {
        let raw = (p as *mut *mut u8).sub(1).read();
        HeapFree(GetProcessHeap(), 0, raw);
    }
}

static CLOCK_START: AtomicI64 = AtomicI64::new(0);

// seconds since the first call
#[unsafe(no_mangle)]
pub extern "C" fn koto_clock() -> f64 {
    let (mut now, mut freq) = (0i64, 0i64);
    unsafe {
        QueryPerformanceCounter(&mut now);
        QueryPerformanceFrequency(&mut freq);
    }
    let start = match CLOCK_START.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed) {
        Ok(_) => now,
        Err(s) => s,
    };
    (now - start) as f64 / freq as f64
}
