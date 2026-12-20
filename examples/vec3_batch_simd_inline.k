// vec3_batch_simd.k with `inline` added to every helper function (nothing else changed).
// vec3_batch.k with 8 Vec3s per value: the same functions, written over f32x8 lanes.
struct V3x8 { x: f32x8, y: f32x8, z: f32x8 }

inline fn add(a: V3x8, b: V3x8) -> V3x8 { V3x8 { x: a.x + b.x, y: a.y + b.y, z: a.z + b.z } }
inline fn scale(a: V3x8, s: f32x8) -> V3x8 { V3x8 { x: a.x * s, y: a.y * s, z: a.z * s } }
inline fn dot(a: V3x8, b: V3x8) -> f32x8 { a.x * b.x + a.y * b.y + a.z * b.z }
inline fn cross(a: V3x8, b: V3x8) -> V3x8 {
    V3x8 { x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x }
}
inline fn normalize(a: V3x8) -> V3x8 { scale(a, 1.0 / sqrt(dot(a, a))) }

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
    let a_x = ax as *f32x8; let a_y = ay as *f32x8; let a_z = az as *f32x8;
    let b_x = bx as *f32x8; let b_y = by as *f32x8; let b_z = bz as *f32x8;
    let c_x = cx as *f32x8; let c_y = cy as *f32x8; let c_z = cz as *f32x8;
    for p in 0..passes {
        for i in 0..n / 8 {
            let a = V3x8 { x: a_x[i], y: a_y[i], z: a_z[i] };
            let b = V3x8 { x: b_x[i], y: b_y[i], z: b_z[i] };
            let d = normalize(add(cross(a, b), scale(a, 0.001)));
            let c = add(V3x8 { x: c_x[i], y: c_y[i], z: c_z[i] }, scale(d, dot(a, d) * 0.000001));
            let na = add(scale(a, 0.999), d);
            c_x[i] = c.x; c_y[i] = c.y; c_z[i] = c.z;
            a_x[i] = na.x; a_y[i] = na.y; a_z[i] = na.z;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for i in 0..n { sum += (cx[i] + cy[i] + cz[i]) as f64 + ax[i] as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    0
}
