use std::time::Instant;
fn main() {
    let n = std::hint::black_box(1_000_000usize);
    let (mut px, mut py, mut vx, mut vy) = (vec![0f32; n], vec![0f32; n], vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        px[i] = (i % 1000) as f32 * 0.01;
        py[i] = (i % 777) as f32 * 0.1 + 1.0;
        vx[i] = ((i % 13) as f32 - 6.0) * 0.1;
    }
    let (dt, g) = (0.016f32, -9.8f32);
    let t0 = Instant::now();
    for _ in 0..200 {
        for i in 0..n {
            let mut v = vy[i] + g * dt;
            let mut y = py[i] + v * dt;
            if y < 0.0 { y = -y; v = -v * 0.8; }
            py[i] = y; vy[i] = v;
            px[i] = px[i] + vx[i] * dt;
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut sum = 0.0f64;
    for i in 0..n { sum += px[i] as f64 + py[i] as f64; }
    println!("{}", sum);
    println!("{}", ms);
}
