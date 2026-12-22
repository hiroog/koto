// An arena (arena.k) for what is made one by one and is not needed any more all at the same time: here the types
// of a small compiler, and the text that shows each of them. The memory does not move, so pointers and slices into
// it can be kept in tables. `arena::release` is not the `release` of this file. The names are sorted by sort.k.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
use "arena.k" as arena;
use "sort.k";

enum Type {
    Name([u8]),
    Pointer(*Entry),
    Slice(*Entry),
    Array(*Entry, i64),
    With([u8], [*Entry]),       // `Map<i64>`
}

struct Entry { name: [u8], is: Type }
struct Types { memory: arena::Arena, all: Vec<Entry>, text: Vec<u8> }

// the text for a type is made of the names of those in it, which are there already
fn show(t: *Types, x: Type) -> [u8] {
    let a = &t.memory;
    match x {
        Type::Name(s) => arena::keep(a, s),
        Type::Pointer(e) => format(arena::room, a, "*{}", e.name),
        Type::Slice(e) => format(arena::room, a, "[{}]", e.name),
        Type::Array(e, n) => format(arena::room, a, "[{}; {}]", e.name, n),
        Type::With(s, types) => {
            // of a length that is not known before: made in `text`, which is used again, and then copied
            t.text.len = 0;
            for e in types, i in 0.. { t.text.format("{}{}", if i == 0 { "<" } else { ", " }, e.name); }
            format(arena::room, a, "{}{}>", s, t.text[..])
        }
    }
}

fn add(t: *Types, x: Type) -> *Entry {
    let e = Entry { name: show(t, x), is: x };
    t.all.push(e);
    arena::keep_one(&t.memory, e)
}

fn release(t: *Types) {
    arena::release(&t.memory);
    free(t.all.ptr);
    free(t.text.ptr);
}

inline fn by_name(a: Entry, b: Entry) -> bool { a.name < b.name }
inline fn by_length(a: Entry, b: Entry) -> bool { a.name.len < b.name.len }

fn list(all: [Entry]) {
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for e in all, i in 0.. {
        if i > 0 { out.append(", "); }
        out.append(e.name);
    }
    print(out[..]);
}

fn main() {
    let mut t = Types { .. };
    defer release(&t);
    let int = add(&t, Type::Name("i64"));
    let byte = add(&t, Type::Name("u8"));
    let text = add(&t, Type::Slice(byte));
    let two = [text, add(&t, Type::Pointer(int))];
    let map = add(&t, Type::With("Map", arena::keep(&t.memory, two[..])));     // `two` is gone after `main`, the copy is not
    add(&t, Type::Array(map, 4));
    list(t.all[..]);                    //= i64, u8, [u8], *i64, Map<[u8], *i64>, [Map<[u8], *i64>; 4]
    sort(t.all[..], by_name);
    list(t.all[..]);                    //= *i64, Map<[u8], *i64>, [Map<[u8], *i64>; 4], [u8], i64, u8
    sort(t.all[..], by_length);         // those of the same length stay in the order of their names
    list(t.all[..]);                    //= u8, i64, *i64, [u8], Map<[u8], *i64>, [Map<[u8], *i64>; 4]

    // many more: the first names are still there
    let first = t.all[0].name;
    let mut last = int;
    for n in 0..10000 { last = add(&t, Type::Array(if n % 5 == 0 { int } else { last }, n)); }
    print("{} types, {} blocks; {}, {}", t.all.len, t.memory.all.len, first, t.all[t.all.len - 1].name);
    //= 10006 types, 8 blocks; u8, [[[[[i64; 9995]; 9996]; 9997]; 9998]; 9999]
    let mut wrong = 0;
    sort(t.all[..], by_name);
    for i in 1..t.all.len { if t.all[i].name < t.all[i - 1].name { wrong += 1; } }
    print("{} wrong", wrong);           //= 0 wrong

    // room for values of any type, all zero
    let numbers = arena::room::<f64>(&t.memory, 100000);
    print("{} {}", numbers.len, numbers[99999]);        //= 100000 0
}
