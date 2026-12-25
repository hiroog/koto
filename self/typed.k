// Checks the types of koto programs with all files that they use, and prints what it finds: the layout of each
// struct and enum, the value of each constant, the types of functions and statics, or the first error.
//   koto self\typed.k -- examples\count_names.k
//   koto self\typed.k -- --time 200 examples\count_names.k      (200 times: how long the best took, without reading)
// tests/check.rs compares it with what src/codegen.rs finds (src/codegen/trace.rs prints that).
use "lexer.k";
use "ast.k";
use "load.k";
use "types.k";
use "check.k";
use "clif.k";
use "../examples/arena.k";
use "../examples/file.k";
use "../examples/names.k" as map;

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

// a program with all its files
fn read(a: *Arena, path: [u8], text: [u8], p: *Program) -> Result<(), Fault> {
    add_file(a, p, path, text);
    let files = p.files;
    p[0] = read_tree(a, text, 0)?;
    p.files = files;
    load_uses(a, p, false)
}

fn main() -> i64 {
    let mut paths = args();
    let mut rounds = 0;
    if paths.len > 2 && paths[0] == "--time" { rounds = number_in(paths[1]); paths = paths[2..]; }
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    let mut total = 0.0;
    for path in paths {
        let text = match read_file(path) {
            Ok(text) => text,
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        };
        defer free(text.ptr);
        if rounds == 0 { out.format("file {}\n", path); }
        let mut best = 1e9;
        for _ in 0..max(rounds, 1) {
            let mut a = Arena { .. };
            defer release(&a);
            let mut p = Program { .. };
            let mut c = Check { a: &a, p: &p, log: &out, b: cl_open(true, false), .. };
            defer cl_close(c.b);
            if rounds > 0 { c.log = null; }
            let mut done = read(&a, path, text, &p);
            let start = clock();
            if let Ok(_) = done {
                c.t = new_types(&a);
                defer release_check(&c);
                done = check(&c);
            }
            best = min(best, clock() - start);
            if rounds > 0 { continue; }
            if let Err(e) = done { out.format("error {}:{}:{} {}\n", p.files[e.pos.file].path, e.pos.line, e.pos.col, e.why); }
        }
        total += best;
    }
    if rounds > 0 { print("{:.3} ms", total * 1000.0); return 0; }
    print(out[..]);
    0
}
