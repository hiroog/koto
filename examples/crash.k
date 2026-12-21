// What a crash looks like: the function and line it happened at, and the callers.
//   koto examples\crash.k            (or as an exe; see also tests/run.rs)
struct Node { value: i32, next: *Node }

inline fn value(n: *Node) -> i32 { n.value }

fn sum(list: *Node, count: i32) -> i32 {
    let mut n = list;
    let mut total = 0i32;
    for i in 0..count {
        total += value(n);          // line 5, inline in sum: the third node does not exist
        n = n.next;
    }
    total
}

fn main() -> i64 {
    let list = alloc::<Node>(2);
    list[0] = Node { value: 1, next: &list[1] };
    list[1].value = 2;
    print("the first two: {}", sum(list, 2));
    print("all three: {}",
        sum(list, 3));
    0
}
