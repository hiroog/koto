// Slices: `[T]` is the address of some T and how many there are. A function that takes one
// works on any part of any array, and with --debug every index is checked against the length.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
struct Vec2 { x: f32, y: f32 }
struct Mesh { name: *u8, points: [Vec2], order: [u16] }

static primes: [i32; 6] = [2, 3, 5, 7, 11, 13];
static mut line: [u8; 32];
static mut selected: [i32];                         // no initializer: null, length 0

fn sum(s: [i32]) -> i32 {
    let mut t = 0i32;
    for i in 0..s.len { t += s[i]; }
    t
}

fn fill(s: [i32], v: i32) { for i in 0..s.len { s[i] = v; } }

fn sort(s: [i32]) {                                 // quicksort: the parts are slices again
    if s.len < 2 { return; }
    let pivot = s[s.len / 2];
    let mut i = 0;
    let mut j = s.len - 1;
    loop {
        while s[i] < pivot { i += 1; }
        while s[j] > pivot { j = j - 1; }
        if i >= j { break; }
        let t = s[i]; s[i] = s[j]; s[j] = t;
        i += 1; j = j - 1;
    }
    sort(s[..i]);
    sort(s[i..]);
}

inline fn last(s: [i32]) -> i32 { s[s.len - 1] }

// the first `n` elements, or all if there are fewer
fn first(s: [i32], n: i64) -> [i32] { s[..min(n, s.len)] }

fn width(m: *Mesh) -> f32 {
    let mut w = 0.0f32;
    for i in 0..m.order.len { w = max(w, m.points[m.order[i]].x); }
    w
}

fn main() -> i64 {
    // of an array: all of it, or a part
    print(sum(primes[..]));                         //= 41
    print(sum(primes[1..4]));                       //= 15
    print("{} {}", sum(primes[4..]), sum(primes[..2]));             //= 24 5
    let mut a = [5i32, 3, 9, 1, 8, 2, 7];
    sort(a[..]);
    print("{} {} {} {}", a[0], a[1], a[5], a[6]);   //= 1 2 8 9
    fill(a[2..5], 0);                               // the elements themselves, not a copy
    print("{} {} {} {}", a[1], a[2], a[4], a[5]);   //= 2 0 0 8

    // of a slice; the length is part of the value
    let part = a[1..6];
    print("{} {} {}", part.len, last(part), part[1..][0]);          //= 5 8 0
    print("{} {}", first(part, 2).len, first(part, 100).len);       //= 2 5
    print(part[2..2].len);                          //= 0
    print(selected.len);                            //= 0
    selected = part;
    selected[0] = 77;
    print(a[1]);                                    //= 77

    // of a pointer: how many has to be said once, here
    let n = 1000;
    let big = alloc::<i32>(n)[0..n];
    fill(big, 3);
    print(sum(big) + last(big[..n / 2]));           //= 3003
    free(big.ptr);

    // in structs, and with struct elements
    let points = [Vec2 { x: 1.0, y: 2.0 }, Vec2 { x: 4.5, y: 0.0 }, Vec2 { x: 9.0, y: 1.0 }];
    let order = [1u16, 0];
    let m = Mesh { name: "two of three", points: points[..], order: order[..] };
    m.points[0].y = 6.0;
    print("{}: {} {} {}", m.name, width(&m), points[0].y, size_of::<[Vec2]>());     //= two of three: 4.5 6 16

    // text: `format` gets the size of its buffer with the slice
    print(format(line[..], "{} and {}", 1.5, "a text that is too long for it"));    //= 31
    print(line[..].ptr);                            //= 1.5 and a text that is too long
    0
}
