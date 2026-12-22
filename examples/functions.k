// Functions as arguments: every `fn` that is not `extern` can take the name of any function. An `inline fn` is
// expanded for the function that is given, and of another `fn` there is one for each function that is given.
// So nothing is called through a pointer, and an `inline fn` given leaves no call at all.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).

// ---- sort

// the largest first stays below its parent: heap sort, no recursion and no memory
inline fn sift<T>(v: [T], from: i64, n: i64, less: fn(T, T) -> bool) {
    let x = v[from];
    let mut at = from;
    loop {
        let mut c = at * 2 + 1;
        if c >= n { break; }
        if c + 1 < n && less(v[c], v[c + 1]) { c += 1; }
        if !less(x, v[c]) { break; }
        v[at] = v[c];
        at = c;
    }
    v[at] = x;
}
// one function for each `T` and `less`: `sort<Word, more_often>` in --asm
fn sort<T>(v: [T], less: fn(T, T) -> bool) {
    let mut k = v.len / 2;
    while k > 0 { k -= 1; sift(v, k, v.len, less); }
    k = v.len;
    while k > 1 {
        k -= 1;
        let top = v[0];
        v[0] = v[k];
        v[k] = top;
        sift(v, 0, k, less);
    }
}

inline fn less<T>(a: T, b: T) -> bool { a < b }
inline fn greater<T>(a: T, b: T) -> bool { a > b }

struct Word { text: [u8], n: i64 }
inline fn more_often(a: Word, b: Word) -> bool { a.n > b.n }
fn by_text(a: Word, b: Word) -> bool { a.text[0] < b.text[0] }

// quick sort: it calls itself with the function that it was given
fn quick_sort<T>(mut v: [T], less: fn(T, T) -> bool) {
    while v.len > 1 {
        let x = v[(v.len - 1) / 2];
        let mut i = 0;
        let mut k = v.len - 1;
        loop {
            while less(v[i], x) { i += 1; }
            while less(x, v[k]) { k -= 1; }
            if i >= k { break; }
            let a = v[i];
            v[i] = v[k];
            v[k] = a;
            i += 1;
            k -= 1;
        }
        // the shorter part by a call and the longer one here: never more than 64 calls deep
        let left = v[0..k + 1];
        let right = v[k + 1..v.len];
        if left.len < right.len { quick_sort(left, less); v = right; } else { quick_sort(right, less); v = left; }
    }
}

// ---- a hash table for keys of any type: `hash` and `same` say how to find them (names.k is one for names)

struct Entry<K, V> { key: K, hash: u64, value: V }
struct Map<K, V> { slots: [u32], all: Vec<Entry<K, V>> }
fn release<K, V>(m: *Map<K, V>) { free(m.slots.ptr); free(m.all.ptr); }
fn grow<K, V>(m: *Map<K, V>) {
    let n = max(m.slots.len * 2, 8);
    free(m.slots.ptr);
    m.slots = alloc::<u32>(n)[0..n];
    for e in m.all, number in 1u32.. {
        let mut at = e.hash as i64 & (n - 1);
        while m.slots[at] != 0 { at = (at + 1) & (n - 1); }
        m.slots[at] = number;
    }
}
// The value of a key; a new one gets `value`. The pointer is good until the next one is added.
inline fn get_or_add<K, V>(m: *Map<K, V>, key: K, value: V, hash: fn(K) -> u64, same: fn(K, K) -> bool) -> *V {
    if m.all.len * 4 >= m.slots.len * 3 { grow(m); }
    let h = hash(key);
    let last = m.slots.len - 1;
    let mut at = h as i64 & last;
    while m.slots[at] != 0 {
        let k = m.slots[at] as i64 - 1;
        if m.all[k].hash == h && same(m.all[k].key, key) { return &m.all[k].value; }
        at = (at + 1) & last;
    }
    m.all.push(Entry { key: key, hash: h, value: value });
    m.slots[at] = m.all.len as u32;
    &m.all[m.all.len - 1].value
}

struct Cell { x: i32, y: i32 }
fn cell_hash(c: Cell) -> u64 {
    let h = (((c.x as u32) as u64) << 32 | ((c.y as u32) as u64)) * 0x9E37_79B9_7F4A_7C15u64;
    h ^ (h >> 32)
}
inline fn same_cell(a: Cell, b: Cell) -> bool { a.x == b.x && a.y == b.y }
fn visits(m: *Map<Cell, i64>, c: Cell) -> *i64 { get_or_add(m, c, 0, cell_hash, same_cell) }

// ---- given on, and with the types found from the function

inline fn map<A, B>(x: Option<A>, f: fn(A) -> B) -> Option<B> { if let Some(a) = x { Some(f(a)) } else { None } }
inline fn twice<T>(f: fn(T) -> T, x: T) -> T { f(f(x)) }
inline fn twice_in<T>(x: Option<T>, f: fn(T) -> T) -> Option<T> { map(map(x, f), f) }
fn half(x: i32) -> f64 { x as f64 / 2.0 }
fn next(x: i32) -> i32 { x + 1 }

// ---- without types as parameters

// `f` can be a koto function, or the address of an `extern fn`: then it is called through the pointer
fn integral(from: f64, to: f64, f: fn(f64) -> f64) -> f64 {
    let step = (to - from) / 1000.0;
    let mut sum = 0.0;
    for i in 0..1000 { sum += f(from + (i as f64 + 0.5) * step); }
    sum * step
}
inline fn square(x: f64) -> f64 { x * x }
extern fn cube(x: f64) -> f64 { x * x * x }

// no `extern fn` can take a `[u8]`, so there is no pointer to such a function: only names can be given
fn count_words(text: [u8], want: fn([u8]) -> bool) -> i64 {
    let mut n = 0;
    let mut start = 0;
    for i in 0..text.len + 1 {
        if i == text.len || text[i] == ' ' {
            if i > start && want(text[start..i]) { n += 1; }
            start = i + 1;
        }
    }
    n
}
fn is_long(w: [u8]) -> bool { w.len > 3 }
inline fn has_capital(w: [u8]) -> bool { w[0] >= 'A' && w[0] <= 'Z' }

fn main() {
    let mut a = [5, 3, 9, -1, 3];
    sort(a[..], less);
    print("{} {} {} {} {}", a[0], a[1], a[2], a[3], a[4]);          //= -1 3 3 5 9
    let mut words = [Word { text: "fn", n: 4 }, Word { text: "let", n: 9 }, Word { text: "if", n: 7 }];
    sort(words[..], more_often);
    for w in words { print("{:3} {}", w.n, w.text); }
    //=   9 let
    //=   7 if
    //=   4 fn
    quick_sort(a[..], greater);
    print("{} {} {} {} {}", a[0], a[1], a[2], a[3], a[4]);          //= 9 5 3 3 -1
    quick_sort(words[..], by_text);
    print("{} {} {}", words[0].text, words[1].text, words[2].text); //= fn if let
    let mut many = alloc::<i32>(10000)[0..10000];
    defer free(many.ptr);
    let mut r = 1u32;
    for mut x in many { r = r * 1664525 + 1013904223; x = (r >> 8) as i32 % 5000; }
    quick_sort(many, less);
    let mut wrong = 0;
    for i in 1..many.len { if many[i] < many[i - 1] { wrong += 1; } }
    print("{} wrong", wrong);                                       //= 0 wrong

    // a walk on a grid: how often is each cell visited?
    let mut m: Map<Cell, i64> = Map { .. };
    defer release(&m);
    let mut c = Cell { x: 0, y: 0 };
    for i in 0..1000 {
        visits(&m, c)[0] += 1;
        if i % 3 == 0 { c.x = (c.x + 1) % 5; } else { c.y = (c.y + 3) % 4; }
    }
    print("{} cells, {} times at the start", m.all.len, visits(&m, Cell { x: 0, y: 0 })[0]);        //= 20 cells, 67 times at the start

    if let Some(x) = map(Some(5), half) { print(x); }               //= 2.5
    if let Some(x) = twice_in(Some(5), next) { print(x); }          //= 7
    print(twice(next, 1));                                          //= 3

    print("{:.3} {:.3}", integral(0.0, 3.0, square), integral(0.0, 2.0, cube));     //= 9.000 4.000
    let text: [u8] = "Alice was beginning to get very tired of sitting by Bob";
    print("{} long, {} with a capital", count_words(text, is_long), count_words(text, has_capital));        //= 5 long, 2 with a capital
}
