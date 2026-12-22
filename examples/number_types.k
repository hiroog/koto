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

fn main() {
    numbers();
}
