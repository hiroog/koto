// Calls between koto and C on Linux; calls.c has the other side. The exit code is 42, or the number of what is wrong.
enum Color: u8 { Red = 1, Blue = 250 }
struct Pair { a: i32, b: f64 }
struct Wide { a: [i64; 20], b: [f32; 20] }
extern fn many(a: i8, b: u8, c: i16, d: u16, e: i32, f: u32, g: i64, h: i8, i: u16, x: f32, y: f64, j: i32) -> i64;
extern fn floats(a: f32, b: f64, c: f32, d: f64, e: f32, f: f64, g: f32, h: f64, i: f32, j: f64) -> f64;
extern fn neg8(x: i32) -> i8;
extern fn big8(x: i32) -> u8;
extern fn half(x: f32) -> f32;
extern fn is_odd(x: i32) -> bool;
extern fn color(c: Color) -> Color;
extern fn fill(p: *Pair, n: i32);
extern fn call_back(f: fn(i8, u8, i16, i32, i64, u32, i32, i8, f32, f64) -> i16) -> i32;
extern fn get_adder() -> fn(i32, i32) -> i32;
extern fn back(a: i8, b: u8, c: i16, d: i32, e: i64, f: u32, g: i32, h: i8, x: f32, y: f64) -> i16 {
    let w = wide(3);
    if a == -1 && b == 255 && c == -300 && d == -5 && e == -6 && f == 4000000000 && g == -7 && h == -8 && x == 1.5 && y == 2.5 && w.a[19] == 22 && w.b[19] == 19.5 { -1234 } else { 1 }
}
fn wide(x: i64) -> Wide { let mut w = Wide { a: [0; 20], b: [0.0; 20] }; for i in 0..20 { w.a[i] = x + i; w.b[i] = i as f32 + 0.5; } w }
fn deep(n: i64) -> i64 { let mut a: [i64; 3000] = [0; 3000]; for i in 0..3000 { a[i] = n + i; } if n == 0 { a[2999] } else { deep(n - 1) + a[n] - a[0] } }
fn main() -> i64 {
    if many(-1, 200, -300, 60000, -5, 4000000000, -7, -8, 65535, 1.5, -2.5, -9) != 1 { return 1; }
    if floats(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0) != 385.0 { return 2; }
    if neg8(200) != -56 || big8(456) != 200 { return 3; }
    if neg8(200) as i64 + 56 != 0 || big8(456) as i64 != 200 { return 4; }
    if half(3.0) != 1.5 { return 5; }
    if !is_odd(3) || is_odd(4) { return 6; }
    if color(Color::Red) != Color::Blue { return 7; }
    let mut p = [Pair { a: 0, b: 0.0 }; 3];
    fill(&p[0], 3);
    if p[2].a != 2 || p[2].b != 2.5 { return 8; }
    if call_back(back) != -1234 { return 9; }
    let add = get_adder();
    if add(-3, 5) != 2 { return 10; }
    if deep(50) != 2999 + 1275 { return 11; }
    if floor(-1.5) != -2.0 || sqrt(9.0) != 3.0 { return 12; }
    let v = f32x8(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0);
    if hsum(v * 2.0) != 72.0 { return 13; }
    42
}
