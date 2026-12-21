// Crash reports: which function and line a program was at when it crashed, and who called it.
// Included by koto_rt.rs.
//
//   koto: crashed: access violation writing address 0x0 (null pointer)
//     at store (demo.k:3)
//     at main (demo.k:9)
//
// Nothing here runs unless the program crashes: the compiler writes a table of functions
// and line numbers as data (src/debug.rs), and unwind information, which Windows uses to
// find the callers. The generated code itself is the same with or without them.

type Handler = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, h: Handler) -> *mut u8;
    fn SetUnhandledExceptionFilter(h: Option<Handler>) -> Option<Handler>;
    fn SetThreadStackGuarantee(bytes: *mut u32) -> i32;
    fn RtlCaptureContext(c: *mut Context);
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut u8) -> *mut u8;
    fn RtlVirtualUnwind(kind: u32, base: u64, pc: u64, f: *mut u8, c: *mut Context, data: *mut *mut u8, frame: *mut u64, saved: *mut u8) -> *mut u8;
    fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64;
    fn GetModuleFileNameA(module: u64, buf: *mut u8, n: u32) -> u32;
}

#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    next: *mut u8,
    address: *mut u8,
    nparams: u32,
    params: [u64; 15],
}

// the x64 CONTEXT; only the stack and instruction pointers are read here
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Context([u64; 154]);
const RSP: usize = 0x98 / 8;
const RIP: usize = 0xF8 / 8;

#[repr(C)]
struct ExceptionPointers {
    record: *const ExceptionRecord,
    context: *const Context,
}

// The table the compiler writes. `name` and `lines` are offsets from its start. Lines are
// counted through all source files.
#[repr(C)]
struct DebugInfo {
    nfns: u32,
    nfiles: u32,
    // followed by nfns × DebugFn, nfiles × DebugFile
}

#[repr(C)]
struct DebugFile {
    before: u32, // the number of lines in the files before this one
    name: u32,
}

#[repr(C)]
struct DebugFn {
    start: usize, // 0: an `inline fn`, which has no code of its own
    size: u32,
    line: u32,
    name: u32,
    lines: u32,
}

static INFO: AtomicUsize = AtomicUsize::new(0);
static NEXT_FILTER: AtomicUsize = AtomicUsize::new(0);
static REPORTED: AtomicUsize = AtomicUsize::new(0);

// called once, before the program's `main`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_start(info: *const u8) {
    INFO.store(info as usize, Ordering::Relaxed);
    unsafe {
        let mut stack = 32 * 1024; // kept free for the report of a stack overflow
        SetThreadStackGuarantee(&mut stack);
        AddVectoredExceptionHandler(1, first_chance);
        let next = SetUnhandledExceptionFilter(Some(unhandled));
        NEXT_FILTER.store(next.map_or(0, |f| f as usize), Ordering::Relaxed);
    }
}

// Sees every exception first, also ones that some library handles itself. A fault in koto
// code is always a crash; it is reported here because an exception in a callback (such as a
// window procedure) may never get to `unhandled`.
unsafe extern "system" fn first_chance(e: *mut ExceptionPointers) -> i32 {
    unsafe {
        let (r, c) = (&*(*e).record, &*(*e).context);
        if fault(r.code).is_some() {
            let pc = c.0[RIP];
            // called through a bad function pointer: the caller is on top of the stack
            let bad_call = r.code == ACCESS_VIOLATION && r.params[1] == pc && module(pc) == 0;
            if find(pc).is_some() || (bad_call && find(*(c.0[RSP] as *const u64) - 1).is_some()) {
                report_exception(r, c);
            }
        }
    }
    0 // go on as if this handler were not there
}

unsafe extern "system" fn unhandled(e: *mut ExceptionPointers) -> i32 {
    unsafe {
        report_exception(&*(*e).record, &*(*e).context);
        match NEXT_FILTER.load(Ordering::Relaxed) {
            0 => 0,
            f => core::mem::transmute::<usize, Handler>(f)(e),
        }
    }
}

const ACCESS_VIOLATION: u32 = 0xC000_0005;
const ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;

fn fault(code: u32) -> Option<&'static str> {
    Some(match code {
        ACCESS_VIOLATION => "access violation",
        0xC000_0006 => "page could not be read",
        ILLEGAL_INSTRUCTION => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_0095 => "integer division overflow",
        0xC000_0096 => "privileged instruction",
        0xC000_00FD => "stack overflow",
        _ => return None,
    })
}

unsafe fn report_exception(r: &ExceptionRecord, c: &Context) {
    if REPORTED.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    let pc = c.0[RIP];
    let mut o = Out::new(To::Error);
    o.bytes(b"koto: crashed: ");
    let at = unsafe { find(pc) };
    match (r.code, &at) {
        // the check before a division is an illegal instruction on purpose
        (ILLEGAL_INSTRUCTION, Some(At { trap: 1, .. })) => o.bytes(b"integer division by zero"),
        (ILLEGAL_INSTRUCTION, Some(At { trap: 2, .. })) => o.bytes(b"integer division overflow"),
        _ => match fault(r.code) {
            Some(s) => o.bytes(s.as_bytes()),
            None => {
                o.bytes(b"exception 0x");
                o.uint(r.code as u64, 16);
            }
        },
    }
    if r.code == ACCESS_VIOLATION {
        o.bytes(match r.params[0] {
            0 => b" reading address 0x",
            1 => b" writing address 0x",
            _ => b" calling address 0x",
        });
        o.uint(r.params[1], 16);
        match r.params[1] {
            0 => o.bytes(b" (null pointer)"),
            1..0x10000 => o.bytes(b" (close to a null pointer)"),
            _ => {}
        }
    }
    o.bytes(b"\n");
    unsafe { callers(&mut o, c) };
    o.flush(true);
}

// `koto: <text>` with the place in the program that got here
fn report_here(args: core::fmt::Arguments) {
    let mut c = Context([0; 154]);
    let mut o = Out::new(To::Error);
    o.bytes(b"koto: ");
    let _ = o.write_fmt(args);
    o.bytes(b"\n");
    unsafe {
        RtlCaptureContext(&mut c);
        callers(&mut o, &c);
    }
    o.flush(true);
}

// ---------------------------------------------------------------- where

struct At {
    func: &'static DebugFn,
    line: u32,
    trap: u32, // 1: division by zero, 2: division overflow (at exactly this address)
}

unsafe fn varint(p: &mut *const u8) -> u32 {
    let (mut v, mut shift) = (0, 0);
    loop {
        let b = unsafe { **p };
        *p = unsafe { p.add(1) };
        v |= ((b & 0x7F) as u32) << shift;
        shift += 7;
        if b < 0x80 {
            return v;
        }
    }
}

fn functions() -> &'static [DebugFn] {
    match INFO.load(Ordering::Relaxed) {
        0 => &[],
        t => unsafe {
            let n = (*(t as *const DebugInfo)).nfns as usize;
            core::slice::from_raw_parts((t + size_of::<DebugInfo>()) as *const DebugFn, n)
        },
    }
}

// the source file with this line
fn file_of(line: u32) -> &'static DebugFile {
    let fns = functions();
    let files = unsafe {
        let n = (*(INFO.load(Ordering::Relaxed) as *const DebugInfo)).nfiles as usize;
        core::slice::from_raw_parts(fns.as_ptr().add(fns.len()) as *const DebugFile, n)
    };
    files.iter().rfind(|f| f.before < line).unwrap_or(&files[0])
}

// the koto function and line of a code address
unsafe fn find(pc: u64) -> Option<At> {
    let pc = pc as usize;
    let func = functions().iter().find(|f| f.start != 0 && pc >= f.start && pc - f.start < f.size as usize)?;
    let off = (pc - func.start) as u32;
    let mut at = At { func, line: func.line, trap: 0 };
    unsafe {
        let mut p = (INFO.load(Ordering::Relaxed) + func.lines as usize) as *const u8;
        // (distance from the previous entry, line) from that offset on
        let mut start = 0;
        for _ in 0..varint(&mut p) {
            start += varint(&mut p);
            let line = varint(&mut p);
            if start <= off {
                at.line = line;
            }
        }
        let mut trap = 0;
        for _ in 0..varint(&mut p) {
            trap += varint(&mut p);
            let kind = varint(&mut p);
            if trap == off {
                at.trap = kind;
            }
        }
    }
    Some(at)
}

fn module(pc: u64) -> u64 {
    let mut base = 0;
    unsafe { RtlPcToFileHeader(pc, &mut base) }
}

// "  at f (demo.k:3)" for each koto function on the stack, and "  in name.dll" for the
// libraries between them (or on top)
unsafe fn callers(o: &mut Out, c: &Context) {
    unsafe {
        let mut c = *c;
        let own = module(koto_start as *const () as u64);
        let (mut library, mut said, mut top) = (0, 0, true);
        let mut last: Option<(*const DebugFn, u32)> = None;
        let (mut repeated, mut shown) = (0u64, 0);
        for _ in 0..200_000 {
            let pc = c.0[RIP];
            if pc == 0 && !top {
                break;
            }
            // a return address may be the first one of the next line
            if let Some(at) = find(if top { pc } else { pc - 1 }) {
                if last == Some((at.func as *const _, at.line)) && library == 0 {
                    repeated += 1;
                } else {
                    more(o, &mut repeated);
                    if shown == 40 {
                        o.bytes(b"  ..\n");
                        return;
                    }
                    if library != 0 {
                        in_library(o, library);
                    }
                    place(o, &at);
                    shown += 1;
                    last = Some((at.func, at.line));
                }
                (library, said) = (0, 0);
            } else {
                let m = module(pc);
                if m != 0 && m != own && m != said {
                    if top {
                        in_library(o, m);
                    } else if library == 0 {
                        library = m; // only shown if there is a koto function further up
                    }
                    said = m;
                }
            }
            // the caller
            let (mut base, mut data, mut frame) = (0, null_mut(), 0);
            let f = RtlLookupFunctionEntry(pc, &mut base, null_mut());
            if f.is_null() {
                // a function that does not use the stack, or no code at all
                let sp = c.0[RSP];
                c.0[RIP] = *(sp as *const u64);
                c.0[RSP] = sp + 8;
            } else {
                RtlVirtualUnwind(0, base, pc, f, &mut c, &mut data, &mut frame, null_mut());
            }
            top = false;
        }
        more(o, &mut repeated);
    }
}

fn more(o: &mut Out, repeated: &mut u64) {
    if *repeated > 0 {
        o.bytes(b"  .. ");
        o.uint(*repeated, 10);
        o.bytes(b" more times\n");
        *repeated = 0;
    }
}

unsafe fn in_library(o: &mut Out, module: u64) {
    let mut path = [0u8; 300];
    let n = unsafe { GetModuleFileNameA(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = &path[..n.min(path.len())];
    let name = path.rsplit(|&b| b == b'\\').next().unwrap_or(path);
    o.bytes(b"  in ");
    o.bytes(name);
    o.bytes(b"\n");
}

unsafe fn place(o: &mut Out, at: &At) {
    let base = INFO.load(Ordering::Relaxed);
    let text = |off: u32| (base + off as usize) as *const u8;
    // the line may be in an `inline fn` expanded here: the function that starts last before it
    let mut f = at.func;
    for g in functions() {
        if g.line <= at.line && g.line > f.line || f.line > at.line {
            f = g;
        }
    }
    let file = file_of(at.line);
    o.bytes(b"  at ");
    o.cstr(text(f.name));
    o.bytes(b" (");
    o.cstr(text(file.name));
    o.bytes(b":");
    o.uint((at.line - file.before) as u64, 10);
    if f.name != at.func.name {
        o.bytes(b", inline in ");
        o.cstr(text(at.func.name));
    }
    o.bytes(b")\n");
}

impl Out {
    fn uint(&mut self, v: u64, base: u64) {
        let mut d = [0u8; 20];
        let (mut i, mut v) = (d.len(), v);
        loop {
            i -= 1;
            d[i] = b"0123456789abcdef"[(v % base) as usize];
            v /= base;
            if v == 0 {
                break;
            }
        }
        self.bytes(&d[i..]);
    }
}
