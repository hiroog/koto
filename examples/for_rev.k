// `for rev`: from the last one to the first. And binary literals.

struct Item { name: u8, weight: i32 }

const EVEN: u8 = 0b0101_0101;                               // a bit pattern, as 0x55 is

fn main() {
    for rev i in 0..4 { print(i); }
    //= 3
    //= 2
    //= 1
    //= 0
    for rev i in 5..5 { print(i); }                         // nothing
    for rev i in 7..5 { print(i); }

    // down to the smallest number that there is
    let mut n = 0;
    for rev i in 0u8..255 { n += i as i64; }
    for rev i in -128i8..127 { n += i as i64; }
    print(n);                                               //= 32130

    // elements, also to write to them; a number that goes along belongs to the same element as always
    let mut v = [Item { name: 'a', weight: 1 }, Item { name: 'b', weight: 2 }, Item { name: 'c', weight: 3 }];
    let s = [10, 20, 30];
    for rev mut x in v, y in s, i in 0.., k in 100u8.. {
        x.weight += y;
        print("{:c} {} {} {}", x.name, x.weight, i, k);
    }
    //= c 33 2 102
    //= b 22 1 101
    //= a 11 0 100

    // moving what is behind a place by one, in the same array
    let mut a = [1, 2, 3, 4, 0];
    for rev i in 1..4 { a[i + 1] = a[i]; }
    a[1] = 9;
    print("{} {} {} {} {}", a[0], a[1], a[2], a[3], a[4]);  //= 1 9 2 3 4

    // `break` and `continue`, and a name that is `rev`
    for rev i in 0..10 {
        if i % 2 == 0 { continue; }
        if i < 5 { break; }
        print(i);
    }
    //= 9
    //= 7
    //= 5
    for rev in 0..2 { print(rev); }
    //= 0
    //= 1
    let rev = 3;
    for i in rev..rev + 1 { print(i); }                     //= 3

    print("{} {} {}", 0b101, 0b1111_0000u8, EVEN);          //= 5 240 85
    print(0b1000_0000i8);                                   //= -128
    let mut bits = 0;
    for rev k in 0..8 { bits = bits << 1 | (EVEN >> k as u8 & 1) as i64; }
    print("{:x}", bits);                                    //= 55
}
