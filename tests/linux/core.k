// The language without the runtime, on Linux. The exit code is 42, or the number of what is wrong.
use "shapes.k" as shapes;
extern fn putchar(c: i32) -> i32;
extern fn cos(x: f64) -> f64;

struct Two<T> { a: T, b: T }
fn larger<T>(x: Two<T>) -> T { if x.a > x.b { x.a } else { x.b } }
fn on(x: i64, f: fn(i64) -> i64) -> i64 { f(x) }
fn triple(x: i64) -> i64 { x * 3 }
inline fn square(x: i64) -> i64 { x * x }

const SIZE: i64 = 4 * 8;
static TABLE: [i32; 4] = [2, 3, 5, 7];
static mut calls: i64 = 0;

fn put(text: [u8]) { for c in text { putchar(c as i32); } }
fn counted() { defer calls += 1; calls += 10; }
fn digit(c: u8) -> Option<i64> { match c { '0'..='9' => Some((c - '0') as i64), _ => None } }
fn number(text: [u8]) -> Result<i64, i64> {
    let mut n = 0;
    for c in text, i in 0.. { let Some(d) = digit(c) else { return Err(i); }; n = n * 10 + d; }
    Ok(n)
}
fn sum(a: [u8], b: [u8]) -> Result<i64, i64> { Ok(number(a)? + number(b)?) }

fn main() -> i64 {
    put("koto\n");
    if larger(Two { a: 3, b: 9 }) != 9 || larger(Two { a: 2.5, b: 1.0 }) != 2.5 { return 1; }
    if on(5, triple) != 15 || square(7) != 49 || SIZE != 32 { return 2; }
    let mut all = 0;
    for x in TABLE { all += x; }
    if all != 17 { return 3; }
    counted();
    if calls != 11 { return 4; }
    match sum("120", "3") { Ok(n) => if n != 123 { return 5; }, Err(_) => return 6 }
    match sum("120", "3x") { Ok(_) => return 7, Err(at) => if at != 1 { return 8; } }
    if shapes::area(shapes::Shape::Rect { w: 2.0, h: 3.0 }) != 6.0 || shapes::area(shapes::Shape::Circle(2.0)) != 12.0 { return 9; }
    let zero = 0.0;
    if cos(zero) != 1.0 { return 10; }
    let v = f32x4(1.0, 2.0, 3.0, 4.0);
    if hsum(select(v > 2.0, v, splat(0.0))) != 7.0 { return 11; }
    42
}
