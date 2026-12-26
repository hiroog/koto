// Structs by value to and from C functions on Linux, by the rules of System V: `sysv_parts`, `sysv_sig` and the calls in
// src/codegen.rs. For Windows, where they are much simpler, see `passed` in check.k and `c_call` in emit.k.
//
// A struct of up to 16 bytes travels in one or two registers. A larger argument, or one for which there are not enough
// registers left, is copied to the stack; a larger return value is written to a place of the caller, whose address is a
// hidden first argument.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "check.k";
use "emit.k";
use "clif.k";
use "../examples/arena.k";

fn is_struct(x: *Ty) -> bool { match x.kind { Kind::Struct(_) => true, _ => false } }

// The numbers in a value as C sees them. Not the same as `leaves`, where one place that several variants of an enum share is
// an integer if their types differ.
fn c_leaves(a: *Arena, x: *Ty, base: u32, out: *[Leaf]) {
    match x.kind {
        Kind::Struct(s) => { for f in s.info.fields { c_leaves(a, f.ty, base + f.at, out); } }
        Kind::Array(e, n) => { for k in 0..n { c_leaves(a, e, base + k * bytes_of(e), out); } }
        Kind::Enum(e) => {
            c_leaves(a, e.tag, base, out);
            for v in e.info.variants { for f in v.fields { c_leaves(a, f.ty, base + f.at, out); } }
        }
        _ => leaves(a, x, base, out),
    }
}
fn is_vector(m: Mach) -> bool { mach_bytes(m) == 16 }

// The registers that a struct travels in, each with the place of what it holds. None: in memory, as everything larger than 16
// bytes. Each 8 bytes are one register: for floats if there are only floats in them, else for integers. A vector is one
// register. (Of a number: itself.)
fn sysv_parts(c: *Check, x: *Ty) -> Option<[Leaf]> {
    let mut parts: [Leaf] = none();
    if !is_struct(x) {
        if let Some(m) = scalar_of(x) { add(c.a, &parts, Leaf { at: 0, m: m }); }
        return Some(parts);
    }
    let size = bytes_of(x);
    if size > 16 { return None; }
    let mut all: [Leaf] = none();
    c_leaves(c.a, x, 0, &all);
    for l in all { if is_vector(l.m) { add(c.a, &parts, l); return Some(parts); } }     // nothing else has room
    let mut at = 0u32;
    while at < size {
        let mut some = false;
        let mut floats = true;
        for l in all { if l.at / 8 == at / 8 { some = true; if !in_float_register(l.m) { floats = false; } } }
        let m = match size - at {
            1 => Mach::I8,
            2 => Mach::I16,
            4 => if floats { Mach::F32 } else { Mach::I32 },
            _ => if floats { Mach::F64 } else { Mach::I64 },
        };
        if some { add(c.a, &parts, Leaf { at: at, m: m }); }        // (else there are only empty structs in it)
        at += 8;
    }
    Some(parts)
}
fn sysv_in_memory(c: *Check, x: *Ty) -> bool { match sysv_parts(c, x) { Some(_) => false, None => true } }

// does C get the same from both?
fn sysv_same(c: *Check, x: *Ty, y: *Ty) -> bool {
    let Some(a) = sysv_parts(c, x) else { return sysv_in_memory(c, y) && bytes_of(x) == bytes_of(y); };
    let Some(b) = sysv_parts(c, y) else { return false; };
    if a.len != b.len { return false; }
    for p in a, q in b { if p.m != q.m { return false; } }
    true
}

// An `f32x8` and nothing else: with AVX (-mavx), C has it in one register of 32 bytes, which Cranelift does not know, and
// without AVX in memory.
fn only_vector(c: *Check, x: *Ty) -> bool {
    if !is_struct(x) || bytes_of(x) != 32 || align_of(x) != 32 { return false; }
    let mut all: [Leaf] = none();
    c_leaves(c.a, x, 0, &all);
    all.len == 2 && is_vector(all[0].m) && is_vector(all[1].m)
}
// C may read such an argument with instructions that need its alignment, and Cranelift keeps the stack only at a multiple of 16.
fn too_aligned(x: *Ty) -> bool { is_struct(x) && align_of(x) > 16 }

// the structs that cannot be passed; `structs`: may they be passed at all?
fn sysv_structs(c: *Check, params: [*Ty], ret: *Ty, structs: bool, pos: Pos, what: [u8]) -> Result<(), Fault> {
    for x in params { if is_struct(x) { c_value(c, x, structs, pos, what)?; } }
    if is_struct(ret) { c_value(c, ret, structs, pos, what)?; }
    for x in params { not_only_vector(c, x, pos, what)?; }
    not_only_vector(c, ret, pos, what)?;
    for x in params {
        if too_aligned(x) { return halt(c, pos, "{}: struct `{}` as an argument by value is not supported for Linux: it has to be at a multiple of {} on the stack (pass a pointer instead)", what, show(c, x), align_of(x)); }
    }
    Ok(())
}
fn not_only_vector(c: *Check, x: *Ty, pos: Pos, what: [u8]) -> Result<(), Fault> {
    if !only_vector(c, x) { return Ok(()); }
    halt(c, pos, "{}: struct `{}` by value is not supported for Linux: how C passes a single vector of 32 bytes depends on its compiler options (pass a pointer instead)", what, show(c, x))
}

// How an argument travels: in registers, or (size > 0) copied to so many bytes on the stack, after 8 unused ones (gap)
struct Way { parts: [Leaf], size: u32, gap: bool }

// (of a number nothing is said)
fn ways(c: *Check, params: [*Ty], ret: *Ty) -> [Way] {
    let all = room::<Way>(c.a, params.len);
    let mut ints = 6;           // registers left
    let mut floats = 8;
    let mut stack = 0u32;       // bytes on it
    if sysv_in_memory(c, ret) { ints -= 1; }
    for x in params, mut to in all {
        let mut n = 0;          // so many of its registers are for floats
        if !is_struct(x) {
            if in_float_register(mach(x)) { if floats > 0 { floats -= 1; } else { stack += 8; } } else if ints > 0 { ints -= 1; } else { stack += 8; }
            continue;
        }
        // all of it in registers, or nothing
        if let Some(parts) = sysv_parts(c, x) {
            for p in parts { if in_float_register(p.m) { n += 1; } }
            if parts.len - n <= ints && n <= floats {
                ints -= parts.len - n;
                floats -= n;
                to.parts = parts;
                continue;
            }
        }
        // Cranelift puts one right after the other
        to.gap = round_up(stack, max(align_of(x), 8)) != stack;
        to.size = round_up(bytes_of(x), 8);
        stack += to.size + if to.gap { 8 } else { 0 };
    }
    all
}

fn sysv_sig(c: *Check, params: [*Ty], ret: *Ty) -> Sig {
    let mut to: [u8] = none();
    let mut rets: [u8] = none();
    let mut stack: [u32] = none();
    if is_struct(ret) {
        if let Some(parts) = sysv_parts(c, ret) { for p in parts { add(c.a, &rets, p.m as u8); } } else { add(c.a, &to, Mach::I64 as u8); }
    } else if ret != c.t.unit && ret != c.t.never { add(c.a, &rets, in_c(ret)); }
    for x in params, w in ways(c, params, ret) {
        if !is_struct(x) { add(c.a, &to, in_c(x)); continue; }
        for p in w.parts { add(c.a, &to, p.m as u8); }
        if w.gap { add(c.a, &to, ON_STACK); add(c.a, &stack, 8); }
        if w.size > 0 { add(c.a, &to, ON_STACK); add(c.a, &stack, w.size); }
    }
    Sig { params: to, rets: rets, stack: stack, .. }
}

// ---- the parts of `c_call`

// what is handed to Cranelift for the arguments
fn sysv_args(c: *Check, args: [V], ret: *Ty, flat: *[u32]) {
    let types = room::<*Ty>(c.a, args.len);
    for v in args, mut x in types { x = v.ty; }
    for v in args, w in ways(c, types, ret) {
        if !is_struct(v.ty) { add(c.a, flat, v.vals[0]); continue; }
        let s = spill(c, v);
        for p in w.parts { add(c.a, flat, cl_slot_load(c.b, p.m, s, p.at as i32)); }
        if w.size > 0 {
            let from = cl_slot_addr(c.b, s);
            if w.gap { add(c.a, flat, from); }          // whatever is there
            add(c.a, flat, from);
        }
    }
}

// a struct that came back in registers
fn sysv_result(c: *Check, ret: *Ty) -> V {
    let s = slot(c, 16, 16);
    if let Some(parts) = sysv_parts(c, ret) { for p in parts, k in 0.. { cl_slot_store(c.b, cl_result(c.b, k), s, p.at as i32); } }
    unspill(c, ret, s)
}
