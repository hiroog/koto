// Which lanes of a mask are true: `first(m)` and `bits(m)`.

// the place of the first element that is `x`, 8 at a time
fn find(s: [i32], x: i32) -> Option<i64> {
    let whole = s.len / 8;
    for v in (s.ptr as *i32x8)[0..whole], k in 0.. {
        if let Some(lane) = first(v == x) { return Some(k * 8 + lane); }
    }
    for i in whole * 8..s.len { if s[i] == x { return Some(i); } }      // those after the last whole vector
    None
}

fn main() {
    let v = f32x4(1.0, 5.0, 2.0, 7.0);
    print("{} {}", first(v > 1.5), bits(v > 1.5));                      //= Some(..) 14
    if let Some(k) = first(v > 1.5) { print("lane {}", k); }            //= lane 1
    print("{} {}", first(v > 9.0) == None, bits(v > 9.0));              //= 1 0
    print("{} {}", first(v > 0.0) == Some(0), bits(v > 0.0));           //= 1 15

    // lane 0 is the lowest bit
    let w = i32x8(3, 1, 4, 1, 5, 9, 2, 6);
    print("{:x} {:x}", bits(w == 1), bits(w > 4));                      //= a b0
    match first(w > 4) { Some(k) => print(k), None => print("none") }   //= 4
    // the last 4 lanes alone
    print("{} {}", first(w == 6) == Some(7), bits(w == 6));             //= 1 128

    // every lane that is true: take the lowest bit away until none is left
    let mut left = bits(w > 2);
    let mut lanes = 0;
    while left != 0 { left = left & (left - 1); lanes += 1; }
    print(lanes);                                                       //= 5

    let mut s = [0i32; 29];
    for mut x in s, i in 0i32.. { x = i * i; }
    let mut wrong = 0;
    for i in 0..29 { if find(s[..], (i * i) as i32) != Some(i) { wrong += 1; } }
    print("{} {}", wrong, find(s[..], 5) == None);                      //= 0 1
}
