// Reads koto source, splits it into tokens and counts how often each name occurs, with a hash table written in koto.
// The hash table is in names.k, the lexer in koto_lexer.k.
//   koto examples\count_names.k -- examples\scene.k examples\window.k
// Without arguments it reads examples\tokens.k (from the directory above `examples`).
// What follows `//=` on a line is the expected output of that (tests/run.rs checks it, for the JIT and for an exe).
use "names.k";
use "koto_lexer.k";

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

struct Counts { tokens: i64, names: Map<i64> }      // how often each name occurs

fn count(n: *Counts, source: [u8]) {
    let mut l = Lexer { text: source.ptr, at: 0 };
    loop {
        match next(&l) {
            Token::End => return,
            Token::Name(s) => get_or_add(&n.names, s, 0)[0] += 1,
            _ => {}
        }
        n.tokens += 1;
    }
}

// the names that occur most often; among equals, the one seen first
fn show(n: *Counts, lines: i64) {
    let all = n.names.all;
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for line in 0..min(lines, all.len) {
        let mut best = &all[0];
        for e in all { if e.value > best.value { best = &e; } }
        out.format("{:5} {}\n", best.value, best.key);
        best.value = 0;
    }
    if out.len > 0 { print(out[..out.len - 1]); }
}

fn main() -> i64 {
    setlocale(0, ".UTF8");          // file names are UTF-8, also for `fopen`
    // each `defer` stands next to what it gives back; they run at every `return`, the last one first
    let mut texts: Vec<[u8]> = Vec::new();      // the names point into them
    defer { for t in texts { free(t.ptr); } free(texts.ptr); }
    let mut n = Counts { .. };
    defer release(&n.names);
    let mut paths: Vec<*u8> = Vec::new();
    defer free(paths.ptr);
    for a in args() { paths.push(a.ptr); }
    if paths.len == 0 { paths.push("examples/tokens.k"); }
    for path in paths {
        let Some(s) = read_file(path) else { print("cannot read {}", path); return 1; };
        texts.push(s);
        count(&n, s);
    }
    print("{} tokens, {} different names", n.tokens, n.names.all.len);      //= 1400 tokens, 78 different names
    if let Some(c) = get(&n.names, "print") { print("`print` occurs {} times", c[0]); }     //= `print` occurs 9 times
    show(&n, 5);
    //=    33 Token
    //=    30 at
    //=    28 l
    //=    24 n
    //=    23 t
    0
}
