// Declarations of C functions: each file has its own. arena.k has a `memcpy` with `n: i64`, this file has one with
// `n: u64`, and both can be used here.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
use "arena.k" as arena;

extern fn memcpy(to: *void, from: *void, n: u64) -> *void;
extern fn memcmp(a: *void, b: *void, n: u64) -> i32;
extern fn qsort(base: *Pair, n: u64, size: u64, order: fn(*Pair, *Pair) -> i32);

struct Pair { key: i32, name: [u8] }

extern fn by_key(a: *Pair, b: *Pair) -> i32 { a.key - b.key }

fn main() {
    let mut a = arena::Arena { .. };
    defer arena::release(&a);

    // in arena.k: its own `memcpy`, with an `i64`
    let words: [[u8]; 3] = ["three", "one", "two"];
    let mut pairs = [Pair { .. }; 3];
    let keys = [3i32, 1, 2];
    for w in words, key in keys, mut p in pairs {
        p = Pair { key: key, name: arena::keep(&a, w) };
    }
    qsort(&pairs[0], 3, size_of::<Pair>(), by_key);
    for p in pairs { print("{} {}", p.key, p.name); }           //= 1 one
                                                                //= 2 two
                                                                //= 3 three

    // here: the one of this file, with a `u64`
    let bytes: u64 = 8;
    let from = [7i32, 8, 9];
    let mut to = [0i32; 3];
    memcpy(&to[0], &from[0], bytes);
    print("{} {} {}", to[0], to[1], to[2]);                     //= 7 8 0
    print(memcmp(&to[0], &from[0], bytes));                     //= 0

    // the other one can be called, too: it is the same function
    let rest: i64 = 4;
    arena::memcpy(&to[2], &from[2], rest);
    print(to[2]);                                               //= 9
    let f: fn(*void, *void, u64) -> *void = memcpy;
    let g: fn(*void, *void, i64) -> *void = arena::memcpy;
    print(f as *void == g as *void);                            //= 1
}
