// Same update as particles_soa.k, but array-of-structs layout (16-byte Particle).
struct Particle { x: f32, y: f32, vx: f32, vy: f32 }

fn main() -> i64 {
    let n = 1_000_000;
    let steps = 200;
    let ps = alloc::<Particle>(n)[0..n];
    for mut p in ps, i in 0.. {
        p.x = (i % 1000) as f32 * 0.01;
        p.y = (i % 777) as f32 * 0.1 + 1.0;
        p.vx = ((i % 13) as f32 - 6.0) * 0.1;
    }
    let dt = 0.016f32;
    let g = -9.8f32;
    let t0 = clock();
    for s in 0..steps {
        for mut slot in ps {
            let mut p = slot;           // one 16-byte struct load into 4 registers
            p.vy += g * dt;
            p.y += p.vy * dt;
            if p.y < 0.0 {
                p.y = -p.y;
                p.vy = -p.vy * 0.8;
            }
            p.x += p.vx * dt;
            slot = p;
        }
    }
    let t1 = clock();
    let mut sum = 0.0;
    for p in ps { sum += p.x as f64 + p.y as f64; }
    print(sum);
    print((t1 - t0) * 1000.0);
    free(ps.ptr);
    0
}
