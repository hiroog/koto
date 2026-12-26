// Functions, structs and enums with types as parameters, where they are used, in koto: the second half of
// src/codegen/generic.rs, with the same names and order. The rules are told there. For body.k.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "check.k";
use "later.k";
use "body.k";
use "calls.k";
use "clif.k";
use "emit.k";
use "../examples/arena.k";

// an argument: the type of a value, or a koto function
struct Arg { v: V, func: *Func }

// the types in it, if all are known
fn all_known(c: *Check, args: [TypeArg]) -> Option<[*Ty]> {
    let list = room::<*Ty>(c.a, args.len);
    for mut to in list, x in args { if x.ty == null { return None; } to = x.ty; }
    Some(list)
}
fn first_unknown(args: [TypeArg]) -> [u8] { for x in args { if x.ty == null { return x.name; } } "" }

// The type of `Struct { .. }` or `Enum::Variant(..)` (number k) where nothing else tells the parameters: from the types
// of its values, if `type_of` knows them.
fn infer(c: *Check, g: *Generic, k: i64, given: [FieldValue], pos: Pos) -> *Ty {
    let args = type_args_of(c.a, params_of(g), none());
    for f in given {
        let t = field_named(fields_of(g, k), f.name);
        if t == null { return null; }
        learn_from(c, t, f.value, false, args);
    }
    let Some(list) = all_known(c, args) else { return null; };
    match instance(c.t, g, list, pos) { Ok(ty) => ty, Err(_) => null }
}

// `e` is the value for a field of the type `t`. literals: what a number without a type is by itself.
fn learn_from(c: *Check, t: *Type, e: *Expr, literals: bool, args: [TypeArg]) {
    if let Ok(_) = resolve_in(c.t, t, args) { return; }
    let got = if literals { own(c, e) } else { type_of(c, e) };
    if got != null { learn(t, got, args); }
}
fn own(c: *Check, e: *Expr) -> *Ty {
    match e.kind {
        ExprKind::Int(_, None, d) => own_type(c.t, d),
        ExprKind::Float(_, None) => c.t.f64,
        ExprKind::Unary(_, x) | ExprKind::Binary(_, x, _) => own(c, x),
        _ => null,
    }
}

// ---- functions

// What the types stand for in a call of `f`, as far as that can be told without looking at the values: they are
// written, or known from the arguments, or from the type that is wanted.
fn types_of_call(c: *Check, f: *FnDef, type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<[TypeArg], Fault> {
    let known = type_args_of(c.a, f.types, none());
    if type_args.len > 0 {
        if type_args.len != known.len { return halt(c, pos, "`{}<{}>` takes {} type(s), {} given", f.name, joined(c.a, f.types, ", "), known.len, type_args.len); }
        for mut k in known, t in type_args { k.ty = resolve(c, t)?; }
        return Ok(known);
    }
    // a variable whose number has no type yet comes last: it takes the type that the others tell
    let n = min(f.params.len, args.len);
    let last = room::<bool>(c.a, n);
    for i in 0..n { last[i] = !flexible(c, args[i]) && is_open(c, args[i]); }
    for i in 0..n { if !last[i] && !flexible(c, args[i]) { learn_from(c, f.params[i].ty, args[i], false, known); } }
    let by_result = keep(c.a, known);
    if exp != null && let Some(r) = f.ret { learn(r, exp, by_result); }
    for i in 0..n { if last[i] { learn_from(c, f.params[i].ty, args[i], false, known); } }
    for mut k in known, r in by_result {
        if r.ty == null { continue; }
        if k.ty == null { k.ty = r.ty; } else if numbers_differ(k.ty, r.ty) { k.ty = r.ty; }
    }
    Ok(known)
}

// for `type_of`
fn type_of_call(c: *Check, f: *Func, type_args: [*Type], args: [*Expr]) -> *Ty {
    let Ok(known) = types_of_call(c, f.def, type_args, args, null, f.def.pos) else { return null; };
    match resolve_ret(c.t, f.def.ret, known) { Ok(ty) => ty, Err(_) => null }
}

// The function that a call of `f`, which has types as parameters, means, and what the arguments are. f is null if the
// code there does not go on.
struct Meant { f: *Func, args: [Arg] }
fn instance_of_fn(c: *Check, f: *Func, type_args: [*Type], args: [*Expr], exp: *Ty, pos: Pos) -> Result<Meant, Fault> {
    let def = f.def;
    let name = def.name;
    let text = takes_format(c.t, def);
    count_args(c, name, def.params.len, text, args, pos)?;
    let known = types_of_call(c, def, type_args, args, exp, pos)?;
    // What nothing else tells is what a number without a type is by itself: `or(None, 1)`.
    for i in 0..min(def.params.len, args.len) { if flexible(c, args[i]) { learn_from(c, def.params[i].ty, args[i], true, known); } }
    let what = format(room, c.a, "argument of `{}`", name);
    let mut values: [Arg] = none();
    for p in def.params, k in 0.. {
        if text && k + 1 == def.params.len {
            let v = format_arg(c, name, args[k..], pos)?;
            if c.term { return Ok(Meant { .. }); }
            add(c.a, &values, Arg { v: v, func: null });
            break;
        }
        let a = args[k];
        let mut want: *Ty = null;
        if let Ok(ty) = resolve_in(c.t, p.ty, known) { want = ty; }
        let mut got = function_arg(c, a, p.ty, known, want)?;
        if got.func == null { got.v = arg(c, a, want)?; }
        if c.term { return Ok(Meant { .. }); }
        if want == null {
            learn(p.ty, got.v.ty, known);
            match resolve_in(c.t, p.ty, known) {
                Ok(ty) => want = ty,
                Err(e) => {
                    if first_unknown(known).len == 0 { return Err(e); }
                    let mut hint: [u8] = "";
                    if let ExprKind::Str(_) = a.kind { hint = format(room, c.a, " (a string literal is a `[u8]` only where that type is known: write the types, `{}::<..>(..)`)", name); }
                    return halt(c, a.pos, "{}: expected `{}`, found `{}`{}", what, written(c.a, p.ty), show(c, got.v.ty), hint);
                }
            }
        }
        expect_ty(c, a.pos, want, got.v.ty, what)?;
        add(c.a, &values, got);
    }
    let p = first_unknown(known);
    if p.len > 0 {
        let holes = room::<[u8]>(c.a, def.types.len);
        for mut x in holes { x = ".."; }
        return halt(c, pos, "the type `{}` in `{}<{}>` is not known here: write it, `{}::<{}>(..)`", p, name, joined(c.a, def.types, ", "), name, joined(c.a, holes, ", "));
    }
    // An ordinary function is made for the functions given to it. An `inline fn` is expanded for them (see
    // `expand_inline`), so for it they make no difference here.
    let given = if def.inlined { none::<*Func>() } else { functions_in(c, values) };
    Ok(Meant { f: make_fn(c, f, known, given, pos)?, args: values })
}

// for each argument the function that it is, or null; empty if none is one
fn functions_in(c: *Check, args: [Arg]) -> [*Func] {
    let given = room::<*Func>(c.a, args.len);
    let mut any = false;
    for mut to in given, x in args { to = x.func; if x.func != null { any = true; } }
    if any { given } else { none() }
}

// The same for `f` that has no types as parameters: `f` itself, unless functions are given to it. `f` may also be a
// function that was given, for which the call says what it is given.
fn made_for(c: *Check, f: *Func, args: [Arg], pos: Pos) -> Result<*Func, Fault> {
    let given = functions_in(c, args);
    if given.len == 0 { return Ok(f); }
    if is_unknown(f) { return Ok(keep_one(c.a, Func { name: f.name, id: NO_CODE, given: given, params: f.params, ret: f.ret, .. })); }
    make_fn(c, f, f.type_args, given, pos)
}

// `f`, which these arguments are for, has code: no address is there for a function that has to be given by its name
fn all_given(c: *Check, f: *Func, args: [*Expr]) -> Result<(), Fault> {
    if !f.by_name { return Ok(()); }
    let k = missing_fn(c, f);
    halt(c, args[k].pos, "argument of `{}`: no `extern fn` can be a `{}`, so there is no pointer to one: give the name of a function", f.def.name, show(c, f.params[k]))
}

// `e` is the name of a koto function: which one, or null
fn koto_fn(c: *Check, e: *Expr) -> *Func {
    let ExprKind::Var(name) = e.kind else { return null; };
    let l = lookup(c, name);
    if l != null { return l.func; }
    let f = fn_named(c, name);
    if f == null || f.c { null } else { f }
}

// An argument that is the name of a koto function: which one it is (func is null if it is none). `t` is the type of the
// parameter as it is written, or null, and `want` what that is; one of them is known.
fn function_arg(c: *Check, a: *Expr, t: *Type, known: [TypeArg], want: *Ty) -> Result<Arg, Fault> {
    let mut wanted = false;
    if t != null && let Type::Fn(..) = t[0] { wanted = true; }
    if want != null && let Kind::FnPtr(..) = want.kind { wanted = true; }
    if !wanted { return Ok(Arg { .. }); }
    let mut func = koto_fn(c, a);
    if func == null { return Ok(Arg { .. }); }
    if func.open {
        // `less<T>`: the types come from what it has to take and to give
        let ExprKind::Var(name) = a.kind else { return Ok(Arg { .. }); };
        let def = func.def;
        let mut ps: [*Ty] = none();
        let mut r: *Ty = null;
        let mut found = false;
        if want != null && let Kind::FnPtr(all, ret) = want.kind { ps = all; r = ret; found = true; }
        if !found && let Type::Fn(all, ret) = t[0] {
            ps = room(c.a, all.len);
            for mut to in ps, p in all { if let Ok(ty) = resolve_in(c.t, p, known) { to = ty; } }
            if let Some(x) = ret && let Ok(ty) = resolve_in(c.t, x, known) { r = ty; }
        }
        let args = type_args_of(c.a, def.types, none());
        for i in 0..min(def.params.len, ps.len) { if ps[i] != null { learn(def.params[i].ty, ps[i], args); } }
        if let Some(x) = def.ret && r != null { learn(x, r, args); }
        let p = first_unknown(args);
        if p.len > 0 { return halt(c, a.pos, "the type `{}` in `{}<{}>` is not known here", p, name, joined(c.a, def.types, ", ")); }
        func = make_fn(c, func, args, none(), a.pos)?;
    }
    Ok(Arg { v: V { ty: fn_of_ty(c.t, func.params, func.ret), vals: none() }, func: func })
}

fn same_args(x: [TypeArg], y: [TypeArg]) -> bool {
    if x.len != y.len { return false; }
    for a in x, b in y { if a.ty != b.ty { return false; } }
    true
}

fn with_more<T>(r: Result<T, Fault>, a: *Arena, more: [u8]) -> Result<T, Fault> {
    match r { Ok(x) => Ok(x), Err(e) => fail(e.pos, format(room, a, "{}{}", e.why, more)) }
}

// `f` with these types, and with these functions for its parameters (see `Func.given`); made by the first call that
// needs it
fn make_fn(c: *Check, f: *Func, type_args: [TypeArg], given: [*Func], pos: Pos) -> Result<*Func, Fault> {
    let def = f.def;
    for m in c.made { if m.def == def && same_args(m.type_args, type_args) && m.given == given { return Ok(m); } }
    for x in type_args { if depth(x.ty) > DEEPEST { return halt(c, pos, "`{}<{}>` leads to types inside types without end", def.name, joined(c.a, def.types, ", ")); } }
    let new = keep_one(c.a, Func { def: def, id: NO_CODE, code: -1, type_args: type_args, given: given, has_return: block_returns(def.body), .. });
    new.name = name_of_made(c, new);
    let at = used_at(c, new, pos);
    new.params = with_more(params_ty(c.t, def, type_args), c.a, at)?;
    new.ret = with_more(resolve_ret(c.t, def.ret, type_args), c.a, at)?;
    // in an `inline fn` that is only checked: so is this call, and nothing is made for it
    for g in given { if g != null { if is_unknown(g) { return Ok(new); } } }
    if !def.inlined {
        new.by_name = missing_fn(c, new) >= 0;
        if !new.by_name { new.id = declare_fn(c, new); }
        // the way to the first use, up to a few steps
        let mut s = Vec<u8>::new();
        defer free(s.ptr);
        s.append(at);
        for i in 0..c.inside.len { let x = c.inside[c.inside.len - 1 - i]; s.append(used_at(c, x.f, x.pos)); }
        s.append(c.used);
        let mut end = 0;
        let mut lines = 0;
        while end < s.len && lines < 5 { if s[end] == '\n' { lines += 1; } end += 1; }
        while end > 0 && (s[end - 1] == '\n' || s[end - 1] == ' ') { end -= 1; }
        new.used = keep(c.a, s[..end]);
    }
    add(c.a, &c.made, new);
    Ok(new)
}

// What is added to an error in a function that was made for some types: which they are, and what uses it there.
fn used_at(c: *Check, f: *Func, pos: Pos) -> [u8] {
    if f.type_args.len == 0 && f.given.len == 0 { return ""; }
    format(room, c.a, "\n  in `{}`, used at {}:{}", f.name, c.p.files[pos.file].path, pos.line)
}

// `sort<Word, more_often>`: the types, then the functions given. Where others of its parameters take the address of a
// function, `_` says that none is given there.
fn name_of_made(c: *Check, f: *Func) -> [u8] {
    let mut list: [[u8]] = none();
    for x in f.type_args { add(c.a, &list, show(c, x.ty)); }
    for i in 0..min(f.def.params.len, f.given.len) {
        if f.given[i] != null { add(c.a, &list, f.given[i].name); continue; }
        if let Ok(ty) = resolve_in(c.t, f.def.params[i].ty, f.type_args) && let Kind::FnPtr(..) = ty.kind { add(c.a, &list, "_"); }
    }
    format(room, c.a, "{}<{}>", f.def.name, joined(c.a, list, ", "))
}

// ---- structs and enums

// A struct or an enum whose types were found from its values, and the types of these; ty is null if the code there
// does not go on.
struct Inferred { ty: *Ty, values: [V] }

fn infer_variant(c: *Check, g: *Generic, k: i64, x: *VariantLit, pos: Pos) -> Result<Inferred, Fault> {
    let v = &g.e.variants[k];
    let name = variant_name(c.a, g.e, v.name);
    if x.fields.len != v.fields.len && !x.rest { return halt(c, pos, "`{}` has {} value(s), {} given", name, v.fields.len, x.fields.len); }
    infer_value(c, g, k, name, x.fields, pos)
}

fn infer_struct(c: *Check, g: *Generic, given: [FieldValue], rest: bool, pos: Pos) -> Result<Inferred, Fault> {
    let name = written_generic(c.t, g);
    if !rest {
        for f in fields_of(g, 0) {
            let mut there = false;
            for x in given { if x.name == f.name { there = true; } }
            if !there { return halt(c, pos, "missing field `{}` in `{}` (end the literal with `..` to make the other fields zero)", f.name, name); }
        }
    }
    infer_value(c, g, 0, name, given, pos)
}

// The same as `infer` while the values are checked, in written order. A literal without a type takes the one that the
// other values tell.
fn infer_value(c: *Check, g: *Generic, k: i64, name: [u8], given: [FieldValue], pos: Pos) -> Result<Inferred, Fault> {
    let types = room::<*Type>(c.a, given.len);
    for mut to in types, f in given {
        to = field_named(fields_of(g, k), f.name);
        if to == null { return halt(c, f.value.pos, "`{}` has no field `{}`", name, f.name); }
    }
    let args = type_args_of(c.a, params_of(g), none());
    if given.len > 1 {
        let last = room::<bool>(c.a, given.len);
        for mut to in last, f in given { to = !flexible(c, f.value) && is_open(c, f.value); }
        for t in types, f in given, late in last { if !late && !flexible(c, f.value) { learn_from(c, t, f.value, false, args); } }
        for t in types, f in given, late in last { if late { learn_from(c, t, f.value, false, args); } }
        for t in types, f in given { if flexible(c, f.value) { learn_from(c, t, f.value, true, args); } }
    }
    let values = room::<V>(c.a, given.len);
    for t in types, f in given, mut to in values {
        let mut want: *Ty = null;
        if let Ok(ty) = resolve_in(c.t, t, args) { want = ty; }
        to = expr(c, f.value, want)?;
        if c.term { return Ok(Inferred { .. }); }
        if want == null { learn(t, to.ty, args); }
    }
    let Some(list) = all_known(c, args) else {
        let of = written_generic(c.t, g);
        return halt(c, pos, "the type `{}` in `{}` is not known here: write it, as in `let x: {} = ..`", first_unknown(args), of, of);
    };
    Ok(Inferred { ty: instance(c.t, g, list, pos)?, values: values })
}
