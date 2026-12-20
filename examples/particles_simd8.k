// particles_soa.k vectorized by hand: f32x8 lanes, branch replaced by a mask + select.
// Same arithmetic in the same order, so the result is bit-identical to the scalar version.
fn main() -> i64 {
    let n = 1_000_000;          // multiple of 8
    let steps = 200;
    let px = alloc::<f32>(n);
    let py = alloc::<f32>(n);
    let vx = alloc::<f32>(n);
    let vy = alloc::<f32>(n);
    for i in 0..n {
        px[i] = (i % 1000) as f32 * 0.01;
        py[i] = (i % 777) as f32 * 0.1 + 1.0;
        vx[i] = ((i % 13) as f32 - 6.0) * 0.1;
    }
    // view the same memory as vectors (alloc is 64-byte aligned)
    let pxv = px as *f32x8;
    let pyv = py as *f32x8;
    let vxv = vx as *f32x8;
    let vyv = vy as *f32x8;
    let dt = splat::<f32x8>(0.016);
    let gdt = splat::<f32x8>(-9.8 * 0.016);
    let t0 = clock();
    for s in 0..steps {
        for i in 0..n / 8 {
            let v = vyv[i] + gdt;
            let y = pyv[i] + v * dt;
            let below = y < 0.0;                    // m32x8
            pyv[i] = select(below, -y, y);
            vyv[i] = select(below, -v * 0.8, v);
            pxv[i] = pxv[i] + vxv[i] * dt;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for i in 0..n { sum += px[i] as f64 + py[i] as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    free(px); free(py); free(vx); free(vy);
    0
}
