// Makes an executable for Linux of an object file with `cc` (gcc or clang), in koto: src/link_linux.rs. `cc` knows where the
// C library is, and what starts our `main`. (link_windows.k does it on Windows.)
use "lists.k";
use "load.k";
use "text.k";
use "process_linux.k";
use "system_linux.k";
use "clif.k";
use "../examples/arena.k";
use "../examples/file.k";

extern fn getpid() -> i32;
extern fn unlink(path: *u8) -> i32;

static USAGE: [u8] = """
usage:
  koto build <file.k> [-o out] [--time] [--opt=none|speed] [--clif] [--asm] [--verify]
        write an executable for Linux (x86-64), linked with `cc`; with `-o out.o` an object file
""";

// Makes `to` of `bytes`, an object file. `libs`: those that the program names (`extern "m" fn ..`). `lld` and `gui` are for
// Windows. The object file and the runtime are files beside the executable while `cc` runs. Ok: how long it took, for --time.
// Err: all that `cc` said.
fn link(a: *Arena, bytes: [u8], to: [u8], libs: [[u8]], lld: bool, gui: bool) -> Result<[u8], [u8]> {
    let start = clock();
    let mut runtime: [u8] = none();
    cl_runtime(&runtime);
    let name = trimmed(to, 0);
    let obj = format(room, a, "{}.{}.o", name, getpid());
    let rt = format(room, a, "{}.{}.rt.o", name, getpid());
    defer { unlink(with_zero(a, obj)); unlink(with_zero(a, rt)); }
    if let Err(why) = write_file(obj, bytes) { return Err(format(room, a, "cannot write {}: {}", obj, why)); }
    if let Err(why) = write_file(rt, runtime) { return Err(format(room, a, "cannot write {}: {}", rt, why)); }

    let mut args: [[u8]] = none();
    // without the parts of the runtime that the program does not use
    let always: [[u8]; 5] = [obj, rt, "-Wl,--gc-sections", "-o", to];
    for x in always { add(a, &args, x); }
    for x in libs { add(a, &args, format(room, a, "-l{}", x)); }
    // `extern fn cos(..)` without a library is a function of the C runtime. Here, those for floats are in a library of their own.
    add(a, &args, "-lm");
    match run_program(a, "cc", args) {
        Err(why) => Err(format(room, a, "cannot run `cc`: {} (install gcc or clang)", why)),
        Ok(ran) => {
            if ran.code != 0 { return Err(format(room, a, "link failed:\n{}{}", lossy(a, ran.out), lossy(a, ran.error))); }
            Ok(format(room, a, "write and link {:.3} ms", (clock() - start) * 1000.0))
        }
    }
}
