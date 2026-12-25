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
use "../examples/arena.k";

fn is_null(e: *Expr) -> bool { match e.kind { ExprKind::Null => true, _ => false } }
fn is_string(e: *Expr) -> bool { match e.kind { ExprKind::Str(_) => true, _ => false } }

// ---- operators

fn binary(c: *Check, op: BinOp, l: *Expr, r: *Expr, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    if op == BinOp::And || op == BinOp::Or {
        let lv = expr(c, l, t.bool)?;
        if c.term { return Ok(t.never); }
        expect_ty(c, l.pos, t.bool, lv, "operand of && / ||")?;
        let rv = expr(c, r, t.bool)?;
        if !c.term { expect_ty(c, r.pos, t.bool, rv, "operand of && / ||")?; }
        c.term = false;
        return Ok(t.bool);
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
                expr(c, s, null)?;
                return Ok(if c.term { t.never } else { t.bool });
            }
            if !equal { if let Kind::Slice(_) = ty.kind {
                let lv = expr(c, l, ty)?;
                if c.term { return Ok(t.never); }
                let rv = expr(c, r, ty)?;
                if c.term { return Ok(t.never); }
                return binop_values(c, op, lv, rv, pos);
            } }
        }
    }
    // literal typing: `x * 2.0` gives the literal x's type, whichever side it is on
    let outer = if arith { exp } else { null };
    let mut lv = t.never;
    let mut rv = t.never;
    if is_untyped_literal(l) && !is_untyped_literal(r) {
        rv = expr(c, r, outer)?;
        if c.term { return Ok(t.never); }
        lv = expr(c, l, rv)?;
    } else {
        let from = type_from(c, l, r);
        lv = expr(c, l, if from != null { from } else { outer })?;
        if c.term { return Ok(t.never); }
        rv = expr_like(c, r, lv, l)?;
    }
    if c.term { return Ok(t.never); }
    if !arith && lv == rv && !is_null(l) && !is_null(r) { not_by_address(c, lv, pos)?; }
    // comparing any pointer with a `*void` compares the addresses
    if !arith { if let Kind::Ptr(_) = lv.kind { if rv == ptr_to(t, t.void) { lv = rv; } } }
    if (op == BinOp::Eq || op == BinOp::Ne) && lv == rv && is_full_enum(lv) {
        // where one side is a variant as it is written, only that one has to be compared
        let a = written_variant(c, l, lv);
        let b = written_variant(c, r, lv);
        same_enums(c, lv, if a >= 0 && b < 0 { a } else { b }, pos)?;
        return Ok(t.bool);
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
    if let Kind::Slice(e) = x.kind { if text_type(e) == "[u8]" { return "[[u8]]"; } }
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

fn binop_values(c: *Check, op: BinOp, ty: *Ty, other: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    if let Kind::Ptr(_) = ty.kind { if (op == BinOp::Add || op == BinOp::Sub) && is_int(other) { return fail(pos, "a pointer is not a number: the address of an element is `&p[i]` (`&p[-i]` for one before it)"); } }
    if ty != other { return halt(c, pos, "operands of {} differ: `{}` vs `{}` (use `as` to convert)", op, show(c, ty), show(c, other)); }
    if let Kind::Vec(l, n) = ty.kind { return vec_binop(c, op, ty, l, n, pos); }
    let equal = op == BinOp::Eq || op == BinOp::Ne;
    if let Kind::Slice(e) = ty.kind {
        if equal {
            if !compares_as_bytes(e) { return halt(c, pos, "slices of `{}` cannot be compared with `==` (write a function)", show(c, e)); }
            return Ok(t.bool);
        }
        if e == t.u8 && compares(op) { return Ok(t.bool); }
    }
    if leaf_count(ty) == 0 { return not_for(c, op, ty, pos, ""); }
    match ty.kind {
        Kind::Enum(_) => if is_full_enum(ty) { return not_for(c, op, ty, pos, ", which has values (use `match`)"); },
        Kind::Struct(_) | Kind::Array(..) | Kind::Slice(_) | Kind::List(_) => return not_for(c, op, ty, pos, " (write a function)"),
        _ => {}
    }
    if compares(op) { return if equal || ty != t.bool && !is_plain(ty) { Ok(t.bool) } else { not_for(c, op, ty, pos, "") }; }
    let ok = match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => is_int(ty) || is_float(ty),
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => is_int(ty) || ty == t.bool,
        _ => is_int(ty),
    };
    if ok { Ok(ty) } else { not_for(c, op, ty, pos, "") }
}

fn vec_binop(c: *Check, op: BinOp, ty: *Ty, l: Lane, n: u32, pos: Pos) -> Result<*Ty, Fault> {
    let ok = match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul => l != Lane::Mask,
        BinOp::Div => l == Lane::F32,
        BinOp::Shl | BinOp::Shr => l == Lane::I32,
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => l != Lane::F32,
        _ => compares(op) && l != Lane::Mask,
    };
    if !ok { return not_for(c, op, ty, pos, ""); }
    Ok(if compares(op) { vec_of(c.t, Lane::Mask, n) } else { ty })
}

fn cast(c: *Check, v: *Ty, to: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    let mut from = v;
    if let Kind::Enum(e) = v.kind { if e.plain && is_int(to) { from = e.tag; } }       // its number
    if from == to { return Ok(to); }
    if leaf_count(v) == 0 { return halt(c, pos, "cannot cast `{}`", show(c, from)); }
    if let Kind::Vec(lf, nf) = from.kind { if let Kind::Vec(lt, nt) = to.kind {
        if nf != nt { return halt(c, pos, "cannot cast `{}` to `{}` (lane counts differ)", show(c, from), show(c, to)); }
        if lt != Lane::Mask && !(lf == Lane::F32 && lt == Lane::F32) { return Ok(to); }
    } }
    let mut ok = (is_int(from) || from == t.bool) && is_int(to) || is_int(from) && is_float(to) || is_float(from) && (is_int(to) || is_float(to));
    let address = match to.kind { Kind::Ptr(_) | Kind::FnPtr(..) | Kind::I64 => true, _ => false };
    match from.kind {
        Kind::Ptr(_) | Kind::FnPtr(..) => ok = address,
        Kind::I64 => if address { ok = true; },
        _ => {}
    }
    if ok { Ok(to) } else { halt(c, pos, "cannot cast `{}` to `{}`", show(c, from), show(c, to)) }
}

// ---- calls

// false: the code there does not go on
fn given_args(c: *Check, name: [u8], params: [*Ty], args: [*Expr], pos: Pos) -> Result<bool, Fault> {
    if args.len != params.len { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, params.len, args.len); }
    for a in args, want in params {
        let v = expr(c, a, want)?;
        if c.term { return Ok(false); }
        expect_ty(c, a.pos, want, v, format(room, c.a, "argument of `{}`", name))?;
    }
    Ok(true)
}

// after a call: a function that returns `!` does not go on
fn called(c: *Check, ret: *Ty) -> *Ty { if ret == c.t.never { c.term = true; } ret }

fn call_pointer(c: *Check, name: [u8], ps: [*Ty], r: *Ty, args: [*Expr], pos: Pos) -> Result<*Ty, Fault> {
    c_sig(c, ps, r, true, pos, format(room, c.a, "call through `{}`", name))?;
    if !given_args(c, name, ps, args, pos)? { return Ok(c.t.never); }
    Ok(called(c, r))
}

fn call(c: *Check, both_names: [u8], type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let local = local_name(both_names);
    let name = global_name(both_names);
    let l = lookup(c, local);
    let mut f: *Func = null;
    let mut ty: *Ty = null;
    if l != null { f = l.func; ty = l.ty; } else { let s = static_named(c, name); if s != null { ty = s.ty; } }
    if f == null && ty != null {
        // through a function pointer held in a variable
        if let Kind::FnPtr(ps, r) = ty.kind {
            if type_args.len > 0 { return halt(c, pos, "`{}` takes no type argument", name); }
            return call_pointer(c, name, ps, r, args, pos);
        }
    }
    if f == null { f = fn_named(c, name); }
    if f == null { return call_builtin(c, name, type_args, args, exp, pos); }
    if f.open {
        let m = instance_of_fn(c, f, type_args, args, exp, pos)?;
        if m.f == null { return Ok(c.t.never); }
        if m.f.def.inlined { return expand_inline(c, m.f, m.args, pos); }
        all_given(c, m.f, args)?;
        return Ok(called(c, m.f.ret));
    }
    if type_args.len > 0 { return halt(c, pos, "`{}` takes no type argument", name); }
    if f.c { return Ok(if given_args(c, name, f.params, args, pos)? { called(c, f.ret) } else { c.t.never }); }
    let mut text = false;
    if f.params.len > 0 { text = f.params[f.params.len - 1] == c.t.text; }
    count_args(c, name, f.params.len, text, args, pos)?;
    let mut values: [Arg] = none();
    for a in args, k in 0.. {
        if k == f.params.len { break; }
        let want = f.params[k];
        if want == c.t.text {
            if !format_arg(c, name, args[k..], pos)? { return Ok(c.t.never); }
            add(c.a, &values, Arg { ty: want, func: null });
            break;
        }
        let mut got = function_arg(c, a, null, none(), want)?;
        if got.func == null {
            got.ty = arg(c, a, want)?;
            if c.term { return Ok(c.t.never); }
        }
        expect_ty(c, a.pos, want, got.ty, format(room, c.a, "argument of `{}`", name))?;
        add(c.a, &values, got);
    }
    if f.def != null { if f.def.inlined { return expand_inline(c, f, values, pos); } }
    f = made_for(c, f, values, pos)?;
    all_given(c, f, args)?;
    Ok(called(c, f.ret))
}

fn needs_int<T>(c: *Check, pos: Pos, what: [u8], ty: *Ty) -> Result<T, Fault> { halt(c, pos, "{} must be an integer, found `{}`", what, show(c, ty)) }

fn call_builtin(c: *Check, name: [u8], type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    if type_args.len > 1 { return halt(c, pos, "`{}` takes one type at most, {} given", name, type_args.len); }
    let to: *Type = if type_args.len > 0 { type_args[0] } else { null };
    // vector constructors: f32x4(a, b, c, d) etc.
    let vt = vector_named(c, name, pos);
    if vt != null { if let Kind::Vec(l, n) = vt.kind {
        if l == Lane::Mask { return fail(pos, "masks come from comparisons; they cannot be constructed"); }
        if args.len != n as i64 { return halt(c, pos, "`{}` takes {} lanes, {} given", name, n, args.len); }
        let lane = lane_ty(t, vt);
        for a in args {
            let v = expr(c, a, lane)?;
            if c.term { return Ok(t.never); }
            expect_ty(c, a.pos, lane, v, format(room, c.a, "lane of `{}`", name))?;
        }
        return Ok(vt);
    } }
    match name {
        "splat" | "select" | "hsum" | "any" | "all" | "shuffle" => return vec_builtin(c, name, to, args, exp, pos),
        "size_of" => {
            if to == null { return fail(pos, "write `size_of::<T>()`"); }
            if args.len > 0 { return fail(pos, "`size_of` takes no arguments"); }
            resolve(c, to)?;
            if exp != null { if is_int(exp) { return Ok(exp); } }
            return Ok(t.i64);
        }
        _ => {}
    }
    if name == "print" && to == null && args.len > 0 {
        if starts_format(c, args[0]) { return Ok(if formatted(c, args, pos)? { t.unit } else { t.never }); }
        if args.len > 1 { return fail(args[0].pos, "to print several values, start with a format string: `print(\"{} {}\", a, b)`"); }
    }
    if name == "format" && to == null { return call_format(c, args, pos); }

    let count = match name {
        "print" | "sqrt" | "abs" | "floor" | "alloc" | "free" => 1,
        "min" | "max" => 2,
        "clock" | "args" => 0,
        _ => return halt(c, pos, "unknown function `{}`", name),
    };
    if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    if name == "alloc" {
        if to == null { return fail(pos, "write `alloc::<T>(count)`"); }
        let elem = resolve(c, to)?;
        let n = expr(c, args[0], t.i64)?;
        if c.term { return Ok(t.never); }
        if !is_int(n) { return needs_int(c, args[0].pos, "alloc count", n); }
        return Ok(ptr_to(t, elem));
    }
    if to != null { return halt(c, pos, "`{}` takes no type argument", name); }
    if name == "clock" { return Ok(t.f64); }
    if name == "args" { return Ok(slice_of_ty(t, slice_of_ty(t, t.u8))); }
    let mut want: *Ty = null;
    if name != "print" && name != "free" {
        if args.len > 1 { want = type_from(c, args[0], args[1]); }
        if want == null { want = exp; }
    }
    let ty = expr(c, args[0], want)?;
    if c.term { return Ok(t.never); }
    if let Kind::Vec(l, _) = ty.kind { return vec_math(c, name, l, ty, args[1..], pos); }
    match name {
        "print" => {
            match ty.kind {
                Kind::Ptr(_) | Kind::FnPtr(..) | Kind::Slice(_) | Kind::Enum(_) => printable(c, ty, Spec { .. }, args[0].pos)?,
                _ => if !is_int(ty) && !is_float(ty) && ty != t.bool { return halt(c, args[0].pos, "cannot print `{}`", show(c, ty)); },
            }
            Ok(t.unit)
        }
        "free" => if let Kind::Ptr(_) = ty.kind { Ok(t.unit) } else { fail(args[0].pos, "free expects a pointer") },
        "sqrt" | "floor" | "abs" => {
            if is_float(ty) || name == "abs" && is_int(ty) && !is_unsigned(ty) { return Ok(ty); }
            halt(c, args[0].pos, "`{}` is not defined for `{}`", name, show(c, ty))
        }
        _ => {
            // min / max
            let v = expr_like(c, args[1], ty, args[0])?;
            if c.term { return Ok(t.never); }
            expect_ty(c, args[1].pos, ty, v, format(room, c.a, "second argument of `{}`", name))?;
            if is_int(ty) || is_float(ty) { return Ok(ty); }
            halt(c, pos, "`{}` is not defined for `{}`", name, show(c, ty))
        }
    }
}

// `text`: the last of the `n` parameters is a `Format`
fn count_args(c: *Check, name: [u8], n: i64, text: bool, args: [*Expr], pos: Pos) -> Result<(), Fault> {
    if text && args.len < n { return halt(c, pos, "`{}` takes {} argument(s) and then a format string with its values, {} given", name, n - 1, args.len); }
    if !text && args.len != n { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, n, args.len); }
    Ok(())
}

// ---- print, format

fn call_format(c: *Check, args: [*Expr], pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    if gives_room(c, args) { return format_where(c, args, pos); }
    let mut into_slice = false;
    let mut into_memory = false;
    if args.len > 1 { into_slice = starts_format(c, args[1]); }
    if args.len > 2 && !into_slice { into_memory = starts_format(c, args[2]); }
    if !into_slice && !into_memory { return fail(pos, "write `format(buffer, size, \"text {}\", values..)`, or `format(slice, \"text {}\", values..)`, or `format(f, x, \"text {}\", values..)` with a function that gives the memory: the text is a string literal"); }
    let want = if into_slice { slice_of_ty(t, t.u8) } else { ptr_to(t, t.u8) };
    let buffer = expr(c, args[0], want)?;
    if c.term { return Ok(t.never); }
    expect_ty(c, args[0].pos, want, buffer, "buffer of `format`")?;
    if into_memory {
        let size = expr(c, args[1], t.i64)?;
        if c.term { return Ok(t.never); }
        if !is_int(size) { return needs_int(c, args[1].pos, "buffer size", size); }
    }
    Ok(if formatted(c, args[if into_slice { 1 } else { 2 }..], pos)? { t.i64 } else { t.never })
}

// `format(f, x, "text {} ..", values..)`?
fn gives_room(c: *Check, args: [*Expr]) -> bool {
    if args.len < 3 { return false; }
    starts_format(c, args[2]) && koto_fn(c, args[0]) != null
}

fn format_where(c: *Check, args: [*Expr], pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    let ExprKind::Var(name) = args[0].kind else { return Ok(t.never); };
    let f = koto_fn(c, args[0]);
    let x = expr(c, args[1], if f.params.len > 0 { f.params[0] } else { null })?;
    if c.term { return Ok(t.never); }
    let ps = room::<*Ty>(c.a, 2);
    ps[0] = x;
    ps[1] = t.i64;
    let want = fn_of_ty(t, ps, slice_of_ty(t, t.u8));
    let g = function_arg(c, args[0], null, none(), want)?;
    expect_ty(c, args[0].pos, want, g.ty, format(room, c.a, "`{}`, which gives `format` its memory", name))?;
    if !formatted(c, args[2..], pos)? { return Ok(t.never); }
    let mut to = g.func.ret;
    if g.func.def != null { if g.func.def.inlined {
        let mut values: [Arg] = none();
        add(c.a, &values, Arg { ty: x, func: null });
        add(c.a, &values, Arg { ty: t.i64, func: null });
        to = expand_inline(c, g.func, values, pos)?;
    } }
    Ok(if c.term { t.never } else { to })
}

// Is `e` what a text to be formatted starts with: a string literal, or a parameter that is a `Format`?
fn starts_format(c: *Check, e: *Expr) -> bool { is_string(e) || format_param(c, e) }
fn format_param(c: *Check, e: *Expr) -> bool {
    let ExprKind::Var(name) = e.kind else { return false; };
    let l = lookup(c, name);
    if l == null { return false; }
    l.ty == c.t.text
}

// `args[0]` is a format string literal, the rest its values; or it is a `Format`. false: the code there does not go on.
fn formatted(c: *Check, args: [*Expr], pos: Pos) -> Result<bool, Fault> {
    if format_param(c, args[0]) {
        if args.len > 1 { return fail(args[1].pos, "a `Format` has its values already: write `\"{} ..\"` before it to add others"); }
        return Ok(true);
    }
    let ExprKind::Str(text) = args[0].kind else { return Ok(true); };
    let specs = specs_in(c.a, text, args[0].pos)?;
    if specs.len != args.len - 1 { return halt(c, pos, "the format string has {} `{{}}`, but {} value(s) are given", specs.len, args.len - 1); }
    for a in args[1..], s in specs {
        let ty = if format_param(c, a) { c.t.text } else { expr(c, a, null)? };
        if c.term { return Ok(false); }
        printable(c, ty, s, a.pos)?;
    }
    Ok(true)
}

// the arguments for a parameter that is a `Format`: all that are left
fn format_arg(c: *Check, name: [u8], args: [*Expr], pos: Pos) -> Result<bool, Fault> {
    if !starts_format(c, args[0]) { return halt(c, args[0].pos, "argument of `{}`: a `Format` starts with a string literal: write `{}(.. \"{{}}\", ..)`", name, name); }
    formatted(c, args, pos)
}

fn printable(c: *Check, ty: *Ty, s: Spec, pos: Pos) -> Result<(), Fault> {
    let t = c.t;
    let mut bad: [u8] = "";
    let pointer = match ty.kind { Kind::Ptr(_) | Kind::FnPtr(..) => true, _ => false };
    if s.decimals != None && !is_float(ty) { bad = "with a number of decimals (`.N`)"; } else if s.char {
        if ty != t.u8 { bad = "as a character (`{:c}` takes a `u8`)"; }
    } else if is_int(ty) || ty == t.bool || pointer { return Ok(()); } else if ty == t.text {
        if s.width > 0 || s.zero || s.hex { bad = "in a width or in hexadecimal"; }
    } else if s.hex { bad = "in hexadecimal"; } else if !is_bytes(ty) && !is_float(ty) {
        match ty.kind { Kind::Enum(_) => {} _ => bad = "(print its parts)" }
    }
    if bad.len == 0 { return Ok(()); }
    halt(c, pos, "cannot print `{}` {}", show(c, ty), bad)
}

// ---- vectors

// sqrt / abs / floor / min / max
fn vec_math(c: *Check, name: [u8], l: Lane, ty: *Ty, rest: [*Expr], pos: Pos) -> Result<*Ty, Fault> {
    let mut ok = false;
    match name {
        "sqrt" | "floor" => ok = l == Lane::F32,
        "abs" => ok = l != Lane::Mask,
        "min" | "max" => {
            let v = expr(c, rest[0], ty)?;
            if c.term { return Ok(c.t.never); }
            expect_ty(c, rest[0].pos, ty, v, format(room, c.a, "second argument of `{}`", name))?;
            ok = l != Lane::Mask;
        }
        _ => {}
    }
    if ok { Ok(ty) } else { halt(c, pos, "`{}` is not defined for `{}`", name, show(c, ty)) }
}

fn vec_builtin(c: *Check, name: [u8], to: *Type, args: [*Expr], exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    let count = match name { "splat" | "hsum" | "any" | "all" => 1, "select" => 3, _ => 5 };
    if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    match name {
        "splat" => {
            let mut vt: *Ty = null;
            if to != null { vt = resolve(c, to)?; } else if exp != null { if let Kind::Vec(..) = exp.kind { vt = exp; } }
            if vt == null { return fail(pos, "write `splat::<f32x4>(x)` (vector type unknown here)"); }
            let mut lane = lane_ty(t, vt);
            if let Kind::Vec(l, _) = vt.kind { if l == Lane::Mask { lane = null; } }
            if lane == null { return halt(c, pos, "cannot splat into `{}`", show(c, vt)); }
            let x = expr(c, args[0], lane)?;
            if c.term { return Ok(t.never); }
            expect_ty(c, args[0].pos, lane, x, "splat value")?;
            Ok(vt)
        }
        "select" => {
            let m = expr(c, args[0], null)?;
            if c.term { return Ok(t.never); }
            let mut n = 0u32;
            if let Kind::Vec(l, k) = m.kind { if l == Lane::Mask { n = k; } }
            if n == 0 { return halt(c, args[0].pos, "select needs a mask (from a vector comparison), found `{}`", show(c, m)); }
            let from = type_from(c, args[1], args[2]);
            let a = expr(c, args[1], if from != null { from } else { exp })?;
            if c.term { return Ok(t.never); }
            let b = expr(c, args[2], a)?;
            if c.term { return Ok(t.never); }
            expect_ty(c, args[2].pos, a, b, "select branches")?;
            let Kind::Vec(_, k) = a.kind else { return fail(args[1].pos, "select works on vectors"); };
            if k != n { return fail(pos, "mask and values have different lane counts"); }
            Ok(a)
        }
        "hsum" => {
            let v = expr(c, args[0], null)?;
            if c.term { return Ok(t.never); }
            if let Kind::Vec(l, _) = v.kind { if l != Lane::Mask { return Ok(lane_ty(t, v)); } }
            halt(c, args[0].pos, "hsum needs f32xN or i32xN, found `{}`", show(c, v))
        }
        "any" | "all" => {
            let m = expr(c, args[0], null)?;
            if c.term { return Ok(t.never); }
            if let Kind::Vec(l, _) = m.kind { if l == Lane::Mask { return Ok(t.bool); } }
            halt(c, args[0].pos, "`{}` needs a mask, found `{}`", name, show(c, m))
        }
        _ => {
            let v = expr(c, args[0], exp)?;
            if c.term { return Ok(t.never); }
            let mut n = 0u32;
            if let Kind::Vec(_, k) = v.kind { n = k; }
            if n != 4 { return halt(c, args[0].pos, "shuffle works on 4-lane vectors, found `{}`", show(c, v)); }
            for a in args[1..] {
                let mut ok = false;
                if let ExprKind::Int(k, _, _) = a.kind { ok = k >= 0 && k < 4; }
                if !ok { return fail(a.pos, "shuffle lanes must be constants 0..3"); }
            }
            Ok(v)
        }
    }
}

// ---- inline fn

// Check the body of an `inline fn` for this call. It sees only its own parameters, as in a call.
fn expand_inline(c: *Check, f: *Func, args: [Arg], pos: Pos) -> Result<*Ty, Fault> {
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
    c.locals = null;
    c.loops = none();
    c.defers = none();
    c.ret = f.ret;
    c.type_args = f.type_args;
    c.def = def;
    c.uses = mem_uses(c, def.body);
    for p in def.params, a in args { add_local(c, if a.func != null { known_local(c, p.name, a.ty, a.func) } else { bind(c, p.name, a.ty, p.mutable) }); }
    // a body with `return` goes on after it
    let joins = f.has_return && f.ret != c.t.never;
    let mut result = block_to(c, def.body, f.ret, if joins { Exit::Return } else { Exit::Nowhere });
    if let Ok(v) = result {
        if !c.term { if let Err(e) = ends_with_value(c, f, v) { result = Err(e); } }
        if joins { if let Ok(_) = result { c.term = false; result = Ok(f.ret); } }
    }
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

// `Vec::new()`, `Vec::with_capacity(n)`
fn new_list(c: *Check, x: *VariantLit, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let n = x.fields.len;
    if x.form != Form::Tuple || !(x.name == "new" && n == 0 || x.name == "with_capacity" && n == 1) { return fail(pos, "a `Vec` is made by `Vec::new()` or `Vec::with_capacity(n)`"); }
    let mut is = false;
    if exp != null { if let Kind::List(_) = exp.kind { is = true; } }
    if !is { return fail(pos, "the type of the elements is not known here: write `let mut v: Vec<T> = Vec::new();`"); }
    if n == 0 { return Ok(exp); }
    let v = expr(c, x.fields[0].value, c.t.i64)?;
    if c.term { return Ok(c.t.never); }
    if !is_int(v) { return needs_int(c, x.fields[0].value.pos, "the capacity", v); }
    Ok(exp)
}

// Is `base.name(..)` a method of a `Vec`? (Otherwise it calls a function pointer.)
fn is_list(c: *Check, base: *Expr) -> bool {
    let mut ty = type_of(c, base);
    if ty == null { return false; }
    if let Kind::Ptr(e) = ty.kind { ty = e; }
    match ty.kind { Kind::List(_) => true, _ => false }
}

fn list_method(c: *Check, base: *Expr, name: [u8], args: [*Expr], pos: Pos) -> Result<*Ty, Fault> {
    let t = c.t;
    if name != "format" {
        let count = match name {
            "push" | "append" => 1,
            "pop" => 0,
            _ => return halt(c, pos, "a `Vec` has `.push(x)`, `.append(s)`, `.format(\"..\", ..)` and `.pop()`, no `.{}()`", name),
        };
        if args.len != count { return halt(c, pos, "`{}` takes {} argument(s), {} given", name, count, args.len); }
    }
    if name == "pop" {
        let p = popped(c, base, pos)?;
        return Ok(if p.at == At::Gone { t.never } else { p.ty });
    }
    let p = list_place(c, base, name, pos)?;
    if p.at == At::Gone { return Ok(t.never); }
    let elem = elem_of(p.ty);
    if name == "format" {
        if elem != t.u8 { return halt(c, pos, "`format` writes text into a `Vec<u8>`, found `{}`", show(c, p.ty)); }
        let mut starts = false;
        if args.len > 0 { starts = starts_format(c, args[0]); }
        if !starts { return fail(pos, "write `v.format(\"..\", values..)`: the text is a string literal (`v.append(s)` adds a `[u8]`)"); }
        return Ok(if formatted(c, args, pos)? { t.unit } else { t.never });
    }
    let mut want = elem;
    let mut v = t.never;
    if name == "append" {
        // a short text is written without a value of its own
        if let ExprKind::Str(s) = args[0].kind { if elem == t.u8 && s.len <= 32 { return Ok(t.unit); } }
        want = slice_of_ty(t, elem);
        v = arg(c, args[0], want)?;
    } else { v = expr(c, args[0], want)?; }
    if c.term { return Ok(t.never); }
    expect_ty(c, args[0].pos, want, v, format(room, c.a, "argument of `{}`", name))?;
    Ok(t.unit)
}

// the `Vec` that the method `name` changes
fn list_place(c: *Check, base: *Expr, name: [u8], pos: Pos) -> Result<Place, Fault> {
    if !is_place(base) { return halt(c, base.pos, "`{}` needs a variable, a field or an element", name); }
    let mut p = place(c, base)?;
    if p.at == At::Gone { return Ok(p); }
    if let Kind::Ptr(_) = p.ty.kind { p = follow(p); }
    assignable(c, p, base.pos, pos)?;
    Ok(p)
}

// the `v` of `v.pop()`, or null
fn pop_of(c: *Check, e: *Expr) -> *Expr {
    let ExprKind::CallPtr(f, args) = e.kind else { return null; };
    if let ExprKind::Field(v, m) = f.kind { if m == "pop" && args.len == 0 && is_list(c, v) { return v; } }
    null
}

// what `v.pop()` gives
fn popped(c: *Check, v: *Expr, pos: Pos) -> Result<Place, Fault> {
    let p = list_place(c, v, "pop", pos)?;
    if p.at == At::Gone { return Ok(p); }
    Ok(Place { at: At::Popped, ty: option_of(c.t, elem_of(p.ty), pos)?, .. })
}
