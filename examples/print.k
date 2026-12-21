// `print` with text and values, and `format` (the same into memory).
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
extern fn strcmp(a: *u8, b: *u8) -> i32;

struct Vec3 { x: f32, y: f32, z: f32 }

static title: *u8 = "a {} in a variable is only text";
static mut line: [u8; 64];

fn next(n: *i32) -> i32 { n[0] += 1; n[0] }

inline fn show(name: *u8, v: Vec3) { print("{} = ({}, {:.2}, {:8.3})", name, v.x, v.y, v.z); }

fn main() -> i64 {
    // a string, by itself or among numbers
    print("hello");                                 //= hello
    print(title);                                   //= a {} in a variable is only text
    print("");                                      //=
    let frame = 12;
    let ms = 16.6789;
    print("frame {}: {} ms, {}", frame, ms, if ms < 20.0 { "ok" } else { "slow" });     //= frame 12: 16.6789 ms, ok
    print("braces {{}} and 100 %");                 //= braces {} and 100 %
    print("日本語 {} 個", 3);                        //= 日本語 3 個

    // decimals, width, zeros in front, hexadecimal
    print("{:.2}|{:8.2}|{:08.2}|{:.0}", ms, ms, -ms, 2.5f32);       //= 16.68|   16.68|-0016.68|2
    print("[{:5}] [{:05}] [{:5}] [{:5}]", 42, -42, "ab", "日本");    //= [   42] [-0042] [ab   ] [日本   ]
    print("{:x} {:08x} {:x} {:x}", 255, 0xBEEFu16, -1i32, -1i8);    //= ff 0000beef ffffffff ff

    // every number type; a bool is 1 or 0, as with print(true)
    print("{} {} {} {}", -8i8, 200u8, -30000i16, 60000u16);         //= -8 200 -30000 60000
    print("{} {}", -2000000000i32, 4000000000u32);                  //= -2000000000 4000000000
    print("{} {}", -5, 0xFFFF_FFFF_FFFF_FFFFu64);                   //= -5 18446744073709551615
    print("{} {} {}", 0.25f32, 1.0 / 0.0, ms > 1.0);                //= 0.25 inf 1
    print("{:.3}", 123456789012345678901234567890.0);               //= 123456789012345677877719597056.000

    // pointers: *u8 is text, any other an address
    let none: *u8 = null;
    let p: *Vec3 = null;
    print("{} {}", none, p);                        //= null 0x0
    print(p);                                       //= 0x0
    print("{:x}", 0x1234 as *u8);                   //= 1234

    // values are computed once each, from left to right
    let mut n = 0i32;
    print("{} {} {}", next(&n), next(&n), next(&n));                //= 1 2 3
    show("v", Vec3 { x: 1.0, y: 2.0, z: 3.0 });     //= v = (1, 2.00,    3.000)

    // text longer than the runtime's buffer (512 bytes) comes out whole
    let long = alloc::<u8>(1001);
    for i in 0..1000 { long[i] = 0x61; }
    let copy = alloc::<u8>(1010);
    print(format(copy, 1010, "<{}>", long));        //= 1002
    print("{} {}", copy[1000] == 0x61, copy[1001]); //= 1 62

    // format: always NUL-terminated, cut to the size given (never within a character)
    print(format(&line[0], 64, "{:.1} fps, {}", 59.94, "vsync"));   //= 15
    print(&line[0]);                                //= 59.9 fps, vsync
    print(strcmp(&line[0], "59.9 fps, vsync"));     //= 0
    print(format(&line[0], 6, "0123456789"));       //= 5
    print(&line[0]);                                //= 01234
    print(format(&line[0], 6i32, "a日本"));          //= 4
    print(&line[0]);                                //= a日
    line[0] = 0x7A;
    print(format(&line[0], 0, "x"));                //= 0
    print(&line[0]);                                //= z日
    0
}
