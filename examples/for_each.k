// `for x in s`: the elements of a slice or an array in turn. There is no index to write, so there
// is none to get wrong, and --debug has nothing to check in the loop.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
struct Vec2 { x: f32, y: f32 }
struct Ball { at: Vec2, v: Vec2, mass: f32 }
struct Row { cells: [i32; 3] }

static primes: [i32; 6] = [2, 3, 5, 7, 11, 13];
static mut grid: [[i16; 4]; 3];
static mut rows: [Row; 2];

fn sum(s: [i32]) -> i32 {
    let mut t = 0;
    for x in s { t += x; }                          // x is another name for the element: reading it loads it
    t
}

fn fill(s: [i32], v: i32) { for mut x in s { x = v; } }     // `mut`: assigning to it stores into the slice

fn move_all(balls: [Ball], dt: f32) {
    for mut b in balls {                            // only the fields that are used are read and written
        b.v.y -= 10.0 * dt;
        b.at.x += b.v.x * dt;
        b.at.y += b.v.y * dt;
    }
}

// several side by side: they must have the same length (--debug checks that once, before the loop)
fn add(to: [i32], a: [i32], b: [i32]) { for mut t in to, x in a, y in b { t = x + y; } }

fn dot(a: [f32], b: [f32]) -> f32 {
    let mut t = 0.0;
    for x in a, y in b { t += x * y; }
    t
}

// `i in 0..` counts along; it starts anywhere and has the type of its start
fn find(s: [i32], what: i32) -> i64 {
    for x in s, i in 0.. { if x == what { return i; } }
    -1
}

fn largest(s: [i32]) -> *i32 {
    let mut best = s.ptr;
    for x in s { if x > best[0] { best = &x; } }    // the address of the element
    best
}

fn main() -> i64 {
    print(sum(primes[..]));                         //= 41
    print(sum(primes[1..4]) + sum(primes[2..2]));   //= 15
    print("{} {}", find(primes[..], 7), find(primes[..], 8));       //= 3 -1
    print(largest(primes[..])[0]);                  //= 13

    // an array needs no `[..]`
    let mut a = [5, 3, 9, 1];
    for mut x in a { x = x * 2; }
    for x in a, i in 10i32.. { print("{} {}", i, x); }
    //= 10 10
    //= 11 6
    //= 12 18
    //= 13 2
    let mut b = [0; 4];
    fill(b[..], 100);
    add(b[..], a[..], b[..]);
    print("{} {} {} {}", b[0], b[1], b[2], b[3]);   //= 110 106 118 102

    // break, continue, and a slice that changes on the way: the loop goes over the one it began with
    let mut rest = b[..];
    let mut n = 0;
    for x in rest {
        rest = rest[1..];
        if x == 106 { continue; }
        if x == 118 { break; }
        n += 1;
    }
    print("{} {}", n, rest.len);                    //= 1 1

    let balls = alloc::<Ball>(3)[0..3];
    for mut ball in balls, i in 0i32.. { ball = Ball { at: Vec2 { x: i as f32, y: 1.0 }, v: Vec2 { x: 2.0, .. }, mass: 1.0 }; }
    move_all(balls, 0.5);
    for ball in balls { print("{} {} {}", ball.at.x, ball.at.y, ball.v.y); }
    //= 1 -1.5 -5
    //= 2 -1.5 -5
    //= 3 -1.5 -5
    free(balls.ptr);

    // an element that is an array itself
    for mut row in grid, y in 0.. { for mut cell in row, x in 0.. { cell = y * 10 + x; } }
    print("{} {} {}", grid[0][3], grid[1][0], grid[2][3]);          //= 3 10 23
    for mut row in rows { for mut c in row.cells, p in primes[3..] { c += p; } }
    print("{} {}", rows[0].cells[0], rows[1].cells[2]);             //= 7 13

    // vectors, and their lanes
    let v = [f32x4(1.0, 2.0, 3.0, 4.0), splat::<f32x4>(0.5)];
    let mut total = splat::<f32x4>(0.0);
    for q in v { total += q * splat::<f32x4>(q.x); }
    print("{} {}", total.x, total.w);               //= 1.25 4.25
    let f = [1.0, 2.0, 3.0];
    print(dot(f[..], f[1..].ptr[-1..2]));           //= 14

    // an array that is written right here: it is made once, before the loop
    let names: [[u8]; 2] = ["one", "three"];        // (without a name, the strings would be `*u8`, as in any array without a type)
    for name in names, n in [1, 3] { print("{} {} {}", name, name.len, n); }
    //= one 3 1
    //= three 5 3
    let mut low = 5;
    let mut high = 7;
    for p in [&low, &high] { p[0] *= 10; }          // (`for mut x in [low, high]` is an error: it would not change them)
    print("{} {}", low, high);                      //= 50 70
    0
}
