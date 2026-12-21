// O(N^2) gravity, N = 2000 bodies, 10 steps (40M pair interactions).
struct Vec3 { x: f32, y: f32, z: f32 }
struct Body { pos: Vec3, vel: Vec3, mass: f32 }

fn step(bs: [Body], dt: f32) {
    for i in 0..bs.len {
        let pi = bs[i].pos;
        let mut ax = 0.0f32;
        let mut ay = 0.0f32;
        let mut az = 0.0f32;
        for j in 0..bs.len {
            let pj = bs[j].pos;
            let dx = pj.x - pi.x;
            let dy = pj.y - pi.y;
            let dz = pj.z - pi.z;
            let d2 = dx * dx + dy * dy + dz * dz + 0.01;
            let inv = 1.0 / sqrt(d2);
            let s = bs[j].mass * inv * inv * inv;
            ax += dx * s;
            ay += dy * s;
            az += dz * s;
        }
        bs[i].vel.x += ax * dt;
        bs[i].vel.y += ay * dt;
        bs[i].vel.z += az * dt;
    }
    for i in 0..bs.len {
        bs[i].pos.x += bs[i].vel.x * dt;
        bs[i].pos.y += bs[i].vel.y * dt;
        bs[i].pos.z += bs[i].vel.z * dt;
    }
}

fn main() -> i64 {
    let n = 2000;
    let bs = alloc::<Body>(n)[0..n];
    for i in 0..n {
        let f = i as f32;
        bs[i].pos = Vec3 { x: (i % 17) as f32 - 8.0, y: (i % 23) as f32 * 0.5, z: f * 0.001 };
        bs[i].mass = 1.0 + (i % 5) as f32 * 0.1;
    }
    let t0 = clock();
    for s in 0..10 { step(bs, 0.001); }
    let t1 = clock();
    let mut e = 0.0;
    for i in 0..n {
        let v = bs[i].vel;
        e += (bs[i].mass * (v.x * v.x + v.y * v.y + v.z * v.z)) as f64;
    }
    print(e);
    print((t1 - t0) * 1000.0);
    free(bs.ptr);
    0
}
