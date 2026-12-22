// The type of a number that is written without one comes from how the variable is used later.
struct Point { x: i32, y: f32 }

fn sum(s: [i32]) -> i32 {
    let mut t = 0;                      // `i32`: the elements are added to it, and it is returned
    for x in s { t += x; }
    t
}

fn mean(s: [f32]) -> f32 {
    let mut t = 0.0;
    let mut n = 0.0;
    for x in s { t = t + x; n += 1.0f32; }
    t / n
}

fn count_above(s: [i32]) -> i32 {
    let mut n = 0;
    let limit = 5;                      // from the comparison
    for x in s { if x > limit { n += 1; } }
    return n;
}

fn chain() -> i32 {
    let a = 1;                          // all three have one type: that of the result
    let mut b = a + 1;
    let c = if a < 3 { b } else { 0 };
    b += c;
    b
}

fn pick(first: bool, x: u16) -> u16 {
    let mut n = 7;
    n = if first { 5 } else { x };
    let m = max(n, x);
    m
}

fn arms(k: i64, x: i32) -> i32 {
    let z = 9;
    match k { 0 => z, 1 => x, _ => z + 1 }
}

inline fn twice(x: i32) -> i32 { let mut r = 0; r += x; r * 2 }

fn numbers() {
    let a = [1i32, 6, 9];
    print("{} {} {}", sum(a[..]), count_above(a[..]), chain());  //= 16 2 4
    print("{}", mean([1.0f32, 2.0][..]));                        //= 1.5
    print("{} {}", pick(true, 3), pick(false, 300));             //= 5 300
    print("{} {} {}", arms(0, 4), arms(1, 4), arms(2, 4));       //= 9 4 10
    let n = 3;
    let p = Point { x: n, y: 1.0 };
    print("{} {}", twice(n), p.x);                               //= 6 3
    let big = 3000000000;               // nothing needs a type: `i64`, as `print` and an index take any
    let last = 2;
    print("{} {}", big, a[last]);                                //= 3000000000 9
}

fn add(p: *i32, x: i32) { p[0] += x; }
fn first(s: [u8]) -> u8 { s[0] }
fn whole(a: [i32; 2]) -> i32 { a[0] * a[1] }

struct Cell { x: i32, y: u8 }

// in an array it is the type of the elements; in a `for` over numbers, that of the number
fn arrays() {
    let mut a = [0; 3];                         // `[i32; 3]`: `add` takes a `*i32`
    let mut n = 0;
    for i in 0..3 { add(&a[i], 5); add(&n, i); }    // `i` is an `i32` as well
    print("{} {}", sum(a[..]), n);              //= 15 3
    let bytes = [7, 8];                         // `[u8; 2]`
    let part = bytes[1..];
    print("{} {}", first(bytes[..]), first(part));  //= 7 8
    let mut grid = [[1, 2], [3, 4]];
    let two = 2i32;
    grid[1][0] = two;                           // one element decides for all
    print("{} {}", whole(grid[0]), whole(grid[1])); //= 2 8
    let mut cells = [Cell { x: 0, y: 0 }; 7];
    for i in 0..7 { cells[i].x = i % 5; }
    for mut c in cells, i in 0.., k in 3.. { c.y = i; c.x += k; }
    print("{} {}", cells[6].x, cells[6].y);     //= 10 6
    let mut t = 0;
    for x in [10, 20, 30], y in a { t += x * y; }
    print("{}", t);                             //= 300
    let from = 1;
    for i in from..two { print("{}", whole([from, i])); }   //= 1
}

fn larger<T>(a: T, b: T) -> T { if a > b { a } else { b } }
fn total<T>(s: [T], from: T) -> T { let mut t = from; for x in s { t += x; } t }
struct Pair<T> { a: T, b: T }

// `T` comes from the arguments that have a type, or from the result that is needed
fn with_types() {
    let n = 4;
    let x = 3i32;
    print("{}", sum([larger(n, x), 1][..]));    //= 5
    let m = 6;
    let r: u16 = larger(m, 5);
    print("{} {}", r, total([1.5f32, 2.0][..], 0.0));   //= 6 3.5
    let k = 8;
    let own = larger(k, 7);                     // the result of a call has a type: `k` is an `i64` so far,
    print("{} {}", own, twice(k));              //= 8 16
    let q = Pair { a: k, b: x };                // but here and in `twice` it has to be an `i32`
    print("{}", q.a * q.b);                     //= 24
}

struct Two<A, B> { a: A, b: B }
fn show(x: Option<i32>) { if let Some(n) = x { print("{}", n); } else { print("none"); } }
fn both(t: Two<u8, f32>) { print("{} {}", t.a, t.b); }
fn nested(x: Option<Two<i16, Option<i32>>>) { if let Some(t) = x { print("{}", t.a); show(t.b); } }
fn or<T>(x: Option<T>, other: T) -> T { if let Some(n) = x { n } else { other } }

fn last(s: [i32]) -> Option<i32> {
    let mut found = Some(-1);                   // `Option<i32>`, from `Some(x)` and from the result
    for x in s { found = Some(x); }
    found
}

// The numbers in the types of a value, each with a type of its own.
fn inside() {
    let x = 3i32;
    show(last([4i32, 5][..]));                  //= 5
    let one = Some(1);
    show(one);                                  //= 1
    let two = Two { a: 200, b: 1.5 };
    both(two);                                  //= 200 1.5
    let n = 8;
    let some = Some(n);                         // `n` is an `i32`, too
    show(some);                                 //= 8
    let deep = Some(Two { a: 300, b: Some(7) });
    nested(deep);                               //= 300
                                                //= 7
    let list = [Some(6), None];
    for e in list { show(e); }                  //= 6
                                                //= none
    let maybe = if n > 9 { Some(0) } else { None };
    print("{}", or(maybe, x));                  //= 3
    let mut swap = Some(2);
    swap = if n > 7 { Some(x) } else { swap };
    show(swap);                                 //= 3
}

fn twice_of(x: i32) -> i32 { x * 2 }
fn small(x: u8) { print("{}", x); }
enum Shape<T> { Dot, Box { w: T, h: T }, Named(T, [u8]) }

fn double(first: bool) -> Option<i64> {
    let a = Some(4);
    let n = a?;                                 // `a?` gives the number in `a`
    if first { print("{}", twice_of(n)); }
    Some(5)
}

// What is taken out of a value decides, too.
fn taken_out() {
    let mut t = Two { a: 1, b: 2 };
    small(t.a);                                 //= 1
    t.b += 3i32;                                // `Two<u8, i32>`
    print("{}", twice_of(t.b));                 //= 10
    let some = Some(6);
    if let Some(n) = some { print("{}", twice_of(n)); }     //= 12
    let Some(n) = some else { return; };
    small(match some { Some(m) => 1, None => 0 });          //= 1
    print("{}", n);                             //= 6
    double(true);                               //= 8
    let box = Shape::Box { w: 3, h: 4 };
    match box { Shape::Box { w, h } => small(w * h), Shape::Named(x, name) => print(name), Shape::Dot => {} }   //= 12
    let mut best = Some(0);
    for i in 0..4 { if let Some(mut b) = best { b += i; } }
    let sum = match best { Some(b) => b, None => 0 };       // of the type in `best`
    print("{}", twice_of(sum));                 //= 12
    let deep = Some(Two { a: Some(9), b: 1 });
    if let Some(two) = deep { if let Some(x) = two.a { small(x); } }  //= 9
}

fn main() {
    numbers();
    arrays();
    with_types();
    inside();
    taken_out();
}
