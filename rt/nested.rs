// `print` and `format` where a value can be a `Format`: text and values again. Included by
// koto_rt.rs. Only a program that has a parameter of this type uses them. The functions of
// koto_rt.rs do not know it, so that what they are for the others stays as it is.

// see write_desc
unsafe fn write_nested(o: &mut Out, mut desc: *const u8, mut args: *const u64) {
    unsafe {
        loop {
            match (*desc, *desc.add(1)) {
                (0, _) => return,
                (1, _) => {
                    let n = (desc.add(1) as *const u32).read_unaligned() as usize;
                    o.bytes(core::slice::from_raw_parts(desc.add(5), n));
                    desc = desc.add(5 + n);
                    continue;
                }
                (_, b'd') => {
                    // the address of its two addresses
                    let f = *args as *const usize;
                    write_nested(o, *f as *const u8, *f.add(1) as *const u64);
                }
                _ => {
                    // any other value, by itself
                    let mut one = [0; 6];
                    one[..5].copy_from_slice(core::slice::from_raw_parts(desc, 5));
                    write_desc(o, one.as_ptr(), args);
                }
            }
            desc = desc.add(5);
            args = args.add(1);
        }
    }
}

// all of it to `to`; returns how much that was (see Out::total)
unsafe fn nested_to(to: To, desc: *const u8, args: *const u64) -> usize {
    let mut o = Out::new(to);
    unsafe { write_nested(&mut o, desc, args) };
    o.flush(true);
    o.total
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_print_nested(desc: *const u8, args: *const u64) {
    let mut o = Out::new(To::Output);
    unsafe { write_nested(&mut o, desc, args) };
    o.bytes(b"\n");
    o.flush(true);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format_nested(buf: *mut u8, size: i64, desc: *const u8, args: *const u64) -> i64 {
    if size <= 0 {
        return 0;
    }
    unsafe {
        let n = nested_to(To::Memory { at: buf, room: size as usize - 1 }, desc, args);
        *buf.add(n) = 0;
        n as i64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format_length_nested(first: *mut u8, desc: *const u8, args: *const u64) -> i64 {
    unsafe { nested_to(To::End { at: first, room: FIRST }, desc, args) as i64 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_format_into_nested(at: *mut u8, room: i64, first: *const u8, len: i64, desc: *const u8, args: *const u64) -> i64 {
    let (room, n) = (room.max(0) as usize, len as usize);
    if n <= room.min(FIRST) {
        unsafe { core::ptr::copy_nonoverlapping(first, at, n) };
        return len;
    }
    unsafe { nested_to(if n <= room { To::End { at, room } } else { To::Memory { at, room } }, desc, args) as i64 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_append_format_nested(list: *mut [usize; 3], desc: *const u8, args: *const u64) {
    unsafe { append_nested(list, desc, args, koto_alloc, koto_free) };
}

#[cfg(windows)] // with the rest of --debug: see bounds.rs
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koto_debug_append_format_nested(list: *mut [usize; 3], desc: *const u8, args: *const u64) {
    unsafe { append_nested(list, desc, args, koto_debug_alloc, koto_debug_free) };
}

// see append_format
unsafe fn append_nested(list: *mut [usize; 3], desc: *const u8, args: *const u64, alloc: extern "C" fn(i64) -> *mut u8, free: extern "C" fn(*mut u8)) {
    unsafe {
        let [p, len, cap] = *list;
        let write = |p: *mut u8, cap: usize| len + nested_to(To::End { at: p.wrapping_add(len), room: cap.saturating_sub(len) }, desc, args);
        let end = write(p as *mut u8, cap);
        if end <= cap {
            (*list)[1] = end;
            return;
        }
        let cap = end.max(cap * 2).max(64);
        let new = alloc(cap as i64);
        write(new, cap);
        moved(p as *mut u8, len as i64, new, free);
        *list = [new as usize, end, cap];
    }
}
