// A literal without a suffix takes the type that its use needs, also when the literal comes
// first or sits in both branches of an `if`. Without such a use it is i64 or f64.
// Expected output in comments. Runs the same under JIT and as an exe.
struct P { x: f32, n: u32 }

const COUNT: i32 = 6;
const BYTES: u32 = size_of::<P>() * STRIDE;         // size_of is as flexible as a literal
const STRIDE: u32 = 3;
const SUM: f32 = (1.0 + 0.5) * SCALE;
const SCALE: f32 = 2.0;

static mut log: i64;
fn note(k: i64) -> bool { log = log * 10 + k; true }
fn noted(k: i64, x: f32) -> f32 { note(k); x }

fn size_u32(a: [u32; 3]) -> u32 { a[0] + a[1] + a[2] }
fn total(a: [f32; 4]) -> f32 { a[0] + a[1] + a[2] + a[3] }

fn main() -> i64 {
    let bytes: u32 = 40;
    let dt: f32 = 0.5;
    let n: i32 = 3;
    let fast = n > 2;
    let p = P { x: 1.5, n: 7 };

    // array elements: the first element that has a type of its own decides
    let offsets = [0, bytes, bytes * 2];
    print(size_u32(offsets));                       // 120
    print(total([0.0, 1 as f32, -2.0, p.x]));       // 0.5
    print(size_of::<[u32; 3]>());                   // 12
    let nested = [[0, 1], [n, n + 1]];
    print(nested[0][1] + nested[1][1] + n);         // 8
    let sizes = [0, size_of::<P>(), p.n];
    print(size_u32(sizes));                         // 15
    let m = &n;
    let pointers = [null, m];
    print(pointers[1][0]); print(pointers[0] == null);  // 3 1

    // both branches of an `if`, or one of them
    let speed = if fast { 15.0 } else { 5.0 } * dt;
    print(speed + p.x);                             // 9
    let k = if fast { 1 } else if n == 0 { 2 } else { n };
    print(k + n);                                   // 4
    print((if n < 0 { -1 } else { 1 }) == n - 2);   // 1
    let v = if fast { 2.0 } else { 3.0 } * splat::<f32x4>(dt);
    print(hsum(v));                                 // 4

    // arithmetic on literals, size_of, min / max / select
    print((2 * 3 + 1) * n);                         // 21
    print((1.0 / 4.0) * dt + p.x);                  // 1.625
    print(size_of::<P>() * p.n);                    // 56
    print(max(0, n - 5) + n); print(min(4.0, dt) + p.x);    // 3 2
    print(hsum(select(v > 0.0, 1.0, v)));           // 4
    let mut c = 0;                                  // i64: nothing else is known here
    for i in 1 + 1..n * 2 { c += i as i64; }        // i is an i32: 2 + 3 + 4 + 5
    print(c);                                       // 14
    print(BYTES); print(SUM);                       // 24 3

    // no type from the context: i64 and f64, as before
    let big = [0, 5_000_000_000];
    print(big[1]);                                  // 5000000000
    let third = if fast { 1.0 } else { 2.0 } / 3.0;
    print(third);                                   // 0.3333333333333333

    // operands are still evaluated from left to right
    let r = if note(1) { 2.0 } else { 3.0 } * noted(2, dt);
    let a = [if note(3) { 0.0 } else { 1.0 }, noted(4, dt), noted(5, p.x)];
    print(log); print(r + a[0] + a[1] + a[2]);      // 12345 3

    // the count of `alloc` may be any integer type
    let q = alloc::<u16>(COUNT);
    let b = alloc::<u8>(bytes);
    let w = alloc::<f32>(COUNT as i64 * 2);
    q[COUNT - 1] = 9; b[39] = 1; w[11] = 0.25;
    print(q[5]); print(b[39]); print(w[11]);        // 9 1 0.25
    free(q); free(b); free(w);
    0
}
