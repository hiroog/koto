// Rust reference for examples/vec3_batch.k. Slices are re-sliced to length n so LLVM
// can drop bounds checks and auto-vectorize (this is the "Rust SIMD" baseline).
use std::time::Instant;
#[derive(Clone, Copy)]
struct Vec3 { x: f32, y: f32, z: f32 }
fn add(a: Vec3, b: Vec3) -> Vec3 { Vec3 { x: a.x + b.x, y: a.y + b.y, z: a.z + b.z } }
fn scale(a: Vec3, s: f32) -> Vec3 { Vec3 { x: a.x * s, y: a.y * s, z: a.z * s } }
fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
fn cross(a: Vec3, b: Vec3) -> Vec3 { Vec3 { x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x } }
fn normalize(a: Vec3) -> Vec3 { scale(a, 1.0 / dot(a, a).sqrt()) }
fn main() {
    let n = std::hint::black_box(262144usize);
    let mk = || vec![0f32; n];
    let (mut ax, mut ay, mut az, mut bx, mut by, mut bz, mut cx, mut cy, mut cz) = (mk(), mk(), mk(), mk(), mk(), mk(), mk(), mk(), mk());
    for i in 0..n {
        ax[i] = (i % 7) as f32 + 1.0; ay[i] = (i % 11) as f32 - 5.0; az[i] = (i % 13) as f32 * 0.5;
        bx[i] = (i % 5) as f32 - 2.0; by[i] = 1.0; bz[i] = (i % 3) as f32 + 0.25;
    }
    let t0 = Instant::now();
    for _ in 0..80 {
        let (ax, ay, az) = (&mut ax[..n], &mut ay[..n], &mut az[..n]);
        let (bx, by, bz) = (&bx[..n], &by[..n], &bz[..n]);
        let (cx, cy, cz) = (&mut cx[..n], &mut cy[..n], &mut cz[..n]);
        for i in 0..n {
            let a = Vec3 { x: ax[i], y: ay[i], z: az[i] };
            let b = Vec3 { x: bx[i], y: by[i], z: bz[i] };
            let d = normalize(add(cross(a, b), scale(a, 0.001)));
            let c = add(Vec3 { x: cx[i], y: cy[i], z: cz[i] }, scale(d, dot(a, d) * 0.000001));
            let na = add(scale(a, 0.999), d);
            cx[i] = c.x; cy[i] = c.y; cz[i] = c.z;
            ax[i] = na.x; ay[i] = na.y; az[i] = na.z;
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut sum = 0.0f64;
    for i in 0..n { sum += (cx[i] + cy[i] + cz[i]) as f64 + ax[i] as f64; }
    println!("{}", sum);
    println!("{}", ms);
}
