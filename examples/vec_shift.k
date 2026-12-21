// Shifts of i32x4 / i32x8: every lane by its own amount.
// Expected output in comments. Runs the same under JIT and as an exe.
fn show(v: i32x4) { print(v.x); print(v.y); print(v.z); print(v.w); }

fn powers(by: i32x4) -> i32x4 { 1 << by }           // the amounts are only known at run time

fn main() -> i64 {
    show(i32x4(1, 1, 1, 1) << i32x4(0, 1, 2, 3));   // 1 2 4 8
    show(powers(i32x4(4, 0, 31, 10)));              // 16 1 -2147483648 1024
    show(i32x4(-16, 16, -1, 1024) >> i32x4(2, 2, 31, 10));  // -4 4 -1 1 (the sign is kept)
    show(i32x4(1, 1, 1, 1) << i32x4(32, 33, -1, 64));       // 1 2 -2147483648 1 (modulo 32, like i32)

    // both halves of an i32x8, and a different amount in each
    let v = splat::<i32x8>(256) >> i32x8(0, 1, 2, 3, 4, 5, 6, 7);
    print(v[0]); print(v[3]); print(v[4]); print(v[7]);     // 256 32 16 2
    print(hsum(v));                                 // 510

    // one amount for all lanes: a literal or `splat`
    show(i32x4(1, 2, 3, 4) << 4);                   // 16 32 48 64
    let n = v[7] + 1;
    show(i32x4(-8, 8, 80, 800) >> splat::<i32x4>(n));       // -1 1 10 100

    // the same as the scalar shift, lane by lane
    let mut wrong = 0;
    for i in 0..1000 {
        let x = i32x4(i as i32 * 7919, -5, 0x7FFF_FFFF, i as i32) * 65537;
        let by = i32x4(i as i32, i as i32 / 3, i as i32 * 5, 31 - i as i32);
        let l = x << by;
        let r = x >> by;
        if l.x != x.x << by.x || l.y != x.y << by.y || l.z != x.z << by.z || l.w != x.w << by.w { wrong += 1; }
        if r.x != x.x >> by.x || r.y != x.y >> by.y || r.z != x.z >> by.z || r.w != x.w >> by.w { wrong += 1; }
    }
    print(wrong);                                   // 0
    0
}
