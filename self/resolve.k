// Prints the trees of koto programs with all files that they use, after it is decided what each name means.
//   koto self\resolve.k -- examples\count_names.k
//   koto self\resolve.k -- --bind examples\window.k       (as `koto bind` reads it: without the file that it writes)
//   koto self\resolve.k -- --target=linux examples\window.k      (before --bind and --time)
//   koto self\resolve.k -- --time 200 examples\count_names.k      (200 times: how long the best took)
// tests/names.rs compares it with what src/main.rs and src/names.rs give.
use "lexer.k";
use "ast.k";
use "load.k";
use "names.k";
use "show.k";
use "../examples/arena.k";
use "../examples/file.k";
use "system_windows.k" for windows;
use "system_linux.k" for linux;

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

// a program with all its files
fn read(a: *Arena, path: [u8], text: [u8], target: Target, binding: bool, p: *Program) -> Result<(), Fault> {
    add_file(a, p, path, text);
    let files = p.files;
    p[0] = read_tree(a, text, 0)?;
    p.files = files;
    load_uses(a, p, target, binding)
}

fn main() -> i64 {
    let mut paths = args();
    let mut rounds = 0;
    let mut binding = false;
    let mut target = host();
    if paths.len > 0 && paths[0] == "--target=linux" { target = Target::Linux; paths = paths[1..]; }
    if paths.len > 0 && paths[0] == "--bind" { binding = true; paths = paths[1..]; }
    if paths.len > 2 && paths[0] == "--time" { rounds = number_in(paths[1]); paths = paths[2..]; }
    let mut out = Vec<u8>::new();
    defer free(out.ptr);
    let mut total = 0.0;
    for path in paths {
        let text = match read_file(path) {
            Ok(text) => text,
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        };
        defer free(text.ptr);
        let mut best = 1e9;
        for _ in 0..rounds {
            let mut a = Arena { .. };
            let mut p = Program { .. };
            let start = clock();
            let _ = read(&a, path, text, target, binding, &p);
            best = min(best, clock() - start);
            release(&a);
        }
        if rounds > 0 { total += best; continue; }
        let mut a = Arena { .. };
        defer release(&a);
        let mut p = Program { .. };
        out.format("file {}\n", path);
        match read(&a, path, text, target, binding, &p) {
            Ok(_) => show(&out, p),
            Err(e) => out.format("error {}:{}:{} {}\n", p.files[e.pos.file].path, e.pos.line, e.pos.col, e.why),
        }
    }
    if rounds > 0 { print("{:.3} ms", total * 1000.0); return 0; }
    print(out[..]);
    0
}
