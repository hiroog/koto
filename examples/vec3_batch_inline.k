// vec3_batch.k with `inline` added to every helper function (nothing else changed).
// Batch Vec3 math, scalar: N vectors stored SoA, the same per-element update each pass.
struct Vec3 { x: f32, y: f32, z: f32 }

inline fn add(a: Vec3, b: Vec3) -> Vec3 { Vec3 { x: a.x + b.x, y: a.y + b.y, z: a.z + b.z } }
inline fn scale(a: Vec3, s: f32) -> Vec3 { Vec3 { x: a.x * s, y: a.y * s, z: a.z * s } }
inline fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
inline fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 { x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x }
}
inline fn normalize(a: Vec3) -> Vec3 { scale(a, 1.0 / sqrt(dot(a, a))) }

fn main() -> i64 {
    let n = 262144;
    let passes = 80;
    let ax = alloc::<f32>(n); let ay = alloc::<f32>(n); let az = alloc::<f32>(n);
    let bx = alloc::<f32>(n); let by = alloc::<f32>(n); let bz = alloc::<f32>(n);
    let cx = alloc::<f32>(n); let cy = alloc::<f32>(n); let cz = alloc::<f32>(n);
    for i in 0..n {
        ax[i] = (i % 7) as f32 + 1.0; ay[i] = (i % 11) as f32 - 5.0; az[i] = (i % 13) as f32 * 0.5;
        bx[i] = (i % 5) as f32 - 2.0; by[i] = 1.0; bz[i] = (i % 3) as f32 + 0.25;
    }
    let t0 = clock();
    for p in 0..passes {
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
    let t1 = clock();
    let mut sum = 0.0;
    for i in 0..n { sum += (cx[i] + cy[i] + cz[i]) as f64 + ax[i] as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    0
}
