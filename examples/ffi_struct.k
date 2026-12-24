// C interop beyond numbers: structs by value, callbacks, function pointers, constants.
// Expected output in comments. Runs the same under JIT and as an exe.
struct POINT { x: i32, y: i32 }                           // 8 bytes: passed in one register
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct DivT { quot: i32, rem: i32 }                       // C div_t (8 bytes: returned in RAX)
struct LLDivT { quot: i64, rem: i64 }                     // C lldiv_t (16 bytes: caller buffer)
struct Complex { x: f64, y: f64 }                         // C _complex (16 bytes: passed by address)

const SM_CXSCREEN: i32 = 0;
const FLAGS: i32 = 0x8000_0000;                           // hex is a bit pattern: -2147483648 as i32
const MASK: i64 = 0xFF00;

extern fn div(a: i32, b: i32) -> DivT;
extern fn lldiv(a: i64, b: i64) -> LLDivT;
extern fn _cabs(z: Complex) -> f64;
extern fn qsort(base: *i32, n: i64, size: i64, cmp: fn(*i32, *i32) -> i32);
extern "user32" fn PtInRect(r: *RECT, p: POINT) -> i32;
extern "user32" fn EnumWindows(cb: fn(i64, i64) -> i32, param: i64) -> i32;
extern "user32" fn GetSystemMetrics(index: i32) -> i32;

// koto functions with the C calling convention: C code calls them through a pointer
extern fn by_value(a: *i32, b: *i32) -> i32 {
    if a[0] < b[0] { -1 } else if a[0] > b[0] { 1 } else { 0 }
}

extern fn count_window(hwnd: i64, param: i64) -> i32 {
    let counter = param as *i64;
    counter[0] += 1;
    1 // keep enumerating
}

fn main() -> i64 {
    let d = div(17, 5);
    print(d.quot); print(d.rem);                          // 3  2
    let q = lldiv(10_000_000_000, 7);
    print(q.quot); print(q.rem);                          // 1428571428  4
    print(_cabs(Complex { x: 3.0, y: 4.0 }));             // 5

    let r = alloc::<RECT>(1);
    r[0] = RECT { left: 10, top: 10, right: 100, bottom: 50 };
    print(PtInRect(r, POINT { x: 20, y: 20 }));           // 1
    print(PtInRect(r, POINT { x: 5, y: 20 }));            // 0
    free(r);

    // qsort calls back into koto
    let a = alloc::<i32>(6);
    a[0] = 5; a[1] = -2; a[2] = 9; a[3] = 0; a[4] = 3; a[5] = 1;
    qsort(a, 6, size_of::<i32>(), by_value);
    for i in 0..6 { print(a[i]); }                        // -2 0 1 3 5 9

    // a function pointer in a variable, called from koto
    let cmp: fn(*i32, *i32) -> i32 = by_value;
    print(cmp(a, &a[1]));                                 // -1
    free(a);

    let n = alloc::<i64>(1);
    EnumWindows(count_window, n as i64);
    print(n[0] > 0);                                      // 1 (there are top-level windows)
    free(n);

    print(size_of::<RECT>()); print(size_of::<LLDivT>()); // 16  16
    print(FLAGS); print(MASK);                            // -2147483648  65280
    print(GetSystemMetrics(SM_CXSCREEN) > 0);             // 1
    0
}
