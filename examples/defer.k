// `defer`: what has to happen when a block is left, written next to what makes it necessary.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

fn digit(c: u8) -> Option<i64> { if c >= '0' && c <= '9' { Some((c - '0') as i64) } else { None } }

// The sum of the squares of the digits. `?` leaves in the middle, and the memory is still given back.
fn squares(s: [u8]) -> Option<i64> {
    let mut all: Vec<i64> = Vec::new();
    defer { print("  free {} numbers", all.len); free(all.ptr); }       // as they are at the end: `push` may move them
    for c in s { all.push(digit(c)?); }
    let mut sum = 0;
    for n in all { sum += n * n; }
    Some(sum)
}

// The last one runs first, so what was made last goes first.
fn order(early: bool) -> i64 {
    defer print("  1");
    defer print("  2");
    if early { return 10; }             // the third is not reached yet
    defer { print("  3"); print("  and more"); }
    print("  the end");
    20
}

// In a loop: at the end of every round, also with `continue` and `break`
fn rounds() {
    let mut i = 0;
    while i < 10 {
        defer i += 1;
        if i == 1 { continue; }
        if i == 3 { break; }
        print("  round {}", i);
    }
    print("  i is {}", i);
}

static mut depth: i64 = 0;
fn walk(n: i64) -> i64 {
    depth += 1;
    defer depth -= 1;
    if n == 0 { return depth; }         // the value is read first, then `depth` goes back
    walk(n - 1)
}

// in an `inline fn`: when the body that is expanded ends, not the function around it
inline fn half(n: i64) -> Option<i64> {
    defer print("  half of {}", n);
    if n % 2 == 1 { return None; }
    Some(n / 2)
}

fn main() {
    if let Some(n) = squares("345") { print(n); }
    //=   free 3 numbers
    //= 50
    if let None = squares("12x4") { print("no number"); }
    //=   free 2 numbers
    //= no number
    print(order(false));
    //=   the end
    //=   3
    //=   and more
    //=   2
    //=   1
    //= 20
    print(order(true));
    //=   2
    //=   1
    //= 10
    rounds();
    //=   round 0
    //=   round 2
    //=   i is 4
    print("{} {}", walk(4), depth);     //= 5 0
    if let Some(n) = half(6) { print(n); }
    //=   half of 6
    //= 3
}
