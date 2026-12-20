// vec3_batch_simd.k with the helper functions inlined by hand (measures call overhead).
struct V3x8 { x: f32x8, y: f32x8, z: f32x8 }

fn add(a: V3x8, b: V3x8) -> V3x8 { V3x8 { x: a.x + b.x, y: a.y + b.y, z: a.z + b.z } }
fn scale(a: V3x8, s: f32x8) -> V3x8 { V3x8 { x: a.x * s, y: a.y * s, z: a.z * s } }
fn dot(a: V3x8, b: V3x8) -> f32x8 { a.x * b.x + a.y * b.y + a.z * b.z }
fn cross(a: V3x8, b: V3x8) -> V3x8 {
    V3x8 { x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x }
}
fn normalize(a: V3x8) -> V3x8 { scale(a, 1.0 / sqrt(dot(a, a))) }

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
            // same math as vec3_batch_simd.k, with every function call written out by hand
            let ax_ = a_x[i]; let ay_ = a_y[i]; let az_ = a_z[i];
            let bx_ = b_x[i]; let by_ = b_y[i]; let bz_ = b_z[i];
            let k1 = splat::<f32x8>(0.001);
            let ux = (ay_ * bz_ - az_ * by_) + ax_ * k1;
            let uy = (az_ * bx_ - ax_ * bz_) + ay_ * k1;
            let uz = (ax_ * by_ - ay_ * bx_) + az_ * k1;
            let s = 1.0 / sqrt(ux * ux + uy * uy + uz * uz);
            let dx = ux * s; let dy = uy * s; let dz = uz * s;
            let t = (ax_ * dx + ay_ * dy + az_ * dz) * 0.000001;
            c_x[i] = c_x[i] + dx * t; c_y[i] = c_y[i] + dy * t; c_z[i] = c_z[i] + dz * t;
            a_x[i] = ax_ * 0.999 + dx; a_y[i] = ay_ * 0.999 + dy; a_z[i] = az_ * 0.999 + dz;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for i in 0..n { sum += (cx[i] + cy[i] + cz[i]) as f64 + ax[i] as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    0
}
