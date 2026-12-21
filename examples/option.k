// `Option<T>`: a value, or none. `let .. else`: names for what is in a pattern, or a way out.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

// Every program has  enum Option<T> { None, Some(T) }  and can write `Some(x)` and `None`.
fn position(s: [u8], c: u8) -> Option<i64> {
    for x in s, i in 0.. { if x == c { return Some(i); } }
    None
}

// all digits, or it is no number
fn number(s: [u8]) -> Option<i64> {
    if s.len == 0 { return None; }
    let mut n = 0;
    for c in s {
        match c { '0'..='9' => n = n * 10 + ((c - '0') as i64), _ => return None }
    }
    Some(n)
}

// The names in the pattern can be used after the `let`; the `else` must leave.
fn area(s: [u8]) -> Option<i64> {
    let Some(at) = position(s, 'x') else { return None; };
    let Some(w) = number(s[0..at]) else { return None; };
    let Some(h) = number(s[at + 1..s.len]) else { return None; };
    Some(w * h)
}

// An enum of one's own with types as parameters. For every list of types there is one enum.
enum Result<T, E> { Ok(T), Err(E) }
enum Fault { Empty, NoDigit(u8) }

fn digit(s: [u8]) -> Result<i32, Fault> {
    if s.len == 0 { return Result::Err(Fault::Empty); }
    match s[0] {
        '0'..='9' => Result::Ok((s[0] - '0') as i32),
        _ => Result::Err(Fault::NoDigit(s[0])),
    }
}

fn report(s: [u8]) {
    match digit(s) {
        Result::Ok(n) => print("digit {}", n),
        Result::Err(Fault::Empty) => print("nothing there"),
        Result::Err(Fault::NoDigit(c)) => print("character {} is no digit", c),
    }
}

// A list is an enum that points to itself.
enum List<T> { End, Item(T, *List<T>) }

fn before(x: i32, rest: *List<i32>) -> *List<i32> {
    let p = alloc::<List<i32>>(1);
    p[0] = List::Item(x, rest);
    p
}

struct Settings { width: Option<i32>, height: Option<i32> }
static mut last: Option<i64>;                       // zeros: None

fn or(x: Option<i32>, other: i32) -> i32 { match x { Some(n) => n, None => other } }
fn last_or(other: i64) -> i64 {
    let Some(n) = last else { return other; };
    n
}

fn main() {
    let sizes: [[u8]; 3] = ["640x480", "640x", "640"];
    for s in sizes {
        match area(s) {
            Some(n) => print("{}: {}", s, n),
            None => print("{}: no size", s),
        }
    }
    //= 640x480: 307200
    //= 640x: no size
    //= 640: no size

    report("7");                                    //= digit 7
    report("x");                                    //= character 120 is no digit
    report("");                                     //= nothing there

    // The type of `None` comes from where it is used; that of `Some(x)` also from x.
    let mut best = Some(2.5);
    best = None;
    print(match best { Some(x) => x, None => -1.0 });               //= -1
    let set = Settings { width: Some(80), .. };     // the other fields are zero: None
    print("{} {}", or(set.width, 0), or(set.height, 25));           //= 80 25
    print(last_or(-1));                             //= -1
    last = Some(9);
    print(last_or(-1));                             //= 9

    // `else` may also leave the loop, or go on with the next round
    let mut sum = 0;
    let texts: [[u8]; 3] = ["12", "-", "30"];
    for s in texts {
        let Some(mut n) = number(s) else { continue; };             // `mut`: a new variable, as in `let mut n`
        n *= 10;
        sum += n;
    }
    print(sum);                                     //= 420

    let end: List<i32> = List::End;
    let mut l = before(1, before(2, before(3, &end)));
    loop {
        let List::Item(x, rest) = l else { break; };
        print("item {}", x);
        l = rest;
    }
    //= item 1
    //= item 2
    //= item 3
    print("{} {} {}", size_of::<Option<u8>>(), size_of::<Option<i64>>(), size_of::<Option<[u8]>>());        //= 2 16 24
}
