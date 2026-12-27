// The game of swarm.k without a window (it runs on Linux too).
//
//   koto examples\swarm_bench.k                       plays a part of a game alone, and compares what the grid says about the
//                                                     crowd with loops over all enemies
//   koto examples\swarm_bench.k -- time               how long one step of time takes, for crowds of different sizes

use "swarm_world.k";
use "swarm_crowd.k";
use "sort.k";

const DT: f32 = 1.0 / 60.0;

static mut world: World;

struct Checked { touches: i64, found: i64, wrong: i64 }

// the crowd as it is now, against loops over all enemies
fn compare(c: *Crowd, p: Player, sum: *Checked) {
    // sorting and pushing again, now without moving after it
    sort_by_cell(c);
    find_pushes(c, p.x, p.z);
    let e = c.now;
    for i in 0..c.count {
        let mut px = 0.0f32;
        let mut pz = 0.0f32;
        for x in e.x[..c.count], z in e.z[..c.count] {
            let dx = e.x[i] - x;
            let dz = e.z[i] - z;
            let d2 = dx * dx + dz * dz;
            if d2 < TOUCH * TOUCH && d2 > 0.0 {
                px += dx * (TOUCH / sqrt(d2) - 1.0);
                pz += dz * (TOUCH / sqrt(d2) - 1.0);
                sum.touches += 1;
            }
        }
        // the grid adds them in another order
        if abs(px - c.push_x[i]) > 0.00001 || abs(pz - c.push_z[i]) > 0.00001 { sum.wrong += 1; }
    }
    for q in 0..100 {
        let x = p.x + (random(&world) - 0.5) * 30.0;
        let z = p.z + (random(&world) - 0.5) * 30.0;
        if abs(x) > HALF || abs(z) > HALF { continue; }
        let mut near = 0;
        let mut best = 24.0f32 * 24.0;
        for e_x in e.x[..c.count], e_z in e.z[..c.count] {
            let dx = e_x - x;
            let dz = e_z - z;
            let d2 = dx * dx + dz * dz;
            if d2 < 0.6 * 0.6 { near += 1; }
            best = min(best, d2);
        }
        if count_enemies(c, x, z, 0.6) != near { sum.wrong += 1; }
        match find_enemy(c, x, z, 0.6) {
            Some(k) => {
                let dx = e.x[k] - x;
                let dz = e.z[k] - z;
                if dx * dx + dz * dz >= 0.6 * 0.6 { sum.wrong += 1; }
                sum.found += 1;
            }
            None => if near > 0 { sum.wrong += 1; },
        }
        if let Some(at) = closest_enemy(c, x, z, 24.0) {
            if (at.x - x) * (at.x - x) + (at.z - z) * (at.z - z) != best { sum.wrong += 1; }
        } else if best < 24.0 * 24.0 {
            sum.wrong += 1;
        }
    }
}

fn play() {
    let w = &world;
    start(w, 1500);
    let mut sum = Checked { .. };
    for s in 1..1201 {
        step(w, play_alone(w), DT);
        if s % 100 == 0 { compare(&w.crowd, w.player, &sum); }
    }
    print("{} enemies, {} kills, level {}, health {:.1}", w.crowd.count, w.kills, w.level, w.player.health);      //= 1400 enemies, 306 kills, level 6, health 95.1
    print("{} touches, {} found, {} wrong", sum.touches, sum.found, sum.wrong);                                    //= 9018 touches, 201 found, 0 wrong
}

// Microseconds for sorting, for the pushes, and for a whole step of the crowd (both, and the move): each the median of 101 steps: when the enemies are on their way (after 1 second), and when
// they stand as close as they can around the player (after 40).
fn time() {
    print("enemies        sort   push   step");
    for n in [1000, 5000, 10000, 20000, 40000, 65536] {
        for steps in [60, 2400] {
            start(&world, n);
            let c = &world.crowd;
            for s in 0..steps { move_crowd(c, 0.0, 0.0, 0.9, DT); }
            let mut sorts = [0.0f64; 101];
            let mut pushes = sorts;
            let mut all = sorts;
            for k in 0..101 {
                let t0 = clock();
                sort_by_cell(c);
                let t1 = clock();
                find_pushes(c, 0.0, 0.0);
                let t2 = clock();
                move_crowd(c, 0.0, 0.0, 0.9, DT);
                let t3 = clock();
                sorts[k] = t1 - t0;
                pushes[k] = t2 - t1;
                all[k] = t3 - t2;
            }
            print("{:5} {} {:6.0} {:6.0} {:6.0}", n, if steps == 60 { "far  " } else { "close" },
                  median(sorts[..]), median(pushes[..]), median(all[..]));
        }
    }
}

fn median(v: [f64]) -> f64 {
    sort(v, less);
    v[v.len / 2] * 1000000.0
}

fn main() {
    let given = args();
    if given.len > 0 && given[0] == "time" { time(); } else { play(); }
}
