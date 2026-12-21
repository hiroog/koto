// Particle physics update, structure-of-arrays layout (one array per component).
fn main() -> i64 {
    let n = 1_000_000;
    let steps = 200;
    let px = alloc::<f32>(n)[0..n];
    let py = alloc::<f32>(n)[0..n];
    let vx = alloc::<f32>(n)[0..n];
    let vy = alloc::<f32>(n)[0..n];
    for i in 0..n {
        px[i] = (i % 1000) as f32 * 0.01;
        py[i] = (i % 777) as f32 * 0.1 + 1.0;
        vx[i] = ((i % 13) as f32 - 6.0) * 0.1;
    }
    let dt = 0.016f32;
    let g = -9.8f32;
    let t0 = clock();
    for s in 0..steps {
        for i in 0..n {
            let mut v = vy[i] + g * dt;
            let mut y = py[i] + v * dt;
            if y < 0.0 {
                y = -y;
                v = -v * 0.8;
            }
            py[i] = y;
            vy[i] = v;
            px[i] = px[i] + vx[i] * dt;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for i in 0..n { sum += px[i] as f64 + py[i] as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    free(px.ptr); free(py.ptr); free(vx.ptr); free(vy.ptr);
    0
}
