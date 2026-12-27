// The enemies of swarm.k: they run to the player and push each other apart. Made for tens of thousands of them.
//
// Every number of an enemy has an array of its own (SoA), and the enemies are sorted by the cell of a grid at each step, so
// that those that are close to each other are also close in memory. A cell is as large as the distance at which two enemies
// touch, so that an enemy looks at its own cell and the 8 around it. The three cells of a row are one piece of the arrays:
// it is read 8 enemies at a time.

const HALF: f32 = 100.0;                            // the arena goes from -HALF to HALF in x and z
const MAX_ENEMIES: i64 = 1 << 16;
const ENEMY_RADIUS: f32 = 0.45;
const TOUCH: f32 = ENEMY_RADIUS * 2.0;              // at most 1, the size of a cell
const GRID: i32 = 2 * 100 + 4;                      // cells in a row: the arena, and an empty border around it

struct Enemies {
    x: [f32], z: [f32],
    vx: [f32], vz: [f32],
    speed: [f32],                                   // how fast it runs
    life: [f32],
}

struct Crowd {
    count: i64,
    now: Enemies,                                   // the first `count` of each array
    other: Enemies,                                 // where the next sort writes them to
    push_x: [f32], push_z: [f32],                   // how far each one is pushed by the others
    stop: [f32],                                    // the part of it that comes from those in front, as a number below 0
    cell: [i32],                                    // the cell of each one, before they are sorted
    // The enemies of cell c are first[c]..first[c + 1]
    first: [i32],
}

// ---------------------------------------------------------------- 8 at a time
// from element k on, which need not be a multiple of 8
inline fn load(s: [f32], k: i64) -> f32x8 { (&s.ptr[k] as *f32x8)[0] }
// the arrays seen as vectors; the last one may have some enemies that are not there
inline fn vectors(s: [f32], count: i64) -> [f32x8] { (s.ptr as *f32x8)[0..(count + 7) / 8] }

// ---------------------------------------------------------------- the crowd
// (8 more than there can be: the last vector is read as a whole)
fn numbers() -> [f32] { alloc::<f32>(MAX_ENEMIES + 8)[0..MAX_ENEMIES + 8] }
fn enemies() -> Enemies {
    Enemies { x: numbers(), z: numbers(), vx: numbers(), vz: numbers(), speed: numbers(), life: numbers() }
}
fn new_crowd() -> Crowd {
    Crowd {
        count: 0, now: enemies(), other: enemies(), push_x: numbers(), push_z: numbers(), stop: numbers(),
        cell: alloc::<i32>(MAX_ENEMIES + 8)[0..MAX_ENEMIES + 8],
        first: alloc::<i32>(GRID * GRID + 1)[0..GRID * GRID + 1],
    }
}

// one more, if there is room; it is in the grid from the next step on
fn add_enemy(c: *Crowd, x: f32, z: f32, speed: f32, life: f32) {
    let k = c.count;
    if k == MAX_ENEMIES { return; }
    let e = c.now;
    e.x[k] = x;
    e.z[k] = z;
    e.vx[k] = 0.0;
    e.vz[k] = 0.0;
    e.speed[k] = speed;
    e.life[k] = life;
    c.count = k + 1;
}

inline fn cell_of(x: f32, z: f32) -> i32 { (z + HALF + 2.0) as i32 * GRID + (x + HALF + 2.0) as i32 }

// Sorts the enemies by their cell, and leaves out those without life: count how many each cell has, then put each one at its place.
fn sort_by_cell(c: *Crowd) {
    let e = c.now;
    let to = c.other;
    let cell = c.cell;
    let first = c.first;
    let n = c.count;
    for mut f in first { f = 0; }
    let to_grid = splat::<f32x8>(HALF + 2.0);
    for x in vectors(e.x, n), z in vectors(e.z, n), mut k in (cell.ptr as *i32x8)[0..(n + 7) / 8] {
        k = (z + to_grid) as i32x8 * splat::<i32x8>(GRID) + (x + to_grid) as i32x8;     // as in cell_of
    }
    let mut alive = 0i64;
    for i in 0..n {
        if e.life[i] > 0.0 {
            first[cell[i]] += 1;
            alive += 1;
        }
    }
    // from the numbers of enemies to the end of each cell; filling the cells from the back moves these to the starts
    let mut sum = 0;
    for mut f in first {
        sum += f;
        f = sum;
    }
    for back in 1..n + 1 {                          // the last one first, so that those of a cell stay in order
        let i = n - back;
        if e.life[i] > 0.0 {
            let k = first[cell[i]] - 1;
            first[cell[i]] = k;
            to.x[k] = e.x[i];
            to.z[k] = e.z[i];
            to.vx[k] = e.vx[i];
            to.vz[k] = e.vz[i];
            to.speed[k] = e.speed[i];
            to.life[k] = e.life[i];
        }
    }
    // nobody after the last one, also not for those who read the last vector as a whole
    for mut life in to.life[alive..alive + 8] { life = 0.0; }
    c.now = to;
    c.other = e;
    c.count = alive;
}

// For each enemy, the sum over all that touch it: away from the other one, as far as they overlap. In the middle of a crowd
// those from all sides cancel out; so `stop` is for those alone that are in front, on the way to (to_x, to_z).
fn find_pushes(c: *Crowd, to_x: f32, to_z: f32) {
    let xs = c.now.x;
    let zs = c.now.z;
    let first = c.first;
    let touch = splat::<f32x8>(TOUCH);
    let lanes = i32x8(0, 1, 2, 3, 4, 5, 6, 7);
    for i in 0..c.count {
        let x = splat::<f32x8>(xs[i]);
        let z = splat::<f32x8>(zs[i]);
        let cell = cell_of(xs[i], zs[i]);
        let way_x = to_x - xs[i];
        let way_z = to_z - zs[i];
        let near = 1.0 / sqrt(max(way_x * way_x + way_z * way_z, 0.01));
        let ux = splat::<f32x8>(way_x * near);
        let uz = splat::<f32x8>(way_z * near);
        let zero = splat::<f32x8>(0.0);
        let mut px = zero;
        let mut pz = zero;
        let mut stop = zero;
        for row in [cell - GRID, cell, cell + GRID] {
            let end = first[row + 2] as i64;
            let mut k = first[row - 1] as i64;
            while k < end {
                let dx = x - load(xs, k);
                let dz = z - load(zs, k);
                let d2 = dx * dx + dz * dz;
                // not itself, and nothing after the end of the row
                let touches = (d2 < touch * touch) & (d2 > 0.0) & (lanes < splat::<i32x8>((end - k) as i32));
                let w = select(touches, touch / sqrt(d2) - 1.0, zero);
                let ax = dx * w;
                let az = dz * w;
                px += ax;
                pz += az;
                stop += min(ax * ux + az * uz, zero);
                k += 8;
            }
        }
        c.push_x[i] = hsum(px);
        c.push_z[i] = hsum(pz);
        c.stop[i] = hsum(stop);
    }
}

// one step of time: everyone runs to (to_x, to_z), but not closer to it than `keep_off`
fn move_crowd(c: *Crowd, to_x: f32, to_z: f32, keep_off: f32, dt: f32) {
    sort_by_cell(c);
    find_pushes(c, to_x, to_z);
    let e = c.now;
    let n = c.count;
    let d = splat::<f32x8>(dt);
    let blend = splat::<f32x8>(min(dt * 5.0, 1.0));     // how fast they turn
    let edge = splat::<f32x8>(HALF - ENEMY_RADIUS);
    let to_x8 = splat::<f32x8>(to_x);
    let to_z8 = splat::<f32x8>(to_z);
    for mut e_x in vectors(e.x, n), mut e_z in vectors(e.z, n), mut e_vx in vectors(e.vx, n), mut e_vz in vectors(e.vz, n),
        speed in vectors(e.speed, n), px in vectors(c.push_x, n), pz in vectors(c.push_z, n), stop in vectors(c.stop, n) {
        let dx = to_x8 - e_x;
        let dz = to_z8 - e_z;
        let near = 1.0 / sqrt(max(dx * dx + dz * dz, splat::<f32x8>(0.01)));
        // slower with others in front: if all went on running, those in the middle would be pressed together
        let free = max(stop * 4.0 + 1.0, splat::<f32x8>(0.0));
        let s = speed * near * free;
        let vx = e_vx + (dx * s - e_vx) * blend;
        let vz = e_vz + (dz * s - e_vz) * blend;
        // Exactly 0 for those that stand: halved again and again, a number gets so small (below 1e-38) that the CPU needs many
        // times as long for it.
        let moves = vx * vx + vz * vz > 0.000001;
        e_vx = select(moves, vx, splat::<f32x8>(0.0));
        e_vz = select(moves, vz, splat::<f32x8>(0.0));
        // each of two goes a part of the way that is missing between them; the rest comes with the next steps
        let x = e_x + vx * d + px * 0.25;
        let z = e_z + vz * d + pz * 0.25;
        let off_x = x - to_x8;
        let off_z = z - to_z8;
        let off = sqrt(max(off_x * off_x + off_z * off_z, splat::<f32x8>(0.0001)));
        let out = max(splat::<f32x8>(keep_off) / off - 1.0, splat::<f32x8>(0.0));
        e_x = max(min(x + off_x * out, edge), -edge);
        e_z = max(min(z + off_z * out, edge), -edge);
    }
}

// ---------------------------------------------------------------- questions about the crowd
// These are for after `move_crowd`. The cells are those from before the last move, which is much shorter than a cell.

// a living enemy closer to (x, z) than `r`, which is at most 0.8
fn find_enemy(c: *Crowd, x: f32, z: f32, r: f32) -> Option<i64> {
    let e = c.now;
    let cell = cell_of(x, z);
    for row in [cell - GRID, cell, cell + GRID] {
        let end = c.first[row + 2] as i64;
        let mut k = c.first[row - 1] as i64;
        while k < end {
            let dx = load(e.x, k) - splat::<f32x8>(x);
            let dz = load(e.z, k) - splat::<f32x8>(z);
            // (it may be one after the end of the row, but it is one that is there)
            if any((dx * dx + dz * dz < splat::<f32x8>(r * r)) & (load(e.life, k) > 0.0)) {
                for i in k..k + 8 {
                    let dx = e.x[i] - x;
                    let dz = e.z[i] - z;
                    if dx * dx + dz * dz < r * r && e.life[i] > 0.0 { return Some(i); }
                }
            }
            k += 8;
        }
    }
    None
}

// how many are closer to (x, z) than `r`, which is at most 1
fn count_enemies(c: *Crowd, x: f32, z: f32, r: f32) -> i64 {
    let e = c.now;
    let cell = cell_of(x, z);
    let mut n = 0;
    for row in [cell - GRID, cell, cell + GRID] {
        for i in c.first[row - 1] as i64..c.first[row + 2] as i64 {
            let dx = e.x[i] - x;
            let dz = e.z[i] - z;
            if dx * dx + dz * dz < r * r && e.life[i] > 0.0 { n += 1; }
        }
    }
    n
}

struct Place { x: f32, z: f32 }

// where the enemy is that is closest to (x, z), of all those closer than `r`
fn closest_enemy(c: *Crowd, x: f32, z: f32, r: f32) -> Option<Place> {
    let mut best = splat::<f32x8>(r * r);           // of each of the 8 lanes
    let mut best_x = splat::<f32x8>(0.0);
    let mut best_z = best_x;
    for e_x in vectors(c.now.x, c.count), e_z in vectors(c.now.z, c.count), life in vectors(c.now.life, c.count) {
        let dx = e_x - splat::<f32x8>(x);
        let dz = e_z - splat::<f32x8>(z);
        let d2 = dx * dx + dz * dz;
        let closer = (d2 < best) & (life > 0.0);
        best = select(closer, d2, best);
        best_x = select(closer, e_x, best_x);
        best_z = select(closer, e_z, best_z);
    }
    let all: [f32x8; 3] = [best, best_x, best_z];
    let lanes = (&all[0] as *f32)[0..24];
    let mut found = 0;
    for i in 1..8 { if lanes[i] < lanes[found] { found = i; } }
    if lanes[found] < r * r { Some(Place { x: lanes[found + 8], z: lanes[found + 16] }) } else { None }
}
