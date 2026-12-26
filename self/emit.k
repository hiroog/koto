// What the bodies of functions (body.k, calls.k, matching.k) make machine code with: values, places, calls, the stack, and
// the checks of --debug. In koto, the parts of `FnCx` in src/codegen.rs that know no expressions; clif.k is Cranelift.
//
// The order of all steps is that of the Rust version, so the machine code is the same, byte for byte (tests/gen.rs).
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "check.k";
use "calls.k";
use "matching.k";
use "sysv.k";
use "clif.k";
use "../examples/arena.k";

// a value of a type: values of the machine, one for each of its leaves
struct V { ty: *Ty, vals: [u32] }

enum At {
    Gone,                       // no place: the code there does not go on
    Vars,                       // registers: `ids` are the variables
    Mem,                        // at addr + off
    Lane,                       // of a vector in registers: ids[0]
    Val,                        // a temporary value: `ids`
    Popped,                     // `v.pop()`, only while patterns or `?` look at it
}
struct Place {
    at: At,
    ty: *Ty,
    mutable: bool,
    name: [u8],                 // of the variable, if it has one
    ids: [u32],
    addr: u32,
    off: u32,
    lane: u8,
    popped: *Popped,
}

// `v.pop()` before it is known whether there is an element (see src/codegen/list.rs)
struct Popped {
    ty: *Ty,                    // Option<T>
    elem: *Ty,
    len: Place,
    n: u32,                     // the length
    last: u32,                  // n - 1
    addr: u32,                  // of the last element, if there is one
}

fn value(v: V) -> Place { Place { at: At::Val, ty: v.ty, ids: v.vals, .. } }
fn in_memory(ty: *Ty, addr: u32) -> Place { Place { at: At::Mem, ty: ty, mutable: true, addr: addr, .. } }

fn list1(c: *Check, x: u32) -> [u32] { let all = room::<u32>(c.a, 1); all[0] = x; all }
fn list2(c: *Check, x: u32, y: u32) -> [u32] { let all = room::<u32>(c.a, 2); all[0] = x; all[1] = y; all }
fn one(c: *Check, ty: *Ty, x: u32) -> V { V { ty: ty, vals: list1(c, x) } }
fn unit_value(c: *Check) -> V { V { ty: c.t.unit, vals: none() } }
fn never(c: *Check) -> V { V { ty: c.t.never, vals: none() } }
fn add_all(c: *Check, to: *[u32], xs: [u32]) { for x in xs { add(c.a, to, x); } }

// ---- types of the machine

// the values of the machine in a type; do not `add` to it
fn leaf_list(c: *Check, x: *Ty) -> [Leaf] {
    if x.flat.len == 0 {
        let mut all: [Leaf] = none();
        leaves(c.a, x, 0, &all);
        x.flat = all;
    }
    x.flat
}
// of a type that is one value
fn mach(x: *Ty) -> Mach { match scalar_of(x) { Some(m) => m, None => Mach::I64 } }
fn lane_mach(l: Lane) -> Mach { if l == Lane::F32 { Mach::F32X4 } else { Mach::I32X4 } }
fn in_float_register(m: Mach) -> bool { match m { Mach::I8 | Mach::I16 | Mach::I32 | Mach::I64 => false, _ => true } }

// Does a koto function give this back in memory? There are 8 registers for integers, and 8 for floats and vectors.
fn ret_in_memory(c: *Check, ret: *Ty) -> bool {
    if leaf_count(ret) <= 8 { return false; }
    let mut floats = 0;
    let all = leaf_list(c, ret);
    for l in all { if in_float_register(l.m) { floats += 1; } }
    floats > 8 || all.len - floats > 8
}

fn koto_sig(c: *Check, f: *Func) -> Sig {
    let mut params: [u8] = none();
    let mut rets: [u8] = none();
    let by_address = ret_in_memory(c, f.ret);
    if by_address { add(c.a, &params, Mach::I64 as u8); }
    for p in f.params, k in 0.. {
        if given_fn(f, k) != null { continue; }
        for l in leaf_list(c, p) { add(c.a, &params, l.m as u8); }
    }
    if !by_address { for l in leaf_list(c, f.ret) { add(c.a, &rets, l.m as u8); } }
    Sig { params: params, rets: rets, tail: 1, .. }
}
// the koto function that was given for parameter k, or null
fn given_fn(f: *Func, k: i64) -> *Func { if k < f.given.len { f.given[k] } else { null } }

// ---- what the function refers to

fn declare(c: *Check, name: [u8], l: Linkage, s: Sig) -> u32 { let s = s; cl_declare_fn(c.b, name.ptr, name.len, l, &s) }
fn import(c: *Check, name: [u8], params: [u8], rets: [u8]) -> u32 { declare(c, name, Linkage::Import, Sig { params: params, rets: rets, .. }) }

struct FnRef { id: u32, ref: u32 }
fn func_ref(c: *Check, id: u32) -> u32 {
    for r in c.refs { if r.id == id { return r.ref; } }
    let r = cl_fn_ref(c.b, id);
    add(c.a, &c.refs, FnRef { id: id, ref: r });
    r
}

// a string literal of the function: it is in the program only if the function is
struct TextData { id: u32, bytes: [u8] }
fn text_data(c: *Check, bytes: [u8]) -> u32 {
    let mut id = 0u32;
    if c.spare.len > 0 { id = c.spare[0]; c.spare = c.spare[1..]; } else { id = cl_declare_text(c.b); }
    add(c.a, &c.texts, TextData { id: id, bytes: bytes });
    cl_data_addr(c.b, cl_data_ref(c.b, id))
}

// ---- instructions

fn int(c: *Check, x: i64) -> u32 { cl_int(c.b, Mach::I64, x) }
// (`cl_int` wants the bits, extended by zeros)
fn int_of(c: *Check, m: Mach, x: i64) -> u32 {
    let up = 64 - 8 * mach_bytes(m) as i64;
    cl_int(c.b, m, (x as u64 << up as u64 >> up as u64) as i64)
}
fn plus(c: *Check, x: u32, k: i64) -> u32 { cl_imm(c.b, Imm::Iadd, x, k) }
fn times(c: *Check, x: u32, k: i64) -> u32 { cl_imm(c.b, Imm::Imul, x, k) }
fn bin(c: *Check, op: Bin, x: u32, y: u32) -> u32 { cl_bin(c.b, op, x, y) }
fn flip(c: *Check, x: u32) -> u32 { cl_imm(c.b, Imm::Bxor, x, 1) }

fn jump(c: *Check, to: u32, xs: [u32]) { cl_jump(c.b, to, xs.ptr, xs.len); }
fn branch(c: *Check, x: u32, yes: u32, no: u32) { cl_branch(c.b, x, yes, null, 0, no, null, 0); }
fn branch_with(c: *Check, x: u32, yes: u32, a: [u32], no: u32, b: [u32]) { cl_branch(c.b, x, yes, a.ptr, a.len, no, b.ptr, b.len); }
fn block_values(c: *Check, b: u32) -> [u32] {
    let all = room::<u32>(c.a, cl_block_params(c.b, b));
    for mut x in all, k in 0.. { x = cl_block_param(c.b, b, k); }
    all
}
// the block gets a value of this type
fn block_takes(c: *Check, b: u32, ty: *Ty) { for l in leaf_list(c, ty) { cl_param(c.b, b, l.m); } }
// start emitting into a block that has predecessors
fn enter(c: *Check, b: u32) { cl_switch(c.b, b); c.term = false; }

// the source line of the code that follows, for crash reports; gives the previous one
fn line_of(c: *Check, pos: Pos) -> u32 { c.p.files[pos.file].before + pos.line }
fn at_line(c: *Check, pos: Pos) -> u32 { cl_line(c.b, line_of(c, pos)) }

fn const_value(c: *Check, ty: *Ty, x: Const) -> u32 {
    match x {
        Const::Int(n) => int_of(c, mach(ty), n),
        Const::Float(n) => if ty.kind == Kind::F32 { cl_f32(c.b, n as f32) } else { cl_f64(c.b, n) },
        Const::Bool(b) => cl_int(c.b, Mach::I8, b as i64),
    }
}

fn zero(c: *Check, m: Mach) -> u32 {
    match m {
        Mach::F32 => cl_f32(c.b, 0.0),
        Mach::F64 => cl_f64(c.b, 0.0),
        Mach::I8 | Mach::I16 | Mach::I32 | Mach::I64 => cl_int(c.b, m, 0),
        _ => cl_zero_vector(c.b, m),
    }
}
// the leaves of an all-zero value (one zero for each type of the machine)
fn zeros(c: *Check, ty: *Ty, out: *[u32]) {
    let mut made = [0u32; 10];
    let mut there = [false; 10];
    for l in leaf_list(c, ty) {
        let k = l.m as i64;
        if !there[k] { made[k] = zero(c, l.m); there[k] = true; }
        add(c.a, out, made[k]);
    }
}

fn splat(c: *Check, vt: *Ty, x: u32) -> V {
    let Kind::Vec(l, n) = vt.kind else { return V { ty: vt, vals: none() }; };
    let y = cl_convert(c.b, Conv::Splat, lane_mach(l), x);
    let all = room::<u32>(c.a, n as i64 / 4);
    for mut z in all { z = y; }
    V { ty: vt, vals: all }
}

// an integer as an i64 (extended by its type)
fn widen(c: *Check, ty: *Ty, x: u32) -> u32 {
    let bits = bits_of(ty);
    if bits == 64 { return x; }
    cl_convert(c.b, if bits > 0 && !is_unsigned(ty) { Conv::Sextend } else { Conv::Uextend }, Mach::I64, x)
}

// ---- variables and memory

fn new_vars(c: *Check, ty: *Ty) -> [u32] {
    let all = leaf_list(c, ty);
    let vars = room::<u32>(c.a, all.len);
    for mut v in vars, l in all { v = cl_var(c.b, l.m); }
    vars
}

struct Room { size: u32, shift: u8 }
fn slot_data(size: u32, align: u32) -> Room {
    let align = max(align, 8);
    let mut shift = 0u8;
    while 1u32 << shift as u32 < align { shift += 1; }
    Room { size: round_up(max(size, 8), align), shift: shift }
}
fn slot(c: *Check, size: u32, align: u32) -> u32 { let r = slot_data(size, align); cl_slot(c.b, r.size, r.shift) }

// The address of a new place on the stack for a value of type `ty`. The stack is aligned to 16. Where that is not enough
// (an `f32x8`, which C may read as a whole), the place is larger and the address in it rounded up.
fn stack_room(c: *Check, ty: *Ty) -> u32 {
    let align = align_of(ty);
    let more = max(align, 16) - 16;
    let addr = cl_slot_addr(c.b, slot(c, bytes_of(ty) + more, min(align, 16)));
    if more == 0 { return addr; }
    cl_imm(c.b, Imm::Band, plus(c, addr, more as i64), -(align as i64))
}

// put `v` in a stack slot of its own, and give the address
fn put_in_slot(c: *Check, v: V) -> u32 {
    let addr = stack_room(c, v.ty);
    write(c, in_memory(v.ty, addr), v.vals);
    addr
}
// copy a value to a fresh stack slot (field layout as in memory)
fn spill(c: *Check, v: V) -> u32 {
    let s = slot(c, bytes_of(v.ty), align_of(v.ty));
    for l in leaf_list(c, v.ty), x in v.vals { cl_slot_store(c.b, x, s, l.at as i32); }
    s
}
fn unspill(c: *Check, ty: *Ty, s: u32) -> V {
    let all = leaf_list(c, ty);
    let vals = room::<u32>(c.a, all.len);
    for mut x in vals, l in all { x = cl_slot_load(c.b, l.m, s, l.at as i32); }
    V { ty: ty, vals: vals }
}

fn read(c: *Check, p: Place) -> V {
    match p.at {
        At::Vars => {
            let vals = room::<u32>(c.a, p.ids.len);
            for mut x in vals, v in p.ids { x = cl_get(c.b, v); }
            V { ty: p.ty, vals: vals }
        }
        At::Mem => {
            let all = leaf_list(c, p.ty);
            let vals = room::<u32>(c.a, all.len);
            for mut x in vals, l in all { x = cl_load(c.b, l.m, p.addr, (p.off + l.at) as i32, false); }
            V { ty: p.ty, vals: vals }
        }
        At::Lane => one(c, p.ty, cl_lane(c.b, cl_get(c.b, p.ids[0]), p.lane)),
        At::Val => V { ty: p.ty, vals: p.ids },
        At::Popped => take_popped(c, p.popped),
        At::Gone => never(c),
    }
}
fn read_one(c: *Check, p: Place) -> u32 { read(c, p).vals[0] }

fn write(c: *Check, p: Place, vals: [u32]) {
    match p.at {
        At::Vars => { for v in p.ids, x in vals { cl_set(c.b, v, x); } }
        At::Mem => { for l in leaf_list(c, p.ty), x in vals { cl_store(c.b, x, p.addr, (p.off + l.at) as i32); } }
        At::Lane => cl_set(c.b, p.ids[0], cl_set_lane(c.b, cl_get(c.b, p.ids[0]), vals[0], p.lane)),
        _ => {}
    }
}

// ---- calls

fn results(c: *Check, n: i64) -> [u32] {
    let all = room::<u32>(c.a, n);
    for mut x in all, k in 0.. { x = cl_result(c.b, k); }
    all
}
// (0 if it gives nothing)
fn call_host(c: *Check, id: u32, args: [u32]) -> u32 {
    let f = func_ref(c, id);
    if cl_call(c.b, f, args.ptr, args.len) > 0 { cl_result(c.b, 0) } else { 0 }
}
// a function of the runtime that only the programs which use it refer to; it takes numbers, and gives one or nothing
fn call_runtime(c: *Check, name: [u8], args: [u32], gives: bool) -> u32 {
    let params = room::<u8>(c.a, args.len);
    for mut p in params { p = Mach::I64 as u8; }
    call_host(c, import(c, name, params, if gives { I64S[..1] } else { none() }), args)
}
static I64S: [u8; 4] = [3, 3, 3, 3];

// after a call of a function that returns `!`: the code there does not go on
fn no_return(c: *Check) -> V { cl_trap(c.b); c.term = true; never(c) }

// A call with the C convention of `f`, or of the function at `at` with the signature `sig`. A struct of 1, 2, 4 or 8 bytes
// is an integer; of any other the address is passed, as is that of the place for the result. (For Linux see sysv.k.)
struct Callee { f: u32, sig: u32, at: u32, pointer: bool }
fn c_call(c: *Check, f: Callee, args: [V], ret: *Ty) -> V {
    let mut flat: [u32] = none();
    let is_struct = match ret.kind { Kind::Struct(_) => true, _ => false };
    let by_address = is_struct && if c.linux { sysv_in_memory(c, ret) } else { passed(ret).m == None };
    let mut place = 0u32;
    if by_address {
        place = stack_room(c, ret);
        add(c.a, &flat, place);
    }
    if c.linux { sysv_args(c, args, ret, &flat); } else {
        for v in args {
            if let Kind::Struct(_) = v.ty.kind {
                add(c.a, &flat, match passed(v.ty).m { Some(m) => cl_slot_load(c.b, m, spill(c, v), 0), None => put_in_slot(c, v) });
            } else { add(c.a, &flat, v.vals[0]); }
        }
    }
    if f.pointer { cl_call_at(c.b, f.sig, f.at, flat.ptr, flat.len); } else { cl_call(c.b, f.f, flat.ptr, flat.len); }
    if ret == c.t.never { return no_return(c); }
    if ret == c.t.unit { return unit_value(c); }
    if by_address { return read(c, in_memory(ret, place)); }
    if is_struct && c.linux { return sysv_result(c, ret); }
    let x = cl_result(c.b, 0);
    if !is_struct { return one(c, ret, x); }
    let s = slot(c, 8, 8);
    cl_slot_store(c.b, x, s, 0);
    unspill(c, ret, s)
}

fn koto_call(c: *Check, f: *Func, args: [u32]) -> V {
    // The value is read right after the call, so all calls in a function share one place.
    let mut flat = args;
    let mut to = 0u32;
    let by_address = ret_in_memory(c, f.ret);
    if by_address {
        to = ret_place(c, f.ret);
        flat = none();
        add(c.a, &flat, to);
        add_all(c, &flat, args);
    }
    let mut n = 0;
    if f.id == NO_CODE {
        // the unknown function in an `inline fn` that is only checked, or one that it is given to: this code is not kept
        let s = koto_sig(c, f);
        let sig = cl_sig_ref(c.b, &s);
        n = cl_call_at(c.b, sig, int(c, 0), flat.ptr, flat.len);
    } else {
        let r = func_ref(c, f.id);
        n = cl_call(c.b, r, flat.ptr, flat.len);
    }
    if f.ret == c.t.never { return no_return(c); }
    if by_address { return read(c, in_memory(f.ret, to)); }
    V { ty: f.ret, vals: results(c, n) }
}
const NO_CODE: u32 = 0xFFFFFFFE;        // `Func.id` of one without code of its own

// the address of the place for what the functions called here write, which gets large enough for `ty`
fn ret_place(c: *Check, ty: *Ty) -> u32 {
    // the stack is aligned to 16, which is enough: an `f32x8` is written and read in halves
    let r = slot_data(bytes_of(ty), min(align_of(ty), 16));
    if !c.has_ret_slot { c.has_ret_slot = true; c.ret_slot = cl_slot(c.b, r.size, r.shift); }
    cl_grow_slot(c.b, c.ret_slot, r.size, r.shift);
    cl_slot_addr(c.b, c.ret_slot)
}

// ---- the checks of --debug (rt/bounds.rs)

// what the code calls and reads
struct Host {
    index_failed: u32, check_pointer: u32, range_failed: u32, lengths_failed: u32, match_failed: u32, check_range: u32, heap: u32,
    print_i64: u32, print_u64: u32, print_f64: u32, print: u32, format: u32, alloc: u32, free: u32, clock: u32, grow: u32, same: u32,
}

// go on if `ok`, else call `failed`, which does not return
fn or_fail(c: *Check, ok: u32, failed: u32, args: [u32]) {
    let fail = cl_block(c.b);
    let go_on = cl_block(c.b);
    cl_cold(c.b, fail);
    branch(c, ok, go_on, fail);
    cl_switch(c.b, fail);
    call_host(c, failed, args);
    cl_trap(c.b);
    cl_switch(c.b, go_on);
}

// both slices of a `for` have the same length
fn check_lengths(c: *Check, first: u32, len: u32, pos: Pos) {
    if !c.debug { return; }
    let outer = at_line(c, pos);
    let ok = cl_icmp(c.b, Cmp::Eq, first, len);
    or_fail(c, ok, c.host.lengths_failed, [first, len][..]);
    cl_line(c.b, outer);
}

// 0 <= i < n (`&a[n]` is allowed as well)
fn check_index(c: *Check, i: u32, n: u32, unsigned: bool, pos: Pos) {
    if !c.debug { return; }
    let outer = at_line(c, pos);
    let ok = cl_icmp(c.b, if c.address_only { Cmp::Ule } else { Cmp::Ult }, i, n);
    let fail = cl_block(c.b);
    let go_on = cl_block(c.b);
    cl_cold(c.b, fail);
    branch(c, ok, go_on, fail);
    cl_switch(c.b, fail);
    let u = int(c, unsigned as i64);
    call_host(c, c.host.index_failed, [i, n, u][..]);
    cl_trap(c.b);
    cl_switch(c.b, go_on);
    cl_line(c.b, outer);
}

// 0 <= from <= to <= len, or for a pointer (no `len`): the range is inside the block that it points into
fn check_range(c: *Check, ptr: u32, from: u32, to: Option<u32>, len: Option<u32>, size: u32, pos: Pos) {
    if !c.debug { return; }
    let outer = at_line(c, pos);
    if let Some(len) = len {
        let to = match to { Some(x) => x, None => len };
        let ok1 = cl_icmp(c.b, Cmp::Ule, from, to);
        let ok2 = cl_icmp(c.b, Cmp::Ule, to, len);
        or_fail(c, bin(c, Bin::Band, ok1, ok2), c.host.range_failed, [from, to, len][..]);
    } else if let Some(to) = to {
        let size = int(c, size as i64);
        call_host(c, c.host.check_range, [ptr, from, to, size][..]);
    }
    cl_line(c.b, outer);
}

const HEAP_SIZE: i64 = 1 << 36;         // these two as in rt/bounds.rs
const GRANULE_BITS: i64 = 16;

// `p[i]`, at `addr`: inside of the block that p points into, if that is one of `alloc`
fn check_pointer(c: *Check, p: u32, i: u32, addr: u32, size: u32, pos: Pos) {
    if !c.debug { return; }
    let outer = at_line(c, pos);
    let look_up = cl_block(c.b);
    let fail = cl_block(c.b);
    let go_on = cl_block(c.b);
    cl_cold(c.b, fail);
    let heap = cl_data_addr(c.b, cl_data_ref(c.b, c.host.heap));
    let base = cl_load(c.b, Mach::I64, heap, 0, true);
    let at = bin(c, Bin::Isub, p, base);
    let all = int(c, HEAP_SIZE);
    branch(c, cl_icmp(c.b, Cmp::Ult, at, all), look_up, go_on);

    cl_switch(c.b, look_up);
    let table = cl_load(c.b, Mach::I64, heap, 8, true);
    let k = cl_imm(c.b, Imm::Ushr, at, GRANULE_BITS);
    let k = cl_imm(c.b, Imm::Ishl, k, 4);       // 16 bytes each: start, end
    let granule = bin(c, Bin::Iadd, table, k);
    let start = cl_load(c.b, Mach::I64, granule, 0, false);
    let end = cl_load(c.b, Mach::I64, granule, 8, false);
    let after = if c.address_only { addr } else { plus(c, addr, size as i64) };
    let ok1 = cl_icmp(c.b, Cmp::Uge, addr, start);
    let ok2 = cl_icmp(c.b, Cmp::Ule, after, end);
    branch(c, bin(c, Bin::Band, ok1, ok2), go_on, fail);

    cl_switch(c.b, fail);
    let size = int(c, size as i64);
    let only = int(c, c.address_only as i64);
    call_host(c, c.host.check_pointer, [p, i, size, only][..]);
    jump(c, go_on, none());
    cl_switch(c.b, go_on);
    cl_line(c.b, outer);
}

// what the pointer `p` points to
fn follow(c: *Check, p: Place, pos: Pos) -> Place {
    let Kind::Ptr(e) = p.ty.kind else { return p; };
    let x = read_one(c, p);
    if c.debug { let zero = int(c, 0); check_pointer(c, x, zero, x, bytes_of(e), pos); }
    in_memory(e, x)
}

// ---- `v.pop()`: nothing is taken until this

// go to `some` with one element less, or to `nothing` if there is none
fn branch_popped(c: *Check, p: *Popped, some: u32, nothing: u32) {
    let take = cl_block(c.b);
    branch(c, p.n, take, nothing);
    cl_switch(c.b, take);
    write(c, p.len, [p.last][..]);
    jump(c, some, none());
}
// the element (in the code that `some` leads to)
fn popped_value(c: *Check, p: *Popped) -> V { read(c, in_memory(p.elem, p.addr)) }

// the whole `Option<T>` as a value
fn take_popped(c: *Check, p: *Popped) -> V {
    let some = cl_block(c.b);
    let nothing = cl_block(c.b);
    let done = cl_block(c.b);
    block_takes(c, done, p.ty);
    branch_popped(c, p, some, nothing);
    cl_switch(c.b, nothing);
    jump(c, done, pack(c, p.ty, 0, none()).vals);
    cl_switch(c.b, some);
    jump(c, done, pack(c, p.ty, 1, popped_value(c, p).vals).vals);
    cl_switch(c.b, done);
    V { ty: p.ty, vals: block_values(c, done) }
}

// ---- signatures

// a value in the C convention (one that may be there: see `c_value` in check.k)
fn in_c(x: *Ty) -> u8 {
    let Some(m) = passed(x).m else { return Mach::I64 as u8; };         // the address of a struct
    let ty = if let Kind::Enum(e) = x.kind { e.tag } else { x };
    let more = match ty.kind {
        Kind::Bool | Kind::U8 | Kind::U16 | Kind::U32 => UEXT,
        Kind::I8 | Kind::I16 | Kind::I32 => SEXT,
        _ => 0,
    };
    m as u8 + more
}
fn sig_in_c(c: *Check, ps: [*Ty], ret: *Ty) -> Sig {
    if c.linux { return sysv_sig(c, ps, ret); }
    let mut params: [u8] = none();
    let mut rets: [u8] = none();
    if ret != c.t.unit && ret != c.t.never { add(c.a, if passed(ret).m == None { &params } else { &rets }, in_c(ret)); }
    for p in ps { add(c.a, &params, in_c(p)); }
    Sig { params: params, rets: rets, .. }
}
fn same_sig(x: Sig, y: Sig) -> bool { x.params == y.params && x.rets == y.rets && x.tail == y.tail && x.stack == y.stack }

// the symbol of a function; the prefix keeps it apart from those of C (as the C `main`)
fn declare_fn(c: *Check, f: *Func) -> u32 { declare(c, format(room, c.a, "koto_fn_{}", f.name), Linkage::Local, sig_of(c, f)) }
fn sig_of(c: *Check, f: *Func) -> Sig {
    if f.c { return sig_in_c(c, f.params, f.ret); }
    let mut s = koto_sig(c, f);
    if f.name == "main" { s.tail = 0; }         // the C `main` calls it
    s
}

// the functions of the runtime
fn declare_host(c: *Check) {
    let h = &c.host;
    let ints = I64S[..];
    let float = [Mach::F64 as u8];
    let byte = [Mach::I8 as u8];
    if c.debug {
        h.index_failed = import(c, "koto_index_failed", ints[..3], none());
        h.check_pointer = import(c, "koto_check_pointer", ints, none());
        h.range_failed = import(c, "koto_range_failed", ints[..3], none());
        h.lengths_failed = import(c, "koto_lengths_failed", ints[..2], none());
        h.match_failed = import(c, "koto_match_failed", ints[..1], none());
        h.check_range = import(c, "koto_check_range", ints, none());
        let name: [u8] = "koto_heap";
        h.heap = cl_declare_data(c.b, name.ptr, name.len, Linkage::Import, false);
    }
    h.print_i64 = import(c, "koto_print_i64", ints[..1], none());
    h.print_u64 = import(c, "koto_print_u64", ints[..1], none());
    h.print_f64 = import(c, "koto_print_f64", float[..], none());
    h.print = import(c, "koto_print", ints[..2], none());
    h.format = import(c, "koto_format", ints, ints[..1]);
    h.alloc = import(c, if c.debug { "koto_debug_alloc" } else { "koto_alloc" }, ints[..1], ints[..1]);
    h.free = import(c, if c.debug { "koto_debug_free" } else { "koto_free" }, ints[..1], none());
    h.clock = import(c, "koto_clock", none(), float[..]);
    h.grow = import(c, if c.debug { "koto_debug_grow" } else { "koto_grow" }, ints[..3], ints[..1]);
    h.same = import(c, "koto_same", ints[..3], byte[..]);
}
