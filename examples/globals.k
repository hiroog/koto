// Global variables (`static`) and struct literals that leave fields out (`..`).
// Expected output in comments. Runs the same under JIT and as an exe.
struct POINT { x: i32, y: i32 }
struct Item { name: *u8, size: u32, at: POINT, scale: f32, on: bool, tag: [u8; 5], cmp: fn(*i32, *i32) -> i32 }
struct Simd { v: f32x4, m: i32x8, n: i32 }

extern fn strlen(s: *u8) -> i64;
extern fn qsort(base: *i32, n: i64, size: i64, cmp: fn(*i32, *i32) -> i32);

const BASE: u32 = 0x100;
const N: i32 = 7;

static mut counter: i32;                            // no initializer: zero
static mut total: f64 = -0.5;
static mut point: POINT = POINT { x: N * 2 - 1, .. };
static mut grid: [[i32; 3]; 2] = [[1, 2, 3], [4, 5, 6]];
static mut big: [u8; 100000];                       // takes no space in the exe
static mut calls: i32;
static mut order: fn(*i32, *i32) -> i32 = descending;
static mut simd: Simd;
static flags: u32 = BASE | 1 << 4 | size_of::<POINT>();
static wrapped: u8 = 250 + 10;
static primes: [i32; 5] = [2, 3, 5, 7, 11];         // read-only data
static names: [*u8; 3] = ["one", "three", ""];
static items: [Item; 2] = [
    Item { name: "first", size: size_of::<Item>(), at: POINT { y: -3, .. }, tag: [9; 5], cmp: descending, .. },
    Item { scale: 1.5, on: true, .. },
];

extern fn descending(a: *i32, b: *i32) -> i32 {     // called by C: a global is its only state
    calls += 1;
    b[0] - a[0]
}

fn bump() -> i32 { counter += 1; counter }
inline fn bump2() -> i32 { bump(); bump() }

fn main() -> i64 {
    // globals: shared by all functions, initialized before main
    bump();
    print(bump2()); print(counter);                 // 3 3
    total += 1.0;
    print(total);                                   // 0.5
    print(point.x); print(point.y);                 // 13 0
    point = POINT { y: 8, .. };
    print(point.x); print(point.y);                 // 0 8
    let i = 1;
    grid[i][2] = 60;
    print(grid[0][2] + grid[1][i + 1]);             // 63
    big[99999] = 200;
    print(big[99999]); print(big[i]);               // 200 0
    print(flags);                                   // 280
    print(wrapped);                                 // 4
    let mut s = 0i32;
    for k in 0..5 { s += primes[k]; }
    print(s);                                       // 28
    print(strlen(names[1])); print(strlen(names[i + 1]));   // 5 0

    // structs of strings, function pointers and nested values, as constant data
    print(strlen(items[0].name)); print(items[0].size); print(items[0].at.x); print(items[0].at.y); // 5 40 0 -3
    print(items[0].tag[4]); print(items[0].scale); print(items[0].on);                              // 9 0 0
    print(items[1].name as i64); print(items[1].scale); print(items[1].on);                         // 0 1.5 1

    // addresses of globals; a callback that counts; a call through a global pointer
    let p = &point;
    p.x = 40;
    print(point.x);                                 // 40
    let mut a = [3, 1, 2];
    let mut v: [i32; 4] = [3, 9, 1, 4];
    qsort(&v[0], 4, 4, order);
    print(v[0]); print(v[3]); print(calls > 0);     // 9 1 1
    print(order(&v[0], &v[3]));                     // -8

    // a local with the name of a global hides it
    let counter = 100;
    print(counter + a[0]);                          // 103

    // `..` on locals: registers, memory, vectors
    let e = Item { size: 5, .. };
    print(e.size); print(e.tag[0]); print(e.scale); // 5 0 0
    let mut f = Item { .. };
    f.tag[i] = 3;
    print(f.tag[1] + f.tag[i + 1]); print(f.cmp as i64);    // 3 0
    simd.v = splat::<f32x4>(2.0);
    simd = Simd { v: simd.v * 1.5, .. };
    print(hsum(simd.v)); print(hsum(simd.m)); print(simd.n);    // 12 0 0
    0
}
