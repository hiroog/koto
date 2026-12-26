// The arguments of the program: what `args()` returns. Included by koto_rt.rs.
//
// On Windows they are taken from the command line of the process, by the rules of the C runtime.
// (Its `argv` is no help: it is in the system's code page, not UTF-8, and in a JIT run it
// belongs to the compiler.) For Linux see `read_args` in linux.rs.

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
}

// how many arguments at the start are not for the program: its own name, and in a JIT run
// all those of the compiler, which sets this before the program starts
pub static ARGS_SKIP: AtomicUsize = AtomicUsize::new(1);

// The address of a slice of slices, `[[u8]]`, made at the first call and never freed. The
// text is UTF-8, with a NUL after each argument, so that `.ptr` can be given to C.
#[unsafe(no_mangle)]
pub extern "C" fn koto_args() -> *const [usize; 2] {
    static ARGS: AtomicUsize = AtomicUsize::new(0);
    let made = ARGS.load(Ordering::Acquire);
    if made != 0 {
        return made as *const [usize; 2];
    }
    let made = read_args(ARGS_SKIP.load(Ordering::Relaxed)) as usize;
    match ARGS.compare_exchange(0, made, Ordering::Release, Ordering::Acquire) {
        Ok(_) => made as *const [usize; 2],
        Err(first) => {
            koto_free(made as *mut u8); // another thread was first
            first as *const [usize; 2]
        }
    }
}

// One block of memory: the slice of all arguments, those of each argument, their text.
#[cfg(windows)]
fn read_args(skip: usize) -> *mut [usize; 2] {
    let line = unsafe {
        let line = GetCommandLineW();
        let n = (0..).take_while(|&k| *line.add(k) != 0).count();
        core::slice::from_raw_parts(line, n)
    };
    split(line, skip)
}

#[cfg(windows)]
fn split(line: &[u16], skip: usize) -> *mut [usize; 2] {
    let is = |k: usize, c: u8| line.get(k) == Some(&(c as u16));
    let space = |k: usize| is(k, b' ') || is(k, b'\t');
    // there are at most this many arguments, and UTF-8 takes up to 3 bytes for each unit
    let most = line.len() / 2 + 1;
    let block = koto_alloc((16 * (1 + most) + 3 * line.len() + most) as i64) as *mut [usize; 2];
    let mut text = unsafe { block.add(1 + most) } as *mut u8;
    let mut put = |b: &[u8]| unsafe {
        core::ptr::copy_nonoverlapping(b.as_ptr(), text, b.len());
        text = text.add(b.len());
        text as usize
    };
    let (mut k, mut count, mut nth) = (0, 0, 0);
    loop {
        // the first one, the name of the program, may be empty and knows no backslashes
        while nth > 0 && space(k) {
            k += 1;
        }
        if nth > 0 && k == line.len() {
            break;
        }
        let wanted = nth >= skip;
        let start = put(b"");
        let mut quoted = false;
        while k < line.len() && (quoted || !space(k)) {
            let slashes = if nth > 0 { (k..).take_while(|&j| is(j, b'\\')).count() } else { 0 };
            if slashes > 0 {
                // before a quote, two of them are one, and one makes the quote a character
                let quote = is(k + slashes, b'"');
                for _ in 0..if !wanted { 0 } else if quote { slashes / 2 } else { slashes } {
                    put(b"\\");
                }
                k += slashes;
                if quote && slashes % 2 == 1 {
                    if wanted {
                        put(b"\"");
                    }
                    k += 1;
                }
            } else if is(k, b'"') {
                // two quotes inside quotes are one
                if nth > 0 && quoted && is(k + 1, b'"') {
                    if wanted {
                        put(b"\"");
                    }
                    k += 1;
                } else {
                    quoted = !quoted;
                }
                k += 1;
            } else {
                let c = char::decode_utf16(line[k..].iter().copied()).next();
                let c = c.map_or('?', |c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
                if wanted {
                    put(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                k += c.len_utf16();
            }
        }
        nth += 1;
        if wanted {
            let end = put(b"");
            put(b"\0");
            count += 1;
            unsafe { *block.add(count) = [start, end - start] };
        }
    }
    unsafe { *block = [block.add(1) as usize, count] };
    block
}
