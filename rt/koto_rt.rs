// koto runtime: the few services the language's builtins need.
//
// This one file is used twice, so JIT runs and .exe files behave identically:
//  * compiled into the koto compiler (JIT: generated code calls these functions directly)
//  * built by build.rs into a `no_std` static library that is linked into every .exe
// It uses only `core` and Win32 (kernel32): no Rust std, no C runtime calls.
// What happens when a program crashes is in crash.rs, the checks of --debug in bounds.rs,
// the arguments of the program in args.rs, and texts inside texts in nested.rs.

use core::fmt::Write;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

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
const HEAP_ZERO_MEMORY: u32 = 8;
const ALLOC_ALIGN: usize = 64; // cache-line aligned allocations

include!("crash.rs");
include!("bounds.rs");
include!("args.rs");

// ---------------------------------------------------------------- where text goes
//
// `print` writes to standard output, crash reports to standard error. Both also go to
//  * the file named by the environment variable KOTO_LOG, if set (started anew by each run)
//  * the debugger (OutputDebugString), if one is attached or there is nowhere else to
//    write: a program built with --gui has no standard output unless it is redirected

const BUF: usize = 512;

#[derive(Clone, Copy, PartialEq)]
enum To {
    Output,
    Error,
    Memory { at: *mut u8, room: usize }, // `format`: the caller's buffer
    End { at: *mut u8, room: usize }, // of a `Vec`: too much text is counted, but not stored
}

// Collects text and passes it on in pieces of up to BUF bytes (so a line up to that long
// is one write).
struct Out {
    buf: [core::mem::MaybeUninit<u8>; BUF], // the first `len` are set
    len: usize,
    to: To,
    total: usize, // bytes stored by To::Memory, or that To::End would need
}

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

impl Out {
    fn new(to: To) -> Out {
        Out { buf: [const { core::mem::MaybeUninit::uninit() }; BUF], len: 0, to, total: 0 }
    }

    #[inline(never)] // it would be in every executable many times
    fn bytes(&mut self, mut b: &[u8]) {
        if let To::End { at, room } = self.to {
            // straight to where it belongs
            if b.len() <= room.saturating_sub(self.total) {
                unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), at.add(self.total), b.len()) };
            }
            self.total += b.len();
            return;
        }
        while !b.is_empty() {
            if self.len == BUF {
                self.flush(false);
            }
            let n = b.len().min(BUF - self.len);
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), self.buf.as_mut_ptr().add(self.len).cast(), n) };
            self.len += n;
            b = &b[n..];
        }
    }

    // pass the text on; unless it is the end, a character that is not complete yet stays
    fn flush(&mut self, end: bool) {
        let text = unsafe { core::slice::from_raw_parts(self.buf.as_ptr().cast::<u8>(), self.len) };
        let n = if end { self.len } else { whole_chars(text) };
        let text = &text[..n];
        match &mut self.to {
            To::Memory { at, room } => {
                // what does not fit is dropped, again without splitting a character
                let fit = if n <= *room { n } else { whole_chars(&text[..*room]) };
                unsafe {
                    core::ptr::copy_nonoverlapping(text.as_ptr(), *at, fit);
                    *at = at.add(fit);
                }
                *room = if fit == n { *room - fit } else { 0 };
                self.total += fit;
            }
            To::End { .. } => {} // see `bytes`
            to => {
                let sent = send(if *to == To::Output { STD_OUTPUT_HANDLE } else { STD_ERROR_HANDLE }, text);
                if !sent || unsafe { IsDebuggerPresent() } != 0 {
                    let mut w = [0u16; BUF + 1];
                    wide(text, &mut w);
                    unsafe { OutputDebugStringW(w.as_ptr()) };
                }
                if let Some(h) = log_file() {
                    let mut written = 0;
                    unsafe { WriteFile(h, text.as_ptr(), n as u32, &mut written, null_mut()) };
                }
            }
        }
        self.buf.copy_within(n..self.len, 0);
        self.len -= n;
    }

    fn cstr(&mut self, mut s: *const u8) {
        unsafe {
            while *s != 0 {
                self.bytes(core::slice::from_ref(&*s));
                s = s.add(1);
            }
        }
    }
}

// the length of `b` without a UTF-8 character that is cut off at its end
fn whole_chars(b: &[u8]) -> usize {
    for back in 1..=b.len().min(3) {
        let c = b[b.len() - back];
        if c >= 0xC0 {
            let need = if c >= 0xF0 { 4 } else if c >= 0xE0 { 3 } else { 2 };
            return if back < need { b.len() - back } else { b.len() };
        }
        if c < 0x80 {
            break;
        }
    }
    b.len()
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

// ---------------------------------------------------------------- print, format

fn print_line(args: core::fmt::Arguments) {
    let mut o = Out::new(To::Output);
    let _ = o.write_fmt(args);
    o.bytes(b"\n");
    o.flush(true);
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

// Text and values as described by `desc`, which the compiler makes from the format string
// (src/format.rs). `args` holds 8 bytes per value.
unsafe fn write_desc(o: &mut Out, mut desc: *const u8, mut args: *const u64) {
    unsafe {
        loop {
            match *desc {
                0 => return,
                // text: length (4 bytes), bytes
                1 => {
                    let n = (desc.add(1) as *const u32).read_unaligned() as usize;
                    o.bytes(core::slice::from_raw_parts(desc.add(5), n));
                    desc = desc.add(5 + n);
                }
                // a value: kind, zero-padded, width, digits after the point (255: as needed)
                _ => {
                    let (kind, zero, w, p) = (*desc.add(1), *desc.add(2) != 0, *desc.add(3) as usize, *desc.add(4) as usize);
                    let v = *args;
                    desc = desc.add(5);
                    args = args.add(1);
                    let _ = match (kind, zero) {
                        (b'i', false) => write!(o, "{:w$}", v as i64),
                        (b'i', true) => write!(o, "{:0w$}", v as i64),
                        (b'u', false) => write!(o, "{v:w$}"),
                        (b'u', true) => write!(o, "{v:0w$}"),
                        (b'x', false) => write!(o, "{v:w$x}"),
                        (b'x', true) => write!(o, "{v:0w$x}"),
                        (b'p', _) => write!(o, "{v:#w$x}"),
                        (b'f', false) if p == 255 => write!(o, "{:w$}", f64::from_bits(v)),
                        (b'f', true) if p == 255 => write!(o, "{:0w$}", f64::from_bits(v)),
                        (b'f', false) => write!(o, "{:w$.p$}", f64::from_bits(v)),
                        (b'f', true) => write!(o, "{:0w$.p$}", f64::from_bits(v)),
                        (b'c', _) => {
                            o.bytes(&[v as u8]);
                            for _ in 1..w {
                                o.bytes(b" ");
                            }
                            Ok(())
                        }
                        (b't', _) => {
                            // a `[u8]`: the address of its address and length
                            let s = v as *const usize;
                            let s = core::slice::from_raw_parts((*s).max(1) as *const u8, *s.add(1));
                            o.bytes(s);
                            for _ in s.iter().filter(|&c| c & 0xC0 != 0x80).count()..w {
                                o.bytes(b" ");
                            }
                            Ok(())
                        }
                        _ => {
                            // a NUL-terminated string, padded on the right
                            let s = if v == 0 { c"null".as_ptr() as *const u8 } else { v as *const u8 };
                            o.cstr(s);
                            let (mut chars, mut c) = (0, s);
                            while w > 0 && *c != 0 {
                                chars += (*c & 0xC0 != 0x80) as usize; // of UTF-8, count first bytes
                                c = c.add(1);
                            }
                            for _ in chars..w {
                                o.bytes(b" ");
                            }
                            Ok(())
                        }
                    };
                }
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_print(desc: *const u8, args: *const u64) {
    let mut o = Out::new(To::Output);
    unsafe { write_desc(&mut o, desc, args) };
    o.bytes(b"\n");
    o.flush(true);
}

// Into a buffer of `size` bytes, always NUL-terminated (if it has any room at all); returns
// the length of the text stored, without the NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format(buf: *mut u8, size: i64, desc: *const u8, args: *const u64) -> i64 {
    if size <= 0 {
        return 0;
    }
    let mut o = Out::new(To::Memory { at: buf, room: size as usize - 1 });
    unsafe {
        write_desc(&mut o, desc, args);
        o.flush(true);
        *buf.add(o.total) = 0;
    }
    o.total as i64
}

// `format(f, x, ..)`, before `f` gives the memory: how long the text is. The text is also
// written to `first`, which has FIRST bytes, if it is not longer than that.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format_length(first: *mut u8, desc: *const u8, args: *const u64) -> i64 {
    let mut o = Out::new(To::End { at: first, room: FIRST });
    unsafe { write_desc(&mut o, desc, args) };
    o.total as i64
}

pub const FIRST: usize = 128;

// After that: the text of `len` bytes, without a NUL, into the `room` bytes that `f` gave. If
// that is less, as much as fits, without a part of a character. Returns the length stored.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format_into(at: *mut u8, room: i64, first: *const u8, len: i64, desc: *const u8, args: *const u64) -> i64 {
    let (room, n) = (room.max(0) as usize, len as usize);
    if n <= room.min(FIRST) {
        unsafe { core::ptr::copy_nonoverlapping(first, at, n) };
        return len;
    }
    let mut o = Out::new(if n <= room { To::End { at, room } } else { To::Memory { at, room } });
    unsafe { write_desc(&mut o, desc, args) };
    o.flush(true);
    o.total as i64
}

// At the end of a `Vec<u8>` (address, length, capacity). Text that does not fit is written
// again into more memory, twice as much or as much as it takes; only then is the old one given
// back, since a value may be text in it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_append_format(list: *mut [usize; 3], desc: *const u8, args: *const u64) {
    unsafe { append_format(list, desc, args, |n| koto_alloc_as(n, 0), koto_free) };
}

unsafe fn append_format(list: *mut [usize; 3], desc: *const u8, args: *const u64, alloc: impl Fn(i64) -> *mut u8, free: extern "C" fn(*mut u8)) {
    unsafe {
        let [p, len, cap] = *list;
        let write = |p: *mut u8, cap: usize| {
            let mut o = Out::new(To::End { at: p.wrapping_add(len), room: cap.saturating_sub(len) });
            write_desc(&mut o, desc, args);
            len + o.total
        };
        let mut end = write(p as *mut u8, cap);
        if end > cap {
            let cap = end.max(cap * 2).max(64);
            let new = alloc(cap as i64);
            end = write(new, cap);
            moved(p as *mut u8, len as i64, new, free);
            *list = [new as usize, end, cap];
        } else {
            (*list)[1] = end;
        }
    }
}

// zeroed, 64-byte aligned; the pointer HeapAlloc returned is kept just below the block
#[unsafe(no_mangle)]
pub extern "C" fn koto_alloc(bytes: i64) -> *mut u8 {
    koto_alloc_as(bytes, HEAP_ZERO_MEMORY)
}

fn koto_alloc_as(bytes: i64, flags: u32) -> *mut u8 {
    let size = (bytes.max(0) as usize).saturating_add(ALLOC_ALIGN);
    unsafe {
        let raw = HeapAlloc(GetProcessHeap(), flags, size);
        if raw.is_null() {
            report_here(format_args!("out of memory (alloc of {bytes} bytes)"));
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

// Memory for a `Vec` that is full: `bytes` bytes that start with the first `used` at p, and p
// is freed. What is after them is not zeroed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_grow(p: *mut u8, used: i64, bytes: i64) -> *mut u8 {
    unsafe { moved(p, used, koto_alloc_as(bytes, 0), koto_free) }
}

unsafe fn moved(p: *mut u8, used: i64, new: *mut u8, free: extern "C" fn(*mut u8)) -> *mut u8 {
    if !p.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(p, new, used as usize) };
        free(p);
    }
    new
}

// The same, and the `n` bytes at `s` follow. They may be some of those at p.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_join(p: *mut u8, used: i64, bytes: i64, s: *const u8, n: i64) -> *mut u8 {
    unsafe {
        let new = koto_alloc_as(bytes, 0);
        koto_copy(new.add(used as usize), s, n);
        moved(p, used, new, koto_free)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_copy(to: *mut u8, from: *const u8, n: i64) {
    if n > 0 {
        unsafe { core::ptr::copy_nonoverlapping(from, to, n as usize) };
    }
}

// Do these bytes have the same values?
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_same(a: *const u8, b: *const u8, n: i64) -> bool {
    let n = n as usize;
    unsafe {
        let word = |p: *const u8, k: usize| p.add(k).cast::<u64>().read_unaligned();
        if n < 8 {
            return (0..n).all(|k| *a.add(k) == *b.add(k));
        }
        let mut k = 0;
        while k + 8 <= n {
            if word(a, k) != word(b, k) {
                return false;
            }
            k += 8;
        }
        word(a, n - 8) == word(b, n - 8)
    }
}

// Which text comes first, by its bytes; one that the other starts with is before it.
// Below 0: `a`, 0: they are the same, above 0: `b`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_order(a: *const u8, a_len: i64, b: *const u8, b_len: i64) -> i64 {
    let n = a_len.min(b_len).max(0) as usize;
    unsafe {
        // as numbers whose highest byte is the first one
        let eight = |p: *const u8, k: usize| u64::from_be(p.add(k).cast::<u64>().read_unaligned());
        let four = |p: *const u8, k: usize| u32::from_be(p.add(k).cast::<u32>().read_unaligned()) as u64;
        let one = |p: *const u8, k: usize| *p.add(k) as u64;
        // the last piece may overlap the one before it: those bytes are the same in both
        let (x, y) = if n >= 8 {
            let mut k = 0;
            while k + 8 < n && eight(a, k) == eight(b, k) {
                k += 8;
            }
            let k = k.min(n - 8);
            (eight(a, k), eight(b, k))
        } else if n >= 4 {
            let all = |p| four(p, 0) << 32 | four(p, n - 4);
            (all(a), all(b))
        } else if n > 0 {
            let all = |p| one(p, 0) << 16 | one(p, n / 2) << 8 | one(p, n - 1);
            (all(a), all(b))
        } else {
            (0, 0)
        };
        if x != y { if x < y { -1 } else { 1 } } else { a_len - b_len }
    }
}

// The name of the variant whose number is `tag`, with a NUL. `all`: how many there are, then the
// number of each and where its name is, from `all` on (8 bytes each), then the names.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_variant_name(all: *const u8, tag: i64) -> *const u8 {
    unsafe {
        let at = |k: i64| (all as *const i64).offset(k as isize).read_unaligned();
        let n = at(0);
        // mostly they count up from 0
        if tag >= 0 && tag < n && at(1 + 2 * tag) == tag {
            return all.offset(at(2 + 2 * tag) as isize);
        }
        let mut k = 0;
        while k < n {
            if at(1 + 2 * k) == tag {
                return all.offset(at(2 + 2 * k) as isize);
            }
            k += 1;
        }
        c"?".as_ptr() as *const u8 // memory in which there is no value of this enum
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

include!("nested.rs");
