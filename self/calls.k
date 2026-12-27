// Operators, casts, calls, builtin functions, `Vec<T>` and `inline fn`: the rest of `FnCx` in src/codegen.rs, and
// src/codegen/list.rs, in koto. The same names and order; the rules are told there. For body.k.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "check.k";
use "later.k";
use "generic.k";
use "matching.k";
use "body.k";
use "format.k";
use "clif.k";
use "emit.k";
use "../examples/arena.k";

fn is_null(e: *Expr) -> bool { match e.kind { ExprKind::Null => true, _ => false } }
fn is_string(e: *Expr) -> bool { match e.kind { ExprKind::Str(_) => true, _ => false } }

// ---- operators

fn truth(c: *Check, x: u32) -> V { one(c, c.t.bool, x) }

// `x == y` was compared: is that `==` or `!=`?
fn equal_or_not(c: *Check, op: BinOp, same: u32) -> V { truth(c, if op == BinOp::Eq { same } else { flip(c, same) }) }

fn binary(c: *Check, op: BinOp, l: *Expr, r: *Expr, exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    if op == BinOp::And || op == BinOp::Or {
        let lv = expr(c, l, t.bool)?;
        if c.term { return Ok(never(c)); }
        expect_ty(c, l.pos, t.bool, lv.ty, "operand of && / ||")?;
        let right = cl_block(c.b);
        let merge = cl_block(c.b);
        cl_param(c.b, merge, Mach::I8);
        if op == BinOp::And { branch_with(c, lv.vals[0], right, none(), merge, lv.vals); } else { branch_with(c, lv.vals[0], merge, lv.vals, right, none()); }
        enter(c, right);
        let rv = expr(c, r, t.bool)?;
        if !c.term {
            expect_ty(c, r.pos, t.bool, rv.ty, "operand of && / ||")?;
            jump(c, merge, rv.vals);
        }
        enter(c, merge);
        return Ok(truth(c, cl_block_param(c.b, merge, 0)));
    }
    let arith = !compares(op);
    // text: `s == "abc"`
    if !arith && (is_string(l) || is_string(r)) {
        let equal = op == BinOp::Eq || op == BinOp::Ne;
        let s = if is_string(r) { l } else { r };
        let ty = type_of(c, s);
        if ty != null {
            if is_text_ptr(ty) { return halt(c, pos, "this would compare addresses, not text: compare a `[u8]` (`p[0..n] {} \"..\"`)", if equal { "==" } else { "<" }); }
            if equal && is_bytes(ty) {
                let v = expr(c, s, null)?;
                if c.term { return Ok(never(c)); }
                let ExprKind::Str(text) = (if is_string(r) { r } else { l }).kind else { return Ok(never(c)); };
                return Ok(equal_or_not(c, op, is_text(c, v, text)));
            }
            if !equal && let Kind::Slice(_) = ty.kind {
                let lv = expr(c, l, ty)?;
                if c.term { return Ok(never(c)); }
                let rv = expr(c, r, ty)?;
                if c.term { return Ok(never(c)); }
                return binop_values(c, op, lv, rv, pos);
            }
        }
    }
    // literal typing: `x * 2.0` gives the literal x's type, whichever side it is on
    let outer = if arith { exp } else { null };
    let mut lv = never(c);
    let mut rv = lv;
    if is_untyped_literal(l) && !is_untyped_literal(r) {
        rv = expr(c, r, outer)?;
        if c.term { return Ok(never(c)); }
        lv = expr(c, l, rv.ty)?;
    } else {
        lv = expr(c, l, from_or_lane(c, l, r, outer))?;
        if c.term { return Ok(never(c)); }
        rv = expr_like(c, r, lane_or(c, r, lv.ty), l)?;
    }
    if c.term { return Ok(never(c)); }
    lv = in_all_lanes(c, l, lv, rv.ty);
    rv = in_all_lanes(c, r, rv, lv.ty);
    if !arith && lv.ty == rv.ty && !is_null(l) && !is_null(r) { not_by_address(c, lv.ty, pos)?; }
    // comparing any pointer with a `*void` compares the addresses
    if !arith && let Kind::Ptr(_) = lv.ty.kind && rv.ty == ptr_to(t, t.void) { lv.ty = rv.ty; }
    if (op == BinOp::Eq || op == BinOp::Ne) && lv.ty == rv.ty && is_full_enum(lv.ty) {
        // where one side is a variant as it is written, only that one has to be compared
        let a = written_variant(c, l, lv.ty);
        let b = written_variant(c, r, lv.ty);
        let same = if a >= 0 && b < 0 { same_enums(c, rv, lv, a, pos)? } else { same_enums(c, lv, rv, b, pos)? };
        return Ok(equal_or_not(c, op, same));
    }
    binop_values(c, op, lv, rv, pos)
}
fn written_variant(c: *Check, e: *Expr, ty: *Ty) -> i64 {
    let ExprKind::Variant(x) = e.kind else { return -1; };
    match variant_named(c.t, x.ty, x.name, ty, e.pos) { Ok(Which::Known(_, k)) => k, _ => -1 }
}

// what a caller that gives `*u8` means instead; empty: another type
fn text_type(x: *Ty) -> [u8] {
    if is_text_ptr(x) { return "[u8]"; }
    if let Kind::Slice(e) = x.kind && text_type(e) == "[u8]" { return "[[u8]]"; }
    ""
}
// `y == x` where `T` is `*u8`: whoever calls that means the text
fn not_by_address(c: *Check, compared: *Ty, pos: Pos) -> Result<(), Fault> {
    if text_type(compared).len == 0 { return Ok(()); }
    for x in c.type_args {
        if x.ty == null { continue; }
        if text_type(x.ty).len == 0 { continue; }
        let all = room::<[u8]>(c.a, c.type_args.len);
        for mut to in all, y in c.type_args {
            to = if y.ty != null { text_type(y.ty) } else { "" };
            if to.len == 0 { to = ".."; }
        }
        return halt(c, pos, "this would compare addresses, not text: `{}` is `{}` here. Write the type in the call that decides it: `{}::<{}>(..)`", x.name, show(c, x.ty), c.def.name, joined(c.a, all, ", "));
    }
    Ok(())
}

fn not_for<T>(c: *Check, op: BinOp, ty: *Ty, pos: Pos, more: [u8]) -> Result<T, Fault> { halt(c, pos, "{} is not defined for `{}`{}", op, show(c, ty), more) }

fn compared(op: BinOp, unsigned: bool) -> Cmp {
    match op {
        BinOp::Eq => Cmp::Eq,
        BinOp::Ne => Cmp::Ne,
        BinOp::Lt => if unsigned { Cmp::Ult } else { Cmp::Slt },
        BinOp::Le => if unsigned { Cmp::Ule } else { Cmp::Sle },
        BinOp::Gt => if unsigned { Cmp::Ugt } else { Cmp::Sgt },
        _ => if unsigned { Cmp::Uge } else { Cmp::Sge },
    }
}
fn float_compared(op: BinOp) -> Fcmp {
    match op { BinOp::Eq => Fcmp::Eq, BinOp::Ne => Fcmp::Ne, BinOp::Lt => Fcmp::Lt, BinOp::Le => Fcmp::Le, BinOp::Gt => Fcmp::Gt, _ => Fcmp::Ge }
}
fn int_op(op: BinOp, unsigned: bool) -> Bin {
    match op {
        BinOp::Add => Bin::Iadd,
        BinOp::Sub => Bin::Isub,
        BinOp::Mul => Bin::Imul,
        BinOp::Div => if unsigned { Bin::Udiv } else { Bin::Sdiv },
        BinOp::Rem => if unsigned { Bin::Urem } else { Bin::Srem },
        BinOp::BitAnd => Bin::Band,
        BinOp::BitOr => Bin::Bor,
        BinOp::BitXor => Bin::Bxor,
        BinOp::Shl => Bin::Ishl,
        _ => if unsigned { Bin::Ushr } else { Bin::Sshr },
    }
}
fn float_op(op: BinOp) -> Bin { match op { BinOp::Add => Bin::Fadd, BinOp::Sub => Bin::Fsub, BinOp::Mul => Bin::Fmul, _ => Bin::Fdiv } }

fn binop_values(c: *Check, op: BinOp, lv: V, rv: V, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    let ty = lv.ty;
    if let Kind::Ptr(_) = ty.kind && (op == BinOp::Add || op == BinOp::Sub) && is_int(rv.ty) { return fail(pos, "a pointer is not a number: the address of an element is `&p[i]` (`&p[-i]` for one before it)"); }
    if ty != rv.ty { return halt(c, pos, "operands of {} differ: `{}` vs `{}` (use `as` to convert)", op, show(c, ty), show(c, rv.ty)); }
    if let Kind::Vec(l, n) = ty.kind { return vec_binop(c, op, lv, rv, l, n, pos); }
    let equal = op == BinOp::Eq || op == BinOp::Ne;
    if let Kind::Slice(e) = ty.kind {
        if equal { return Ok(equal_or_not(c, op, same_slices(c, lv, rv, pos)?)); }
        if e == t.u8 && compares(op) { return Ok(truth(c, text_order(c, compared(op, false), lv, rv))); }
    }
    if leaf_count(ty) == 0 { return not_for(c, op, ty, pos, ""); }
    let mut pointer = false;
    match ty.kind {
        Kind::Enum(_) => if is_full_enum(ty) { return not_for(c, op, ty, pos, ", which has values (use `match`)"); },
        Kind::Struct(_) | Kind::Array(..) | Kind::Slice(_) | Kind::List(_) => return not_for(c, op, ty, pos, " (write a function)"),
        Kind::Ptr(_) | Kind::FnPtr(..) => pointer = true,
        _ => {}
    }
    let x = lv.vals[0];
    let y = rv.vals[0];
    // u8 and pointers compare unsigned; i32/i64 signed
    let unsigned = is_unsigned(ty) || pointer;
    if compares(op) {
        if !equal && (ty == t.bool || is_plain(ty)) { return not_for(c, op, ty, pos, ""); }
        return Ok(truth(c, if is_float(ty) { cl_fcmp(c.b, float_compared(op), x, y) } else { cl_icmp(c.b, compared(op, unsigned), x, y) }));
    }
    let ok = match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => is_int(ty) || is_float(ty),
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => is_int(ty) || ty == t.bool,
        _ => is_int(ty),
    };
    if !ok { return not_for(c, op, ty, pos, ""); }
    Ok(one(c, ty, bin(c, if is_float(ty) { float_op(op) } else { int_op(op, unsigned) }, x, y)))
}

// `a << b` / `a >> b` on 4 lanes, each lane by its own amount (modulo 32, like i32): one instruction if all amounts are
// one splatted value, otherwise the lanes are shifted one by one (x64 has nothing for that).
fn shift_chunk(c: *Check, op: BinOp, a: u32, b: u32) -> u32 {
    let shift = int_op(op, false);
    if cl_is_splat(c.b, b) { return bin(c, shift, a, cl_lane(c.b, b, 0)); }
    let mut r = a;
    for k in 0..4 {
        let x = cl_lane(c.b, a, k as u8);
        let by = cl_lane(c.b, b, k as u8);
        r = cl_set_lane(c.b, r, bin(c, shift, x, by), k as u8);
    }
    r
}

fn vec_binop(c: *Check, op: BinOp, lv: V, rv: V, l: Lane, n: u32, pos: Pos) -> Result<V, Fault> {
    let ok = match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul => l != Lane::Mask,
        BinOp::Div => l == Lane::F32,
        BinOp::Shl | BinOp::Shr => l == Lane::I32,
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => l != Lane::F32,
        _ => compares(op) && l != Lane::Mask,
    };
    if !ok { return not_for(c, op, lv.ty, pos, ""); }
    let vals = room::<u32>(c.a, lv.vals.len);
    for mut to in vals, x in lv.vals, y in rv.vals {
        if compares(op) { to = if l == Lane::F32 { cl_fcmp(c.b, float_compared(op), x, y) } else { cl_icmp(c.b, compared(op, false), x, y) }; continue; }
        if op == BinOp::Shl || op == BinOp::Shr { to = shift_chunk(c, op, x, y); continue; }
        to = bin(c, if l == Lane::F32 { float_op(op) } else { int_op(op, false) }, x, y);
    }
    Ok(V { ty: if compares(op) { vec_of(c.t, Lane::Mask, n) } else { lv.ty }, vals: vals })
}

fn cast(c: *Check, v: V, to: *Ty, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    let mut from = v.ty;
    if let Kind::Enum(e) = v.ty.kind && e.plain && is_int(to) { from = e.tag; }       // its number
    if from == to { return Ok(V { ty: to, vals: v.vals }); }
    if leaf_count(v.ty) == 0 { return halt(c, pos, "cannot cast `{}`", show(c, from)); }
    if let Kind::Vec(lf, nf) = from.kind && let Kind::Vec(lt, nt) = to.kind {
        if nf != nt { return halt(c, pos, "cannot cast `{}` to `{}` (lane counts differ)", show(c, from), show(c, to)); }
        if lt != Lane::Mask && !(lf == Lane::F32 && lt == Lane::F32) {
            let vals = room::<u32>(c.a, v.vals.len);
            for mut y in vals, x in v.vals {
                y = x;                  // mask -> i32xN: same bits (-1 / 0)
                if lf == Lane::I32 && lt == Lane::F32 { y = cl_convert(c.b, Conv::FromSint, Mach::F32X4, x); }
                if lf == Lane::F32 && lt == Lane::I32 { y = cl_convert(c.b, Conv::ToSint, Mach::I32X4, x); }
            }
            return Ok(V { ty: to, vals: vals });
        }
    }
    let x = v.vals[0];
    let m = mach(to);
    if (is_int(from) || from == t.bool) && is_int(to) {
        // widen by sign (unsigned ones and bool: by zeros), narrow by truncation
        let have = mach_bytes(mach(from));
        let want = mach_bytes(m);
        if have == want { return Ok(one(c, to, x)); }
        return Ok(one(c, to, cl_convert(c.b, if want < have { Conv::Ireduce } else if is_unsigned(from) || from == t.bool { Conv::Uextend } else { Conv::Sextend }, m, x)));
    }
    if is_int(from) && is_float(to) { return Ok(one(c, to, cl_convert(c.b, if is_unsigned(from) { Conv::FromUint } else { Conv::FromSint }, m, x))); }
    if is_float(from) && is_int(to) { return Ok(one(c, to, cl_convert(c.b, if is_unsigned(to) { Conv::ToUint } else { Conv::ToSint }, m, x))); }
    if is_float(from) && is_float(to) { return Ok(one(c, to, cl_convert(c.b, if to == t.f64 { Conv::Fpromote } else { Conv::Fdemote }, m, x))); }
    let address = match to.kind { Kind::Ptr(_) | Kind::FnPtr(..) | Kind::I64 => true, _ => false };
    let ok = match from.kind { Kind::Ptr(_) | Kind::FnPtr(..) | Kind::I64 => address, _ => false };
    if ok { Ok(one(c, to, x)) } else { halt(c, pos, "cannot cast `{}` to `{}`", show(c, from), show(c, to)) }
}

// ---- calls

// the values of the arguments (if the code there goes on)
fn given_args(c: *Check, name: [u8], params: [*Ty], args: [*Expr], pos: Pos) -> Result<[V], Fault> {
    if args.len != params.len { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, params.len, args.len); }
    let vals = room::<V>(c.a, args.len);
    for a in args, want in params, mut to in vals {
        let v = expr(c, a, want)?;
        if c.term { return Ok(vals); }
        expect_ty(c, a.pos, want, v.ty, format(room, c.a, "argument of `{}`", name))?;
        to = v;
    }
    Ok(vals)
}

// through the function pointer `at`, or the one in the variable `var`, which is read after the arguments
fn call_pointer(c: *Check, name: [u8], ps: [*Ty], r: *Ty, args: [*Expr], pos: Pos, at: u32, var: [u8]) -> Result<V, Fault> {
    c_sig(c, ps, r, true, pos, format(room, c.a, "call through `{}`", name))?;
    let vals = given_args(c, name, ps, args, pos)?;
    if c.term { return Ok(never(c)); }
    let s = sig_in_c(c, ps, r);
    let sig = cl_sig_ref(c.b, &s);
    let mut to = at;
    if var.len > 0 {
        let e = keep_one(c.a, Expr { kind: ExprKind::Var(var), pos: pos });
        to = read_one(c, place(c, e)?);
    }
    Ok(c_call(c, Callee { sig: sig, at: to, pointer: true, .. }, vals, r))
}

// the values that a koto function gets (those that are functions are none)
fn flat_args(c: *Check, args: [Arg]) -> [u32] {
    let mut all: [u32] = none();
    for a in args { add_all(c, &all, a.v.vals); }
    all
}

fn call(c: *Check, both_names: [u8], type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let local = local_name(both_names);
    let name = global_name(both_names);
    let l = lookup(c, local);
    let mut f: *Func = null;
    let mut ty: *Ty = null;
    if l != null { f = l.func; ty = l.ty; } else { let s = static_named(c, name); if s != null { ty = s.ty; } }
    // through a function pointer held in a variable
    if f == null && ty != null && let Kind::FnPtr(ps, r) = ty.kind {
        if type_args.len > 0 { return halt(c, pos, "`{}` takes no type argument", name); }
        return call_pointer(c, name, ps, r, args, pos, 0, if l != null { local } else { name });
    }
    if f == null { f = fn_named(c, name); }
    if f == null { return call_builtin(c, name, type_args, args, exp, pos); }
    if f.open {
        let m = instance_of_fn(c, f, type_args, args, exp, pos)?;
        if m.f == null { return Ok(never(c)); }
        if m.f.def.inlined { return expand_inline(c, m.f, m.args, pos); }
        all_given(c, m.f, args)?;
        return Ok(koto_call(c, m.f, flat_args(c, m.args)));
    }
    if type_args.len > 0 { return halt(c, pos, "`{}` takes no type argument", name); }
    if f.c {
        let vals = given_args(c, name, f.params, args, pos)?;
        if c.term { return Ok(never(c)); }
        let mut r = func_ref(c, f.id);
        if f.own_sig { let sig = cl_sig_ref(c.b, &f.sig); r = cl_fn_ref_as(c.b, r, sig); }
        return Ok(c_call(c, Callee { f: r, .. }, vals, f.ret));
    }
    let mut text = false;
    if f.params.len > 0 { text = f.params[f.params.len - 1] == c.t.text; }
    count_args(c, name, f.params.len, text, args, pos)?;
    let mut values: [Arg] = none();
    for a in args, k in 0.. {
        if k == f.params.len { break; }
        let want = f.params[k];
        if want == c.t.text {
            let v = format_arg(c, name, args[k..], pos)?;
            if c.term { return Ok(never(c)); }
            add(c.a, &values, Arg { v: v, func: null });
            break;
        }
        let mut got = function_arg(c, a, null, none(), want)?;
        if got.func == null {
            got.v = arg(c, a, want)?;
            if c.term { return Ok(never(c)); }
        }
        expect_ty(c, a.pos, want, got.v.ty, format(room, c.a, "argument of `{}`", name))?;
        add(c.a, &values, got);
    }
    if f.def != null { if f.def.inlined { return expand_inline(c, f, values, pos); } }
    f = made_for(c, f, values, pos)?;
    all_given(c, f, args)?;
    Ok(koto_call(c, f, flat_args(c, values)))
}

fn needs_int<T>(c: *Check, pos: Pos, what: [u8], ty: *Ty) -> Result<T, Fault> { halt(c, pos, "{} must be an integer, found `{}`", what, show(c, ty)) }

fn call_builtin(c: *Check, name: [u8], type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    if type_args.len > 1 { return halt(c, pos, "`{}` takes one type at most, {} given", name, type_args.len); }
    let to: *Type = if type_args.len > 0 { type_args[0] } else { null };
    // vector constructors: f32x4(a, b, c, d) etc.
    let vt = vector_named(c, name, pos);
    if vt != null && let Kind::Vec(l, n) = vt.kind {
        if l == Lane::Mask { return fail(pos, "masks come from comparisons; they cannot be constructed"); }
        if args.len != n as i64 { return halt(c, pos, "`{}` takes {} lanes, {} given", name, n, args.len); }
        let lane = lane_ty(t, vt);
        let lanes = room::<u32>(c.a, args.len);
        for a in args, mut to in lanes {
            let v = expr(c, a, lane)?;
            if c.term { return Ok(never(c)); }
            expect_ty(c, a.pos, lane, v.ty, format(room, c.a, "lane of `{}`", name))?;
            to = v.vals[0];
        }
        let mut vals: [u32] = none();
        for k in 0..args.len / 4 {
            let mut x = cl_convert(c.b, Conv::Splat, lane_mach(l), lanes[4 * k]);
            for i in 1..4 { x = cl_set_lane(c.b, x, lanes[4 * k + i], i as u8); }
            add(c.a, &vals, x);
        }
        return Ok(V { ty: vt, vals: vals });
    }
    match name {
        "splat" | "select" | "hsum" | "any" | "all" | "first" | "bits" | "shuffle" => return vec_builtin(c, name, to, args, exp, pos),
        "size_of" => {
            if to == null { return fail(pos, "write `size_of::<T>()`"); }
            if args.len > 0 { return fail(pos, "`size_of` takes no arguments"); }
            let size = bytes_of(resolve(c, to)?) as i64;
            let mut ty = t.i64;
            if exp != null { if is_int(exp) { ty = exp; } }
            return Ok(one(c, ty, cl_int(c.b, mach(ty), size)));
        }
        _ => {}
    }
    if name == "print" && to == null && args.len > 0 {
        if starts_format(c, args[0]) {
            let x = formatted(c, args, pos)?;
            if c.term { return Ok(never(c)); }
            if x.nested { call_runtime(c, "koto_print_nested", [x.desc, x.vals][..], false); } else { call_host(c, c.host.print, [x.desc, x.vals][..]); }
            return Ok(unit_value(c));
        }
        if args.len > 1 { return fail(args[0].pos, "to print several values, start with a format string: `print(\"{} {}\", a, b)`"); }
    }
    if name == "format" && to == null { return call_format(c, args, pos); }

    let count = match name {
        "print" | "sqrt" | "abs" | "floor" | "alloc" | "free" | "flush_denormals" => 1,
        "min" | "max" => 2,
        "clock" | "args" => 0,
        _ => return halt(c, pos, "unknown function `{}`", name),
    };
    if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    if name == "alloc" {
        if to == null { return fail(pos, "write `alloc::<T>(count)`"); }
        let elem = resolve(c, to)?;
        let n = expr(c, args[0], t.i64)?;
        if c.term { return Ok(never(c)); }
        if !is_int(n.ty) { return needs_int(c, args[0].pos, "alloc count", n.ty); }
        let bytes = times(c, widen(c, n.ty, n.vals[0]), bytes_of(elem) as i64);
        return Ok(one(c, ptr_to(t, elem), call_host(c, c.host.alloc, [bytes][..])));
    }
    if to != null { return halt(c, pos, "`{}` takes no type argument", name); }
    if name == "clock" { return Ok(one(c, t.f64, call_host(c, c.host.clock, none()))); }
    if name == "flush_denormals" {
        // the setting of the CPU, for this thread; gives what it was
        let on = expr(c, args[0], t.bool)?;
        if c.term { return Ok(never(c)); }
        expect_ty(c, args[0].pos, t.bool, on.ty, "argument of `flush_denormals`")?;
        let was = call_runtime(c, "koto_flush_denormals", [cl_convert(c.b, Conv::Uextend, Mach::I64, on.vals[0])][..], true);
        return Ok(truth(c, cl_convert(c.b, Conv::Ireduce, Mach::I8, was)));
    }
    if name == "args" {
        // only a program that calls it gets the import
        let at = call_runtime(c, "koto_args", none(), true);
        return Ok(read(c, in_memory(slice_of_ty(t, slice_of_ty(t, t.u8)), at)));
    }
    let mut want: *Ty = null;
    if name != "print" && name != "free" {
        want = if args.len > 1 { from_or_lane(c, args[0], args[1], exp) } else { exp };
    }
    let v = expr(c, args[0], want)?;
    if c.term { return Ok(never(c)); }
    let ty = v.ty;
    if let Kind::Vec(..) = ty.kind {
        if args.len == 1 { return vec_math(c, name, v, v, pos, pos); }
        let w = expr(c, args[1], lane_or(c, args[1], ty))?;
        if c.term { return Ok(never(c)); }
        return vec_math(c, name, v, in_all_lanes(c, args[1], w, ty), args[1].pos, pos);
    }
    match name {
        "print" => {
            match ty.kind {
                Kind::Ptr(_) | Kind::FnPtr(..) | Kind::Slice(_) | Kind::Enum(_) => {
                    let s = printable(c, v, Spec { .. }, args[0].pos)?;
                    let x = make_text(c, [Piece { is_value: true, .. }][..], [s][..]);
                    call_host(c, c.host.print, [x.desc, x.vals][..]);
                    return Ok(unit_value(c));
                }
                _ => if !is_int(ty) && !is_float(ty) && ty != t.bool { return halt(c, args[0].pos, "cannot print `{}`", show(c, ty)); },
            }
            let mut x = v.vals[0];
            if ty == t.f32 { x = cl_convert(c.b, Conv::Fpromote, Mach::F64, x); } else if ty != t.f64 { x = widen(c, ty, x); }
            call_host(c, if is_float(ty) { c.host.print_f64 } else if ty == t.u64 { c.host.print_u64 } else { c.host.print_i64 }, [x][..]);
            Ok(unit_value(c))
        }
        "free" => {
            let Kind::Ptr(_) = ty.kind else { return fail(args[0].pos, "free expects a pointer"); };
            call_host(c, c.host.free, v.vals);
            Ok(unit_value(c))
        }
        "sqrt" | "floor" | "abs" => {
            let int = name == "abs" && is_int(ty) && !is_unsigned(ty);
            if !is_float(ty) && !int { return halt(c, args[0].pos, "`{}` is not defined for `{}`", name, show(c, ty)); }
            Ok(one(c, ty, cl_un(c.b, if int { Un::Iabs } else { float_fn(name) }, v.vals[0])))
        }
        _ => {
            // min / max
            let w = expr_like(c, args[1], ty, args[0])?;
            if c.term { return Ok(never(c)); }
            let all = in_all_lanes(c, args[0], v, w.ty);
            if let Kind::Vec(..) = all.ty.kind { return vec_math(c, name, all, w, args[1].pos, pos); }
            expect_ty(c, args[1].pos, ty, w.ty, format(room, c.a, "second argument of `{}`", name))?;
            if !is_int(ty) && !is_float(ty) { return halt(c, pos, "`{}` is not defined for `{}`", name, show(c, ty)); }
            let op = if name == "min" { if is_float(ty) { Bin::Fmin } else if is_unsigned(ty) { Bin::Umin } else { Bin::Smin } } else { if is_float(ty) { Bin::Fmax } else if is_unsigned(ty) { Bin::Umax } else { Bin::Smax } };
            Ok(one(c, ty, bin(c, op, v.vals[0], w.vals[0])))
        }
    }
}
fn float_fn(name: [u8]) -> Un { match name { "sqrt" => Un::Sqrt, "floor" => Un::Floor, _ => Un::Fabs } }

// `text`: the last of the `n` parameters is a `Format`
fn count_args(c: *Check, name: [u8], n: i64, text: bool, args: [*Expr], pos: Pos) -> Result<(), Fault> {
    if text && args.len < n { return halt(c, pos, "`{}` takes {} argument(s) and then a format string with its values, {} given", name, n - 1, args.len); }
    if !text && args.len != n { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, n, args.len); }
    Ok(())
}

// ---- print, format

fn call_format(c: *Check, args: [*Expr], pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    if gives_room(c, args) { return format_where(c, args, pos); }
    let mut into_slice = false;
    let mut into_memory = false;
    if args.len > 1 { into_slice = starts_format(c, args[1]); }
    if args.len > 2 && !into_slice { into_memory = starts_format(c, args[2]); }
    if !into_slice && !into_memory { return fail(pos, "write `format(buffer, size, \"text {}\", values..)`, or `format(slice, \"text {}\", values..)`, or `format(f, x, \"text {}\", values..)` with a function that gives the memory: the text is a string literal"); }
    let want = if into_slice { slice_of_ty(t, t.u8) } else { ptr_to(t, t.u8) };
    let buffer = expr(c, args[0], want)?;
    if c.term { return Ok(never(c)); }
    expect_ty(c, args[0].pos, want, buffer.ty, "buffer of `format`")?;
    let mut size = 0u32;
    if into_memory {
        let n = expr(c, args[1], t.i64)?;
        if c.term { return Ok(never(c)); }
        if !is_int(n.ty) { return needs_int(c, args[1].pos, "buffer size", n.ty); }
        size = widen(c, n.ty, n.vals[0]);
    } else { size = buffer.vals[1]; }
    let x = formatted(c, args[if into_slice { 1 } else { 2 }..], pos)?;
    if c.term { return Ok(never(c)); }
    let all = [buffer.vals[0], size, x.desc, x.vals];
    Ok(one(c, t.i64, if x.nested { call_runtime(c, "koto_format_nested", all[..], true) } else { call_host(c, c.host.format, all[..]) }))
}

// `format(f, x, "text {} ..", values..)`?
fn gives_room(c: *Check, args: [*Expr]) -> bool {
    if args.len < 3 { return false; }
    starts_format(c, args[2]) && koto_fn(c, args[0]) != null
}

// The length is counted, `f(x, length)` gives memory for it, and the text is written there. The value is that `[u8]`.
const FIRST: u32 = 128;         // as in rt/koto_rt.rs
fn format_where(c: *Check, args: [*Expr], pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    let ExprKind::Var(name) = args[0].kind else { return Ok(never(c)); };
    let f = koto_fn(c, args[0]);
    let x = expr(c, args[1], if f.params.len > 0 { f.params[0] } else { null })?;
    if c.term { return Ok(never(c)); }
    let ps = room::<*Ty>(c.a, 2);
    ps[0] = x.ty;
    ps[1] = t.i64;
    let want = fn_of_ty(t, ps, slice_of_ty(t, t.u8));
    let g = function_arg(c, args[0], null, none(), want)?;
    expect_ty(c, args[0].pos, want, g.v.ty, format(room, c.a, "`{}`, which gives `format` its memory", name))?;
    let s = formatted(c, args[2..], pos)?;
    if c.term { return Ok(never(c)); }
    let first = cl_slot_addr(c.b, slot(c, FIRST, 1));
    let n = call_runtime(c, if s.nested { "koto_format_length_nested" } else { "koto_format_length" }, [first, s.desc, s.vals][..], true);
    let mut values: [Arg] = none();
    add(c.a, &values, Arg { v: x, func: null });
    add(c.a, &values, Arg { v: one(c, t.i64, n), func: null });
    let mut inlined = false;
    if g.func.def != null { inlined = g.func.def.inlined; }
    let to = if inlined { expand_inline(c, g.func, values, pos)? } else { koto_call(c, g.func, flat_args(c, values)) };
    if c.term { return Ok(never(c)); }
    let n = call_runtime(c, if s.nested { "koto_format_into_nested" } else { "koto_format_into" }, [to.vals[0], to.vals[1], first, n, s.desc, s.vals][..], true);
    Ok(V { ty: to.ty, vals: list2(c, to.vals[0], n) })
}

// Is `e` what a text to be formatted starts with: a string literal, or a parameter that is a `Format`?
fn starts_format(c: *Check, e: *Expr) -> bool { is_string(e) || format_param(c, e) != null }
fn format_param(c: *Check, e: *Expr) -> *Local {
    let ExprKind::Var(name) = e.kind else { return null; };
    let l = lookup(c, name);
    if l == null { return null; }
    if l.ty == c.t.text { l } else { null }
}

// a text for the runtime: how it is put together, and where the values are. nested: one of these is a `Format`
struct Text { desc: u32, vals: u32, nested: bool }

// `args[0]` is a format string literal, the rest its values; or it is a `Format`, which has them already.
fn formatted(c: *Check, args: [*Expr], pos: Pos) -> Result<Text, Fault> {
    let l = format_param(c, args[0]);
    if l != null {
        if args.len > 1 { return fail(args[1].pos, "a `Format` has its values already: write `\"{} ..\"` before it to add others"); }
        let desc = cl_get(c.b, l.vars[0]);
        return Ok(Text { desc: desc, vals: cl_get(c.b, l.vars[1]), nested: true });
    }
    let ExprKind::Str(text) = args[0].kind else { return Ok(Text { .. }); };
    let pieces = pieces_in(c.a, text, args[0].pos)?;
    let mut specs: [Spec] = none();
    for p in pieces { if p.is_value { add(c.a, &specs, p.spec); } }
    if specs.len != args.len - 1 { return halt(c, pos, "the format string has {} `{{}}`, but {} value(s) are given", specs.len, args.len - 1); }
    let mut shown: [Shown] = none();
    for a in args[1..], s in specs {
        let mut v = V { ty: c.t.text, vals: none() };
        let l = format_param(c, a);
        if l != null { for x in l.vars { add(c.a, &v.vals, cl_get(c.b, x)); } } else { v = expr(c, a, null)?; }
        if c.term { return Ok(Text { .. }); }
        add(c.a, &shown, printable(c, v, s, a.pos)?);
    }
    Ok(make_text(c, pieces, shown))
}

// the argument for a parameter that is a `Format`: all that are left
fn format_arg(c: *Check, name: [u8], args: [*Expr], pos: Pos) -> Result<V, Fault> {
    if !starts_format(c, args[0]) { return halt(c, args[0].pos, "argument of `{}`: a `Format` starts with a string literal: write `{}(.. \"{{}}\", ..)`", name, name); }
    let x = formatted(c, args, pos)?;
    Ok(if c.term { never(c) } else { V { ty: c.t.text, vals: list2(c, x.desc, x.vals) } })
}

fn make_text(c: *Check, pieces: [Piece], shown: [Shown]) -> Text {
    let desc = text_data(c, encode(c.a, pieces, shown));
    let mut nested = false;
    for s in shown { if s.kind == 'd' { nested = true; } }
    if shown.len == 0 { return Text { desc: desc, vals: int(c, 0), nested: false }; }
    let to = slot(c, shown.len as u32 * 8, 8);
    for s in shown, k in 0.. { cl_slot_store(c.b, s.x, to, k as i32 * 8); }
    Text { desc: desc, vals: cl_slot_addr(c.b, to), nested: nested }
}

// how the runtime shows a value (see write_desc in koto_rt.rs), and its 8 bytes
fn printable(c: *Check, v: V, s: Spec, pos: Pos) -> Result<Shown, Fault> {
    let t = c.t;
    let ty = v.ty;
    let mut bad: [u8] = "";
    let pointer = match ty.kind { Kind::Ptr(_) | Kind::FnPtr(..) => true, _ => false };
    if s.decimals != None && !is_float(ty) { bad = "with a number of decimals (`.N`)"; } else if s.char {
        if ty != t.u8 { bad = "as a character (`{:c}` takes a `u8`)"; }
    } else if is_int(ty) || ty == t.bool || pointer {} else if ty == t.text {
        if s.width > 0 || s.zero || s.hex { bad = "in a width or in hexadecimal"; }
    } else if s.hex { bad = "in hexadecimal"; } else if !is_bytes(ty) && !is_float(ty) {
        match ty.kind { Kind::Enum(_) => {} _ => bad = "(print its parts)" }
    }
    if bad.len > 0 { return halt(c, pos, "cannot print `{}` {}", show(c, ty), bad); }
    if ty == t.text || is_bytes(ty) { return Ok(Shown { kind: if ty == t.text { 'd' } else { 't' }, x: cl_slot_addr(c.b, spill(c, v)) }); }
    let x = v.vals[0];
    if s.char { return Ok(Shown { kind: 'c', x: cl_convert(c.b, Conv::Uextend, Mach::I64, x) }); }
    if is_int(ty) || ty == t.bool {
        if !s.hex { return Ok(Shown { kind: if is_unsigned(ty) { 'u' } else { 'i' }, x: widen(c, ty, x) }); }
        // the bits of the value's own width: -1i32 is ffffffff
        return Ok(Shown { kind: 'x', x: if bits_of(ty) == 64 { x } else { cl_convert(c.b, Conv::Uextend, Mach::I64, x) } });
    }
    if is_float(ty) { return Ok(Shown { kind: 'f', x: if ty == t.f32 { cl_convert(c.b, Conv::Fpromote, Mach::F64, x) } else { x } }); }
    if pointer { return Ok(Shown { kind: if s.hex { 'x' } else if is_text_ptr(ty) { 's' } else { 'p' }, x: x }); }
    Ok(Shown { kind: 's', x: name_of_variant(c, ty, x) })
}

// ---- vectors

// lane-wise `m ? a : b` on one 128-bit chunk
fn select_chunk(c: *Check, l: Lane, m: u32, a: u32, b: u32) -> u32 { cl_select(c.b, if l == Lane::F32 { cl_convert(c.b, Conv::BitcastLittle, Mach::F32X4, m) } else { m }, a, b) }

// sqrt / abs / floor / min / max; `w`, which is at `at`, is the second one of `min` and `max`
fn vec_math(c: *Check, name: [u8], v: V, w: V, at: Pos, pos: Pos) -> Result<V, Fault> {
    let ty = v.ty;
    let Kind::Vec(l, _) = ty.kind else { return Ok(v); };
    let mut ok = false;
    match name {
        "sqrt" | "floor" => ok = l == Lane::F32,
        "abs" => ok = l != Lane::Mask,
        "min" | "max" => {
            expect_ty(c, at, ty, w.ty, format(room, c.a, "second argument of `{}`", name))?;
            ok = l != Lane::Mask;
        }
        _ => {}
    }
    if !ok { return halt(c, pos, "`{}` is not defined for `{}`", name, show(c, ty)); }
    let vals = room::<u32>(c.a, v.vals.len);
    for mut to in vals, x in v.vals, y in w.vals {
        if name != "min" && name != "max" { to = cl_un(c.b, if l == Lane::I32 { Un::Iabs } else { float_fn(name) }, x); continue; }
        if l == Lane::I32 { to = bin(c, if name == "min" { Bin::Smin } else { Bin::Smax }, x, y); continue; }
        // min(x, y) = x < y ? x : y  (x86 minps semantics; no NaN fix-ups)
        let m = if name == "min" { cl_fcmp(c.b, Fcmp::Lt, x, y) } else { cl_fcmp(c.b, Fcmp::Lt, y, x) };
        to = select_chunk(c, l, m, x, y);
    }
    Ok(V { ty: ty, vals: vals })
}

// bits(m): bit k is set where lane k is true. first(m): the number of the lowest one; the tag is whether there is one.
fn mask_bits(c: *Check, m: V, first: bool, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    let mut bits = cl_un(c.b, Un::HighBits, m.vals[0]);
    for y in m.vals[1..], k in 1.. { bits = bin(c, Bin::Bor, bits, cl_imm(c.b, Imm::Ishl, cl_un(c.b, Un::HighBits, y), 4 * k)); }
    if !first { return Ok(one(c, t.u32, bits)); }
    let ty = option_of(t, t.i64, "first", pos)?;
    let found = cl_icmp_imm_u(c.b, Cmp::Ne, bits, 0);
    let k = cl_convert(c.b, Conv::Uextend, Mach::I64, cl_un(c.b, Un::Ctz, bits));
    Ok(V { ty: ty, vals: keep(c.a, [found, k][..]) })
}

fn vec_builtin(c: *Check, name: [u8], to: *Type, args: [*Expr], exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    let count = match name { "splat" | "hsum" | "any" | "all" | "first" | "bits" => 1, "select" => 3, _ => 5 };
    if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    match name {
        "splat" => {
            let mut vt: *Ty = null;
            if to != null { vt = resolve(c, to)?; } else if exp != null && let Kind::Vec(..) = exp.kind { vt = exp; }
            if vt == null { return fail(pos, "write `splat::<f32x4>(x)` (vector type unknown here)"); }
            let mut lane = lane_ty(t, vt);
            if let Kind::Vec(l, _) = vt.kind && l == Lane::Mask { lane = null; }
            if lane == null { return halt(c, pos, "cannot splat into `{}`", show(c, vt)); }
            let x = expr(c, args[0], lane)?;
            if c.term { return Ok(never(c)); }
            expect_ty(c, args[0].pos, lane, x.ty, "splat value")?;
            Ok(splat(c, vt, x.vals[0]))
        }
        "select" => {
            let m = expr(c, args[0], null)?;
            if c.term { return Ok(never(c)); }
            let mut n = 0u32;
            if let Kind::Vec(l, k) = m.ty.kind && l == Lane::Mask { n = k; }
            if n == 0 { return halt(c, args[0].pos, "select needs a mask (from a vector comparison), found `{}`", show(c, m.ty)); }
            let mut a = expr(c, args[1], from_or_lane(c, args[1], args[2], exp))?;
            if c.term { return Ok(never(c)); }
            let mut b = expr(c, args[2], lane_or(c, args[2], a.ty))?;
            if c.term { return Ok(never(c)); }
            a = in_all_lanes(c, args[1], a, b.ty);
            b = in_all_lanes(c, args[2], b, a.ty);
            expect_ty(c, args[2].pos, a.ty, b.ty, "select branches")?;
            let Kind::Vec(l, k) = a.ty.kind else { return fail(args[1].pos, "select works on vectors"); };
            if k != n { return fail(pos, "mask and values have different lane counts"); }
            let vals = room::<u32>(c.a, m.vals.len);
            for mut to in vals, y in m.vals, i in 0.. { to = select_chunk(c, l, y, a.vals[i], b.vals[i]); }
            Ok(V { ty: a.ty, vals: vals })
        }
        "hsum" => {
            // sum of lanes, strictly in lane order 0,1,2,...
            let v = expr(c, args[0], null)?;
            if c.term { return Ok(never(c)); }
            let mut lane: *Ty = null;
            if let Kind::Vec(l, _) = v.ty.kind && l != Lane::Mask { lane = lane_ty(t, v.ty); }
            if lane == null { return halt(c, args[0].pos, "hsum needs f32xN or i32xN, found `{}`", show(c, v.ty)); }
            let mut sum = 0u32;
            for y in v.vals, i in 0.. { for k in 0..4 {
                let x = cl_lane(c.b, y, k as u8);
                sum = if i == 0 && k == 0 { x } else { bin(c, if lane == t.f32 { Bin::Fadd } else { Bin::Iadd }, sum, x) };
            } }
            Ok(one(c, lane, sum))
        }
        "any" | "all" | "first" | "bits" => {
            let m = expr(c, args[0], null)?;
            if c.term { return Ok(never(c)); }
            let mut mask = false;
            if let Kind::Vec(l, _) = m.ty.kind { mask = l == Lane::Mask; }
            if !mask { return halt(c, args[0].pos, "`{}` needs a mask, found `{}`", name, show(c, m.ty)); }
            if name == "first" || name == "bits" { return mask_bits(c, m, name == "first", pos); }
            let mut x = m.vals[0];
            for y in m.vals[1..] { x = bin(c, if name == "any" { Bin::Bor } else { Bin::Band }, x, y); }
            Ok(truth(c, cl_un(c.b, if name == "any" { Un::AnyTrue } else { Un::AllTrue }, x)))
        }
        _ => {
            // shuffle(v, i0, i1, i2, i3): 4-lane permutation with constant lane numbers (pshufd)
            let v = expr(c, args[0], exp)?;
            if c.term { return Ok(never(c)); }
            let mut n = 0u32;
            let mut lane = Lane::F32;
            if let Kind::Vec(l, k) = v.ty.kind { n = k; lane = l; }
            if n != 4 { return halt(c, args[0].pos, "shuffle works on 4-lane vectors, found `{}`", show(c, v.ty)); }
            let mut bytes = [0u8; 16];
            for a in args[1..], i in 0.. {
                let mut from = -1;
                if let ExprKind::Int(k, _, _) = a.kind && k >= 0 && k < 4 { from = k; }
                if from < 0 { return fail(a.pos, "shuffle lanes must be constants 0..3"); }
                for k in 0..4 { bytes[4 * i + k] = (4 * from + k) as u8; }
            }
            let x = cl_convert(c.b, Conv::BitcastLittle, Mach::I8X16, v.vals[0]);
            let y = cl_shuffle(c.b, x, &bytes[0]);
            Ok(one(c, v.ty, cl_convert(c.b, Conv::BitcastLittle, lane_mach(lane), y)))
        }
    }
}

// ---- inline fn

// Expand the body of an `inline fn` for this call. It sees only its own parameters, as in a call.
fn expand_inline(c: *Check, f: *Func, args: [Arg], pos: Pos) -> Result<V, Fault> {
    let def = f.def;
    for x in c.inside { if x.f.def == def { return halt(c, pos, "`inline fn {}` calls itself; recursive functions cannot be inline", def.name); } }
    add(c.a, &c.expanded, def);
    add(c.a, &c.inside, Inlined { f: f, pos: pos });
    let locals = c.locals;
    let loops = c.loops;
    let defers = c.defers;
    let ret = c.ret;
    let types = c.type_args;
    let outer = c.def;
    let uses = c.uses;
    let inline_ret = c.inline_ret;
    c.locals = null;
    c.loops = none();
    c.defers = none();
    c.ret = f.ret;
    c.type_args = f.type_args;
    c.def = def;
    c.uses = mem_uses(c, def.body);
    let mut new: [*Local] = none();
    for p in def.params, a in args { add(c.a, &new, if a.func != null { known_local(c, p.name, a.v.ty, a.func) } else { bind(c, p.name, a.v.ty, a.v.vals, p.mutable) }); }
    for l in new { add_local(c, l); }
    // only a body with `return` needs a block to go on in; others just have their last value
    c.inline_ret = None;
    if f.has_return && f.ret != c.t.never { let b = cl_block(c.b); block_takes(c, b, f.ret); c.inline_ret = Some(b); }
    let joins = c.inline_ret;
    let mut result = block_to(c, def.body, f.ret, if joins != None { Exit::Return } else { Exit::Nowhere });
    if let Ok(v) = result {
        if !c.term && let Err(e) = ends_with_value(c, f, v.ty) { result = Err(e); } else if let Some(b) = joins {
            if !c.term { jump(c, b, v.vals); }
            enter(c, b);
            result = Ok(V { ty: f.ret, vals: block_values(c, b) });
        }
    }
    c.inline_ret = inline_ret;
    c.uses = uses;
    c.def = outer;
    c.type_args = types;
    c.ret = ret;
    c.defers = defers;
    c.loops = loops;
    c.locals = locals;
    c.inside = c.inside[..c.inside.len - 1];
    match result { Ok(v) => Ok(v), Err(e) => with_more(Err(e), c.a, used_at(c, f, pos)) }
}

// ---- Vec<T>

// `Vec<T>::new()`, `Vec<T>::with_capacity(n)`
fn new_list(c: *Check, x: *VariantLit, pos: Pos) -> Result<V, Fault> {
    let n = x.fields.len;
    let good = x.form == Form::Tuple && (x.name == "new" && n == 0 || x.name == "with_capacity" && n == 1);
    let Some(list) = x.list else { return fail(pos, NEW_LIST); };
    if !good { return fail(pos, NEW_LIST); }
    let ty = resolve(c, list)?;
    let zero = int(c, 0);
    let vals = room::<u32>(c.a, 3);
    for mut x in vals { x = zero; }
    if n == 1 {
        let v = expr(c, x.fields[0].value, c.t.i64)?;
        if c.term { return Ok(never(c)); }
        if !is_int(v.ty) { return needs_int(c, x.fields[0].value.pos, "the capacity", v.ty); }
        vals[2] = widen(c, v.ty, v.vals[0]);
        let bytes = times(c, vals[2], bytes_of(elem_of(ty)) as i64);
        vals[0] = call_host(c, c.host.alloc, [bytes][..]);
    }
    Ok(V { ty: ty, vals: vals })
}
static NEW_LIST: [u8] = "a `Vec` is made by `Vec<T>::new()` or `Vec<T>::with_capacity(n)`";

// Is `base.name(..)` a method of a `Vec`? (Otherwise it calls a function pointer.)
fn is_list(c: *Check, base: *Expr) -> bool {
    let mut ty = type_of(c, base);
    if ty == null { return false; }
    if let Kind::Ptr(e) = ty.kind { ty = e; }
    match ty.kind { Kind::List(_) => true, _ => false }
}

fn list_method(c: *Check, base: *Expr, name: [u8], args: [*Expr], pos: Pos) -> Result<V, Fault> {
    let t = c.t;
    if name == "format" { return format_to_list(c, base, args, pos); }
    let count = match name {
        "push" | "append" => 1,
        "pop" => 0,
        _ => return halt(c, pos, "a `Vec` has `.push(x)`, `.append(s)`, `.format(\"..\", ..)` and `.pop()`, no `.{}()`", name),
    };
    if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    if name == "pop" {
        let p = popped(c, base, pos)?;
        return Ok(if p.at == At::Gone { never(c) } else { take_popped(c, p.popped) });
    }
    let p = list_place(c, base, name, pos)?;
    if p.at == At::Gone { return Ok(never(c)); }
    let elem = elem_of(p.ty);
    if name == "append" { return append(c, p, elem, args[0], pos); }
    let size = bytes_of(elem) as i64;
    let ptr = list_part(c, p, 0);
    let len = list_part(c, p, 1);
    let cap = list_part(c, p, 2);

    // the value first: it may use or change the `Vec`
    let v = expr(c, args[0], elem)?;
    if c.term { return Ok(never(c)); }
    expect_ty(c, args[0].pos, elem, v.ty, "argument of `push`")?;
    let n = read_one(c, len);
    let have = read_one(c, cap);
    let old = read_one(c, ptr);
    let grow = cl_block(c.b);
    let store = cl_block(c.b);
    cl_param(c.b, store, Mach::I64);
    cl_cold(c.b, grow);
    branch_with(c, cl_icmp(c.b, Cmp::Slt, n, have), store, [old][..], grow, none());

    cl_switch(c.b, grow);
    let more = twice(c, have, size);
    let used = times(c, n, size);
    let bytes = times(c, more, size);
    let new = call_host(c, c.host.grow, [old, used, bytes][..]);
    write(c, ptr, [new][..]);
    write(c, cap, [more][..]);
    jump(c, store, [new][..]);

    cl_switch(c.b, store);
    // in registers the variable has it; in memory it need not be read again
    let at = if ptr.at == At::Vars { read_one(c, ptr) } else { cl_block_param(c.b, store, 0) };
    let byte = times(c, n, size);
    write(c, in_memory(elem, bin(c, Bin::Iadd, at, byte)), v.vals);
    let n = plus(c, n, 1);
    write(c, len, [n][..]);
    Ok(unit_value(c))
}

// for how many elements there is memory after there was no room: twice as many (at first a cache line, or 4)
fn twice(c: *Check, have: u32, size: i64) -> u32 {
    let x = bin(c, Bin::Iadd, have, have);
    let least = int(c, max(64 / max(size, 1), 4));
    bin(c, Bin::Smax, x, least)
}

// `v.append(s)`: all elements of a slice. It may be one of `v` itself: where the memory is moved, the old one is given
// back only after they are copied.
fn append(c: *Check, list: Place, elem: *Ty, e: *Expr, pos: Pos) -> Result<V, Fault> {
    let size = bytes_of(elem) as i64;
    let mut text: [u8] = "";
    let mut short = false;
    if let ExprKind::Str(s) = e.kind && elem == c.t.u8 && s.len <= INLINE_TEXT { short = true; text = s; }
    let mut from = 0u32;
    let mut more = 0u32;
    if short { more = int(c, text.len); } else {
        let want = slice_of_ty(c.t, elem);
        let v = arg(c, e, want)?;
        if c.term { return Ok(never(c)); }
        expect_ty(c, e.pos, want, v.ty, "argument of `append`")?;
        from = v.vals[0];
        more = v.vals[1];
        if c.debug { let zero = int(c, 0); check_range(c, from, zero, Some(more), None, size as u32, pos); }
    }
    let ptr = list_part(c, list, 0);
    let len = list_part(c, list, 1);
    let cap = list_part(c, list, 2);
    let n = read_one(c, len);
    let have = read_one(c, cap);
    let old = read_one(c, ptr);
    let all = bin(c, Bin::Iadd, n, more);
    let grow = cl_block(c.b);
    let copy = cl_block(c.b);
    let done = cl_block(c.b);
    cl_param(c.b, copy, Mach::I64);
    cl_cold(c.b, grow);
    branch_with(c, cl_icmp(c.b, Cmp::Sle, all, have), copy, [old][..], grow, none());

    // no room: as for `push`, or as much as it takes
    cl_switch(c.b, grow);
    let have = bin(c, Bin::Smax, twice(c, have, size), all);
    let used = times(c, n, size);
    let bytes = times(c, have, size);
    let mut new = 0u32;
    if short { new = call_host(c, c.host.grow, [old, used, bytes][..]); } else {
        let m = times(c, more, size);
        new = call_runtime(c, if c.debug { "koto_debug_join" } else { "koto_join" }, [old, used, bytes, from, m][..], true);
    }
    write(c, ptr, [new][..]);
    write(c, cap, [have][..]);
    if short { jump(c, copy, [new][..]); } else { jump(c, done, none()); }

    cl_switch(c.b, copy);
    let byte = times(c, n, size);
    let to = bin(c, Bin::Iadd, cl_block_param(c.b, copy, 0), byte);
    if short { for x in numbers_of(c.a, text) { cl_store(c.b, cl_int(c.b, x.m, x.bits), to, x.at); } } else {
        let m = times(c, more, size);
        call_runtime(c, "koto_copy", [to, from, m][..], false);
    }
    jump(c, done, none());
    cl_switch(c.b, done);
    write(c, len, [all][..]);
    Ok(unit_value(c))
}

// `v.format("{}: {}", a, b)`: text at the end of a `Vec<u8>`, by one call of the runtime
fn format_to_list(c: *Check, base: *Expr, args: [*Expr], pos: Pos) -> Result<V, Fault> {
    let list = list_place(c, base, "format", pos)?;
    if list.at == At::Gone { return Ok(never(c)); }
    if elem_of(list.ty) != c.t.u8 { return halt(c, pos, "`format` writes text into a `Vec<u8>`, found `{}`", show(c, list.ty)); }
    let mut starts = false;
    if args.len > 0 { starts = starts_format(c, args[0]); }
    if !starts { return fail(pos, "write `v.format(\"..\", values..)`: the text is a string literal (`v.append(s)` adds a `[u8]`)"); }
    let x = formatted(c, args, pos)?;
    if c.term { return Ok(never(c)); }
    let name: [u8] = if c.debug { if x.nested { "koto_debug_append_format_nested" } else { "koto_debug_append_format" } } else { if x.nested { "koto_append_format_nested" } else { "koto_append_format" } };
    if list.at == At::Mem {
        let at = plus(c, list.addr, list.off as i64);
        call_runtime(c, name, [at, x.desc, x.vals][..], false);
        return Ok(unit_value(c));
    }
    // it lives in registers: in memory only for the call
    let s = spill(c, read(c, list));
    let at = cl_slot_addr(c.b, s);
    call_runtime(c, name, [at, x.desc, x.vals][..], false);
    write(c, list, unspill(c, list.ty, s).vals);
    Ok(unit_value(c))
}

// the `Vec` that the method `name` changes
fn list_place(c: *Check, base: *Expr, name: [u8], pos: Pos) -> Result<Place, Fault> {
    if !is_place(base) { return halt(c, base.pos, "`{}` needs a variable, a field or an element", name); }
    let mut p = place(c, base)?;
    if p.at == At::Gone { return Ok(p); }
    if let Kind::Ptr(_) = p.ty.kind { p = follow(c, p, pos); }
    assignable(c, p, base.pos, pos)?;
    Ok(p)
}

// the `v` of `v.pop()`, or null
fn pop_of(c: *Check, e: *Expr) -> *Expr {
    let ExprKind::CallPtr(f, args) = e.kind else { return null; };
    if let ExprKind::Field(v, m) = f.kind && m == "pop" && args.len == 0 && is_list(c, v) { return v; }
    null
}

// What `v.pop()` gives. Nothing is taken yet: see `branch_popped`.
fn popped(c: *Check, v: *Expr, pos: Pos) -> Result<Place, Fault> {
    let p = list_place(c, v, "pop", pos)?;
    if p.at == At::Gone { return Ok(p); }
    let elem = elem_of(p.ty);
    let ty = option_of(c.t, elem, "pop", pos)?;
    let len = list_part(c, p, 1);
    let n = read_one(c, len);
    let ptr = read_one(c, list_part(c, p, 0));
    let last = plus(c, n, -1);
    let byte = times(c, last, bytes_of(elem) as i64);
    let addr = bin(c, Bin::Iadd, ptr, byte);
    Ok(Place { at: At::Popped, ty: ty, popped: keep_one(c.a, Popped { ty: ty, elem: elem, len: len, n: n, last: last, addr: addr }), .. })
}

// ---- text

const INLINE_TEXT: i64 = 32;        // a text that is not longer is compared without a call

// `a == b` for slices: the same number of elements, and all equal
fn same_slices(c: *Check, a: V, b: V, pos: Pos) -> Result<u32, Fault> {
    let elem = elem_of(a.ty);
    if !compares_as_bytes(elem) { return halt(c, pos, "slices of `{}` cannot be compared with `==` (write a function)", show(c, elem)); }
    let more = cl_block(c.b);
    let done = cl_block(c.b);
    cl_param(c.b, done, Mach::I8);
    let same = cl_icmp(c.b, Cmp::Eq, a.vals[1], b.vals[1]);
    branch_with(c, same, more, none(), done, [same][..]);
    cl_switch(c.b, more);
    let bytes = times(c, a.vals[1], bytes_of(elem) as i64);
    let same = call_host(c, c.host.same, [a.vals[0], b.vals[0], bytes][..]);
    jump(c, done, [same][..]);
    cl_switch(c.b, done);
    Ok(cl_block_param(c.b, done, 0))
}

// `a < b` for text: by the bytes, by one call of the runtime
fn text_order(c: *Check, cc: Cmp, a: V, b: V) -> u32 {
    let order = call_runtime(c, "koto_order", [a.vals[0], a.vals[1], b.vals[0], b.vals[1]][..], true);
    cl_icmp_imm(c.b, cc, order, 0)
}

// `s == "text"`
fn is_text(c: *Check, s: V, text: [u8]) -> u32 {
    let same = cl_icmp_imm(c.b, Cmp::Eq, s.vals[1], text.len);
    if text.len == 0 { return same; }
    let more = cl_block(c.b);
    let done = cl_block(c.b);
    cl_param(c.b, done, Mach::I8);
    branch_with(c, same, more, none(), done, [same][..]);
    cl_switch(c.b, more);
    let same = has_bytes(c, s.vals[0], text);
    jump(c, done, [same][..]);
    cl_switch(c.b, done);
    cl_block_param(c.b, done, 0)
}

// A short text as numbers of 8, 4, 2 or 1 bytes: where each is, its type and its value. The last one may overlap the one
// before it.
struct TextPart { at: i32, m: Mach, bits: i64 }
fn numbers_of(a: *Arena, text: [u8]) -> [TextPart] {
    let mut out: [TextPart] = none();
    if text.len == 0 { return out; }
    let mut size = 8;
    while size > text.len { size /= 2; }
    let mut at = 0;
    while at + size <= text.len { add(a, &out, text_part(text, at, size)); at += size; }
    if text.len - at == 1 { add(a, &out, text_part(text, at, 1)); } else if at < text.len { add(a, &out, text_part(text, text.len - size, size)); }
    out
}
fn text_part(text: [u8], at: i64, size: i64) -> TextPart {
    let mut bits = 0i64;
    for x in text[at..at + size], k in 0.. { bits = bits | x as i64 << 8 * k; }
    TextPart { at: at as i32, m: match size { 8 => Mach::I64, 4 => Mach::I32, 2 => Mach::I16, _ => Mach::I8 }, bits: bits }
}

// Are the bytes at `p` those of `text`?
fn has_bytes(c: *Check, p: u32, text: [u8]) -> u32 {
    if text.len > INLINE_TEXT {
        let q = text_data(c, text);
        let n = int(c, text.len);
        return call_host(c, c.host.same, [p, q, n][..]);
    }
    let parts = numbers_of(c.a, text);
    let mut differ = 0u32;
    for s in parts, k in 0.. {
        let x = cl_load(c.b, s.m, p, s.at, false);
        let want = cl_int(c.b, s.m, s.bits);
        if parts.len == 1 { return cl_icmp(c.b, Cmp::Eq, x, want); }
        let mut d = bin(c, Bin::Bxor, x, want);
        if s.m != Mach::I64 { d = cl_convert(c.b, Conv::Uextend, Mach::I64, d); }
        differ = if k == 0 { d } else { bin(c, Bin::Bor, differ, d) };
    }
    cl_icmp_imm(c.b, Cmp::Eq, differ, 0)
}

// Go to the block of the text that `s` is: first by its length, then by comparing it with those of that length, in the
// order in which they are written.
fn dispatch_text(c: *Check, s: V, texts: [[u8]], to: [u32], other: u32) {
    let mut lengths: [Case] = none();
    for x in texts, b in to {
        let mut there = false;
        for l in lengths { if l.low == x.len { there = true; } }
        if !there { add(c.a, &lengths, Case { low: x.len, high: x.len, to: if x.len == 0 { b } else { cl_block(c.b) } }); }
    }
    dispatch(c, s.vals[1], c.t.i64, lengths, other);
    for l in lengths {
        if l.low == 0 { continue; }
        cl_switch(c.b, l.to);
        let mut left = 0;
        for x in texts { if x.len == l.low { left += 1; } }
        for x in texts, b in to {
            if x.len != l.low { continue; }
            left -= 1;
            let same = has_bytes(c, s.vals[0], x);
            let next = if left > 0 { cl_block(c.b) } else { other };
            branch(c, same, b, next);
            if next != other { cl_switch(c.b, next); }
        }
    }
}
