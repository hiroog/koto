// Rust reference for examples/vec_math.k (same algorithm, same operation order).
use std::time::Instant;
#[derive(Clone, Copy)]
struct Vec3 { x: f32, y: f32, z: f32 }
#[cfg_attr(noinline, inline(never))] fn v3(x: f32, y: f32, z: f32) -> Vec3 { Vec3 { x, y, z } }
#[cfg_attr(noinline, inline(never))] fn add(a: Vec3, b: Vec3) -> Vec3 { v3(a.x + b.x, a.y + b.y, a.z + b.z) }
#[cfg_attr(noinline, inline(never))] fn scale(a: Vec3, s: f32) -> Vec3 { v3(a.x * s, a.y * s, a.z * s) }
#[cfg_attr(noinline, inline(never))] fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
#[cfg_attr(noinline, inline(never))] fn cross(a: Vec3, b: Vec3) -> Vec3 { v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
#[cfg_attr(noinline, inline(never))] fn normalize(a: Vec3) -> Vec3 { scale(a, 1.0 / dot(a, a).sqrt()) }
fn main() {
    let n = std::hint::black_box(20_000_000i64);
    let mut a = v3(1.0, 2.0, 3.0);
    let b = v3(0.5, -1.0, 2.0);
    let mut acc = v3(0.0, 0.0, 0.0);
    let t0 = Instant::now();
    for _ in 0..n {
        let c = cross(a, b);
        let d = normalize(add(c, scale(a, 0.001)));
        acc = add(acc, scale(d, dot(a, d) * 0.000001));
        a = add(scale(a, 0.999), d);
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("{}", (acc.x + acc.y + acc.z) as f64);
    println!("{}", ms);
}
