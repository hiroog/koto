// Compiles a koto program with all files that it uses to an object file, or prints the first error.
//   koto self\gen.k -- examples\count_names.k count_names.obj      (or several such pairs)
//   koto self\gen.k -- --time 20 examples\count_names.k        (20 times: how long the best took, without reading)
// Options before the names: --target=linux (or windows), --debug, --opt=none, --verify, --clif, --asm, as those of the compiler in Rust.
// It is the same file, byte for byte, as src/codegen.rs makes (tests/gen.rs). It needs koto_clif.dll, see clif.k.
use "lexer.k";
use "ast.k";
use "load.k";
use "types.k";
use "check.k";
use "object.k";
use "clif.k";
use "../examples/arena.k";
use "../examples/file.k";
use "system_windows.k" for windows;
use "system_linux.k" for linux;

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

fn main() -> i64 {
    let mut rest = args();
    let mut speed = true;
    let mut debug = false;
    let mut linux = host() == Target::Linux;
    let mut rounds = 0;
    let mut s = Settings { .. };
    while rest.len > 0 {
        match rest[0] {
            "--debug" => debug = true,
            "--target=linux" => linux = true,
            "--target=windows" => linux = false,
            "--opt=none" => speed = false,
            "--verify" => s.verify = true,
            "--clif" => s.show = s.show | 1,
            "--asm" => s.show = s.show | 2,
            "--time" => { if rest.len > 1 { rounds = number_in(rest[1]); rest = rest[1..]; } }
            _ => break,
        }
        rest = rest[1..];
    }
    if rest.len == 0 || rest.len % 2 == 1 && rounds == 0 { print("usage: gen [options] program.k program.obj .."); return 1; }
    if rounds > 0 { for path in rest { if !compile(path, "", linux, speed, debug, s, rounds) { return 1; } } return 0; }
    let mut code = 0;
    for k in 0..rest.len / 2 { if !compile(rest[2 * k], rest[2 * k + 1], linux, speed, debug, s, 1) { code = 1; } }
    code
}

// `to`: the object file, or empty: how long it takes is printed. false: there was an error, which is printed.
fn compile(path: [u8], to: [u8], linux: bool, speed: bool, debug: bool, s: Settings, rounds: i64) -> bool {
    let text = match read_file(path) {
        Ok(text) => text,
        Err(why) => { print("cannot read {}: {}", path, why); return false; }
    };
    defer free(text.ptr);
    let mut best = 1e9;
    let mut n = Counts { .. };
    for _ in 0..rounds {
        let mut a = Arena { .. };
        defer release(&a);
        let mut p = Program { .. };
        let mut done = read_program(&a, path, text, if linux { Target::Linux } else { Target::Windows }, &p);
        let start = clock();
        let mut c = Check { a: &a, p: &p, linux: linux, debug: debug, b: cl_open(linux, speed, s.verify), .. };
        defer cl_close(c.b);
        if let Ok(_) = done {
            c.t = new_types(&a);
            defer release_check(&c);
            done = check(&c);
            if let Ok(_) = done {
                n = Counts { .. };
                let bytes = make_object(&c, s, &n);
                best = min(best, clock() - start);
                if to.len > 0 && let Err(why) = write_file(to, bytes) { print("cannot write {}: {}", to, why); return false; }
            }
        }
        if let Err(e) = done { print("error: {}:{}:{}: {}", p.files[e.pos.file].path, e.pos.line, e.pos.col, e.why); return false; }
    }
    if to.len == 0 { print("{}: {:.3} ms, {} functions, {} bytes of code", path, best * 1000.0, n.fns, n.bytes); }
    true
}
