// `Option<T>`: a value, or none. `Result<T, E>`: a value, or an error. `?` hands a failure on to the caller.
// `let .. else`, `if let`, `while let`: names for what is in one pattern, and what to do for all others.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

// Every program has  enum Option<T> { None, Some(T) }  and  enum Result<T, E> { Ok(T), Err(E) }
// and can write `Some(x)`, `None`, `Ok(x)` and `Err(e)`.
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

// `x?` is the value in `x`; if there is none, the function returns `None`.
fn area(s: [u8]) -> Option<i64> {
    let at = position(s, 'x')?;
    Some(number(s[0..at])? * number(s[at + 1..s.len])?)
}

// The same with the reason for a failure: `?` returns the `Err` as it is.
enum Fault { Empty, NoDigit(u8) }

fn digit(c: u8) -> Result<i64, Fault> {
    match c { '0'..='9' => Ok((c - '0') as i64), _ => Err(Fault::NoDigit(c)) }
}

fn digits(s: [u8]) -> Result<i64, Fault> {
    if s.len == 0 { return Err(Fault::Empty); }
    let mut sum = 0;
    for c in s { sum += digit(c)?; }
    Ok(sum)
}

fn report(s: [u8]) {
    match digits(s) {
        Ok(n) => print("the sum of the digits is {}", n),
        Err(Fault::Empty) => print("nothing there"),
        Err(Fault::NoDigit(c)) => print("character {} is no digit", c),
    }
}

// Only success or an error: `()` stands for no value.
fn check(all: [[u8]]) -> Result<(), Fault> {
    for s in all { digits(s)?; }
    Ok(())
}

// `-> !`: a function that does not return. It can end an `else` or an arm.
extern fn exit(code: i32) -> !;
fn stop(why: Format) -> ! { print("stopped: {}", why); exit(0) }

// An enum of one's own with types as parameters. For every list of types there is one enum.
// A list is an enum that points to itself.
enum List<T> { End, Item(T, *List<T>) }

// Functions and structs can have such parameters too. A function is made for every type that it is used with.
fn new<T>(x: T) -> *T {
    let p = alloc::<T>(1);
    p[0] = x;
    p
}

fn before<T>(x: T, rest: *List<T>) -> *List<T> { new(List::Item(x, rest)) }

struct Pair<A, B> { a: A, b: B }

struct Settings { width: Option<i32>, height: Option<i32> }
static mut last: Option<i64>;                       // zeros: None

fn or<T>(x: Option<T>, other: T) -> T { if let Some(n) = x { n } else { other } }
// The names in the pattern can be used after the `let`; the `else` must leave.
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

    report("127");                                  //= the sum of the digits is 10
    report("x");                                    //= character 120 is no digit
    report("");                                     //= nothing there
    if let Ok(()) = check(sizes[..]) { print("only digits"); } else { print("not only digits"); }           //= not only digits
    let _ = check(sizes[..]);                       // without `let _ =` this is an error: nothing looks at the `Result`

    // The type of `None` comes from where it is used; that of `Some(x)` also from x.
    let mut best = Some(2.5);
    best = None;
    print(match best { Some(x) => x, None => -1.0 });               //= -1
    let usual = Some(80);                           // an `Option<i32>`: that is what a `Settings` needs
    let set = Settings { width: usual, .. };        // the other fields are zero: None
    print("{} {}", or(set.width, 0), or(set.height, 25));           //= 80 25
    let p = Pair { a: or(None, 0.5), b: or(position("koto", 't'), -1) };        // a Pair<f64, i64>
    print("{} {}", p.a, p.b);                       //= 0.5 2
    print(last_or(-1));                             //= -1
    last = Some(9);
    print(last_or(-1));                             //= 9

    // `else` may also leave the loop, or go on with the next round
    let mut sum = 0;
    let texts: [[u8]; 3] = ["12", "-", "30"];
    for s in texts {
        let Some(n) = number(s) else { continue; };
        let mut n = n;                              // a copy that can change
        n *= 10;
        sum += n;
    }
    print(sum);                                     //= 420

    let end: List<i32> = List::End;
    let mut l = before(1, before(2, before(3, &end)));
    while let List::Item(x, rest) = l {
        print("item {}", x);
        l = rest;
    }
    //= item 1
    //= item 2
    //= item 3
    // `v.pop()` gives the last element of a `Vec`, or None if it is empty
    let mut left: Vec<i64> = Vec::new();
    left.push(12);
    let mut odd = 0;
    while let Some(n) = left.pop() {                // halves every number until it is odd
        if n % 2 == 1 { odd += 1; } else { left.push(n / 2); left.push(n / 2); }
    }
    print("{} odd numbers", odd);                   //= 4 odd numbers
    free(left.ptr);
    print("{} {} {}", size_of::<Option<u8>>(), size_of::<Option<i64>>(), size_of::<Option<[u8]>>());        //= 2 16 24

    let Some(n) = number("4x") else { stop("{} is no number", "4x"); };   //= stopped: 4x is no number
    print(n);                                       // not reached
}
