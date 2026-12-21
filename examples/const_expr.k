// Constant expressions: in `const`, in array lengths and in `static`.
// Expected output in comments. Runs the same under JIT and as an exe.
const BLOCKS: i64 = COUNT as i64 / LANES;           // constants may come in any order
const COUNT: i32 = 1 << 5;
const LANES: i64 = 8;
const LAST: i32 = COUNT - 1;
const MASK: u32 = !0xFF & 0xFFFF;
const TOP: u32 = 0xFFFF_FFFF / 2;                   // unsigned division
const SMALL: u8 = 250 + 10;                         // wraps, as at run time
const NEGATIVE: i32 = -7 / 2 + -7 % 4;              // -3 + -3
const SHIFTED: i32 = -256 >> 4;
const DT: f32 = 1.0 / 60.0;
const GRAVITY: f32 = -9.8 * DT;
const HALF: f64 = LANES as f64 * 0.0625;
const ROUNDED: i32 = 2.99 as i32;
const WIDE: bool = LANES > 4 && COUNT != 0;

struct Vertex { pos: [f32; 3], uv: [f32; 2] }
struct Block { lanes: [f32; LANES], tag: [u8; LANES / 2 + 1] }  // lengths of any integer type
const VERTEX_BYTES: u32 = size_of::<Vertex>();
const BUFFER_BYTES: u32 = VERTEX_BYTES * COUNT as u32;

static mut keys: [bool; COUNT * 2];
static table: [i32; COUNT / 8] = [LAST, LAST / 2, LAST % 8, COUNT >> 2];
static sizes: [u32; 2] = [BUFFER_BYTES, size_of::<Block>() / 4];
static scale: f32 = GRAVITY / 2.0;
static mut words: [u16; BUFFER_BYTES / 2];          // a length that comes from `size_of`

fn sum(a: [i32; COUNT / 8]) -> i32 { a[0] + a[1] + a[2] + a[3] }

fn main() -> i64 {
    print(BLOCKS); print(COUNT); print(LAST);       // 4 32 31
    print(MASK); print(TOP); print(SMALL);          // 65280 2147483647 4
    print(NEGATIVE); print(SHIFTED); print(ROUNDED);    // -6 -16 2
    print(HALF); print(WIDE);                       // 0.5 1
    let dt = 1.0f32 / 60.0;                         // the same arithmetic at run time
    print(DT == dt); print(GRAVITY == -9.8 * dt);   // 1 1
    print(scale == GRAVITY / 2.0);                  // 1
    print(VERTEX_BYTES); print(BUFFER_BYTES);       // 20 640
    print(size_of::<Block>());                      // 40

    print(size_of::<[Vertex; COUNT]>());            // 640
    print(sum(table));                              // 31 + 15 + 7 + 8 = 61
    print(sizes[0]); print(sizes[1]);               // 640 10
    keys[COUNT * 2 - 1] = true;
    print(keys[COUNT + LAST]); print(keys[0]);      // 1 0
    words[BUFFER_BYTES / 2 - 1] = 9;
    print(words[319]);                              // 9

    let mut a = [0i32; COUNT];                      // in an expression, too
    for i in 0..COUNT { a[i] = i; }
    print(a[LAST]);                                 // 31
    let b: [i32; COUNT / 8] = [2; 4];
    print(sum(b));                                  // 8
    let p = alloc::<[f32; LANES]>(2);
    p[1][LANES - 1] = 1.5;
    print((p as *f32)[15]);                         // 1.5
    free(p);
    0
}
