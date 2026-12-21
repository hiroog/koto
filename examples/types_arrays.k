// Integer widths, fixed-size arrays, `&` and field access through pointers.
// Expected output in comments. Runs the same under JIT and as an exe.
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct POINT { x: i32, y: i32 }
// Win32 structs that need these features; sizes as the C compiler lays them out
struct PAINTSTRUCT { hdc: i64, fErase: i32, rcPaint: RECT, fRestore: i32, fIncUpdate: i32, rgbReserved: [u8; 32] }
struct BITMAPINFOHEADER {
    biSize: u32, biWidth: i32, biHeight: i32, biPlanes: u16, biBitCount: u16,
    biCompression: u32, biSizeImage: u32, biXPelsPerMeter: i32, biYPelsPerMeter: i32,
    biClrUsed: u32, biClrImportant: u32,
}
struct Poly { n: i32, pts: [POINT; 4] }

extern "user32" fn PtInRect(r: *RECT, p: POINT) -> i32;
extern "user32" fn SetRect(r: *RECT, l: i32, t: i32, rr: i32, b: i32) -> i32;
extern "user32" fn wsprintfA(buf: *u8, fmt: *u8, a: i32, b: i32) -> i32;
extern fn strlen(s: *u8) -> i64;

const LAST: i64 = 3;

fn sum(a: [i32; 4]) -> i32 { a[0] + a[1] + a[2] + a[3] }   // arrays are values (registers)

fn bump(p: *Poly) {
    p.n += 1;                                       // p.n is p[0].n
    p.pts[p.n - 1].x = 100;
}

fn main() -> i64 {
    // integer widths: wrap-around, unsigned compare / divide / shift, widening casts
    let a: u8 = 250u8 + 10;
    print(a);                                       // 4
    let b: u16 = 0xFFFF;
    print(b);                                       // 65535
    print(b as i16);                                // -1
    let c: u32 = 0xFFFF_FFFF;
    print(c);                                       // 4294967295
    print(c / 2);                                   // 2147483647
    print(c > 1);                                   // 1 (unsigned compare)
    print((c as i32) > 1);                          // 0 (-1 as i32)
    print(c >> 28);                                 // 15 (logical shift)
    let d: i8 = -128;
    print(d as i64);                                // -128
    print(d as u8);                                 // 128
    let e: u64 = 0xFFFF_FFFF_FFFF_FFFF;
    print(e);                                       // 18446744073709551615
    print(c as f64);                                // 4294967295
    print(max(c, 7));                               // 4294967295 (unsigned max)
    print(size_of::<PAINTSTRUCT>());                // 72
    print(size_of::<BITMAPINFOHEADER>());           // 40

    // arrays as values: literals, constant indexing, whole-array copies
    let mut v = [1, 2, 3, 4];                       // [i64; 4] by default
    v[2] = 30;
    print(v[2] + v[LAST]);                          // 34 (constant indices; LAST is a const)
    let w: [i32; 4] = [5; 4];
    print(sum(w));                                  // 20
    let mut acc = 0;
    for i in 0..4 { acc += v[i]; }                  // variable index: v is kept in memory
    print(acc);                                     // 37

    // arrays inside structs in memory, and field access through pointers
    let p = alloc::<Poly>(1);
    p.n = 1;
    p.pts[0] = POINT { x: 7, y: 8 };
    bump(p);
    print(p.n); print(p.pts[1].x); print(p.pts[0].y);   // 2 100 8
    free(p);

    // `&`: locals, fields, elements
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    SetRect(&r, 10, 10, 100, 50);                   // Windows writes into the local
    print(r.right);                                 // 100
    print(PtInRect(&r, POINT { x: 20, y: 20 }));    // 1
    let mut ps = PAINTSTRUCT { hdc: 0, fErase: 0, rcPaint: r, fRestore: 0, fIncUpdate: 0, rgbReserved: [0; 32] };
    wsprintfA(&ps.rgbReserved[0], "%d-%d", 12, 34);  // C writes into an array in a struct
    print(strlen(&ps.rgbReserved[0]));              // 5
    print(ps.rgbReserved[2] as i64);                // 45 ('-')
    let rp = &ps.rcPaint;                           // address of a field
    rp.bottom = 99;
    print(ps.rcPaint.bottom);                       // 99
    let q = &v[1];
    print(q[0] + q[1]);                             // 32 (2 + 30)
    0
}
