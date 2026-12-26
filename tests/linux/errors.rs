// Structs that cannot cross the calling convention of C by value, with a part of what is said. For tests/linux.rs, and for
// tests/gen.rs, where the compiler in koto has to say the same.
pub const BY_VALUE: [(&str, &str); 5] = [
    // only an f32x8: C has it in a register or in memory
    ("struct P { v: f32x8 } extern fn f(p: P); fn main() { }", "extern fn `f`: struct `P` by value is not supported for Linux: how C passes"),
    ("struct O { v: [i32x8; 1] } struct P { v: O } extern fn f() -> P; fn main() { }", "extern fn `f`: struct `P` by value is not supported for Linux: how C passes"),
    // on the stack at a multiple of 32
    ("struct P { v: f32x8, x: i32 } extern fn f(p: P); fn main() { }", "extern fn `f`: struct `P` as an argument by value is not supported for Linux: it has to be at a multiple of 32"),
    ("struct P { v: f32x8, x: i32 } fn main() { let f: fn(P) = null; f(P { v: splat(1.0), x: 1 }); }", "call through `f`: struct `P` as an argument by value is not supported for Linux"),
    // the other way round, as on Windows
    ("struct P { x: i32 } extern fn f(p: P) { } fn main() { }", "extern fn `f`: struct `P` by value is supported only when calling C"),
];
