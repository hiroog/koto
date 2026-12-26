// The object file, in koto: the end of `lower_program` and `compile_object` in src/codegen.rs. check.k has made code for
// all functions; those that are used become machine code here.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "check.k";
use "emit.k";
use "clif.k";
use "../examples/arena.k";

// a string literal: with a zero behind it
fn define_string(c: *Check, id: u32, bytes: [u8]) {
    let all = room::<u8>(c.a, bytes.len + 1);
    memcpy(all.ptr, bytes.ptr, bytes.len);
    cl_define_text(c.b, id, all.ptr, all.len);
}

// Which functions are used: `c.roots`, and what the used ones call or take the address of.
fn mark_used(c: *Check) {
    let mut n = 0;
    for l in c.lowered { n = max(n, l.f.id as i64 + 1); }
    let index = room::<*Lowered>(c.a, n);
    for mut l in c.lowered { index[l.f.id] = &l; }
    let mut todo = keep(c.a, c.roots);
    while todo.len > 0 {
        let id = todo[todo.len - 1];
        todo = todo[..todo.len - 1];
        if id as i64 >= n { continue; }             // (a function of C or of the runtime is not in `index`)
        let l = index[id];
        if l == null { continue; }
        if l.used { continue; }
        l.used = true;
        let all = room::<u32>(c.a, cl_used_by(l.code, null, 0));
        cl_used_by(l.code, all.ptr, all.len);
        let more = room::<u32>(c.a, todo.len + all.len);
        memcpy(more.ptr, todo.ptr, todo.len * 4);
        memcpy(&more[todo.len], all.ptr, all.len * 4);
        todo = more;
    }
}

struct Settings { verify: bool, show: u8 }      // show: 1: Cranelift's IR, 2: the machine code
struct Counts { bytes: i64, fns: i64 }

// for the report of a crash: the functions that have code, and each `inline fn` that is in one
fn crash_table(c: *Check, inlined: [*FnDef]) -> u32 {
    let files = room::<TableFile>(c.a, c.p.files.len);
    for mut to in files, f in c.p.files { to = TableFile { path: f.path, before: f.before as i64 }; }
    let mut fns: [TableFn] = none();
    for mut f in c.p.fns {
        let line = line_of(c, f.pos) as i64;
        let mut is = false;
        for x in inlined { if x == &f { is = true; break; } }
        if f.types.len == 0 {
            let code = fn_named(c, f.name).code;
            if code >= 0 || is { add(c.a, &fns, TableFn { name: f.name, line: line, code: code }); }
        } else if is { add(c.a, &fns, TableFn { name: f.name, line: line, code: -1 }); }
        for l in c.lowered { if l.f.def == &f && l.f.code >= 0 && (l.f.type_args.len > 0 || l.f.given.len > 0) { add(c.a, &fns, TableFn { name: l.f.name, line: line, code: l.f.code }); } }
    }
    cl_table(c.b, files.ptr, files.len, fns.ptr, fns.len)
}

// int main(int argc, char **argv) { koto_start(table); [koto_debug_start();] return (int)koto_main(); }
// (for Linux without koto_start, and there is no table)
fn c_main(c: *Check, inlined: [*FnDef]) {
    let table = if c.linux { 0 } else { crash_table(c, inlined) };
    let start = if c.linux { 0 } else { import(c, "koto_start", I64S[..1], none()) };
    let params = [Mach::I32 as u8, Mach::I64 as u8];
    let rets = [Mach::I32 as u8];
    let s = Sig { params: params[..], rets: rets[..], .. };
    let id = declare(c, "main", Linkage::Export, s);
    c.refs = none();
    cl_begin(c.b, id, &s);
    let b = cl_block(c.b);
    cl_fn_params(c.b, b);
    cl_switch(c.b, b);
    if !c.linux {
        let f = func_ref(c, start);
        let at = cl_data_addr(c.b, cl_data_ref(c.b, table));
        cl_call(c.b, f, &at, 1);
    }
    if c.debug { call_host(c, import(c, "koto_debug_start", none(), none()), none()); }
    let main = fn_named(c, "main");
    let x = call_host(c, main.id, none());
    let code = if main.ret == c.t.i64 { cl_convert(c.b, Conv::Ireduce, Mach::I32, x) } else { cl_int(c.b, Mach::I32, 0) };
    cl_return(c.b, &code, 1);
    cl_seal_all(c.b);
    let name: [u8] = "main";
    cl_define_fn(c.b, id, cl_end(c.b), name.ptr, name.len, 0);
}

// After `check`: the object file, which is there until `cl_close`.
fn make_object(c: *Check, s: Settings, n: *Counts) -> [u8] {
    let mut unused: [u32] = none();
    for id in c.dropped {
        let mut there = false;
        for m in c.made { if m.id == id { there = true; } }
        for x in unused { if x == id { there = true; } }
        if !there { add(c.a, &unused, id); }
    }
    mark_used(c);
    let mut inlined: [*FnDef] = none();
    for mut l in c.lowered {
        let f = l.f;
        if !l.used {
            if s.verify { cl_verify(c.b, l.code); }
            add(c.a, &unused, f.id);
            for x in l.texts { add(c.a, &c.unused_texts, x.id); }
            continue;
        }
        for d in l.expanded { add(c.a, &inlined, d); }
        for x in l.texts { define_string(c, x.id, x.bytes); }
        f.code = cl_define_fn(c.b, f.id, l.code, f.name.ptr, f.name.len, s.show);
        l.code = null;
        n.fns += 1;
    }
    c_main(c, inlined);
    // A symbol that is declared has to be defined, or the program does not link: these have no bytes, and are not in the
    // exe.
    for id in unused { cl_define_nothing(c.b, id); }
    for id in c.unused_texts { cl_define_text(c.b, id, null, 0); }
    let mut out = Made { .. };
    cl_finish(c.b, &out);
    n.bytes = out.code_bytes;
    out.bytes
}
