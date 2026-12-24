// Prints the syntax trees of koto files.
//   koto self\parse.k -- examples\window.k
//   koto self\parse.k -- --time 200 examples\window.k     (parses them 200 times and says how long the best took)
// tests/parser.rs compares it with what src/parser.rs gives.
use "lexer.k";
use "ast.k";
use "parser.k";
use "show.k";
use "../examples/file.k";
use "../examples/arena.k";

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

// lexes and parses it: the two times are added to `times`
fn read(a: *Arena, source: [u8], times: *[f64; 2]) -> Result<Program, Fault> {
    let start = clock();
    let mut tokens: Vec<Token> = Vec::with_capacity(source.len / 3);
    defer free(tokens.ptr);
    lex(a, source, 0, &tokens)?;
    let between = clock();
    let tree = parse(a, tokens[..])?;
    times[0][0] += between - start;
    times[0][1] += clock() - between;
    Ok(tree)
}

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut paths = args();
    let mut rounds = 0;
    if paths.len > 2 && paths[0] == "--time" { rounds = number_in(paths[1]); paths = paths[2..]; }
    let mut sources: Vec<[u8]> = Vec::new();
    defer { for s in sources { free(s.ptr); } free(sources.ptr); }
    for path in paths {
        match read_file(path) {
            Ok(s) => sources.push(s),
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        }
    }
    if rounds > 0 {
        let mut best = [1e9; 2];
        for _ in 0..rounds {
            let mut times = [0.0; 2];
            let mut b = Arena { .. };
            for s in sources { let _ = read(&b, s, &times); }
            release(&b);
            for k in 0..2 { best[k] = min(best[k], times[k]); }
        }
        print("lexer {:.3} ms, parser {:.3} ms", best[0] * 1000.0, best[1] * 1000.0);
        return 0;
    }
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    let mut times = [0.0; 2];
    for s in sources, i in 0.. {
        out.format("file {}\n", paths[i]);
        match read(&a, s, &times) {
            Ok(p) => show(&out, p),
            Err(e) => out.format("error {}:{} {}\n", e.pos.line, e.pos.col, e.why),
        }
    }
    print(out[..]);
    0
}
