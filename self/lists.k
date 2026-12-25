// Lists in an arena, which are slices, for all files here.
use "../examples/arena.k";

// a list without elements
fn none<T>() -> [T] { (null as *T)[0..0] }

// Adds `x` to a list in the arena. A list has room for 1, 2, 4, 8, .. elements, so it is full when its
// length is one of these. (Only for lists made here: it writes behind the end.)
fn add<T>(a: *Arena, list: *[T], x: T) {
    let n = list.len;
    if n & n - 1 == 0 {
        let to = room::<T>(a, max(n * 2, 1));
        memcpy(to.ptr, list.ptr, n * size_of::<T>());
        list[0] = to[..n];
    }
    list[0] = list.ptr[0..n + 1];
    list[0][n] = x;
}

fn has_file(name: [u8]) -> bool {
    for i in 1..name.len { if name[i] == ':' && name[i - 1] == ':' { return true; } }
    false
}

fn holds(names: [[u8]], name: [u8]) -> bool { for x in names { if x == name { return true; } } false }
