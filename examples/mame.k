// mame ("bean"), a small script language: numbers, variables and calls of built-in functions.
//   koto examples\mame.k -- examples\mame\numbers.mame     runs a script
//   koto examples\mame.k                                   reads lines from the keyboard, and shows what each gives
// The way of a program: text -> tokens (mame_lexer.k) -> tree (mame_parser.k, mame_ast.k) -> code (mame_compile.k) -> mame_vm.k,
// which runs it. mame_value.k has the values.
use "arena.k";
use "file.k";
use "mame_lexer.k";
use "mame_parser.k";
use "mame_compile.k";
use "mame_value.k";
use "mame_vm.k";
use "mame_windows.k" for windows;
use "mame_linux.k" for linux;

// a line for the standard error, after all that was printed
fn complain(vm: *Vm, text: Format) {
    flush(vm);
    let mut out = Vec<u8>::new();
    defer free(out.ptr);
    out.format("{}\n", text);
    write_text(out[..], true);
}

// None: it did not work, and the reason is written
fn run_text(a: *Arena, vm: *Vm, name: [u8], text: [u8]) -> Option<Value> {
    let program = match parse(a, &vm.globals, text) {
        Ok(program) => program,
        Err(e) => { complain(vm, "{}:{}:{}: {}", name, e.pos.line, e.pos.col, e.why); return None; }
    };
    let result = run(vm, compile(a, name, program));
    if result == None { complain(vm, "{}:{}: {}", name, vm.line, vm.why[..]); }
    flush(vm);
    result
}

fn run_file(a: *Arena, vm: *Vm, path: [u8]) -> i64 {
    let text = match read_file(path) {
        Ok(text) => text,
        Err(why) => { complain(vm, "cannot read {}: {}", path, why); return 2; }
    };
    defer free(text.ptr);
    if run_text(a, vm, path, text) == None { 1 } else { 0 }
}

// one line after the other, until there is no more
fn talk(a: *Arena, vm: *Vm) {
    let mut typed = Vec<u8>::new();
    defer free(typed.ptr);
    let mut used = 0;
    loop {
        write_text("> ", false);
        let mut end = used;
        loop {
            while end < typed.len && typed[end] != '\n' { end += 1; }
            if end < typed.len || !read_more(&typed) { break; }
        }
        if end == typed.len && end == used { write_text("\n", false); return; }
        let line = keep(a, typed[used..end]);       // (the names in it stay)
        used = min(end + 1, typed.len);
        if let Some(v) = run_text(a, vm, "line", line) && v != Value::Nil {
            show(&vm.out, v);
            vm.out.push('\n');
            flush(vm);
        }
    }
}

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut vm = Vm { .. };
    defer release_vm(&vm);
    declare_builtins(&vm.globals, &a);
    let args = args();
    if args.len > 0 { return run_file(&a, &vm, args[0]); }
    talk(&a, &vm);
    0
}
