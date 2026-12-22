// Building text: a `Vec<u8>` that grows. `append` adds a `[u8]`, `push` one character, and `format` values, with the
// format strings of `print`. Here koto source is written: a function that gives the names of the variants of an enum.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

// text as it is written in source: "a\n"
fn quoted(out: *Vec<u8>, s: [u8]) {
    out.push('"');
    for c in s {
        match c {
            '"' => out.append("\\\""),
            '\\' => out.append("\\\\"),
            '\n' => out.append("\\n"),
            '\t' => out.append("\\t"),
            0..32 => out.format("\\x{:02x}", c),
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn joined(out: *Vec<u8>, list: [[u8]], between: [u8]) {
    for s in list, i in 0.. {
        if i > 0 { out.append(between); }
        out.append(s);
    }
}

fn names_of(out: *Vec<u8>, name: [u8], variants: [[u8]]) {
    out.format("enum {} {{ ", name);
    joined(out, variants, ", ");
    out.format(" }}\nfn name_of(x: {}) -> *u8 {{\n    match x {{\n", name);
    for v in variants {
        out.format("        {}::{} => ", name, v);
        quoted(out, v);
        out.append(",\n");
    }
    out.append("    }\n}");
}

fn main() {
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    let variants: [[u8]; 3] = ["Add", "Sub", "Mul"];
    names_of(&out, "Op", variants[..]);
    print(out[..]);
    //= enum Op { Add, Sub, Mul }
    //= fn name_of(x: Op) -> *u8 {
    //=     match x {
    //=         Op::Add => "Add",
    //=         Op::Sub => "Sub",
    //=         Op::Mul => "Mul",
    //=     }
    //= }

    // the same memory again
    out.len = 0;
    quoted(&out, "tab\t, \"quotes\", \\ and \x1b");
    print("{} ({} bytes)", out[..], out.len);           //= "tab\t, \"quotes\", \\ and \x1b" (32 bytes)

    // text of its own: it may move while it grows
    out.len = 0;
    out.append("ab");
    for i in 0..3 { out.append(out[..]); }
    out.format(" = {} times {}", out.len / 2, out[..2]);
    print(out[..]);                                     //= abababababababab = 8 times ab

    // for C there has to be a 0 at the end
    out.push(0);
    print("{}", out.ptr);                               //= abababababababab = 8 times ab
    print("`{:c}` is {}", out[0], out[0]);              //= `a` is 97
}
