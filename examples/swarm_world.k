// The world of swarm.k: everything that moves, and one step of time. No function of Windows and no Direct3D here, so that it
// also runs without a window.
//
// The ground is the plane of x and z; y is up only where something is drawn.

use "swarm_crowd.k";

const PLAYER_SPEED: f32 = 8.0;
const PLAYER_RADIUS: f32 = 0.45;
const FAR: f32 = 28.0;                              // as far from the player, nobody sees an enemy appear

// what the player wants: a direction, each part from -1 to 1
struct Input { x: f32, z: f32 }

struct Player {
    x: f32, z: f32,
    vx: f32, vz: f32,
    face_x: f32, face_z: f32,                       // where it looks: a vector of length 1
}

struct World {
    time: f32,                                      // seconds since the start
    player: Player,
    crowd: Crowd,
    late: f32,                                      // enemies that should be there by now: less than 1, after a step
    seed: u32,                                      // for `random`
}

// `enemies`: how many there are from the start
fn start(w: *World, enemies: i32) {
    if w.crowd.now.x.len == 0 { w.crowd = new_crowd(); }
    w.time = 0.0;
    w.player = Player { face_z: 1.0, .. };
    w.crowd.count = 0;
    w.late = 0.0;
    w.seed = 0x2545_F491;
    for i in 0..enemies { add_somewhere(w, FAR, HALF * 2.0); }
}

fn step(w: *World, input: Input, dt: f32) {
    w.time += dt;
    move_player(&w.player, input, dt);
    // more and more of them
    w.late += (4.0 + w.time * 0.5) * dt;
    while w.late >= 1.0 {
        w.late -= 1.0;
        add_somewhere(w, FAR, FAR + 12.0);
    }
    move_crowd(&w.crowd, w.player.x, w.player.z, dt);
}

// from 0 to 1, without 1
fn random(w: *World) -> f32 {
    let mut s = w.seed;                             // xorshift
    s = s ^ (s << 13);
    s = s ^ (s >> 17);
    s = s ^ (s << 5);
    w.seed = s;
    (s >> 8) as f32 / 16777216.0
}

// an enemy in the arena, between `near` and `far` away from the player
fn add_somewhere(w: *World, near: f32, far: f32) {
    let edge = HALF - ENEMY_RADIUS;
    loop {
        let dx = (random(w) * 2.0 - 1.0) * far;
        let dz = (random(w) * 2.0 - 1.0) * far;
        let x = w.player.x + dx;
        let z = w.player.z + dz;
        let d2 = dx * dx + dz * dz;
        if d2 >= near * near && d2 <= far * far && abs(x) < edge && abs(z) < edge {
            add_enemy(&w.crowd, x, z, 2.5 + random(w) * 2.0, 1.0);
            return;
        }
    }
}

fn move_player(p: *Player, input: Input, dt: f32) {
    // not faster along the diagonal
    let long = sqrt(input.x * input.x + input.z * input.z);
    let speed = PLAYER_SPEED / max(long, 1.0);
    // most of the way to the new velocity in a tenth of a second
    let blend = min(dt * 14.0, 1.0);
    p.vx += (input.x * speed - p.vx) * blend;
    p.vz += (input.z * speed - p.vz) * blend;
    let edge = HALF - PLAYER_RADIUS;
    p.x = max(min(p.x + p.vx * dt, edge), -edge);
    p.z = max(min(p.z + p.vz * dt, edge), -edge);
    if long > 0.0 {
        p.face_x = input.x / long;
        p.face_z = input.z / long;
    }
}
