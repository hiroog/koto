// The values of mame, the script language of mame.k, and the things that they point to.
use "mame_code.k";

enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Builtin(Builtin),
    Fn(*Closure),
    Str(*Str),
    List(*List),
    Dict(*Dict),
    Cell(*Cell),                // a variable that a function inside uses, too; the program sees what is in it
    Unset,                      // a global before its `let` has run; no program sees it
}

// Each thing that a value points to starts with this, for the garbage collector (mame_heap.k).
struct Head { kind: Kind, marked: bool }
enum Kind { Unused, Str, List, Dict, Closure, Cell }

// a function, with the variables of the functions around it that it uses
struct Closure { head: Head, proto: *Proto, ups: [*Cell] }
struct Cell { head: Head, value: Value }
// A string never changes. Its bytes come right after it; the hash is 0 while nobody needed it.
struct Str { head: Head, len: i64, hash: u64 }
struct List { head: Head, items: Vec<Value> }
struct Dict { head: Head, slots: [u32], all: Vec<Pair>, live: i64 }         // see mame_dict.k
struct Pair { key: Value, value: Value, hash: u64 }

inline fn text_of(s: *Str) -> [u8] { (&s[1] as *u8)[0..s.len] }

// Strings are equal if they have the same text; lists and dicts only if they are the same one.
fn equal(a: Value, b: Value) -> bool {
    if a == b { return true; }
    if let Value::Str(x) = a && let Value::Str(y) = b { return text_of(x) == text_of(y); }
    false
}

enum Builtin {
    Print, Str, Num, Type, Len,
    Push, Pop, Insert, Remove, Has, Keys, Values, Sort,
    Find, Split, Join, Replace, Trim, Upper, Lower, Chars, Code, Char, Pad, Fixed,
    Abs, Floor, Sqrt, Min, Max, Clock,
    Input, ReadFile, WriteFile, Args, Error,
}

struct Named { name: [u8], which: Builtin }
static BUILTINS: [Named; 36] = [
    Named { name: "print", which: Builtin::Print },
    Named { name: "str", which: Builtin::Str },
    Named { name: "num", which: Builtin::Num },
    Named { name: "type", which: Builtin::Type },
    Named { name: "len", which: Builtin::Len },
    Named { name: "push", which: Builtin::Push },
    Named { name: "pop", which: Builtin::Pop },
    Named { name: "insert", which: Builtin::Insert },
    Named { name: "remove", which: Builtin::Remove },
    Named { name: "has", which: Builtin::Has },
    Named { name: "keys", which: Builtin::Keys },
    Named { name: "values", which: Builtin::Values },
    Named { name: "sort", which: Builtin::Sort },
    Named { name: "find", which: Builtin::Find },
    Named { name: "split", which: Builtin::Split },
    Named { name: "join", which: Builtin::Join },
    Named { name: "replace", which: Builtin::Replace },
    Named { name: "trim", which: Builtin::Trim },
    Named { name: "upper", which: Builtin::Upper },
    Named { name: "lower", which: Builtin::Lower },
    Named { name: "chars", which: Builtin::Chars },
    Named { name: "code", which: Builtin::Code },
    Named { name: "char", which: Builtin::Char },
    Named { name: "pad", which: Builtin::Pad },
    Named { name: "fixed", which: Builtin::Fixed },
    Named { name: "abs", which: Builtin::Abs },
    Named { name: "floor", which: Builtin::Floor },
    Named { name: "sqrt", which: Builtin::Sqrt },
    Named { name: "min", which: Builtin::Min },
    Named { name: "max", which: Builtin::Max },
    Named { name: "clock", which: Builtin::Clock },
    Named { name: "input", which: Builtin::Input },
    Named { name: "read_file", which: Builtin::ReadFile },
    Named { name: "write_file", which: Builtin::WriteFile },
    Named { name: "args", which: Builtin::Args },
    Named { name: "error", which: Builtin::Error },
];
fn name_of(b: Builtin) -> [u8] {
    for x in BUILTINS { if x.which == b { return x.name; } }
    "?"
}

// what kind of value it is, for messages
fn kind_of(v: Value) -> [u8] {
    match v {
        Value::Nil | Value::Unset | Value::Cell(_) => "nil",
        Value::Bool(_) => "bool",
        Value::Num(_) => "number",
        Value::Builtin(_) | Value::Fn(_) => "function",
        Value::Str(_) => "string",
        Value::List(_) => "list",
        Value::Dict(_) => "dict",
    }
}

// only `nil` and `false` are not true
inline fn is_true(v: Value) -> bool { match v { Value::Nil => false, Value::Bool(b) => b, _ => true } }

// a number that an i64 shows as well, and faster (-0 is 0 then)
inline fn is_whole(x: f64) -> bool { abs(x) < 1e15 && x as i64 as f64 == x }

// a value as `print` shows it
fn show(out: *Vec<u8>, v: Value) {
    if let Value::Str(s) = v { out.append(text_of(s)); } else { show_in(out, v, null); }
}

// the lists and dicts around what is shown now: one that is in itself would have no end
struct Around { outer: *Around, what: *void, depth: i64 }

fn show_in(out: *Vec<u8>, v: Value, around: *Around) {
    match v {
        Value::Nil | Value::Unset | Value::Cell(_) => out.append("nil"),
        Value::Bool(b) => out.append(if b { "true" } else { "false" }),
        Value::Num(x) => if is_whole(x) { out.format("{}", x as i64); } else { out.format("{}", x); },
        Value::Builtin(b) => out.format("<fn {}>", name_of(b)),
        Value::Fn(f) => if f.proto.name.len == 0 { out.append("<fn>"); } else { out.format("<fn {}>", f.proto.name); },
        Value::Str(s) => quoted(out, text_of(s)),
        Value::List(l) => {
            let here = Around { outer: around, what: l, depth: if around == null { 1 } else { around.depth + 1 } };
            if is_around(around, l) { out.append("[..]"); return; }
            out.push('[');
            for x in l.items, i in 0.. {
                if i > 0 { out.append(", "); }
                show_in(out, x, &here);
            }
            out.push(']');
        }
        Value::Dict(d) => {
            let here = Around { outer: around, what: d, depth: if around == null { 1 } else { around.depth + 1 } };
            if is_around(around, d) { out.append("{..}"); return; }
            out.push('{');
            let mut n = 0;
            for p in d.all {
                if p.key == Value::Unset { continue; }
                if n > 0 { out.append(", "); }
                n += 1;
                show_in(out, p.key, &here);
                out.append(": ");
                show_in(out, p.value, &here);
            }
            out.push('}');
        }
    }
}
fn is_around(around: *Around, what: *void) -> bool {
    let mut x = around;
    if x != null && x.depth >= 100 { return true; }
    while x != null { if x.what == what { return true; } x = x.outer; }
    false
}

// as it is written in a program
fn quoted(out: *Vec<u8>, s: [u8]) {
    out.push('"');
    for c in s {
        match c {
            '"' => out.append("\\\""),
            '\\' => out.append("\\\\"),
            '\n' => out.append("\\n"),
            '\t' => out.append("\\t"),
            '\r' => out.append("\\r"),
            0..32 => out.format("\\u{{{:x}}}", c),
            _ => out.push(c),
        }
    }
    out.push('"');
}
