// inline fn tour. Expected output in comments.
struct Vec2 { x: f32, y: f32 }

inline fn add(a: Vec2, b: Vec2) -> Vec2 { Vec2 { x: a.x + b.x, y: a.y + b.y } }
inline fn len2(a: Vec2) -> f32 { a.x * a.x + a.y * a.y }
inline fn clamp01(x: f32) -> f32 {          // early returns become jumps to a join block
    if x < 0.0 { return 0.0; }
    if x > 1.0 { return 1.0; }
    x
}
inline fn sum_to(mut n: i64) -> i64 {       // loops and mutable params work as in a call
    let mut s = 0;
    while n > 0 { s += n; n -= 1; }
    s
}
inline fn twice(a: Vec2) -> Vec2 { add(a, a) }   // inline inside inline
inline fn say(x: i64) { print(x); }               // returns ()
fn not_inline(x: i64) -> i64 { x * 3 }

fn main() -> i64 {
    let n = 5;                       // caller's `n` is not visible inside sum_to
    print(sum_to(4));                // 10
    print(n);                        // 5
    print(clamp01(-2.0) + clamp01(0.25) + clamp01(9.0));   // 1.25
    let v = twice(Vec2 { x: 1.0, y: 2.0 });
    print(len2(v));                  // 20
    say(not_inline(7));              // 21
    let mut acc = 0;
    for i in 0..4 {
        if i == 2 { continue; }      // continue belongs to the caller's loop
        acc += sum_to(i);
    }
    print(acc);                      // 0 + 1 + 6 = 7
    0
}
