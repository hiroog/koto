// Reads koto source, splits it into tokens and counts how often each name occurs, with a hash table written in koto.
//   koto examples\count_names.k -- examples\scene.k examples\window.k
// Without arguments it reads examples\tokens.k (from the directory above `examples`).
// What follows `//=` on a line is the expected output of that (tests/run.rs checks it, for the JIT and for an exe).
extern fn setlocale(category: i32, name: *u8) -> *u8;
extern fn fopen(path: *u8, mode: *u8) -> *void;
extern fn fread(to: *u8, size: i64, n: i64, f: *void) -> i64;
extern fn fclose(f: *void) -> i32;
extern fn _fseeki64(f: *void, at: i64, from: i32) -> i32;
extern fn _ftelli64(f: *void) -> i64;

// ---- files

enum File { Missing, Text([u8]) }

// All of a file, with a NUL after it: `alloc` gives zeros. `free(text.ptr)` when done.
fn read_file(path: *u8) -> File {
    let f = fopen(path, "rb");
    if f == null { return File::Missing; }
    _fseeki64(f, 0, 2);
    let size = max(_ftelli64(f), 0);
    _fseeki64(f, 0, 0);
    let text = alloc::<u8>(size + 1);
    let got = fread(text, 1, size, f);
    fclose(f);
    File::Text(text[0..got])
}

// ---- a hash table: name -> number

// The names are numbered in the order in which they are first seen, so what belongs to a
// name can be in any array with that index. `slots` is searched from the place that the
// hash gives until the name or a 0 is found; its length is a power of two.
struct Name { text: [u8], hash: u64 }
struct Names {
    slots: [u32],           // number + 1, or 0
    all: Vec<Name>,
}

// 8 bytes at a time; the last piece may overlap the one before it
fn hash(s: [u8]) -> u64 {
    let k = 0x9E37_79B9_7F4A_7C15u64;
    let mut h = s.len as u64;
    if s.len >= 8 {
        let mut at = 0;
        while at + 8 < s.len {
            h = (h ^ (&s[at] as *u64)[0]) * k;
            h = h ^ (h >> 32);
            at += 8;
        }
        h = h ^ (&s[s.len - 8] as *u64)[0];
    } else if s.len >= 4 {
        h = h ^ ((&s[0] as *u32)[0] as u64) ^ (((&s[s.len - 4] as *u32)[0] as u64) << 32);
    } else if s.len > 0 {
        h = h ^ ((s[0] as u64) << 8) ^ ((s[s.len / 2] as u64) << 16) ^ ((s[s.len - 1] as u64) << 24);
    }
    h = h * k;
    h ^ (h >> 32)
}

// twice as many slots; the names stay where they are
fn grow(m: *Names) {
    let n = max(m.slots.len * 2, 64);
    free(m.slots.ptr);
    m.slots = alloc::<u32>(n)[0..n];
    for name in m.all, number in 1u32.. {
        let mut at = name.hash as i64 & (n - 1);
        while m.slots[at] != 0 { at = (at + 1) & (n - 1); }
        m.slots[at] = number;
    }
}

// The number of a name; a new one gets the next number. The text is not copied.
fn number_of(m: *Names, text: [u8]) -> i64 {
    // at most 3/4 full, so there is always a 0 to find
    if m.all.len * 4 >= m.slots.len * 3 { grow(m); }
    let h = hash(text);
    let last = m.slots.len - 1;
    let mut at = h as i64 & last;
    while m.slots[at] != 0 {
        let k = m.slots[at] as i64 - 1;
        if m.all[k].hash == h && m.all[k].text == text { return k; }
        at = (at + 1) & last;
    }
    m.all.push(Name { text: text, hash: h });
    m.slots[at] = m.all.len as u32;
    m.all.len - 1
}

// ---- tokens

enum Token { End, Name([u8]), Key([u8]), Number, Text, Sign([u8]) }

struct Lexer { text: *u8, at: i64 }

fn word(s: [u8]) -> Token {
    match s {
        "as" | "break" | "const" | "continue" | "else" | "enum" | "extern" | "false" | "fn" | "for" | "if" | "in" | "inline"
        | "let" | "loop" | "match" | "mut" | "null" | "return" | "static" | "struct" | "true" | "while" => Token::Key(s),
        _ => Token::Name(s),
    }
}

fn in_name(c: u8) -> bool { match c { '0'..='9' | 'A'..='Z' | '_' | 'a'..='z' => true, _ => false } }

fn next(l: *Lexer) -> Token {
    let t = l.text;
    // spaces and comments
    loop {
        match t[l.at] {
            ' ' | '\t' | '\n' | '\r' => l.at += 1,
            '/' => {
                if t[l.at + 1] != '/' { break; }
                while t[l.at] != 0 && t[l.at] != '\n' { l.at += 1; }
            }
            _ => break,
        }
    }
    let start = l.at;
    let c = t[start];
    match c {
        0 => Token::End,
        '0'..='9' => {
            // 12, 0xFFu8, 1.5f32, 1e-3; but `0..n` and `a.0.b` have no fraction
            let hex = t[start + 1] == 'x';
            while in_name(t[l.at]) || !hex && t[l.at] == '-' && t[l.at - 1] == 'e' { l.at += 1; }
            if t[l.at] == '.' && t[l.at + 1] >= '0' && t[l.at + 1] <= '9' {
                l.at += 1;
                while in_name(t[l.at]) || t[l.at] == '-' && t[l.at - 1] == 'e' { l.at += 1; }
            }
            Token::Number
        }
        'A'..='Z' | '_' | 'a'..='z' => {
            while in_name(t[l.at]) { l.at += 1; }
            word(t[start..l.at])
        }
        '"' | '\'' => {
            // three quotes end at three quotes
            let long = c == '"' && t[start + 1] == '"' && t[start + 2] == '"';
            l.at += if long { 3 } else { 1 };
            while t[l.at] != 0 {
                if t[l.at] == '\\' && t[l.at + 1] != 0 { l.at += 2; continue; }
                if t[l.at] == c && (!long || t[l.at + 1] == '"' && t[l.at + 2] == '"') {
                    l.at += if long { 3 } else { 1 };
                    break;
                }
                l.at += 1;
            }
            Token::Text
        }
        _ => {
            l.at += match t[start..start + 2] {
                "::" | "->" | "=>" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "<<" | ">>" | "+=" | "-=" | "*=" | "/=" => 2,
                ".." => if t[start + 2] == '=' { 3 } else { 2 },
                _ => 1,
            };
            Token::Sign(t[start..l.at])
        }
    }
}

// ----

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
        match read_file(path) {
            File::Text(s) => count(&n, s),      // the names point into the text, so it is not freed
            File::Missing => { print("cannot read {}", path); return 1; }
        }
    }
    print("{} tokens, {} different names", n.tokens, n.names.all.len);      //= 992 tokens, 57 different names
    show(&n, 5);
    //=    31 Token
    //=    28 l
    //=    26 at
    //=    24 n
    //=    21 t
    0
}
