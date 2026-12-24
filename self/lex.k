// Prints the tokens of koto files, one on a line: where it is, what it is, and its value.
//   koto self\lex.k -- examples\window.k
//   koto self\lex.k -- --time 200 examples\window.k       (reads them 200 times and says how long the best took)
// tests/lexer.rs compares this with what src/lexer.rs gives.
use "lexer.k";
use "../examples/file.k";
use "../examples/arena.k";

// the type at the end of a number
fn show_suffix(out: *Vec<u8>, suffix: Option<Num>) {
    match suffix { Some(n) => out.format(" {}", n), None => out.append(" -") }
}

fn show(out: *Vec<u8>, t: Token) {
    out.format("{}:{} ", t.pos.line, t.pos.col);
    match t.tok {
        Tok::Ident(s) => out.format("Ident {}", s),
        Tok::Int(n, suffix, digits) => { out.format("Int {}", n); show_suffix(out, suffix); out.format(" {}", digits); }
        Tok::Float(x, suffix) => { out.format("Float {:016x}", (&x as *u64)[0]); show_suffix(out, suffix); }       // all bits of it
        Tok::Str(s) => { out.append("Str "); for c in s { out.format("{:02x}", c); } }
        _ => out.format("{}", t.tok),
    }
    out.push('\n');
}

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut paths = args();
    let mut times = 0;
    if paths.len > 2 && paths[0] == "--time" { times = number_in(paths[1]); paths = paths[2..]; }
    let mut sources: Vec<[u8]> = Vec::new();
    defer { for s in sources { free(s.ptr); } free(sources.ptr); }
    for path in paths {
        match read_file(path) {
            Ok(s) => sources.push(s),
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        }
    }
    let mut tokens: Vec<Token> = Vec::new();
    defer free(tokens.ptr);
    if times > 0 {
        let mut best = 1e9;
        let mut count = 0;
        let mut bytes = 0;
        for s in sources { bytes += s.len; }
        for i in 0..times {
            count = 0;
            let start = clock();
            let mut b = Arena { .. };
            for s in sources {
                let mut list: Vec<Token> = Vec::with_capacity(s.len / 3);
                let _ = lex(&b, s, 0, &list);
                count += list.len;
                free(list.ptr);
            }
            release(&b);
            best = min(best, clock() - start);
        }
        print("{} bytes, {} tokens, {:.3} ms", bytes, count, best * 1000.0);
        return 0;
    }
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for s in sources, i in 0.. {
        out.format("file {}\n", paths[i]);
        tokens.len = 0;
        match lex(&a, s, 0, &tokens) {
            Ok(_) => { for t in tokens { show(&out, t); } }
            Err(e) => out.format("error {}:{} {}\n", e.pos.line, e.pos.col, e.why),
        }
    }
    print(out[..]);
    0
}
