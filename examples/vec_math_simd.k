// vec_math.k with Vec3 held in one f32x4 register (w lane = 0).
// Same operation order as the scalar version, so the result is identical.
fn v3(x: f32, y: f32, z: f32) -> f32x4 { f32x4(x, y, z, 0.0) }
fn scale(a: f32x4, s: f32) -> f32x4 { a * splat::<f32x4>(s) }
fn dot(a: f32x4, b: f32x4) -> f32 { hsum(a * b) }       // ((x + y) + z) + 0
fn cross(a: f32x4, b: f32x4) -> f32x4 {
    shuffle(a, 1, 2, 0, 3) * shuffle(b, 2, 0, 1, 3) - shuffle(a, 2, 0, 1, 3) * shuffle(b, 1, 2, 0, 3)
}
fn normalize(a: f32x4) -> f32x4 { scale(a, 1.0 / sqrt(dot(a, a))) }

fn main() -> i64 {
    let n = 20_000_000;
    let mut a = v3(1.0, 2.0, 3.0);
    let b = v3(0.5, -1.0, 2.0);
    let mut acc = v3(0.0, 0.0, 0.0);
    let t0 = clock();
    for i in 0..n {
        let c = cross(a, b);
        let d = normalize(c + scale(a, 0.001));
        acc = acc + scale(d, dot(a, d) * 0.000001);
        a = scale(a, 0.999) + d;
    }
    let t1 = clock();
    print(acc.x + acc.y + acc.z);
    print((t1 - t0) * 1000.0);
    0
}
