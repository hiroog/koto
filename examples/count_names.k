// Reads koto source, splits it into tokens and counts how often each name occurs, with a hash table written in koto.
// The hash table is in names.k, the lexer in koto_lexer.k, the memory for the names in arena.k, the sort in sort.k.
//   koto examples\count_names.k -- examples\scene.k examples\window.k
// Without arguments it reads examples\tokens.k (from the directory above `examples`).
// What follows `//=` on a line is the expected output of that (tests/run.rs checks it, for the JIT and for an exe).
use "names.k";
use "koto_lexer.k";
use "arena.k";
use "sort.k";

extern fn setlocale(category: i32, name: *u8) -> *u8;
extern fn fopen(path: *u8, mode: *u8) -> *void;
extern fn fread(to: *u8, size: i64, n: i64, f: *void) -> i64;
extern fn fclose(f: *void) -> i32;
extern fn _fseeki64(f: *void, at: i64, from: i32) -> i32;
extern fn _ftelli64(f: *void) -> i64;

// All of a file, or None if it cannot be opened. There is a NUL after it: `alloc` gives zeros. `free(text.ptr)` when done.
fn read_file(path: *u8) -> Option<[u8]> {
    let f = fopen(path, "rb");
    if f == null { return None; }
    defer fclose(f);
    _fseeki64(f, 0, 2);
    let size = max(_ftelli64(f), 0);
    _fseeki64(f, 0, 0);
    let text = alloc::<u8>(size + 1);
    Some(text[0..fread(text, 1, size, f)])
}

struct Counts { tokens: i64, names: Map<i64>, texts: Arena }       // how often each name occurs

fn count(n: *Counts, source: [u8]) {
    let mut l = Lexer { text: source.ptr, at: 0 };
    loop {
        match next(&l) {
            Token::End => return,
            Token::Name(s) => get_or_keep(&n.names, &n.texts, s, 0)[0] += 1,
            _ => {}
        }
        n.tokens += 1;
    }
}

inline fn more_often(a: Entry<i64>, b: Entry<i64>) -> bool { a.value > b.value }
inline fn by_name(a: Entry<i64>, b: Entry<i64>) -> bool { a.key < b.key }

// the names that occur most often (among equals, the one seen first), and the first ones by the alphabet
fn show(n: *Counts, lines: i64) {
    let mut all: Vec<Entry<i64>> = Vec::new();      // a copy: the map finds its entries by their places
    defer free(all.ptr);
    all.append(n.names.all[..]);
    let lines = min(lines, all.len);
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    sort(all[..], more_often);
    for e in all[..lines] { out.format("{:5} {}\n", e.value, e.key); }
    sort(all[..], by_name);
    out.append("by name:");
    for e in all[..lines] { out.push(' '); out.append(e.key); }
    print(out[..]);
}

fn main() -> i64 {
    setlocale(0, ".UTF8");          // file names are UTF-8, also for `fopen`
    // each `defer` stands next to what it gives back; they run at every `return`, the last one first
    let mut n = Counts { .. };
    defer { release(&n.names); free_all(&n.texts); }
    let mut paths: Vec<*u8> = Vec::new();
    defer free(paths.ptr);
    for a in args() { paths.push(a.ptr); }
    if paths.len == 0 { paths.push("examples/tokens.k"); }
    for path in paths {
        let Some(s) = read_file(path) else { print("cannot read {}", path); return 1; };
        count(&n, s);
        free(s.ptr);        // the names are kept, not the file
    }
    print("{} tokens, {} different names", n.tokens, n.names.all.len);      //= 1400 tokens, 78 different names
    if let Some(c) = get(&n.names, "print") { print("`print` occurs {} times", c[0]); }     //= `print` occurs 9 times
    show(&n, 5);
    //=    33 Token
    //=    30 at
    //=    28 l
    //=    24 n
    //=    23 t
    //= by name: Arrow Count Differ Else End
    0
}
