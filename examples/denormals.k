// Numbers so small that the CPU needs many times as long for them, and `flush_denormals(true)`, which makes them 0.
//
//   koto examples\denormals.k -- time       how long the same loop takes both ways

const N: i64 = 4096;

// halved again and again, as the speed of something that comes to rest
fn halve(v: [f32x8], times: i64) { for t in 0..times { for mut x in v { x *= 0.5; } } }
fn fill(v: [f32x8], x: f32) { for mut y in v { y = splat::<f32x8>(x); } }

// only here, however it is left
fn halve_fast(v: [f32x8], times: i64) {
    let old = flush_denormals(true);
    defer flush_denormals(old);
    halve(v, times);
}

fn main() {
    let v = alloc::<f32x8>(N)[0..N];
    defer free(v.ptr);
    fill(v, 1.0);
    halve(v, 126);
    print(v[0].x > 0.0);                            //= 1
    halve(v, 1);                                    // 2 to the -127 is below the smallest normal number
    print(v[0].x > 0.0);                            //= 1
    fill(v, 1.0);
    halve_fast(v, 127);
    print(v[0].x > 0.0);                            //= 0

    // it gives what was set before
    print(flush_denormals(true));                   //= 0
    print(flush_denormals(false));                  //= 1
    print(flush_denormals(false));                  //= 0

    let given = args();
    if given.len > 0 && given[0] == "time" {
        for fast in [false, true] {
            let mut best = 1000.0;
            for k in 0..50 {
                fill(v, 1e-39);
                let start = clock();
                if fast { halve_fast(v, 10); } else { halve(v, 10); }
                best = min(best, clock() - start);
            }
            print("{} {:.1} us", if fast { "as 0:     " } else { "as it is: " }, best * 1000000.0);
        }
    }
}
