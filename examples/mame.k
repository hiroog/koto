// mame ("bean"), a small script language: numbers, strings, lists, dicts, and functions that keep the variables around them.
//   koto examples\mame.k -- examples\mame\numbers.mame     runs a script
//   (--stats before the name: what the garbage collector did; --stress: it runs as often as it can, for tests)
//   koto examples\mame.k                                   reads lines from the keyboard, and shows what each gives
// The way of a program: text -> tokens (mame_lexer.k) -> tree (mame_parser.k, mame_ast.k) -> code (mame_code.k, mame_compile.k) ->
// mame_vm.k, which runs it. mame_value.k, mame_heap.k and mame_dict.k have the values, and mame_builtin.k the functions that are always there.
use "arena.k";
use "file.k";
use "mame_lexer.k";
use "mame_parser.k";
use "mame_compile.k";
use "mame_value.k";
use "mame_vm.k";
use "mame_heap.k";
use "mame_builtin.k";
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
    if result == None { complain(vm, "{}", vm.why[..]); }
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
    loop {
        write_text("> ", false);
        let Some(line) = next_line(vm) else { write_text("\n", false); return; };
        // (the names in it stay)
        if let Some(v) = run_text(a, vm, "line", keep(a, line)) && v != Value::Nil {
            show(&vm.out, v);
            vm.out.push('\n');
            flush(vm);
        }
    }
}

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut args = args();
    let stress = args.len > 0 && args[0] == "--stress";
    if stress { args = args[1..]; }
    let stats = args.len > 0 && args[0] == "--stats";
    if stats { args = args[1..]; }
    let mut vm = Vm { heap: new_heap(stress), .. };
    defer release_vm(&vm);
    declare_builtins(&vm.globals, &a);
    let mut code = 0;
    if args.len > 0 { vm.args = args[1..]; code = run_file(&a, &vm, args[0]); } else { talk(&a, &vm); }
    if stats {
        let h = &vm.heap;
        complain(&vm, "{} collections, {:.1} ms, the longest {:.2} ms; {} KB in blocks", h.count, h.time * 1000.0, h.longest * 1000.0, h.blocks.len * BLOCK / 1024);
    }
    code
}
