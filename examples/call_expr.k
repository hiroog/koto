// Calling the function pointer an expression gives: `obj.v.Method(obj, ..)`, `table[i](..)`, `get()(..)`.
// Expected output in comments. Runs the same under JIT and as an exe.
struct Pair { a: i64, b: i64 }
struct Vtbl { add: fn(*Obj, i32) -> i32, name: fn(*Obj) -> *u8, reset: fn(*Obj), next: fn(*Obj) -> *Obj }
struct Obj { v: *Vtbl, n: i32 }                     // an object with a vtable, as in COM
struct Math { sqrt: fn(f64) -> f64, div: fn(i64, i64) -> Pair }

extern fn strlen(s: *u8) -> i64;
extern fn hypot(a: f64, b: f64) -> f64;
extern fn cbrt(x: f64) -> f64;
extern fn lldiv(a: i64, b: i64) -> Pair;            // returns a struct through memory

extern fn obj_add(o: *Obj, k: i32) -> i32 { o.n += k; o.n }
extern fn obj_name(o: *Obj) -> *u8 { "object" }
extern fn obj_reset(o: *Obj) { o.n = 0; }
extern fn obj_next(o: *Obj) -> *Obj { &o[1] }
extern fn twice(x: i32) -> i32 { x * 2 }
extern fn square(x: i32) -> i32 { x * x }

static vtbl: Vtbl = Vtbl { add: obj_add, name: obj_name, reset: obj_reset, next: obj_next };
static table: [fn(i32) -> i32; 2] = [twice, square];
static mut picks: i32;

fn pick(i: i32) -> fn(i32) -> i32 { picks += 1; table[i] }
inline fn add(o: *Obj, k: i32) -> i32 { return o.v.add(o, k); }

fn main() -> i64 {
    let o = alloc::<Obj>(2);
    o.v = &vtbl;
    o[1] = Obj { v: &vtbl, n: 100 };
    print(o.v.add(o, 5));                           // 5
    print(o.v.add(o, 5) + add(o, 1));               // 21
    print(strlen(o.v.name(o)));                     // 6
    print(o.v.name(o)[0]);                          // 111 ('o')
    print(o.v.next(o).n);                           // 100
    print(o.v.next(o).v.add(&o[1], 1));             // 101
    o.v.reset(o);
    print(o.n);                                     // 0

    for i in 0..2 { print(table[i](7)); }           // 14 49
    print(table[1](table[0](3)));                   // 36
    print(pick(1)(9)); print(picks);                // 81 1
    let local = [square, twice];
    let mut k = 1;
    print(local[k](8)); print((square)(4));         // 16 16
    print((hypot as i64 as fn(f64, f64) -> f64)(3.0, 4.0));   // 5

    let m = Math { sqrt: cbrt, div: lldiv };        // a struct in registers
    print(m.sqrt(27.0)); print(m.div(17, 5).b);     // 3 2

    // a `(` after a block starts a new statement
    if k == 1 { k = 2; }
    (o[1]).n = 7;
    print(o[1].n as i64 + k);                         // 9
    free(o);
    0
}
