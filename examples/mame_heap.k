// The memory for what the values of mame point to (the script language of mame.k). Until now all of it stays until the end.
use "arena.k";
use "mame_value.k";
use "mame_code.k";

struct Heap { all: Arena }

fn release_heap(h: *Heap) { release(&h.all); }

// a string whose text comes later: it has to be written before anything looks at it
fn empty_str(a: *Arena, len: i64) -> *Str {
    let s = room::<Str>(a, 1 + (len + 15) / 16).ptr;
    s.len = len;
    s
}
// one that belongs to the program, and not to the heap
fn lasting_str(a: *Arena, text: [u8]) -> *Str {
    let s = empty_str(a, text.len);
    memcpy(text_of(s).ptr, text.ptr, text.len);
    s
}

fn new_str(h: *Heap, text: [u8]) -> Value { Value::Str(lasting_str(&h.all, text)) }
fn joined_str(h: *Heap, a: [u8], b: [u8]) -> Value {
    let s = empty_str(&h.all, a.len + b.len);
    let to = text_of(s);
    memcpy(to.ptr, a.ptr, a.len);
    memcpy(&to.ptr[a.len], b.ptr, b.len);
    Value::Str(s)
}
fn new_list(h: *Heap, items: [Value]) -> *List {
    let l = keep_one(&h.all, List { items: Vec<Value>::new() });
    l.items.append(items);
    l
}
fn new_dict(h: *Heap) -> *Dict { keep_one(&h.all, Dict { .. }) }
fn new_cell(h: *Heap, v: Value) -> Value { Value::Cell(keep_one(&h.all, Cell { value: v })) }
// (its `ups` are for the caller to set)
fn new_closure(h: *Heap, proto: *Proto) -> *Closure { keep_one(&h.all, Closure { proto: proto, ups: room::<*Cell>(&h.all, proto.ups.len) }) }
