// Checks of indices, for programs compiled with --debug. Included by koto_rt.rs.
//
//   koto: index 10 is out of bounds: the length is 10
//     at sum (demo.k:3)
//     at main (demo.k:9)
//
// The length of an array is part of its type: the generated code compares, and calls
// koto_index_failed. A pointer has no length, so --debug programs get their memory from
// here instead of koto_alloc: blocks lie in one range of addresses, and a table says which
// block an address belongs to. The generated code looks up the pointer that is indexed
// (codegen.rs, check_pointer) and calls koto_check_pointer if the element is not inside.
// Pointers to anything else (locals, statics, memory from C) are not in the range and are
// not checked. A slice has a length: its range is checked when it is made (`p[a..b]` by
// koto_check_range), and then its indices like those of an array.

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
    fn AcquireSRWLockExclusive(lock: *mut *mut u8);
    fn ReleaseSRWLockExclusive(lock: *mut *mut u8);
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_DECOMMIT: u32 = 0x4000;
const PAGE_READWRITE: u32 = 4;

// Every block has granules of its own, so that one table entry per granule is enough.
pub const HEAP_SIZE: usize = 1 << 36; // of addresses; memory is only used for the blocks
pub const GRANULE_BITS: u32 = 16;
const GRANULE: usize = 1 << GRANULE_BITS;
const GRANULES: usize = HEAP_SIZE >> GRANULE_BITS;

#[repr(C)]
pub struct Heap {
    base: AtomicUsize,  // of the range; before koto_debug_start one that no pointer is in
    table: AtomicUsize, // GRANULES × Granule
}

// The block that a granule belongs to. Freed: `start` has all its bits inverted, so that
// it is above every address. Never used: 0, 0.
#[repr(C)]
struct Granule {
    start: AtomicUsize,
    end: AtomicUsize,
}

#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static koto_heap: Heap = Heap { base: AtomicUsize::new(1 << 63), table: AtomicUsize::new(0) };

// guards allocation; holds the granule to look at next
struct Next(core::cell::UnsafeCell<(*mut u8, usize)>);
unsafe impl Sync for Next {}
static NEXT: Next = Next(core::cell::UnsafeCell::new((null_mut(), 0)));

fn locked<T>(f: impl FnOnce(&mut usize) -> T) -> T {
    let n = NEXT.0.get();
    unsafe {
        AcquireSRWLockExclusive(&raw mut (*n).0);
        let r = f(&mut (*n).1);
        ReleaseSRWLockExclusive(&raw mut (*n).0);
        r
    }
}

fn granule(k: usize) -> &'static Granule {
    unsafe { &*(koto_heap.table.load(Ordering::Relaxed) as *const Granule).add(k) }
}

struct Block {
    start: usize,
    end: usize,
    freed: bool,
}

// the block, in use or freed, whose granules hold this address
fn block_at(address: usize) -> Option<Block> {
    let at = address.wrapping_sub(koto_heap.base.load(Ordering::Relaxed));
    if at >= HEAP_SIZE {
        return None;
    }
    let g = granule(at >> GRANULE_BITS);
    let (start, end) = (g.start.load(Ordering::Relaxed), g.end.load(Ordering::Relaxed));
    let freed = start >> 63 != 0;
    (start != 0).then_some(Block { start: if freed { !start } else { start }, end, freed })
}

// called once, before the program's `main`. If there is no room, nothing is checked but
// arrays: koto_debug_alloc then takes memory from koto_alloc.
#[unsafe(no_mangle)]
pub extern "C" fn koto_debug_start() {
    unsafe {
        let table = VirtualAlloc(null_mut(), GRANULES * size_of::<Granule>(), MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        let base = VirtualAlloc(null_mut(), HEAP_SIZE, MEM_RESERVE, PAGE_READWRITE);
        if !table.is_null() && !base.is_null() {
            koto_heap.table.store(table as usize, Ordering::Relaxed);
            koto_heap.base.store(base as usize, Ordering::Relaxed);
        }
    }
}

// Like koto_alloc: zeroed and 64-byte aligned. The first 64 bytes stay free, and the
// address just after a block is still in its last granule. Granules are taken in turn, so
// those of a freed block are used again as late as possible.
#[unsafe(no_mangle)]
pub extern "C" fn koto_debug_alloc(bytes: i64) -> *mut u8 {
    let size = bytes.max(0) as usize;
    let table = koto_heap.table.load(Ordering::Relaxed);
    if table != 0 && size < HEAP_SIZE - GRANULE {
        let n = ((ALLOC_ALIGN + size) >> GRANULE_BITS) + 1;
        let p = locked(|next| {
            let first = free_granules(*next, n).or_else(|| free_granules(0, n))?;
            let at = koto_heap.base.load(Ordering::Relaxed) + (first << GRANULE_BITS);
            if unsafe { VirtualAlloc(at as *mut u8, ALLOC_ALIGN + size, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
                return None;
            }
            *next = first + n;
            let start = at + ALLOC_ALIGN;
            for k in first..first + n {
                granule(k).start.store(start, Ordering::Relaxed);
                granule(k).end.store(start + size, Ordering::Relaxed);
            }
            Some(start as *mut u8)
        });
        if let Some(p) = p {
            return p;
        }
    }
    koto_alloc(bytes) // not checked; reports it if there is no memory at all
}

// Like koto_grow. The old block cannot be used any more, so a pointer into it is found.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_debug_grow(p: *mut u8, used: i64, bytes: i64) -> *mut u8 {
    unsafe { moved(p, used, koto_debug_alloc(bytes), koto_debug_free) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_debug_join(p: *mut u8, used: i64, bytes: i64, s: *const u8, n: i64) -> *mut u8 {
    unsafe {
        let new = koto_debug_alloc(bytes);
        koto_copy(new.add(used as usize), s, n);
        moved(p, used, new, koto_debug_free)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_debug_append_format(list: *mut [usize; 3], desc: *const u8, args: *const u64) {
    unsafe { append_format(list, desc, args, |n| koto_debug_alloc(n), koto_debug_free) };
}

// the first of `n` granules in a row, from `from` on, that no block is using
fn free_granules(from: usize, n: usize) -> Option<usize> {
    let mut run = 0;
    for k in from..GRANULES {
        let start = granule(k).start.load(Ordering::Relaxed);
        run = if start == 0 || start >> 63 != 0 { run + 1 } else { 0 };
        if run == n {
            return Some(k + 1 - n);
        }
    }
    None
}

#[unsafe(no_mangle)]
pub extern "C" fn koto_debug_free(p: *mut u8) {
    let Some(at) = (p as usize).checked_sub(koto_heap.base.load(Ordering::Relaxed)).filter(|&at| at < HEAP_SIZE) else {
        return koto_free(p);
    };
    let ok = locked(|_| match block_at(p as usize) {
        Some(b) if b.start == p as usize && !b.freed => {
            let size = ALLOC_ALIGN + b.end - b.start;
            let first = at >> GRANULE_BITS;
            for k in first..=first + (size >> GRANULE_BITS) {
                granule(k).start.store(!b.start, Ordering::Relaxed);
            }
            unsafe { VirtualFree((b.start - ALLOC_ALIGN) as *mut u8, size, MEM_DECOMMIT) };
            true
        }
        _ => false,
    });
    if !ok {
        match block_at(p as usize) {
            Some(b) if b.start == p as usize => report_here(format_args!("free of memory that was already freed")),
            _ => report_here(format_args!("free of a pointer that did not come from alloc")),
        }
        unsafe { ExitProcess(3) };
    }
}

// a[i] with i outside 0..len
#[unsafe(no_mangle)]
pub extern "C" fn koto_index_failed(i: i64, len: i64, unsigned: i64) -> ! {
    if unsigned != 0 {
        report_here(format_args!("index {} is out of bounds: the length is {len}", i as u64));
    } else {
        report_here(format_args!("index {i} is out of bounds: the length is {len}"));
    }
    unsafe { ExitProcess(3) }
}

// p[i], with p in the range of blocks and the element not completely inside the block that
// p is in. Returns if that is all right after all. `address_only`: `&p[i]`, which may also
// be the address just after the last element.
#[unsafe(no_mangle)]
pub extern "C" fn koto_check_pointer(p: usize, i: i64, size: i64, address_only: i64) {
    check_block(p, i, (address_only == 0) as usize, size, format_args!("index {i}"));
}

// a[from..to] of an array or a slice, unless 0 <= from <= to <= len
#[unsafe(no_mangle)]
pub extern "C" fn koto_range_failed(from: i64, to: i64, len: i64) -> ! {
    report_here(format_args!("range {from}..{to} is out of bounds: the length is {len}"));
    unsafe { ExitProcess(3) }
}

// `for x in a, y in b` with a different number of elements
#[unsafe(no_mangle)]
pub extern "C" fn koto_lengths_failed(first: i64, len: i64) -> ! {
    report_here(format_args!("this `for` goes over {first} elements, but here the length is {len}"));
    unsafe { ExitProcess(3) }
}

// `match` on an enum whose tag is not the number of any variant
#[unsafe(no_mangle)]
pub extern "C" fn koto_match_failed(tag: i64) -> ! {
    report_here(format_args!("this `match` got an enum that is no variant: its number is {tag}"));
    unsafe { ExitProcess(3) }
}

// p[from..to] of a pointer to anything
#[unsafe(no_mangle)]
pub extern "C" fn koto_check_range(p: usize, from: i64, to: i64, size: i64) {
    if from > to {
        report_here(format_args!("range {from}..{to} ends before it starts"));
        unsafe { ExitProcess(3) };
    }
    let at = |i: i64| p.wrapping_add((i as usize).wrapping_mul(size as usize));
    // all of it in the block that p is in, as nearly always
    match block_at(p) {
        Some(b) if !b.freed && p >= b.start && p <= b.end && at(from) >= b.start && at(to) <= b.end && (to.wrapping_sub(from) as u64) <= (b.end - b.start) as u64 && at(from) <= at(to) => {}
        _ => check_block(p, from, to.wrapping_sub(from) as usize, size, format_args!("range {from}..{to}")),
    }
}

// `n` elements from p[i] on must be in one block: the one p is in, if it is in one
fn check_block(p: usize, i: i64, n: usize, size: i64, what: core::fmt::Arguments) {
    let Some(b) = block_at(p) else {
        return; // no block was ever here: the access itself crashes
    };
    let size = size.max(1) as usize;
    if p < b.start || p > b.end {
        // The pointer was moved out of its block, and the index leads back into one:
        // `let q = p - 100; q[100]`
        let a = p.wrapping_add((i as usize).wrapping_mul(size));
        if block_at(a).is_some_and(|t| !t.freed && a >= t.start && a <= t.end && n <= (t.end - a) / size) {
            return;
        }
    }
    let (len, at) = (b.end - b.start, p.wrapping_sub(b.start) as isize);
    let elements = len % size == 0 && at % size as isize == 0;
    let (len, at, unit) = if elements { (len / size, at / size as isize, "element") } else { (len, at, "byte") };
    match (b.freed, elements && at == 0) {
        (true, _) => report_here(format_args!("{what} of memory that was freed (it had {len} {unit}s)")),
        (_, true) => report_here(format_args!("{what} is out of bounds: the length is {len}")),
        _ => report_here(format_args!("{what} is out of bounds: the pointer is at {unit} {at} of {len}")),
    }
    unsafe { ExitProcess(3) }
}
