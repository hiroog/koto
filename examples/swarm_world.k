// The world of swarm.k: everything that moves, and one step of time. No function of Windows and no Direct3D here, so that it
// also runs without a window.
//
// The ground is the plane of x and z; y is up only where something is drawn.

use "swarm_crowd.k";

const PLAYER_SPEED: f32 = 8.0;
const PLAYER_RADIUS: f32 = 0.45;
const PLAYER_HEALTH: f32 = 100.0;
const BULLET_SPEED: f32 = 30.0;
const BULLET_REACH: f32 = 24.0;                     // how far one flies
const BULLET_RADIUS: f32 = 0.15;
const POWER_OF_LEVEL: f32 = 0.05;                   // for each level after the first; a bullet of level 1 has 1
const BLAST_WAIT: f32 = 10.0;                       // seconds from one blast to the next
const BLAST_RADIUS: f32 = 9.0;
const MAX_SPARKS: i64 = 8192;
const FAR: f32 = 28.0;                              // as far from the player, nobody sees an enemy appear

// what the player wants: a direction, each part from -1 to 1, and whether to blast
struct Input { x: f32, z: f32, blast: bool }

struct Player {
    x: f32, z: f32,
    vx: f32, vz: f32,
    face_x: f32, face_z: f32,                       // where it looks: a vector of length 1
    health: f32,                                    // the game is over at 0
    hurt: f32,                                      // seconds since it was hurt
    reload: f32,                                    // seconds until it shoots again
    blast: f32,                                     // seconds until it can blast again
}

// left: how far it still flies; power: how much life it still takes, from one enemy or from several
struct Bullet { x: f32, z: f32, vx: f32, vz: f32, left: f32, power: f32 }

// a piece of an enemy that is no more; only to look at
struct Spark { x: f32, y: f32, z: f32, vx: f32, vy: f32, vz: f32, left: f32 }

struct World {
    time: f32,                                      // seconds since the start
    player: Player,
    crowd: Crowd,
    bullets: Vec<Bullet>,
    sparks: Vec<Spark>,
    kills: i32,
    level: i32,                                     // more bullets at a time, more often, and with more power
    late: f32,                                      // enemies that should be there by now: less than 1, after a step
    seed: u32,                                      // for `random`
}

// `enemies`: how many there are from the start
fn start(w: *World, enemies: i32) {
    if w.crowd.now.x.len == 0 { w.crowd = new_crowd(); }
    w.time = 0.0;
    w.player = Player { face_z: 1.0, health: PLAYER_HEALTH, hurt: 100.0, .. };
    w.bullets.len = 0;
    w.sparks.len = 0;
    w.kills = 0;
    w.level = 1;
    w.crowd.count = 0;
    w.late = 0.0;
    w.seed = 0x2545_F491;
    for i in 0..enemies { add_somewhere(w, FAR, HALF * 2.0); }
}

inline fn over(w: *World) -> bool { w.player.health <= 0.0 }

fn step(w: *World, input: Input, dt: f32) {
    // a slow screen gets more than one step for a frame, so that the game is the same there
    let parts = max((dt * 60.0 + 0.9) as i32, 1);
    for i in 0..parts { small_step(w, input, dt / parts as f32); }
}

fn small_step(w: *World, input: Input, dt: f32) {
    let p = &w.player;
    if !over(w) {
        w.time += dt;
        move_player(p, input, dt);
        // more and more of them, and faster and faster
        w.late += (4.0 + w.time * 0.5 + w.time * w.time * 0.01) * dt;
        while w.late >= 1.0 {
            w.late -= 1.0;
            add_somewhere(w, FAR, FAR + 12.0);
        }
    }
    move_crowd(&w.crowd, p.x, p.z, PLAYER_RADIUS + ENEMY_RADIUS, dt);
    if !over(w) {
        shoot(w, dt);
        p.blast -= dt;
        if input.blast && p.blast <= 0.0 { blast(w); }
    }
    move_bullets(w, dt);
    move_sparks(w, dt);
    p.hurt += dt;
    if !over(w) {
        // those that touch the player hurt; more than 8 at a time do not find room
        let n = min(count_enemies(&w.crowd, p.x, p.z, PLAYER_RADIUS + ENEMY_RADIUS + 0.1), 8);
        if n > 0 {
            p.health = max(p.health - n as f32 * 6.0 * dt, 0.0);
            p.hurt = 0.0;
        }
    }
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
            // later ones need up to one more bullet for every 40 seconds
            let life = 1.0 + floor(random(w) * (1.0 + w.time / 40.0));
            add_enemy(&w.crowd, x, z, 2.5 + random(w) * 2.0, life);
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

// ---------------------------------------------------------------- bullets
// how much life one bullet takes
inline fn power(w: *World) -> f32 { 1.0 + (w.level - 1) as f32 * POWER_OF_LEVEL }

// at the closest enemy, without being asked: a fan of bullets
fn shoot(w: *World, dt: f32) {
    let p = &w.player;
    p.reload -= dt;
    if p.reload > 0.0 { return; }
    let Some(at) = closest_enemy(&w.crowd, p.x, p.z, BULLET_REACH) else { return; };
    let dx = at.x - p.x;
    let dz = at.z - p.z;
    let near = 1.0 / sqrt(max(dx * dx + dz * dz, 0.0001));
    p.face_x = dx * near;
    p.face_z = dz * near;
    p.reload = max(0.30 - w.level as f32 * 0.012, 0.08);
    let n = min(1 + w.level / 2, 15);
    for k in 0..n {
        // to the side by 0.1 of the way for each one, from the middle on
        let side = (k as f32 - (n - 1) as f32 * 0.5) * 0.1;
        let vx = p.face_x + p.face_z * side;
        let vz = p.face_z - p.face_x * side;
        let speed = BULLET_SPEED / sqrt(1.0 + side * side);
        w.bullets.push(Bullet { x: p.x + p.face_x * 0.6, z: p.z + p.face_z * 0.6, vx: vx * speed, vz: vz * speed, left: BULLET_REACH, power: power(w) });
    }
}

fn move_bullets(w: *World, dt: f32) {
    let mut i = 0;
    while i < w.bullets.len {
        let b = &w.bullets[i];
        b.x += b.vx * dt;
        b.z += b.vz * dt;
        b.left -= BULLET_SPEED * dt;
        let mut gone = b.left < 0.0 || abs(b.x) > HALF || abs(b.z) > HALF;
        if !gone {
            if let Some(k) = find_enemy(&w.crowd, b.x, b.z, ENEMY_RADIUS + BULLET_RADIUS) {
                // what is left of its power after the last life of this one is for the next
                let life = w.crowd.now.life[k];
                hit(w, k, b.power, b.vx * 0.25, b.vz * 0.25);
                b.power -= life;
                gone = b.power <= 0.0;
            }
        }
        if gone {                                   // the last one takes its place
            w.bullets[i] = w.bullets[w.bullets.len - 1];
            w.bullets.len -= 1;
        } else {
            i += 1;
        }
    }
}

// takes life from enemy k, and pushes it
fn hit(w: *World, k: i64, power: f32, vx: f32, vz: f32) {
    let e = w.crowd.now;
    e.life[k] -= power;
    e.vx[k] += vx;
    e.vz[k] += vz;
    if e.life[k] > 0.0 { return; }
    w.kills += 1;
    // level n needs 12 * (n - 1) * (n - 1) of them
    if w.kills >= 12 * w.level * w.level {
        w.level += 1;
        w.player.health = min(w.player.health + 10.0, PLAYER_HEALTH);
    }
    for i in 0..5 {
        if w.sparks.len >= MAX_SPARKS { return; }
        let s = Spark {
            x: e.x[k], y: 0.4, z: e.z[k],
            vx: vx * 0.5 + (random(w) - 0.5) * 6.0, vy: 2.0 + random(w) * 4.0, vz: vz * 0.5 + (random(w) - 0.5) * 6.0,
            left: 0.4 + random(w) * 0.4,
        };
        w.sparks.push(s);
    }
}

// everyone around the player is thrown back, and most do not live on
fn blast(w: *World) {
    let p = w.player;
    w.player.blast = BLAST_WAIT;
    let e = w.crowd.now;
    let cells = BLAST_RADIUS as i32 + 1;
    let middle = cell_of(p.x, p.z);
    for row in -cells..cells + 1 {
        // (there are cells only up to the border, which has nobody)
        let y = middle / GRID + row;
        if y < 0 || y >= GRID { continue; }
        let x = middle % GRID;
        let from = w.crowd.first[y * GRID + max(x - cells, 0)] as i64;
        let to = w.crowd.first[y * GRID + min(x + cells + 1, GRID)] as i64;
        for k in from..to {
            let dx = e.x[k] - p.x;
            let dz = e.z[k] - p.z;
            let d = sqrt(dx * dx + dz * dz);
            if d < BLAST_RADIUS && e.life[k] > 0.0 {
                let push = 14.0 * (1.2 - d / BLAST_RADIUS) / max(d, 0.1);
                hit(w, k, 2.0 + power(w), dx * push, dz * push);
            }
        }
    }
}

fn move_sparks(w: *World, dt: f32) {
    let mut i = 0;
    while i < w.sparks.len {
        let s = &w.sparks[i];
        s.x += s.vx * dt;
        s.y += s.vy * dt;
        s.z += s.vz * dt;
        s.vy -= 14.0 * dt;
        if s.y < 0.08 {
            s.y = 0.08;
            s.vy = -s.vy * 0.4;
        }
        s.left -= dt;
        if s.left < 0.0 {
            w.sparks[i] = w.sparks[w.sparks.len - 1];
            w.sparks.len -= 1;
        } else {
            i += 1;
        }
    }
}

// ---------------------------------------------------------------- a player that needs nobody
struct Way { x: f32, z: f32 }
static ways: [Way; 8] = [
    Way { x: 1.0, z: 0.0 }, Way { x: 0.7, z: 0.7 }, Way { x: 0.0, z: 1.0 }, Way { x: -0.7, z: 0.7 },
    Way { x: -1.0, z: 0.0 }, Way { x: -0.7, z: -0.7 }, Way { x: 0.0, z: -1.0 }, Way { x: 0.7, z: -0.7 },
];

// goes where the fewest enemies are, and blasts when there is no way out
fn play_alone(w: *World) -> Input {
    let p = w.player;
    let mut best = ways[0];
    let mut fewest = 1000000.0f32;
    for way in ways {
        let mut n = 0.0f32;
        for far in 1..7 {
            let x = p.x + way.x * far as f32 * 1.8;
            let z = p.z + way.z * far as f32 * 1.8;
            n += if abs(x) > HALF - 1.0 || abs(z) > HALF - 1.0 {
                20.0 / far as f32
            } else {
                count_enemies(&w.crowd, x, z, 1.0) as f32 / far as f32
            };
        }
        // rather on than back, and rather to the middle of the arena
        n -= (way.x * p.vx + way.z * p.vz) * 0.04 - (way.x * p.x + way.z * p.z) * 0.004;
        if n < fewest {
            fewest = n;
            best = way;
        }
    }
    Input { x: best.x, z: best.z, blast: p.hurt < 0.1 }
}
