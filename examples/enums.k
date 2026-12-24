// `enum`: one of several variants, which may carry values, and `match`, which tells them apart.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

// Without values an enum is just an integer: a byte, or the type after the `:` (i32 for a C enum).
enum Color { Red, Green, Blue }
enum Key: i32 { Left = 37, Up, Right, Down, Escape = 27 }

// With values: a tag, and room for the largest variant
struct Vec2 { x: f32, y: f32 }
enum Shape {
    Empty,
    Circle(Vec2, f32),
    Rect { at: Vec2, w: f32, h: f32 },
    Path([Vec2]),
}

const favourite: Color = Color::Blue;
static screen: Shape = Shape::Rect { at: Vec2 { x: 0.0, y: 0.0 }, w: 4.0, h: 3.0 };
static corners: [Vec2; 3] = [Vec2 { x: 1.0, y: 1.0 }, Vec2 { x: 2.0, y: 5.0 }, Vec2 { x: 3.0, y: 0.0 }];

// Every variant must be handled: with a new one in Color, this no longer compiles
fn name(c: Color) -> *u8 {
    match c {
        Color::Red => "red",
        Color::Green => "green",
        Color::Blue => "blue",
    }
}

fn area(s: Shape) -> f32 {
    match s {
        Shape::Empty => 0.0,
        Shape::Circle(_, r) => 3.0 * r * r,
        Shape::Rect { w, h: height, .. } => w * height,        // `h` under another name
        Shape::Path(points) => points.len as f32,
    }
}

// `mut` gives a name to the place in the enum, as `for mut x in s` does: assigning changes it.
// A pointer to an enum can be matched as it is.
fn move_right(s: *Shape, by: f32) {
    match s {
        Shape::Circle(mut at, _) => at.x += by,
        Shape::Rect { mut at, .. } => at.x += by,
        _ => {}
    }
}

fn step(k: Key) -> i32 {
    match k {
        Key::Left | Key::Up => -1,
        Key::Right | Key::Down => 1,
        Key::Escape => 0,
    }
}

// integers and bool: constants, ranges (`a..b` without b, `a..=b` with it); `_` is everything else
const underscore: u8 = 95;
fn kind(c: u8) -> *u8 {
    match c {
        48..=57 => "digit",
        65..=90 | 97..=122 | underscore => "letter",
        32 | 9..11 => "space",
        _ => "other",
    }
}

fn main() {
    print(name(favourite));                         //= blue
    print("{} {}", favourite as i32, favourite == Color::Red);      //= 2 0
    print("{} {}", Key::Down as i32, step(Key::Up));                //= 40 -1
    print("{} {}", size_of::<Color>(), size_of::<Shape>());         //= 1 24
    print("{} {} {}", Key::Escape, Shape::Empty, screen);           //= Escape Empty Rect { .. }

    let mut s = Shape::Circle(Vec2 { x: 1.0, y: 2.0 }, 2.0);
    move_right(&s, 0.5);
    if let Shape::Circle(at, r) = s { print("{} {} {}", at.x, at.y, r); }                  //= 1.5 2 2
    print("{} {} {} {}", area(s), area(screen), area(Shape::Path(corners[..])), area(Shape::Empty));        //= 12 12 3 0

    for c in "a1 _+"[0..5] { print(kind(c)); }
    //= letter
    //= digit
    //= space
    //= letter
    //= other

    // an arm may leave the loop, or the function
    let mut n = 0;
    loop {
        match n {
            7 => break,
            _ => n += 1,
        }
    }
    print(n);                                       //= 7
    print(match n > 5 { true => 1.5, false => 0.0 });               //= 1.5
}
