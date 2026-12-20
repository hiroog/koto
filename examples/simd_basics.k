// SIMD feature tour. Expected output in comments.
struct Pair { a: f32x4, b: f32x4 }

fn twice(v: f32x8) -> f32x8 { v + v }

fn main() -> i64 {
    let a = f32x4(1.0, 2.0, 3.0, 4.0);
    let b = splat::<f32x4>(0.5);
    let c = a * b + 1.0;                  // literal 1.0 is splatted
    print(hsum(c));                       // 9
    print(c.y + c[3]);                    // 5

    let mut v = a;
    v.x = 10.0;
    v[2] = -1.0;
    print(hsum(v));                       // 15

    let m = a > 2.5;                      // m32x4: lanes 2,3 true
    print(any(m));                        // 1
    print(all(m));                        // 0
    print(hsum(select(m, a, -a)));        // 4
    print(hsum(min(a, splat::<f32x4>(2.0))));  // 7
    print(hsum(sqrt(a * a)));             // 10

    let s = shuffle(a, 3, 2, 1, 0);
    print(s.x);                           // 4

    let w = twice(f32x8(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0));
    print(w[7] + w[0]);                   // 18
    print(hsum(w));                       // 72

    let iv = i32x4(1, 2, 3, 4) * 3 - 1;
    print(hsum(iv));                      // 26
    let fv = iv as f32x4;
    print(fv.w);                          // 11

    // vectors in memory: an *f32 array viewed as *f32x8
    let xs = alloc::<f32>(16);
    for i in 0..16 { xs[i] = i as f32; }
    let xv = xs as *f32x8;
    xv[1] = xv[1] * 2.0;                  // lanes 8..15 doubled
    print(xs[15]);                        // 30
    print(xv[1].x);                       // 16
    free(xs);

    let p = Pair { a: a, b: b };
    print(hsum(p.a * p.b));               // 5
    0
}
