// The memory for what the values of mame point to (the script language of mame.k), and the garbage collector.
//
// Things of up to 256 bytes lie in blocks, in which all have the same size; each larger one has memory of its own. `collect`
// marks what the script can still reach, and then goes through all blocks: what has no mark is free again. Nothing moves.
//
// Making something never collects. Only the machine does it, between two instructions, when all values that are in use are on
// its stack: so a function in koto can keep values wherever it wants, unless it calls a function of the script.
use "arena.k";
use "mame_value.k";
use "mame_code.k";

extern fn memset(to: *void, byte: i32, n: i64) -> *void;
extern fn exit(code: i32) -> !;

const BLOCK = 1 << 16;
const LARGEST = 16;                 // in units of 16 bytes: more than that gets memory of its own
const LEAST = 1 << 22;              // so many bytes are made before it is worth looking for some that are free

struct Unused { head: Head, next: *Unused }
struct Block { start: *u8, size: i64 }

struct Heap {
    unused: [*Unused; 17],          // for each size, in units
    blocks: Vec<Block>,
    large: Vec<*Head>,
    used: i64,                      // bytes, with the memory of lists and dicts; at `limit` it is time to collect
    limit: i64,
    grey: Vec<*Head>,               // marked, but what they point to is not yet
    stress: bool,                   // for tests: collect as often as possible, and look for mistakes
    count: i64,                     // so often it was done, and how long that took
    time: f64,
    longest: f64,
}

fn new_heap(stress: bool) -> Heap { Heap { stress: stress, limit: if stress { 0 } else { LEAST }, .. } }

// ---- making things

fn made(h: *Heap, kind: Kind, bytes: i64) -> *Head {
    let units = (bytes + 15) / 16;
    h.used += units * 16;
    if units > LARGEST {
        let p = alloc::<u8>(bytes) as *Head;
        p[0] = Head { kind: kind, marked: false };
        h.large.push(p);
        return p;
    }
    if h.unused[units] == null { new_block(h, units); }
    let p = h.unused[units];
    h.unused[units] = p.next;
    p.head = Head { kind: kind, marked: false };
    p as *Head
}

fn new_block(h: *Heap, units: i64) {
    let b = Block { start: alloc::<u8>(BLOCK), size: units * 16 };
    h.blocks.push(b);
    let mut next: *Unused = null;
    for rev i in 0..BLOCK / b.size {
        let p = &b.start[i * b.size] as *Unused;
        p.next = next;                          // (all of it is 0: `Kind::Unused`)
        next = p;
    }
    h.unused[units] = next;
}

// a string whose text comes later: it has to be written before anything looks at it
fn empty_str(h: *Heap, len: i64) -> *Str {
    let s = made(h, Kind::Str, size_of::<Str>() + len) as *Str;
    s.len = len;
    s.hash = 0;
    s
}
fn new_str(h: *Heap, text: [u8]) -> Value {
    let s = empty_str(h, text.len);
    memcpy(text_of(s).ptr, text.ptr, text.len);
    Value::Str(s)
}
fn joined_str(h: *Heap, a: [u8], b: [u8]) -> Value {
    let s = empty_str(h, a.len + b.len);
    let to = text_of(s).ptr;
    memcpy(to, a.ptr, a.len);
    memcpy(&to[a.len], b.ptr, b.len);
    Value::Str(s)
}
// One that belongs to the program, and not to the heap. (It has its mark already, so `collect` never looks at it.)
fn lasting_str(a: *Arena, text: [u8]) -> Value {
    let s = room::<Str>(a, 1 + (text.len + size_of::<Str>() - 1) / size_of::<Str>()).ptr;
    s[0] = Str { head: Head { kind: Kind::Str, marked: true }, len: text.len, hash: 0 };
    memcpy(text_of(s).ptr, text.ptr, text.len);
    Value::Str(s)
}

fn new_list(h: *Heap, items: [Value]) -> *List {
    let l = made(h, Kind::List, size_of::<List>()) as *List;
    l.items = Vec<Value>::new();
    add_items(h, l, items);
    l
}
// (A list grows only here, so that its memory is counted.)
fn add_items(h: *Heap, l: *List, items: [Value]) {
    let old = l.items.cap;
    l.items.append(items);
    h.used += (l.items.cap - old) * size_of::<Value>();
}
fn add_item(h: *Heap, l: *List, x: Value) {
    let old = l.items.cap;
    l.items.push(x);
    h.used += (l.items.cap - old) * size_of::<Value>();
}

fn new_dict(h: *Heap) -> *Dict {
    let d = made(h, Kind::Dict, size_of::<Dict>()) as *Dict;
    d[0] = Dict { head: d.head, .. };
    d
}
fn new_cell(h: *Heap, v: Value) -> Value {
    let c = made(h, Kind::Cell, size_of::<Cell>()) as *Cell;
    c.value = v;
    Value::Cell(c)
}
// (its `ups` are for the caller to set)
fn new_closure(h: *Heap, proto: *Proto) -> *Closure {
    let n = proto.ups.len;
    let f = made(h, Kind::Closure, size_of::<Closure>() + n * size_of::<*Cell>()) as *Closure;
    f.proto = proto;
    f.ups = (&f[1] as **Cell)[0..n];
    f
}

// ---- finding what is in use

fn mark(h: *Heap, v: Value) {
    match v {
        Value::Str(s) => { check(h, &s.head, Kind::Str); s.head.marked = true; }
        Value::List(l) => { check(h, &l.head, Kind::List); mark_thing(h, &l.head); }
        Value::Dict(d) => { check(h, &d.head, Kind::Dict); mark_thing(h, &d.head); }
        Value::Fn(f) => { check(h, &f.head, Kind::Closure); mark_thing(h, &f.head); }
        Value::Cell(c) => { check(h, &c.head, Kind::Cell); mark_thing(h, &c.head); }
        Value::Nil | Value::Bool(_) | Value::Num(_) | Value::Builtin(_) | Value::Unset => {}
    }
}
fn mark_thing(h: *Heap, x: *Head) { if !x.marked { x.marked = true; h.grey.push(x); } }

fn check(h: *Heap, x: *Head, want: Kind) {
    if h.stress && x.kind != want {
        print("the heap of mame is broken: {} in the place of {}", x.kind, want);
        exit(4);
    }
}

// what the marked things point to, until nothing new comes
fn mark_all(h: *Heap) {
    while let Some(x) = h.grey.pop() {
        match x.kind {
            Kind::List => { for v in (x as *List).items { mark(h, v); } }
            Kind::Dict => { for p in (x as *Dict).all { mark(h, p.key); mark(h, p.value); } }
            Kind::Closure => { for c in (x as *Closure).ups { mark_thing(h, &c.head); } }
            Kind::Cell => mark(h, (x as *Cell).value),
            Kind::Str | Kind::Unused => {}
        }
    }
}

// ---- giving back the rest

fn give_back(x: *Head) {
    match x.kind {
        Kind::List => free((x as *List).items.ptr),
        Kind::Dict => { free((x as *Dict).slots.ptr); free((x as *Dict).all.ptr); }
        _ => {}
    }
}
// the memory that a thing has besides its own
fn bytes_beside(x: *Head) -> i64 {
    match x.kind {
        Kind::List => (x as *List).items.cap * size_of::<Value>(),
        Kind::Dict => dict_bytes(x as *Dict),
        _ => 0,
    }
}
fn dict_bytes(d: *Dict) -> i64 { d.slots.len * size_of::<u32>() + d.all.cap * size_of::<Pair>() }

// Takes away the marks, and everything that had none.
fn sweep(h: *Heap) {
    h.used = 0;
    for mut u in h.unused { u = null; }
    for b in h.blocks {
        let units = b.size / 16;
        let mut unused = h.unused[units];
        for rev i in 0..BLOCK / b.size {
            let x = &b.start[i * b.size] as *Unused;
            if x.head.marked {
                x.head.marked = false;
                h.used += b.size + bytes_beside(&x.head);
                continue;
            }
            if x.head.kind != Kind::Unused {
                give_back(&x.head);
                if h.stress { memset(x, 0xDD, b.size); }
                x.head = Head { kind: Kind::Unused, marked: false };
            }
            x.next = unused;
            unused = x;
        }
        h.unused[units] = unused;
    }
    let mut n = 0;
    for x in h.large {
        if x.marked {
            x.marked = false;
            h.used += if x.kind == Kind::Str { (x as *Str).len } else { 0 };        // (else a function with very many `ups`)
            h.large[n] = x;
            n += 1;
        } else { free(x); }
    }
    h.large.len = n;
}

// After everything that is in use from outside has its mark.
fn finish_collection(h: *Heap, start: f64) {
    mark_all(h);
    sweep(h);
    h.limit = if h.stress { 0 } else { max(2 * h.used, LEAST) };
    let time = clock() - start;
    h.count += 1;
    h.time += time;
    h.longest = max(h.longest, time);
}

fn release_heap(h: *Heap) {
    sweep(h);                       // (nothing is marked)
    for b in h.blocks { free(b.start); }
    free(h.blocks.ptr);
    free(h.large.ptr);
    free(h.grey.ptr);
}
