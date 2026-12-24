// Reads koto source, splits it into tokens and counts how often each name occurs, with a hash table written in koto.
// The hash table is in names.k, the lexer in koto_lexer.k, the memory for the names in arena.k,
// the sort in sort.k, and `read_file` in file.k.
//   koto examples\count_names.k -- examples\scene.k examples\window.k
// Without arguments it reads examples\tokens.k (from the directory above `examples`).
// What follows `//=` on a line is the expected output of that (tests/run.rs checks it, for the JIT and for an exe).
use "names.k" as names;         // `names::release` and `release`, that of arena.k, are two functions
use "koto_lexer.k" as lexer;
use "file.k";
use "arena.k";
use "sort.k";

struct Counts { tokens: i64, names: names::Map<i64>, texts: Arena }       // how often each name occurs

fn count(n: *Counts, source: [u8]) {
    let mut l = lexer::Lexer { text: source.ptr, at: 0 };
    loop {
        match lexer::next(&l) {
            lexer::Token::End => return,
            lexer::Token::Name(s) => names::get_or_keep(&n.names, &n.texts, s, 0)[0] += 1,
            _ => {}
        }
        n.tokens += 1;
    }
}

inline fn more_often(a: names::Entry<i64>, b: names::Entry<i64>) -> bool { a.value > b.value }
inline fn by_name(a: names::Entry<i64>, b: names::Entry<i64>) -> bool { a.key < b.key }

// the names that occur most often (among equals, the one seen first), and the first ones by the alphabet
fn show(n: *Counts, lines: i64) {
    let mut all: Vec<names::Entry<i64>> = Vec::new();      // a copy: the map finds its entries by their places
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
    // each `defer` stands next to what it gives back; they run at every `return`, the last one first
    let mut n = Counts { .. };
    defer { names::release(&n.names); release(&n.texts); }
    let mut paths: Vec<[u8]> = Vec::new();
    defer free(paths.ptr);
    paths.append(args());
    if paths.len == 0 { paths.push("examples/tokens.k"); }
    for path in paths {
        let s = match read_file(path) {
            Ok(s) => s,
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        };
        count(&n, s);
        free(s.ptr);        // the names are kept, not the file
    }
    print("{} tokens, {} different names", n.tokens, n.names.all.len);      //= 1399 tokens, 78 different names
    if let Some(c) = names::get(&n.names, "print") { print("`print` occurs {} times", c[0]); }     //= `print` occurs 9 times
    show(&n, 5);
    //=    33 Token
    //=    30 at
    //=    28 l
    //=    24 n
    //=    23 t
    //= by name: Arrow Count Differ Else End
    0
}
