// The values of mame, the script language of mame.k, and the things that they point to.
use "mame_code.k";

enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Builtin(Builtin),
    Fn(*Closure),
    Cell(*Cell),                // a variable that a function inside uses, too; the program sees what is in it
    Unset,                      // a global before its `let` has run; no program sees it
}

// a function, with the variables of the functions around it that it uses
struct Closure { proto: *Proto, ups: [*Cell] }
struct Cell { value: Value }

enum Builtin { Print, Abs, Floor, Sqrt, Min, Max, Clock }

struct Named { name: [u8], which: Builtin }
static BUILTINS: [Named; 7] = [
    Named { name: "print", which: Builtin::Print },
    Named { name: "abs", which: Builtin::Abs },
    Named { name: "floor", which: Builtin::Floor },
    Named { name: "sqrt", which: Builtin::Sqrt },
    Named { name: "min", which: Builtin::Min },
    Named { name: "max", which: Builtin::Max },
    Named { name: "clock", which: Builtin::Clock },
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
    }
}

// only `nil` and `false` are not true
inline fn is_true(v: Value) -> bool { match v { Value::Nil => false, Value::Bool(b) => b, _ => true } }

// a value as `print` shows it
fn show(out: *Vec<u8>, v: Value) {
    match v {
        Value::Nil | Value::Unset | Value::Cell(_) => out.append("nil"),
        Value::Bool(b) => out.append(if b { "true" } else { "false" }),
        Value::Num(x) => out.format("{}", x),
        Value::Builtin(b) => out.format("<fn {}>", name_of(b)),
        Value::Fn(f) => if f.proto.name.len == 0 { out.append("<fn>"); } else { out.format("<fn {}>", f.proto.name); },
    }
}
