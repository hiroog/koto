// Structs by value between koto and C: writes a program in two halves, of which each checks what it gets from the other.
// koto calls the functions `c0`, `c1`, .. of C, some of them through pointers. They look at each number in their arguments,
// and koto at each number in what they return.
use std::fmt::Write;

// In the order of the sizes, for each kind; a type can be one of those before it.
const SHAPES: &[(&str, &[&str])] = &[
    // integers only
    ("I1", &["u8"]),
    ("I2", &["i16"]),
    ("I3", &["u8", "u8", "u8"]),
    ("I4", &["i32"]),
    ("I4b", &["bool", "i8", "u16"]),
    ("I5", &["[u8; 5]"]),
    ("I6", &["i16", "u16", "i16"]),
    ("I7", &["[i8; 7]"]),
    ("I8", &["i64"]),
    ("I8b", &["i32", "u32"]),
    ("I9", &["[u8; 9]"]),
    ("I12", &["i32", "i32", "u32"]),
    ("I16", &["i64", "u64"]),
    ("I16b", &["u8", "i64"]),
    ("I16c", &["i64", "bool"]),
    ("I17", &["[u8; 17]"]),
    ("I24", &["i64", "i64", "i64"]),
    // floats only
    ("F4", &["f32"]),
    ("F8", &["f32", "f32"]),
    ("F8b", &["f64"]),
    ("F12", &["f32", "f32", "f32"]),
    ("F16", &["[f32; 4]"]),
    ("F16b", &["f64", "f64"]),
    ("F16c", &["f32", "f64"]),
    ("F16d", &["f64", "f32"]),
    ("F20", &["[f32; 5]"]),
    ("F24", &["f64", "f64", "f64"]),
    // both
    ("M8", &["i32", "f32"]),
    ("M8b", &["f32", "u8"]),
    ("M12", &["f32", "f32", "i32"]),
    ("M12b", &["i32", "f32", "f32"]),
    ("M12c", &["f32", "i32", "f32"]),
    ("M16", &["i64", "f64"]),
    ("M16b", &["f64", "i64"]),
    ("M16c", &["f32", "f32", "u8"]),
    ("M16d", &["u16", "f64"]),
    ("M16e", &["i32", "f32", "f32", "f32"]),
    ("M24", &["f64", "i32", "f32", "i16"]),
    // structs and arrays in them
    ("N4", &["F4"]),
    ("N8", &["F4", "F4"]),
    ("N8b", &["I3", "I4"]),
    ("N8c", &["I3", "F4"]),
    ("N12", &["F8", "I2"]),
    ("N16", &["M8", "F8"]),
    ("N16b", &["[F8; 2]"]),
    ("N16c", &["[M8; 2]"]),
    ("N16d", &["N8", "F8b"]),
    ("N16e", &["[[i16; 2]; 3]", "F4"]),
    ("N24", &["M16", "[I1; 3]"]),
    ("N64", &["[N16; 3]", "I12", "f32"]),
    ("N200", &["[i64; 20]", "[f32; 10]"]),
    // vectors
    ("V16", &["f32x4"]),
    ("V16b", &["i32x4"]),
    ("V16c", &["[f32x4; 1]"]),
    ("V16d", &["V16"]),
    ("V32", &["f32x4", "f32"]),
    ("V32b", &["i32", "i32x4"]),
    ("V32c", &["f32x4", "f32x4"]),
    ("V48", &["V16", "I3", "[i32x4; 1]"]),
];

// They are at a multiple of 32: C can only give them back.
const RETURNED: &[(&str, &[&str])] = &[("W64", &["f32x8", "f32"]), ("W64b", &["i32", "i32x8"]), ("W64c", &["[f32x8; 2]"]), ("W96", &["W64", "f64"])];

const NUMBERS: [&str; 11] = ["bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64"];

fn fields(ty: &str) -> Option<&'static [&'static str]> {
    SHAPES.iter().chain(RETURNED).find(|s| s.0 == ty).map(|s| s.1)
}

fn array(ty: &str) -> Option<(&str, usize)> {
    let (of, n) = ty.strip_prefix('[')?.strip_suffix(']')?.rsplit_once("; ")?;
    Some((of, n.parse().unwrap()))
}

// `ty name` in C
fn declared(ty: &str, name: &str) -> String {
    match array(ty) {
        Some((of, n)) => declared(of, &format!("{name}[{n}]")),
        None => format!("{ty} {name}"),
    }
}

struct Values(u64); // the state of the random numbers

// a value: how it is written, and each number in it with how to get at it, both for koto and for C
#[derive(Default)]
struct Made {
    koto: String,
    c: String,
    numbers: Vec<(String, String, String)>,
}

impl Values {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }

    // a number that has something in each of its bytes
    fn number(&mut self, ty: &str) -> (String, String) {
        let n = self.below(100) as i64 + 1;
        let sign = if self.below(2) == 0 { 1 } else { -1 };
        let (x, suffix) = match ty {
            "bool" => return if sign == 1 { ("true".into(), "1".into()) } else { ("false".into(), "0".into()) },
            "f32" => return (format!("{n}.5"), format!("{n}.5f")),
            "f64" => return (format!("{n}000.125"), format!("{n}000.125")),
            "i8" => (n * sign, ""),
            "u8" => (n * 2, ""),
            "i16" => (n * sign * 0x101, ""),
            "u16" => (n * 2 * 0x101, ""),
            "i32" => (n * sign * 0x1010101, ""),
            "u32" => (n * 2 * 0x1010101, "u"),
            "i64" => (n * sign * 0x101010101010101, "ll"),
            "u64" => (n * 0x101010101010101, "ull"),
            _ => panic!("no type `{ty}`"),
        };
        (x.to_string(), format!("{x}{suffix}"))
    }

    fn make(&mut self, ty: &str, path: &str) -> Made {
        let mut all = Made::default();
        let parts: Vec<(String, String)> = if let Some(list) = fields(ty) {
            list.iter().enumerate().map(|(k, t)| (t.to_string(), format!("{path}.f{k}"))).collect()
        } else if let Some((of, n)) = array(ty) {
            (0..n).map(|k| (of.to_string(), format!("{path}[{k}]"))).collect()
        } else if let Some((lane, n)) = ty.split_once('x') {
            (0..n.parse().unwrap()).map(|k| (lane.to_string(), format!("{path}[{k}]"))).collect()
        } else {
            let (koto, c) = self.number(ty);
            return Made { numbers: vec![(path.to_string(), koto.clone(), c.clone())], koto, c };
        };
        let (mut koto, mut c) = (Vec::new(), Vec::new());
        for (k, (t, path)) in parts.iter().enumerate() {
            let one = self.make(t, path);
            koto.push(if fields(ty).is_some() { format!("f{k}: {}", one.koto) } else { one.koto });
            c.push(one.c);
            all.numbers.extend(one.numbers);
        }
        let (koto, c) = (koto.join(", "), c.join(", "));
        (all.koto, all.c) = match () {
            _ if fields(ty).is_some() => (format!("{ty} {{ {koto} }}"), format!("{{{c}}}")),
            _ if array(ty).is_some() => (format!("[{koto}]"), format!("{{{c}}}")),
            _ => (format!("{ty}({koto})"), format!("({ty}){{{c}}}")),
        };
        all
    }
}

// what the functions get and give back; "" is nothing
fn signatures(random: &mut Values) -> Vec<(Vec<&'static str>, &'static str)> {
    let mut all = Vec::new();
    let names: Vec<&str> = SHAPES.iter().map(|s| s.0).collect();
    for &s in &names {
        all.push((vec![s], s));
        // the last registers, and one too few
        for (number, n) in [("i32", 4), ("i64", 5), ("u8", 6), ("f64", 6), ("f32", 7), ("f64", 8)] {
            let mut list = vec![number; n];
            list.extend([s, "i32", "f32", s, "i64", "f64"]);
            all.push((list, ["", "i32", "f64"][n % 3]));
        }
        // after a number on the stack
        let mut list = vec!["i64"; 7];
        list.extend([s, "u8", s, "f32"]);
        all.push((list, s));
    }
    all.extend(RETURNED.iter().flat_map(|s| [(vec![], s.0), (vec!["i64", "I24", "f32", "M16", "i64", "i64", "I16", "i64"], s.0)]));
    for _ in 0..300 {
        let list = (0..random.below(12)).map(|_| if random.below(3) == 0 { NUMBERS[random.below(NUMBERS.len())] } else { names[random.below(names.len())] }).collect();
        all.push((list, names[random.below(names.len())]));
    }
    all
}

// the two halves, in koto and in C
pub fn program() -> (String, String) {
    let mut random = Values(0x2545f4914f6cdd1d);
    let mut koto = String::from("// written by tests/linux/structs.rs\nextern fn wrong(n: i32);\nextern fn count_wrong() -> i32;\n");
    let mut c = String::from("// written by tests/linux/structs.rs\n#include <stdint.h>\n#include <stdbool.h>\n#include <stdio.h>\n");
    for (name, of) in [("i8", "int8_t"), ("u8", "uint8_t"), ("i16", "int16_t"), ("u16", "uint16_t"), ("i32", "int32_t"), ("u32", "uint32_t"), ("i64", "int64_t"), ("u64", "uint64_t"), ("f32", "float"), ("f64", "double")] {
        writeln!(c, "typedef {of} {name};").unwrap();
    }
    for (lane, n) in [("f32", 4), ("i32", 4), ("f32", 8), ("i32", 8)] {
        writeln!(c, "typedef {lane} {lane}x{n} __attribute__((vector_size({})));", n * 4).unwrap();
    }
    c.push_str("static int all_wrong;\nvoid wrong(int n) { printf(\"c%d\\n\", n); all_wrong++; }\nint count_wrong(void) { return all_wrong; }\n");
    for (name, list) in SHAPES.iter().chain(RETURNED) {
        let of: Vec<String> = list.iter().enumerate().map(|(k, t)| format!("f{k}: {t}")).collect();
        writeln!(koto, "struct {name} {{ {} }}", of.join(", ")).unwrap();
        let of: Vec<String> = list.iter().enumerate().map(|(k, t)| format!("{};", declared(t, &format!("f{k}")))).collect();
        writeln!(c, "typedef struct {{ {} }} {name};", of.join(" ")).unwrap();
    }
    let all = signatures(&mut random);
    for (k, (params, ret)) in all.iter().enumerate() {
        let args: Vec<Made> = params.iter().enumerate().map(|(i, t)| random.make(t, &format!("p{i}"))).collect();
        let list = |f: &dyn Fn(usize, &str) -> String| params.iter().enumerate().map(|(i, t)| f(i, t)).collect::<Vec<_>>().join(", ");
        let gives = if ret.is_empty() { String::new() } else { format!(" -> {ret}") };
        let given: Vec<&str> = args.iter().map(|a| a.koto.as_str()).collect();
        let given = given.join(", ");
        let back = (!ret.is_empty()).then(|| random.make(ret, "r"));
        let differ = |of: &Made, koto: bool| of.numbers.iter().map(|(path, k, c)| format!("{path} != {}", if koto { k } else { c })).collect::<Vec<_>>();

        let of_c = if ret.is_empty() { "void" } else { ret };
        writeln!(c, "{of_c} c{k}({}) {{", if params.is_empty() { "void".to_string() } else { list(&|i, t| format!("{t} p{i}")) }).unwrap();
        for a in &args {
            writeln!(c, "    if ({}) wrong({k});", differ(a, false).join(" || ")).unwrap();
        }
        if let Some(b) = &back {
            writeln!(c, "    {ret} r = {};\n    return r;", b.c).unwrap();
        }
        c.push_str("}\n");

        let name = if k % 4 == 3 {
            writeln!(c, "void *get{k}(void) {{ return (void *)c{k}; }}").unwrap();
            writeln!(koto, "extern fn get{k}() -> fn({}){gives};", params.join(", ")).unwrap();
            "f".to_string()
        } else {
            writeln!(koto, "extern fn c{k}({}){gives};", list(&|i, t| format!("p{i}: {t}"))).unwrap();
            format!("c{k}")
        };
        writeln!(koto, "fn t{k}() {{").unwrap();
        if name == "f" {
            writeln!(koto, "    let f = get{k}();").unwrap();
        }
        match &back {
            Some(b) => writeln!(koto, "    let r = {name}({given});\n    if {} {{ wrong({k}); }}", differ(b, true).join(" || ")).unwrap(),
            None => writeln!(koto, "    {name}({given});").unwrap(),
        }
        koto.push_str("}\n");
    }
    koto.push_str("fn main() -> i64 {\n");
    (0..all.len()).for_each(|k| writeln!(koto, "    t{k}();").unwrap());
    koto.push_str("    if count_wrong() == 0 { 42 } else { 1 }\n}\n");
    (koto, c)
}
