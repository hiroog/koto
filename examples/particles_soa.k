// Particle physics update, structure-of-arrays layout (one array per component).
fn main() -> i64 {
    let n = 1_000_000;
    let steps = 200;
    let px = alloc::<f32>(n)[0..n];
    let py = alloc::<f32>(n)[0..n];
    let vx = alloc::<f32>(n)[0..n];
    let vy = alloc::<f32>(n)[0..n];
    for i in 0.., mut x in px, mut y in py, mut v in vx {
        x = (i % 1000) as f32 * 0.01;
        y = (i % 777) as f32 * 0.1 + 1.0;
        v = ((i % 13) as f32 - 6.0) * 0.1;
    }
    let dt = 0.016f32;
    let g = -9.8f32;
    let t0 = clock();
    for s in 0..steps {
        for mut x in px, mut y in py, u in vx, mut v in vy {
            let mut new_v = v + g * dt;
            let mut new_y = y + new_v * dt;
            if new_y < 0.0 {
                new_y = -new_y;
                new_v = -new_v * 0.8;
            }
            y = new_y;
            v = new_v;
            x = x + u * dt;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for x in px, y in py { sum += x as f64 + y as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    free(px.ptr); free(py.ptr); free(vx.ptr); free(vy.ptr);
    0
}
