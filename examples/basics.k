// Feature tour. Expected output is in the comments.

struct Vec2 { x: f32, y: f32 }
struct Body { pos: Vec2, vel: Vec2, mass: f32 }

fn add(a: Vec2, b: Vec2) -> Vec2 {
    Vec2 { x: a.x + b.x, y: a.y + b.y }
}

fn fib(n: i64) -> i64 {
    if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
}

fn sign(x: i32) -> i32 {
    if x < 0 {
        return -1;
    }
    if x == 0 { 0 } else { 1 }
}

fn main() -> i64 {
    print(fib(20));                       // 6765
    print(sign(-5) + sign(0) * 10);       // -1

    let v = add(Vec2 { x: 1.5, y: 2.0 }, Vec2 { x: 0.5, y: 1.0 });
    print(v.x + v.y);                     // 5

    let mut b = Body { pos: Vec2 { x: 0.0, y: 10.0 }, vel: Vec2 { x: 1.0, y: 0.0 }, mass: 2.0 };
    b.vel.y = -2.0;
    b.pos = add(b.pos, b.vel);
    print(b.pos.y);                       // 8

    // loops: while, loop/break/continue, for-range
    let mut sum = 0;
    for i in 0..10 {
        if i % 2 == 0 { continue; }
        sum += i;
    }
    print(sum);                           // 25
    let mut n = 0;
    loop {
        n += 1;
        if n >= 7 && true { break; }
    }
    while n < 100 { n *= 2; }
    print(n);                             // 112

    // explicit memory: an array of structs, laid out like C
    let bodies = alloc::<Body>(4);
    for i in 0..4 {
        bodies[i].mass = i as f32 + 1.0;
        bodies[i].pos.x = 10.0 * i as f32;
    }
    let mut total = 0.0f32;
    for i in 0..4 { total += bodies[i].mass * bodies[i].pos.x; }
    print(total);                         // 200
    free(bodies);

    let x = 7.9f64;
    print(x as i64 + (3 as f64 / 2.0) as i64);  // 8
    print(sqrt(16.0) + min(1.0, -2.0));         // 2
    42
}
