// The world of swarm.k: everything that moves, and one step of time. No function of Windows and no Direct3D here, so that it
// also runs without a window.
//
// The ground is the plane of x and z; y is up only where something is drawn.

const HALF: f32 = 60.0;                             // the arena goes from -HALF to HALF in x and z
const PLAYER_SPEED: f32 = 8.0;
const PLAYER_RADIUS: f32 = 0.45;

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
}

fn start(w: *World) {
    w.time = 0.0;
    w.player = Player { face_z: 1.0, .. };
}

fn step(w: *World, input: Input, dt: f32) {
    w.time += dt;
    move_player(&w.player, input, dt);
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
