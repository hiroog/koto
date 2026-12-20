use std::time::Instant;
#[derive(Clone, Copy, Default)]
struct Vec3 { x: f32, y: f32, z: f32 }
#[derive(Clone, Copy, Default)]
struct Body { pos: Vec3, vel: Vec3, mass: f32 }
fn step(bs: &mut [Body], dt: f32) {
    let n = bs.len();
    for i in 0..n {
        let pi = bs[i].pos;
        let (mut ax, mut ay, mut az) = (0f32, 0f32, 0f32);
        for j in 0..n {
            let pj = bs[j].pos;
            let (dx, dy, dz) = (pj.x - pi.x, pj.y - pi.y, pj.z - pi.z);
            let d2 = dx * dx + dy * dy + dz * dz + 0.01;
            let inv = 1.0 / d2.sqrt();
            let s = bs[j].mass * inv * inv * inv;
            ax += dx * s; ay += dy * s; az += dz * s;
        }
        bs[i].vel.x += ax * dt; bs[i].vel.y += ay * dt; bs[i].vel.z += az * dt;
    }
    for b in bs.iter_mut() {
        b.pos.x += b.vel.x * dt; b.pos.y += b.vel.y * dt; b.pos.z += b.vel.z * dt;
    }
}
fn main() {
    let n = std::hint::black_box(2000usize);
    let mut bs = vec![Body::default(); n];
    for i in 0..n {
        let f = i as f32;
        bs[i].pos = Vec3 { x: (i % 17) as f32 - 8.0, y: (i % 23) as f32 * 0.5, z: f * 0.001 };
        bs[i].mass = 1.0 + (i % 5) as f32 * 0.1;
    }
    let t0 = Instant::now();
    for _ in 0..10 { step(&mut bs, 0.001); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut e = 0.0f64;
    for b in &bs { let v = b.vel; e += (b.mass * (v.x * v.x + v.y * v.y + v.z * v.z)) as f64; }
    println!("{}", e);
    println!("{}", ms);
}
