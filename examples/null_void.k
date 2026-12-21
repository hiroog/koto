// `null` and `*void`. Expected output in comments. Runs the same under JIT and as an exe.
struct Node { value: i32, next: *Node }
struct Slot { data: *void, on_use: fn(*void) -> i32 }

extern fn memcpy(dst: *void, src: *void, n: u64) -> *void;
extern fn memset(p: *void, byte: i32, n: u64) -> *void;
extern fn qsort(base: *void, n: u64, size: u64, cmp: fn(*void, *void) -> i32);

extern fn by_value(a: *void, b: *void) -> i32 { (a as *i32)[0] - (b as *i32)[0] }
extern fn use_node(p: *void) -> i32 { (p as *Node).value }

static mut list: *Node = null;
static empty: Slot = Slot { data: null, on_use: null };
static text: *void = "koto";

fn push(value: i32) {
    let n = alloc::<Node>(1);
    n[0] = Node { value: value, next: list };
    list = n;
}
fn find(value: i32) -> *Node {                      // null if there is none
    let mut n = list;
    while n != null && n.value != value { n = n.next; }
    n
}
fn erase(p: *void) -> *void { p }
fn first(a: *void, b: *i32) -> *void { if a == null { b } else { a } }

fn main() -> i64 {
    // null takes its type from the context: comparisons, arguments, fields, returns
    print(list == null);                            // 1
    push(1); push(2); push(3);
    print(list != null); print(null == list);       // 1 0
    print(find(2).value); print(find(9) == null);   // 2 1
    let mut p: *Node = null;
    print(p as i64);                                // 0
    p = find(3);
    p.next = null;
    print(find(1) == null);                         // 1
    print(empty.data == null && empty.on_use == null);  // 1
    let q = null as *i32;
    print(q == null);                               // 1

    // any *T is accepted where a *void is wanted; back again needs `as`
    let a = [40i32, 10, 30, 20];
    let mut b: [i32; 4] = [0; 4];
    memcpy(&b[0], &a[0], size_of::<[i32; 4]>());
    qsort(&b[0], 4, 4, by_value);
    print(b[0]); print(b[3]);                       // 10 40
    memcpy(&b[0], &a[0] + 1, 8);                    // `+ 1` steps over an i32
    print(b[0]); print(b[1]);                       // 10 30
    let s = Slot { data: p, on_use: use_node };
    print(s.on_use(s.data));                        // 3
    print(s.data == p); print(p == s.data);         // 1 1
    let v: *void = &b[0];
    print(erase(v) == erase(&b[0]));                // 1
    print((first(null, &b[1]) as *i32)[0]);         // 30
    print((text as *u8)[1]);                        // 111 ('o')
    print(memset(p, 0, 4) == p); print(p.value);    // 1 0
    print(size_of::<*void>());                      // 8
    0
}
