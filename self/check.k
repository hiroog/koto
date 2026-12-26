// The front of code generation, in koto: what `lower_program`, `define_statics` and `FnCx` in src/codegen.rs do until all
// functions have code for Cranelift. Errors are the same, and so are the types (tests/check.rs compares them).
// The functions have the same names and order; the rules are told there. types.k has the types and constants, body.k the
// bodies of functions, object.k what comes after this.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "later.k";
use "generic.k";
use "body.k";
use "unused.k";
use "clif.k";
use "emit.k";
use "sysv.k";
use "object.k";
use "../examples/arena.k";
use "../examples/names.k" as map;

struct Func {
    name: [u8],                 // with the types of its parameters: `or<i32>`
    def: *FnDef,                // null: a function of C, or (not c) any function of some type
    c: bool,                    // it has the C calling convention: it can be used as a pointer
    open: bool,                 // `fn f<T>`: a function is made of it for the types of a call
    type_args: [TypeArg],
    given: [*Func],             // for each parameter the koto function that was given for it, or null. Empty: none was
    by_name: bool,              // a parameter is a function that no C function can be: it is only checked
    used: [u8],                 // of one that was made: where, to be added to an error in it
    params: [*Ty],
    ret: *Ty,
    has_return: bool,
    id: u32,                    // of Cranelift, or NO_CODE
    sig: Sig,                   // of a function of C
    own_sig: bool,              // an earlier file declares it with types that extend differently (`i32` and `u32`): it is called with `sig`
    code: i64,                  // the number of its machine code, or -1 (object.k)
    expanded: bool,             // of an `inline fn` as it is written: is it checked where it is used?
}
struct Static { ty: *Ty, mutable: bool, id: u32 }

// a function that was checked, and is to become machine code
struct Lowered { code: *Code, f: *Func, expanded: [*FnDef], texts: [TextData], used: bool }

struct Check {
    a: *Arena,
    t: *Types,
    p: *Program,
    fns: map::Map<*Func>,
    statics: map::Map<Static>,
    log: *Vec<u8>,              // what is found, as text (see typed.k), or null

    b: *Clif,
    linux: bool,                // the code is for Linux: System V, ELF. The runtime (rt/) is not there for it yet
    debug: bool,                // check indices (rt/bounds.rs)
    host: Host,
    lowered: [Lowered],
    roots: [u32],               // the functions that are used whatever the code does: `main`, and those that a `static` has
    dropped: [u32],             // functions that were made for a type which a number does not have
    unused_texts: [u32],
    image: [u8],                // the bytes of the static that is being made
    relocs: bool,               // it has addresses

    made: [*Func],              // of functions with types as parameters, or with functions given to them

    // the function that is being made (body.k)
    refs: [FnRef],
    texts: [TextData],          // its string literals, not yet defined
    spare: [u32],               // data without a name that an earlier round of it declared
    ret_to: Option<u32>,        // where the caller wants the value, if not in registers
    ret_slot: u32,              // the place for what the functions called here write
    has_ret_slot: bool,
    inline_ret: Option<u32>,    // the block after the `inline fn` that is being expanded
    address_only: bool,         // of the place that comes now only the address is needed: `&a[n]`
    later: Later,
    used: [u8],                 // `Func.used` of it
    expanded: [*FnDef],         // the inline fns that are expanded in it
    inside: [Inlined],          // those being expanded right now
    def: *FnDef,                // it, or the inline fn being expanded; so are the next ones
    type_args: [TypeArg],
    ret: *Ty,
    uses: [MemUse],             // locals that need memory
    locals: *Local,             // the last one
    loops: [Loop],
    otherwise: u32,             // the `else` of the innermost `Chain`
    missed: bool,               // does an `Otherwise` of it go there?
    defers: [*Deferred],
    as_arg: bool,               // the expression that comes now is an argument, a slice of an array that has no name
    term: bool,                 // the code here does not go on (after return, break, ..)
}

fn halt<T>(c: *Check, pos: Pos, why: Format) -> Result<T, Fault> { fail(pos, format(room, c.a, why)) }
fn show(c: *Check, x: *Ty) -> [u8] { type_name(c.t, x) }

// where `x` is, as an error at `from` says it
fn place_of(c: *Check, x: Pos, from: Pos) -> [u8] {
    if x.file == from.file { return format(room, c.a, "on line {}", x.line); }
    format(room, c.a, "in {}:{}", c.p.files[x.file].path, x.line)
}

fn fn_named(c: *Check, name: [u8]) -> *Func { match map::get(&c.fns, name) { Some(f) => f[0], None => null } }
fn static_named(c: *Check, name: [u8]) -> *Static { match map::get(&c.statics, name) { Some(s) => s, None => null } }

// ---- the C calling convention

// (For Windows; for Linux see sysv.k.) A value that goes into a register, or null if there is an address instead (`size` bytes)
struct Passed { m: Option<Mach>, size: u32 }
fn passed(x: *Ty) -> Passed {
    if let Kind::Struct(_) = x.kind {
        return match bytes_of(x) {
            1 => Passed { m: Some(Mach::I8), .. },
            2 => Passed { m: Some(Mach::I16), .. },
            4 => Passed { m: Some(Mach::I32), .. },
            8 => Passed { m: Some(Mach::I64), .. },
            _ => Passed { m: None, size: bytes_of(x) },
        };
    }
    Passed { m: scalar_of(x), size: 0 }
}

// can this cross it? `structs`: may they be passed by value?
fn c_value(c: *Check, x: *Ty, structs: bool, pos: Pos, what: [u8]) -> Result<(), Fault> {
    if let Kind::Struct(_) = x.kind {
        if structs { return Ok(()); }
        return halt(c, pos, "{}: struct `{}` by value is supported only when calling C (pass a pointer instead)", what, show(c, x));
    }
    if scalar_of(x) != None { return Ok(()); }
    halt(c, pos, "{}: `{}` cannot cross the C calling convention (numbers, pointers and structs only)", what, show(c, x))
}
fn c_sig(c: *Check, params: [*Ty], ret: *Ty, structs: bool, pos: Pos, what: [u8]) -> Result<(), Fault> {
    if c.linux { sysv_structs(c, params, ret, structs, pos, what)?; }
    if ret.kind != Kind::Unit && ret.kind != Kind::Never { c_value(c, ret, structs, pos, what)?; }
    for x in params { c_value(c, x, structs, pos, what)?; }
    Ok(())
}

// a function of a type that no function with an address (an `extern fn`) can have
fn only_by_name(c: *Check, x: *Ty) -> bool {
    let Kind::FnPtr(ps, r) = x.kind else { return false; };
    for p in ps { if !crosses(p) || c.linux && (only_vector(c, p) || too_aligned(p)) { return true; } }
    if c.linux && only_vector(c, r) { return true; }
    r.kind != Kind::Unit && r.kind != Kind::Never && !crosses(r)
}
fn crosses(x: *Ty) -> bool { if let Kind::Struct(_) = x.kind { return true; } scalar_of(x) != None }

// ---- the functions of the program

fn declare_fns(c: *Check) -> Result<(), Fault> {
    let t = c.t;
    for mut f in c.p.fns {
        if fn_named(c, f.name) != null { return halt(c, f.pos, "function `{}` defined twice", f.name); }
        let new = keep_one(c.a, Func { name: f.name, def: &f, c: f.c_abi, ret: t.unit, id: NO_CODE, code: -1, .. });
        if f.types.len > 0 {
            let mut used: [[u8]] = none();
            for p in f.params[..f.params.len - takes_format(t, &f) as i64] { check_names(t, p.ty, f.types, &used)?; }
            if let Some(r) = f.ret { check_names(t, r, f.types, &used)?; }
            if f.name == "main" { return fail(f.pos, "`main` cannot have types as parameters"); }
            new.open = true;
            map::get_or_add(&c.fns, f.name, new);
            continue;
        }
        new.params = params_ty(t, &f, none())?;
        new.ret = resolve_ret(t, f.ret, none())?;
        if f.c_abi {
            if f.name == "main" { return fail(f.pos, "`main` cannot be `extern`"); }
            // callable from C: numbers and pointers only
            c_sig(c, new.params, new.ret, false, f.pos, format(room, c.a, "extern fn `{}`", f.name))?;
        }
        if !f.inlined && !f.c_abi { for p in new.params { if only_by_name(c, p) { new.by_name = true; } } }
        // (an inline fn is never called, so it gets no symbol: an undefined one would fail to link)
        if !f.inlined && !new.by_name { new.id = declare_fn(c, new); }
        if f.inlined && f.name == "main" { return fail(f.pos, "`main` cannot be `inline`"); }
        new.has_return = block_returns(f.body);
        map::get_or_add(&c.fns, f.name, new);
    }
    Ok(())
}

// ---- functions of C

// the name without that of a file before it
fn symbol(e: *ExternDef) -> [u8] {
    let mut from = 0;
    for i in 1..e.name.len { if e.name[i - 1] == ':' && e.name[i] == ':' { from = i + 1; } }
    e.name[from..]
}
fn same_letters(a: [u8], b: [u8]) -> bool {
    if a.len != b.len { return false; }
    for x in a, y in b { if lower(x) != lower(y) { return false; } }
    true
}
fn lower(x: u8) -> u8 { if x >= 'A' && x <= 'Z' { x + 32 } else { x } }

// it is declared as another type than in `x`
fn differs(c: *Check, e: *ExternDef, x: *ExternDef, new: *Func, f: *Func, why: [u8]) -> Result<(), Fault> {
    let here = show(c, fn_of_ty(c.t, new.params, new.ret));
    halt(c, e.pos, "`{}` is declared here as `{}`, but as `{}` {}{}", symbol(e), here, show(c, fn_of_ty(c.t, f.params, f.ret)), place_of(c, x.pos, e.pos), why)
}
fn same_passed(c: *Check, x: *Ty, y: *Ty) -> bool {
    if c.linux { return sysv_same(c, x, y); }
    let a = passed(x);
    let b = passed(y);
    a.m == b.m && a.size == b.size
}
fn all_same_passed(c: *Check, a: *Func, b: *Func) -> bool {
    if a.params.len != b.params.len || !same_passed(c, a.ret, b.ret) { return false; }
    for x in a.params, y in b.params { if !same_passed(c, x, y) { return false; } }
    true
}

// What a C function was declared as first, by its name in C, and the first with a library
struct Symbol { first: *ExternDef, with_lib: *ExternDef }

fn declare_externs(c: *Check) -> Result<(), Fault> {
    let t = c.t;
    let mut symbols: map::Map<Symbol> = map::Map { .. };
    defer map::release(&symbols);
    let mut by_name: map::Map<*ExternDef> = map::Map { .. };
    defer map::release(&by_name);
    for mut e in c.p.externs {
        let old = fn_named(c, e.name);
        if old != null { if old.def != null { return halt(c, e.pos, "function `{}` defined twice", e.name); } }
        let new = keep_one(c.a, Func { name: e.name, c: true, code: -1, params: room(c.a, e.params.len), .. });
        for mut to in new.params, p in e.params { to = resolve_ty(t, p.ty)?; }
        new.ret = resolve_ret(t, e.ret, none())?;
        let known = map::get_or_add(&symbols, symbol(&e), Symbol { .. });
        if let Some(l) = e.lib {
            if known.with_lib != null {
                let x = known.with_lib;
                let Some(other) = x.lib else { continue; };
                if !same_letters(l, other) { return halt(c, e.pos, "`{}` is declared here in \"{}\", but in \"{}\" {}", symbol(&e), l, other, place_of(c, x.pos, e.pos)); }
            } else { known.with_lib = &e; }
        }
        // the same function declared again, under the same name: it has to be the same declaration
        if old != null {
            if old.params != new.params || old.ret != new.ret { return differs(c, &e, map::get_or_add(&by_name, e.name, &e)[0], new, old, ""); }
            continue;
        }
        c_sig(c, new.params, new.ret, true, e.pos, format(room, c.a, "extern fn `{}`", e.name))?;
        // by another file, with types of its own (see names.k): C has to get the same from both
        new.sig = sig_in_c(c, new.params, new.ret);
        if known.first == null { known.first = &e; new.id = declare(c, symbol(&e), Linkage::Import, new.sig); } else {
            let f = fn_named(c, known.first.name);
            if !all_same_passed(c, new, f) { return differs(c, &e, known.first, new, f, "; C would get different values from these, so one of them is wrong"); }
            new.id = f.id;
            new.own_sig = !same_sig(new.sig, f.sig);
        }
        map::get_or_add(&by_name, e.name, &e);
        map::get_or_add(&c.fns, e.name, new);
    }
    Ok(())
}

// ---- statics

fn define_statics(c: *Check) -> Result<(), Fault> {
    for s in c.p.statics {
        if static_named(c, s.name) != null || const_named(c.t, s.name) != null || fn_named(c, s.name) != null { return halt(c, s.pos, "`{}` defined twice", s.name); }
        let ty = resolve_ty(c.t, s.ty)?;
        if bytes_of(ty) == 0 { return halt(c, s.pos, "static `{}` has size 0", s.name); }
        let name = format(room, c.a, "koto_static_{}", s.name);
        let id = cl_declare_data(c.b, name.ptr, name.len, Linkage::Local, s.mutable);
        c.image = none();
        c.relocs = false;
        if let Some(e) = s.init { c.image = room(c.a, bytes_of(ty) as i64); static_value(c, e, ty, 0)?; }
        let mut some = c.relocs;
        for x in c.image { if x != 0 { some = true; break; } }
        cl_define_data(c.b, id, if some { c.image.ptr } else { null }, bytes_of(ty) as i64, max(align_of(ty), 8));
        map::get_or_add(&c.statics, s.name, Static { ty: ty, mutable: s.mutable, id: id });
    }
    Ok(())
}

// the first `n` bytes of a number
fn put(c: *Check, at: u32, x: i64, n: u32) { for mut b in c.image[at..at + n], k in 0.. { b = (x >> 8 * k & 255) as u8; } }
fn put_text(c: *Check, at: u32, bytes: [u8]) {
    let id = cl_declare_text(c.b);
    define_string(c, id, bytes);
    cl_data_in_data(c.b, id, at);
    c.relocs = true;
}

fn wrong_count<T>(c: *Check, pos: Pos, want: u32, got: i64) -> Result<T, Fault> { halt(c, pos, "expected {} elements, found {}", want, got) }

// write the constant `e`, which must have this type, at byte `at`
fn static_value(c: *Check, e: *Expr, ty: *Ty, at: u32) -> Result<(), Fault> {
    let t = c.t;
    match e.kind {
        ExprKind::Var(n) => {
            let f = fn_named(c, n);
            if f != null && f.c {
                let got = fn_of_ty(t, f.params, f.ret);
                if got != ty { return halt(c, e.pos, "static initializer: expected `{}`, found `{}`", show(c, ty), show(c, got)); }
                cl_fn_in_data(c.b, f.id, at);
                add(c.a, &c.roots, f.id);
                c.relocs = true;
                return Ok(());
            }
        }
        ExprKind::Null => match ty.kind { Kind::Ptr(_) | Kind::FnPtr(..) => return Ok(()), _ => {} },
        ExprKind::Str(s) => {
            if is_bytes(ty) { put(c, at + 8, s.len, 8); }
            if is_bytes(ty) || is_text_ptr(ty) || ty == ptr_to(t, t.void) { put_text(c, at, s); return Ok(()); }
        }
        ExprKind::Variant(x) => {
            let is_list = match ty.kind { Kind::List(_) => true, _ => false };
            if x.list != None || x.ty == "Vec" && is_list {
                if let Some(x_ty) = x.list && x.name == "new" && x.form == Form::Tuple && x.fields.len == 0 {
                    let got = resolve_ty(t, x_ty)?;
                    if got != ty { return halt(c, e.pos, "static initializer: expected `{}`, found `{}`", show(c, ty), show(c, got)); }
                    return Ok(());      // (the bytes are zero already)
                }
                return fail(e.pos, "a `Vec` in a `static` is made by `Vec<T>::new()`");
            }
            return static_variant(c, x, ty, e.pos, at);
        }
        _ => {}
    }
    if is_int(ty) || is_float(ty) || ty == t.bool || is_plain(ty) {
        match constant(t, e, ty)? {
            Const::Int(x) => put(c, at, x, bytes_of(ty)),
            Const::Float(x) => if ty == t.f32 { let y = x as f32; put(c, at, (&y as *u32)[0] as i64, 4); } else { put(c, at, bits_in(x) as i64, 8); },
            Const::Bool(b) => put(c, at, b as i64, 1),
        }
        return Ok(());
    }
    if let Kind::Array(elem, n) = ty.kind {
        if let ExprKind::ArrayLit(all) = e.kind {
            if all.len != n as i64 { return wrong_count(c, e.pos, n, all.len); }
            for x in all, k in 0.. { static_value(c, x, elem, at + k as u32 * bytes_of(elem))?; }
            return Ok(());
        }
        if let ExprKind::ArrayRepeat(x, m) = e.kind {
            let m = array_len(t, m, none())?;
            if m != n { return wrong_count(c, e.pos, n, m as i64); }
            for k in 0..n { static_value(c, x, elem, at + k * bytes_of(elem))?; }
            return Ok(());
        }
    }
    if let Kind::Struct(s) = ty.kind && let ExprKind::StructLit { name, fields, rest } = e.kind {
        if struct_named(t, name, ty) != Which::Known(ty, 0) { return halt(c, e.pos, "static initializer: expected `{}`, found `{}`", s.name, name); }
        for f in match_fields(t, &s.info, fields, rest, e.pos)?, x in fields { static_value(c, x.value, s.info.fields[f].ty, at + s.info.fields[f].at)?; }
        return Ok(());
    }
    not_static(c, e.pos, ty)
}
fn static_variant(c: *Check, x: *VariantLit, ty: *Ty, pos: Pos, at: u32) -> Result<(), Fault> {
    let k = match variant_named(c.t, x.ty, x.name, ty, pos)? {
        Which::Known(found, k) => { if found != ty { return halt(c, pos, "static initializer: expected `{}`, found `{}`", show(c, ty), show(c, found)); } k }
        Which::Open(g, _) => return halt(c, pos, "static initializer: expected `{}`, found `{}`", show(c, ty), written_generic(c.t, g)),
        Which::No => return Ok(()),
    };
    let Kind::Enum(e) = ty.kind else { return Ok(()); };
    put(c, at, e.variants[k].number, bytes_of(e.tag));
    let v = &e.info.variants[k];
    for f in variant_fields(c.t, v, x.form, x.fields, x.rest, pos)?, g in x.fields { static_value(c, g.value, v.fields[f].ty, at + v.fields[f].at)?; }
    Ok(())
}
fn not_static(c: *Check, pos: Pos, ty: *Ty) -> Result<(), Fault> {
    halt(c, pos, "a static needs a constant `{}` here: constant expressions, structs, arrays, strings, `null` and `extern fn` names (set anything else in `main`)", show(c, ty))
}

// ---- what was found, as text: the same as src/codegen/trace.rs writes

fn log_fields(c: *Check, s: *StructInfo) {
    c.log.format("{} {} {} {}", s.name, s.size, s.align, s.leaves);
    for f in s.fields { c.log.format(" {}: {} {} {}", f.name, show(c, f.ty), f.at, f.leaf); }
    c.log.push('\n');
}

// the structs and enums from these numbers on, with their layout
fn log_layouts(c: *Check, structs: i64, enums: i64) {
    for s in c.t.structs[structs..] {
        c.log.format("struct {} ", s.name);
        if s.done { c.log.format("{}", s.info.opaque); log_fields(c, &s.info); } else { c.log.append("-\n"); }
    }
    for e in c.t.enums[enums..] {
        c.log.format("enum {} ", e.name);
        if !e.done { c.log.append("-\n"); continue; }
        c.log.format("{} {} {} {}", show(c, e.tag), e.plain, e.info.size, e.info.align);
        for s in e.info.slots { c.log.format(" {}:{}", s.at, s.m); }
        c.log.push('\n');
        for mut v in e.info.variants, n in e.variants { c.log.format("  {} {} ", n.name, n.number); log_fields(c, &v); }
    }
}

fn log_fn(c: *Check, name: [u8]) {
    let f = fn_named(c, name);
    c.log.format("fn {} {} {}{}{}{}\n", name, show(c, fn_of_ty(c.t, f.params, f.ret)), f.open, f.c, f.by_name, f.has_return);
}
fn log_declared(c: *Check) {
    for d in c.p.consts {
        let k = const_named(c.t, d.name);
        c.log.format("const {} {} ", d.name, show(c, k.ty));
        match k.v {
            Const::Int(x) => c.log.format("{}", x),
            Const::Float(x) => c.log.format("{:016x}", bits_in(x)),
            Const::Bool(x) => c.log.format("{}", x),
        }
        c.log.format(" {}\n", k.untyped != null);
    }
    for f in c.p.fns { log_fn(c, f.name); }
    for f in c.p.externs { log_fn(c, f.name); }
    for s in c.p.statics { let k = static_named(c, s.name); c.log.format("static {} {} {}\n", s.name, show(c, k.ty), k.mutable); }
}
fn bits_in(x: f64) -> u64 { let y = x; (&y as *u64)[0] }

// ---- all of it: c.b is open, and nothing was made with it

fn check(c: *Check) -> Result<(), Fault> {
    build_types(c.t, c.p)?;
    declare_host(c);
    declare_fns(c)?;
    declare_externs(c)?;
    for x in c.p.consts { if fn_named(c, x.name) != null { return halt(c, x.pos, "`{}` defined twice", x.name); } }
    define_statics(c)?;
    if c.log != null { log_layouts(c, 0, 0); log_declared(c); c.log.append("functions\n"); }
    let structs = c.t.structs.len;
    let enums = c.t.enums.len;
    check_fns(c)?;
    if c.log != null {
        for m in c.made { c.log.format("made {} {}{}\n", m.name, m.by_name, m.used); }
        log_layouts(c, structs, enums);
    }
    Ok(())
}

// the bodies of all functions
fn check_fns(c: *Check) -> Result<(), Fault> {
    let main = fn_named(c, "main");
    if main == null { return fail(Pos { line: 1, col: 1, file: 0 }, "no `fn main()` found"); }
    if main.def == null { return fail(Pos { line: 1, col: 1, file: 0 }, "no `fn main()` found"); }
    if main.params.len > 0 || main.ret != c.t.unit && main.ret != c.t.i64 { return fail(main.def.pos, "main must be `fn main()` or `fn main() -> i64`"); }

    add(c.a, &c.roots, main.id);

    // First those that are written, `inline` ones last; they and the ones made for them add to `made`. The last are
    // those that need functions by name, if nothing was made of them.
    let mut order: [*Func] = none();
    for f in c.p.fns { if !f.inlined { add(c.a, &order, fn_named(c, f.name)); } }
    for f in c.p.fns { if f.inlined { add(c.a, &order, fn_named(c, f.name)); } }
    let mut by_name: [*Func] = none();
    let mut first = 0;          // of `order`, `made` and `by_name`: how many are done
    let mut done = 0;
    let mut asked = 0;
    loop {
        let mut check_only = false;
        let mut f: *Func = null;
        if first < order.len { f = order[first]; first += 1; } else if done < c.made.len {
            f = c.made[done];
            done += 1;
            if f.def.inlined { continue; }
        } else if asked < by_name.len {
            f = by_name[asked];
            asked += 1;
            let mut there = false;
            for m in c.made { if m.def == f.def && m.given.len > 0 && same_args(m.type_args, f.type_args) { there = true; } }
            if there { continue; }
            check_only = true;
        } else { break; }
        if f.open { continue; }
        if f.by_name && !check_only { add(c.a, &by_name, f); continue; }
        if f.def.inlined && f.expanded { continue; }
        // once, or again with the types that were found for its numbers (see later.k)
        c.later = Later { .. };
        let made_before = c.made.len;
        let sig = sig_of(c, f);
        let only = check_only || f.def.inlined;         // an inline fn is never called: its code is only checked
        c.spare = none();
        loop {
            if c.log != null { c.log.format("body {} {} {}\n", f.name, show(c, fn_of_ty(c.t, f.params, f.ret)), only); }
            cl_begin(c.b, f.id, &sig);
            let result = function(c, f);
            if c.later.found.len == 0 {
                if let Err(e) = result {
                    let mut e = e;
                    explain(c, &e);
                    return fail(e.pos, format(room, c.a, "{}{}", e.why, f.used));
                }
                let code = cl_end(c.b);
                for id in c.spare { add(c.a, &c.unused_texts, id); }
                if only {
                    cl_free_fn(code);
                    for x in c.texts { add(c.a, &c.unused_texts, x.id); }
                } else { add(c.a, &c.lowered, Lowered { code: code, f: f, expanded: c.expanded, texts: c.texts, used: false }); }
                break;
            }
            cl_drop(c.b);
            again(c);
            // what was only made for this round
            for m in c.made[made_before..] { if !m.def.inlined && !m.by_name { add(c.a, &c.dropped, m.id); } }
            let mut spare: [u32] = none();
            for x in c.texts { add(c.a, &spare, x.id); }
            for x in c.spare { add(c.a, &spare, x); }
            c.spare = spare;
            c.made = c.made[..made_before];
        }
        for d in c.expanded { let f = fn_named(c, d.name); f.expanded = true; }
    }

    // of a function with types as parameters that nothing uses, only the names are checked
    for mut f in c.p.fns {
        if f.types.len == 0 { continue; }
        let mut there = false;
        for m in c.made { if m.def == &f { there = true; } }
        if there { continue; }
        if let Some(x) = unknown_in(c.a, c.p, &f) { return halt(c, x.pos, "unknown name `{}`", x.name); }
    }
    Ok(())
}

fn release_check(c: *Check) {
    for l in c.lowered { if l.code != null { cl_free_fn(l.code); } }
    release_types(c.t);
    map::release(&c.fns);
    map::release(&c.statics);
}
