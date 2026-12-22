// Memory that never moves and is given back all at once, for programs that say `use "arena.k";` (type_names.k, expr_tree.k, names.k).
//   let mut a = Arena { .. };
//   defer release(&a);
//   let s = keep(&a, text);        // a copy: good until `release`
//   let t = format(room, &a, "{}: {}", s, 5);      // made there

extern fn memcpy(to: *void, from: *void, n: i64) -> *void;

struct Arena {
    block: [u8],            // new things go into this one, after the first `used` bytes
    used: i64,
    all: Vec<*u8>,          // every block, also those of a single large thing
}

fn release(a: *Arena) {
    for p in a.all { free(p); }
    free(a.all.ptr);
    a[0] = Arena { .. };
}

// `n` elements that are all zero
fn room<T>(a: *Arena, n: i64) -> [T] {
    let size = size_of::<T>();
    let align = max(min(size & -size, 64), 1);      // the alignment of a type divides its size
    let bytes = n * size;
    let mut start = (a.used + align - 1) & -align;
    if start + bytes > a.block.len {
        // twice as much as the block before, from 4 KB to 1 MB
        let next = min(max(a.block.len * 2, 4096), 1 << 20);
        if bytes > next / 4 {
            // a block of its own; what is left of the other one can still be used
            let p = alloc::<T>(n);
            a.all.push(p as *u8);
            return p[0..n];
        }
        a.block = alloc::<u8>(next)[0..next];
        a.all.push(a.block.ptr);
        start = 0;
    }
    a.used = start + bytes;
    ((a.block.ptr + start) as *T)[0..n]
}

// a copy of all elements
fn keep<T>(a: *Arena, s: [T]) -> [T] {
    let to = room::<T>(a, s.len);
    memcpy(to.ptr, s.ptr, s.len * size_of::<T>());
    to
}

// a copy of one value
fn keep_one<T>(a: *Arena, x: T) -> *T {
    let p = room::<T>(a, 1).ptr;
    p[0] = x;
    p
}
