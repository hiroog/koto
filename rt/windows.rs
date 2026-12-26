// What the runtime needs of Windows (kernel32). Included by koto_rt.rs; linux.rs has the same for Linux.

use core::ptr::null_mut;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(n: u32) -> *mut u8;
    fn GetConsoleMode(h: *mut u8, mode: *mut u32) -> i32;
    fn WriteConsoleW(h: *mut u8, text: *const u16, n: u32, written: *mut u32, reserved: *mut u8) -> i32;
    fn WriteFile(h: *mut u8, buf: *const u8, n: u32, written: *mut u32, overlapped: *mut u8) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut u8, disposition: u32, flags: u32, template: *mut u8) -> *mut u8;
    fn CloseHandle(h: *mut u8) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, n: u32) -> u32;
    fn IsDebuggerPresent() -> i32;
    fn OutputDebugStringW(s: *const u16);
    fn MultiByteToWideChar(codepage: u32, flags: u32, s: *const u8, n: i32, out: *mut u16, max: i32) -> i32;
    fn GetProcessHeap() -> *mut u8;
    fn HeapAlloc(heap: *mut u8, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: *mut u8, flags: u32, p: *mut u8) -> i32;
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    fn ExitProcess(code: u32) -> !;
}

const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
const ZEROED: u32 = 8; // HEAP_ZERO_MEMORY

// text for the standard output or the standard error, and for all else that gets it
fn write_out(output: bool, text: &[u8]) {
    let sent = send(if output { STD_OUTPUT_HANDLE } else { STD_ERROR_HANDLE }, text);
    if !sent || unsafe { IsDebuggerPresent() } != 0 {
        let mut w = [0u16; BUF + 1];
        wide(text, &mut w);
        unsafe { OutputDebugStringW(w.as_ptr()) };
    }
    if let Some(h) = log_file() {
        let mut written = 0;
        unsafe { WriteFile(h, text.as_ptr(), text.len() as u32, &mut written, null_mut()) };
    }
}

// UTF-16 for Windows, NUL-terminated. koto strings are UTF-8; text that is not (from an
// `...A` function of Windows) is taken to be in the system's code page.
fn wide(b: &[u8], w: &mut [u16; BUF + 1]) -> usize {
    const CP_UTF8: u32 = 65001;
    const CP_ACP: u32 = 0;
    const MB_ERR_INVALID_CHARS: u32 = 8;
    if b.is_empty() {
        return 0;
    }
    let mut to = |cp, flags| unsafe { MultiByteToWideChar(cp, flags, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), BUF as i32) };
    let mut n = to(CP_UTF8, MB_ERR_INVALID_CHARS);
    if n == 0 {
        n = to(CP_ACP, 0);
    }
    w[n as usize] = 0;
    n as usize
}

// Write to a standard handle: UTF-16 to a console (whatever its code page is), the bytes
// themselves to a file or pipe. False if there is no such handle.
fn send(which: u32, b: &[u8]) -> bool {
    // the last handle seen to be no console, so that printing to a file asks only once
    static NO_CONSOLE: AtomicUsize = AtomicUsize::new(0);
    let (mut mode, mut written) = (0, 0);
    unsafe {
        let h = GetStdHandle(which);
        if h.is_null() || h as isize == -1 {
            return false;
        }
        if NO_CONSOLE.load(Ordering::Relaxed) != h as usize {
            if GetConsoleMode(h, &mut mode) != 0 {
                let mut w = [0u16; BUF + 1];
                let n = wide(b, &mut w);
                return WriteConsoleW(h, w.as_ptr(), n as u32, &mut written, null_mut()) != 0;
            }
            NO_CONSOLE.store(h as usize, Ordering::Relaxed);
        }
        WriteFile(h, b.as_ptr(), b.len() as u32, &mut written, null_mut()) != 0
    }
}

// the file named by KOTO_LOG, opened when something is first written
fn log_file() -> Option<*mut u8> {
    const NONE: usize = usize::MAX; // also INVALID_HANDLE_VALUE
    const FILE_APPEND_DATA: u32 = 4;
    const SHARE_READ_WRITE: u32 = 3;
    const CREATE_ALWAYS: u32 = 2;
    static LOG: AtomicUsize = AtomicUsize::new(0); // 0: not looked up yet
    static NAME: [u16; 9] = [b'K' as u16, b'O' as u16, b'T' as u16, b'O' as u16, b'_' as u16, b'L' as u16, b'O' as u16, b'G' as u16, 0];
    let mut h = LOG.load(Ordering::Relaxed);
    if h == 0 {
        let mut path = [0u16; 520];
        h = NONE;
        unsafe {
            let n = GetEnvironmentVariableW(NAME.as_ptr(), path.as_mut_ptr(), path.len() as u32) as usize;
            if n > 0 && n < path.len() {
                h = CreateFileW(path.as_ptr(), FILE_APPEND_DATA, SHARE_READ_WRITE, null_mut(), CREATE_ALWAYS, 0x80, null_mut()) as usize;
            }
            if let Err(first) = LOG.compare_exchange(0, h, Ordering::Relaxed, Ordering::Relaxed) {
                if h != NONE {
                    CloseHandle(h as *mut u8); // another thread was first
                }
                h = first;
            } else if n > 0 && h == NONE {
                let mut o = Out::new(To::Error);
                o.bytes(b"koto: cannot open the file named by KOTO_LOG\n");
                o.flush(true);
            }
        }
    }
    (h != NONE).then_some(h as *mut u8)
}

// null if there is not so much memory; `flags`: 0 or ZEROED
unsafe fn heap_alloc(flags: u32, size: usize) -> *mut u8 {
    unsafe { HeapAlloc(GetProcessHeap(), flags, size) }
}

unsafe fn heap_free(p: *mut u8) {
    unsafe { HeapFree(GetProcessHeap(), 0, p) };
}

// a clock, and how much it counts in a second
#[inline(always)]
fn ticks(now: &mut i64, freq: &mut i64) {
    unsafe {
        QueryPerformanceCounter(now);
        QueryPerformanceFrequency(freq);
    }
}

#[inline(always)]
unsafe fn quit(code: u32) -> ! {
    unsafe { ExitProcess(code) }
}
