// More structs by value: with enums, texts and empty structs in them, in loops, and as part of a larger expression. values.c
// has the other side. The exit code is 42, or the number of what is wrong.
enum Num { Double(f64), Three(f32, f32, f32) }
enum Mix { Float(f32), Int(i32) }
struct Real { v: Num }
struct Either { v: Mix }
struct Large { x: i32, r: Real }
struct Empty { }
struct Around { e: Empty, x: f64 }
struct Text { all: [u8] }
struct Point { x: i32, y: i32 }
extern fn real(k: i32, a: Real, x: f64) -> Real;
extern fn either(a: Either, x: i32) -> Either;
extern fn large(a: Large) -> Large;
extern fn around(a: Empty, x: i32, b: Around, c: Empty, y: i32) -> Around;
extern fn nothing(p: *i32) -> Empty;
extern fn rest(t: Text) -> Text;
extern fn both(p: Point) -> i64;
extern fn sum(n: i32, p: Point, x: f64, q: *Point) -> f64;
fn twice(p: Point) -> i64 { both(p) + both(Point { x: p.y, y: p.x }) }
fn main() -> i64 {
    match real(1, Real { v: Num::Three(1.5, 2.5, -1.5) }, 0.5).v { Num::Double(x) => if x != 2.25 { return 1; }, Num::Three(..) => return 2 }
    match real(2, Real { v: Num::Double(1e300) }, 0.5).v { Num::Three(x, y, z) => if x != 3.5 || y != 4.5 || z != 5.5 { return 3; }, Num::Double(_) => return 4 }
    match either(Either { v: Mix::Int(-5) }, 7).v { Mix::Float(x) => if x != 0.75 { return 5; }, Mix::Int(_) => return 6 }
    match either(Either { v: Mix::Float(2.5) }, 9).v { Mix::Int(x) => if x != 9 { return 7; }, Mix::Float(_) => return 8 }
    let l = large(Large { x: 4, r: Real { v: Num::Double(1.25) } });
    if l.x != 5 { return 9; }
    match l.r.v { Num::Double(x) => if x != 2.5 { return 10; }, Num::Three(..) => return 11 }
    let mut five: i32 = 0;
    let e = nothing(&five);
    if five != 5 || around(e, 3, Around { e: e, x: 0.5 }, Empty { }, 4).x != 34.5 { return 12; }
    let t = rest(Text { all: "koto" }).all;
    if t.len != 3 || t[0] != 'o' || t[2] != 'o' { return 13; }
    let mut all = 0;
    for i in 0..10 { all += both(Point { x: i as i32, y: 1 }) * 2 + twice(Point { x: 1, y: i as i32 }); }
    if all != 2 * (4500 + 10) + 10 * 101 + 45 * 101 { return 14; }
    let q = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }];
    if sum(2, Point { x: 10, y: 1 }, 0.5, &q[0]) + sum(1, q[1], 0.0, &q[0]) != 46.5 + 11.0 { return 15; }
    42
}
