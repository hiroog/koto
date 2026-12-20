// vec_math.k with `inline` added to every helper function (nothing else changed).
// Small-vector math through functions. Vec3 is a value: passed and returned in registers.
struct Vec3 { x: f32, y: f32, z: f32 }

inline fn v3(x: f32, y: f32, z: f32) -> Vec3 { Vec3 { x: x, y: y, z: z } }
inline fn add(a: Vec3, b: Vec3) -> Vec3 { v3(a.x + b.x, a.y + b.y, a.z + b.z) }
inline fn scale(a: Vec3, s: f32) -> Vec3 { v3(a.x * s, a.y * s, a.z * s) }
inline fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
inline fn cross(a: Vec3, b: Vec3) -> Vec3 {
    v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}
inline fn normalize(a: Vec3) -> Vec3 { scale(a, 1.0 / sqrt(dot(a, a))) }

fn main() -> i64 {
    let n = 20_000_000;
    let mut a = v3(1.0, 2.0, 3.0);
    let b = v3(0.5, -1.0, 2.0);
    let mut acc = v3(0.0, 0.0, 0.0);
    let t0 = clock();
    for i in 0..n {
        let c = cross(a, b);
        let d = normalize(add(c, scale(a, 0.001)));
        acc = add(acc, scale(d, dot(a, d) * 0.000001));
        a = add(scale(a, 0.999), d);
    }
    let t1 = clock();
    print(acc.x + acc.y + acc.z);
    print((t1 - t0) * 1000.0);   // hot loop, ms
    0
}
