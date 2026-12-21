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
    _fseeki64(f, 0, 2);
    let size = max(_ftelli64(f), 0);
    _fseeki64(f, 0, 0);
    let text = alloc::<u8>(size + 1);
    let got = fread(text, 1, size, f);
    fclose(f);
    Some(text[0..got])
}

struct Counts { tokens: i64, names: Names, of: Vec<i64> }      // of[k]: how often name k occurs

fn count(n: *Counts, source: [u8]) {
    let mut l = Lexer { text: source.ptr, at: 0 };
    loop {
        match next(&l) {
            Token::End => return,
            Token::Name(s) => {
                let k = number_of(&n.names, s);
                if k == n.of.len { n.of.push(0); }
                n.of[k] += 1;
            }
            _ => {}
        }
        n.tokens += 1;
    }
}

// the names that occur most often; among equals, the one seen first
fn show(n: *Counts, lines: i64) {
    for line in 0..min(lines, n.of.len) {
        let mut best = 0;
        for c in n.of, k in 0.. { if c > n.of[best] { best = k; } }
        print("{:5} {}", n.of[best], n.names.all[best].text);
        n.of[best] = 0;
    }
}

fn main() -> i64 {
    setlocale(0, ".UTF8");          // file names are UTF-8, also for `fopen`
    let mut n = Counts { .. };
    let mut paths: Vec<*u8> = Vec::new();
    for a in args() { paths.push(a.ptr); }
    if paths.len == 0 { paths.push("examples/tokens.k"); }
    for path in paths {
        let Some(s) = read_file(path) else { print("cannot read {}", path); return 1; };
        count(&n, s);                   // the names point into the text, so it is not freed
    }
    print("{} tokens, {} different names", n.tokens, n.names.all.len);      //= 990 tokens, 57 different names
    match find(&n.names, "print") {
        Some(k) => print("`print` occurs {} times", n.of[k]),                   //= `print` occurs 6 times
        None => print("no `print`"),
    }
    show(&n, 5);
    //=    31 Token
    //=    28 l
    //=    26 at
    //=    24 n
    //=    21 t
    0
}
