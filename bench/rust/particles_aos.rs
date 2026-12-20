use std::time::Instant;
#[derive(Clone, Copy, Default)]
struct Particle { x: f32, y: f32, vx: f32, vy: f32 }
fn main() {
    let n = std::hint::black_box(1_000_000usize);
    let mut ps = vec![Particle::default(); n];
    for i in 0..n {
        ps[i].x = (i % 1000) as f32 * 0.01;
        ps[i].y = (i % 777) as f32 * 0.1 + 1.0;
        ps[i].vx = ((i % 13) as f32 - 6.0) * 0.1;
    }
    let (dt, g) = (0.016f32, -9.8f32);
    let t0 = Instant::now();
    for _ in 0..200 {
        for i in 0..n {
            let mut p = ps[i];
            p.vy += g * dt;
            p.y += p.vy * dt;
            if p.y < 0.0 { p.y = -p.y; p.vy = -p.vy * 0.8; }
            p.x += p.vx * dt;
            ps[i] = p;
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut sum = 0.0f64;
    for i in 0..n { sum += ps[i].x as f64 + ps[i].y as f64; }
    println!("{}", sum);
    println!("{}", ms);
}
