// The types of a program and its constants, in koto: `Types` in src/codegen.rs, and what src/codegen/generic.rs and
// matching.rs have for it. Errors are the same, too (tests/check.rs compares them). For check.k.
//
// There is one `Ty` for each type, so two types are the same if their addresses are. Where a `*Ty` can be null,
// that says: not known, or nothing in particular is needed.
use "lexer.k";
use "ast.k";
use "lists.k";
use "walk.k";
use "../examples/arena.k";
use "../examples/names.k" as map;

enum Lane { F32, I32, Mask }        // Mask: the result of a comparison

enum Kind {
    Unit,
    Never,                          // of an expression that does not finish
    Bool, I8, I16, I32, I64, U8, U16, U32, U64, F32, F64,
    Void,                           // only as `*void`
    Format,                         // only as the last parameter of a function
    Ptr(*Ty),
    Slice(*Ty),
    List(*Ty),                      // Vec<T>
    Array(*Ty, u32),
    FnPtr([*Ty], *Ty),
    Vec(Lane, u32),                 // SIMD: 4 or 8 lanes
    Struct(*StructTag),
    Enum(*EnumTag),
}
// the types that are made of this one, once something needs them
struct Ty { kind: Kind, ptr: *Ty, slice: *Ty, list: *Ty, flat: [Leaf] }        // flat: see `leaf_list` in emit.k

// a type for a parameter of a type or a function
struct TypeArg { name: [u8], ty: *Ty }

// what a struct or an enum is made of, if it has parameters
struct Of { g: *Generic, list: [*Ty] }
struct Generic { e: *EnumDef, s: *StructDef, tag: *EnumTag, ours: bool }        // e or s; ours: the `Option` or `Result` of every program

struct FieldInfo { name: [u8], ty: *Ty, at: u32, leaf: i64 }
struct StructInfo { name: [u8], fields: [FieldInfo], opaque: bool, size: u32, align: u32, leaves: i64 }     // or a variant of an enum
struct StructTag { name: [u8], def: *StructDef, of: Of, ty: *Ty, busy: bool, done: bool, info: StructInfo } // info: when it is done

struct Numbered { name: [u8], number: i64 }
struct EnumInfo { variants: [StructInfo], slots: [Leaf], size: u32, align: u32 }
// tag: the type of its number; plain: no variant has values
struct EnumTag { name: [u8], def: *EnumDef, of: Of, ty: *Ty, tag: *Ty, variants: [Numbered], plain: bool, busy: bool, done: bool, info: EnumInfo }

// a value of the machine: values of a type are some of these, one after another
enum Mach { I8, I16, I32, I64, F32, F64, F32X4, I32X4, I64X2, I8X16 }     // (the last two only for conversions)
struct Leaf { at: u32, m: Mach }

// An integer is kept as the i64 that its type extends to, an f32 as the f64 of the same value.
enum Const { Int(i64), Float(f64), Bool(bool) }
struct Known { ty: *Ty, v: Const, untyped: *Expr }      // untyped: of `const X = 5;`, which is used like the expression itself
struct ConstState { def: *ConstDef, busy: bool }

enum Named { Nothing, Struct(*StructTag), Enum(*EnumTag), Generic(*Generic), Alias(*Type) }

// What `Enum::Variant` or `Struct { .. }` means: the type and the number of the variant, or (Open) one with
// parameters whose types are not known from this.
enum Which { No, Known(*Ty, i64), Open(*Generic, i64) }

struct Types {
    a: *Arena,
    unit: *Ty, never: *Ty, bool: *Ty, void: *Ty, text: *Ty,         // text: Format
    i8: *Ty, i16: *Ty, i32: *Ty, i64: *Ty, u8: *Ty, u16: *Ty, u32: *Ty, u64: *Ty, f32: *Ty, f64: *Ty,
    others: [*Ty],                  // arrays, functions and vectors
    structs: [*StructTag],          // those without parameters first
    enums: [*EnumTag],
    generics: [*Generic],
    names: map::Map<Named>,
    consts: map::Map<Known>,
    pending: [*Ty],                 // made, and not laid out yet
    busy: i64,                      // how many are being laid out right now
    laid_out: bool,                 // are the sizes known?
}

fn wrong<T>(t: *Types, pos: Pos, why: Format) -> Result<T, Fault> { fail(pos, format(room, t.a, why)) }

// ---- the types

fn new_ty(t: *Types, k: Kind) -> *Ty { keep_one(t.a, Ty { kind: k, .. }) }
fn ptr_to(t: *Types, e: *Ty) -> *Ty { if e.ptr == null { e.ptr = new_ty(t, Kind::Ptr(e)); } e.ptr }
fn slice_of_ty(t: *Types, e: *Ty) -> *Ty { if e.slice == null { e.slice = new_ty(t, Kind::Slice(e)); } e.slice }
fn list_of(t: *Types, e: *Ty) -> *Ty { if e.list == null { e.list = new_ty(t, Kind::List(e)); } e.list }
fn other_ty(t: *Types, k: Kind) -> *Ty {
    for x in t.others { if x.kind == k { return x; } }
    let x = new_ty(t, k);
    add(t.a, &t.others, x);
    x
}
fn array_of(t: *Types, e: *Ty, n: u32) -> *Ty { other_ty(t, Kind::Array(e, n)) }
fn fn_of_ty(t: *Types, params: [*Ty], ret: *Ty) -> *Ty { other_ty(t, Kind::FnPtr(params, ret)) }
fn vec_of(t: *Types, l: Lane, n: u32) -> *Ty { other_ty(t, Kind::Vec(l, n)) }

fn num_ty(t: *Types, n: Num) -> *Ty {
    match n {
        Num::I8 => t.i8, Num::I16 => t.i16, Num::I32 => t.i32, Num::I64 => t.i64,
        Num::U8 => t.u8, Num::U16 => t.u16, Num::U32 => t.u32, Num::U64 => t.u64,
        Num::F32 => t.f32, Num::F64 => t.f64,
    }
}

// the width of an integer type, 0 for any other
fn bits_of(x: *Ty) -> i64 {
    match x.kind {
        Kind::I8 | Kind::U8 => 8,
        Kind::I16 | Kind::U16 => 16,
        Kind::I32 | Kind::U32 => 32,
        Kind::I64 | Kind::U64 => 64,
        _ => 0,
    }
}
fn is_int(x: *Ty) -> bool { bits_of(x) > 0 }
fn is_unsigned(x: *Ty) -> bool { match x.kind { Kind::U8 | Kind::U16 | Kind::U32 | Kind::U64 => true, _ => false } }
fn is_float(x: *Ty) -> bool { match x.kind { Kind::F32 | Kind::F64 => true, _ => false } }
fn is_plain(x: *Ty) -> bool { match x.kind { Kind::Enum(e) => e.plain, _ => false } }
fn is_full_enum(x: *Ty) -> bool { match x.kind { Kind::Enum(e) => !e.plain, _ => false } }
fn is_bytes(x: *Ty) -> bool { match x.kind { Kind::Slice(e) => e.kind == Kind::U8, _ => false } }
fn is_text_ptr(x: *Ty) -> bool { match x.kind { Kind::Ptr(e) => e.kind == Kind::U8, _ => false } }

// the type of one lane (masks read as i32), or null
fn lane_ty(t: *Types, x: *Ty) -> *Ty { match x.kind { Kind::Vec(l, _) => if l == Lane::F32 { t.f32 } else { t.i32 }, _ => null } }
// the same for a vector of numbers, not for a mask
fn number_lane(t: *Types, x: *Ty) -> *Ty { match x.kind { Kind::Vec(l, _) => if l == Lane::Mask { null } else { lane_ty(t, x) }, _ => null } }

fn of_ty(x: *Ty) -> Of { match x.kind { Kind::Struct(s) => s.of, Kind::Enum(e) => e.of, _ => Of { .. } } }

// is it an `Option` or `Result` that every program has?
fn ours(x: *Ty) -> bool {
    let of = of_ty(x);
    of.g != null && of.g.ours
}
fn is_ours(x: *Ty, name: [u8]) -> bool { ours(x) && of_ty(x).g.e.name == name }

// the type of an integer literal where nothing else decides it
fn own_type(t: *Types, d: Digits) -> *Ty { if d == Digits::Char { t.u8 } else { t.i64 } }

fn same_list(a: [*Ty], b: [*Ty]) -> bool { a == b }

// `x` cut to the width of the type, then extended by its sign
fn wrap(x: i64, ty: *Ty) -> i64 {
    let up = 64 - bits_of(ty);
    if up == 0 || up == 64 { x } else if is_unsigned(ty) { (x as u64 << up as u64 >> up as u64) as i64 } else { x << up >> up }
}

// The value of an integer literal for this type, or None if it does not fit. A hex literal is a bit pattern.
fn int_literal(v: i64, ty: *Ty, d: Digits) -> Option<i64> {
    let hex = d != Digits::Decimal;
    let bits = bits_of(ty);
    let signed = !is_unsigned(ty);
    if bits == 64 { return if signed || hex || v >= 0 { Some(v) } else { None }; }
    let all = 1i64 << bits;
    let low = if signed { -(all / 2) } else { 0 };
    let high = if signed { all / 2 - 1 } else { all - 1 };
    if v >= low && v <= high || hex && v >= 0 && v < all { Some(wrap(v, ty)) } else { None }
}

fn names_of(t: *Types, all: [*Ty]) -> [u8] {
    let mut s = Vec<u8>::new();
    defer free(s.ptr);
    for x in all, i in 0.. { if i > 0 { s.append(", "); } s.append(type_name(t, x)); }
    keep(t.a, s[..])
}
fn joined(a: *Arena, all: [[u8]], between: [u8]) -> [u8] {
    let mut s = Vec<u8>::new();
    defer free(s.ptr);
    for x in all, i in 0.. { if i > 0 { s.append(between); } s.append(x); }
    keep(a, s[..])
}

fn type_name(t: *Types, x: *Ty) -> [u8] {
    match x.kind {
        Kind::Unit => "()",
        Kind::Never => "!",
        Kind::Bool => "bool",
        Kind::Void => "void",
        Kind::I8 => "i8",
        Kind::I16 => "i16",
        Kind::I32 => "i32",
        Kind::I64 => "i64",
        Kind::U8 => "u8",
        Kind::U16 => "u16",
        Kind::U32 => "u32",
        Kind::U64 => "u64",
        Kind::F32 => "f32",
        Kind::F64 => "f64",
        Kind::Format => "Format",
        Kind::Ptr(e) => format(room, t.a, "*{}", type_name(t, e)),
        Kind::Slice(e) => format(room, t.a, "[{}]", type_name(t, e)),
        Kind::List(e) => format(room, t.a, "Vec<{}>", type_name(t, e)),
        Kind::Array(e, n) => format(room, t.a, "[{}; {}]", type_name(t, e), n),
        Kind::Vec(l, n) => format(room, t.a, "{}x{}", match l { Lane::F32 => "f32", Lane::I32 => "i32", Lane::Mask => "m32" }, n),
        Kind::Struct(s) => s.name,
        Kind::Enum(e) => e.name,
        Kind::FnPtr(ps, r) => if r.kind == Kind::Unit { format(room, t.a, "fn({})", names_of(t, ps)) } else { format(room, t.a, "fn({}) -> {}", names_of(t, ps), type_name(t, r)) },
    }
}

// a type as it is written, for messages
fn written(a: *Arena, x: *Type) -> [u8] {
    match x {
        Type::Named(n, _) => n,
        Type::Of(n, all, _) => format(room, a, "{}<{}>", n, written_list(a, all)),
        Type::Ptr(e) => format(room, a, "*{}", written(a, e)),
        Type::Fn(ps, None) => format(room, a, "fn({})", written_list(a, ps)),
        Type::Fn(ps, Some(r)) => format(room, a, "fn({}) -> {}", written_list(a, ps), written(a, r)),
        Type::Array(e, _) => format(room, a, "[{}; _]", written(a, e)),
        Type::List(e) => format(room, a, "Vec<{}>", written(a, e)),
        Type::Slice(e) => format(room, a, "[{}]", written(a, e)),
        Type::Never => "!",
        Type::Unit => "()",
    }
}
fn written_list(a: *Arena, all: [*Type]) -> [u8] {
    let names = room::<[u8]>(a, all.len);
    for mut to in names, x in all { to = written(a, x); }
    joined(a, names, ", ")
}

// ---- structs and enums with types as parameters

fn generic_name(g: *Generic) -> [u8] { if g.e != null { g.e.name } else { g.s.name } }
fn params_of(g: *Generic) -> [[u8]] { if g.e != null { g.e.params } else { g.s.params } }
fn written_generic(t: *Types, g: *Generic) -> [u8] { format(room, t.a, "{}<{}>", generic_name(g), joined(t.a, params_of(g), ", ")) }
// the fields of variant k, or of the struct
fn fields_of(g: *Generic, k: i64) -> [Field] { if g.e != null { g.e.variants[k].fields } else { g.s.fields } }
fn parts_of(g: *Generic) -> i64 { if g.e != null { g.e.variants.len } else { 1 } }

fn field_named(all: [Field], name: [u8]) -> *Type { for f in all { if f.name == name { return f.ty; } } null }

// the parameters and the types that they stand for; without a list nothing is known of them
fn type_args_of(a: *Arena, params: [[u8]], list: [*Ty]) -> [TypeArg] {
    let all = room::<TypeArg>(a, params.len);
    for mut x in all, p in params, i in 0.. { x = TypeArg { name: p, ty: if i < list.len { list[i] } else { null } }; }
    all
}
fn arg_named(all: [TypeArg], name: [u8]) -> i64 { for x in all, i in 0.. { if x.name == name { return i; } } -1 }

// Types inside types deeper than this are taken for ones without end.
const DEEPEST: i64 = 16;

fn deepest(all: [*Ty]) -> i64 { let mut n = 0; for x in all { n = max(n, depth(x)); } n }
fn depth(x: *Ty) -> i64 {
    1 + match x.kind {
        Kind::Ptr(e) | Kind::Slice(e) | Kind::List(e) | Kind::Array(e, _) => depth(e),
        Kind::FnPtr(ps, r) => max(deepest(ps), depth(r)),
        _ => deepest(of_ty(x).list),
    }
}

// does `x` have the parameter `p` behind a pointer, or as an element?
fn has_inside(x: *Type, p: [u8]) -> bool {
    match x {
        Type::Ptr(e) | Type::Array(e, _) | Type::Slice(e) | Type::List(e) => is_or_has(e, p),
        Type::Fn(ps, r) => {
            for e in ps { if is_or_has(e, p) { return true; } }
            match r { Some(e) => is_or_has(e, p), None => false }
        }
        Type::Of(_, all, _) => { for e in all { if has_inside(e, p) { return true; } } false }
        Type::Named(..) | Type::Never | Type::Unit => false,
    }
}
fn is_or_has(x: *Type, p: [u8]) -> bool { if let Type::Named(n, _) = x && n == p { return true; } has_inside(x, p) }

fn check_count(t: *Types, g: *Generic, given: i64, pos: Pos) -> Result<(), Fault> {
    if given == params_of(g).len { return Ok(()); }
    wrong(t, pos, "`{}` takes {} type(s), {} given", written_generic(t, g), params_of(g).len, given)
}

// the struct or enum with these types for its parameters
fn instance(t: *Types, g: *Generic, list: [*Ty], pos: Pos) -> Result<*Ty, Fault> {
    check_count(t, g, list.len, pos)?;
    let mut ty: *Ty = null;
    if g.e != null {
        for e in t.enums { if e.of.g == g && same_list(e.of.list, list) { ty = e.ty; break; } }
    } else {
        for s in t.structs { if s.of.g == g && same_list(s.of.list, list) { ty = s.ty; break; } }
    }
    if ty == null {
        for x in list { if depth(x) > DEEPEST { return wrong(t, pos, "`{}` leads to types inside types without end", written_generic(t, g)); } }
        // `()` has no address, so it can only be a value itself
        for x in list, p in params_of(g) {
            if x.kind != Kind::Unit { continue; }
            for k in 0..parts_of(g) {
                for f in fields_of(g, k) { if has_inside(f.ty, p) { return wrong(t, pos, "`{}` in `{}` cannot be `()`", p, written_generic(t, g)); } }
            }
        }
        let name = format(room, t.a, "{}<{}>", generic_name(g), names_of(t, list));
        let of = Of { g: g, list: list };
        if g.e != null {
            ty = add_enum(t, EnumTag { name: name, def: g.e, of: of, tag: g.tag.tag, variants: g.tag.variants, .. });
        } else {
            ty = add_struct(t, StructTag { name: name, def: g.s, of: of, .. });
        }
        add(t.a, &t.pending, ty);
    }
    // One that is found inside another waits until that is done: it may hold it.
    if t.laid_out && t.busy == 0 { lay_out_pending(t)?; }
    Ok(ty)
}

fn add_struct(t: *Types, s: StructTag) -> *Ty {
    let tag = keep_one(t.a, s);
    tag.ty = new_ty(t, Kind::Struct(tag));
    add(t.a, &t.structs, tag);
    tag.ty
}
fn add_enum(t: *Types, e: EnumTag) -> *Ty {
    let tag = keep_one(t.a, e);
    tag.ty = new_ty(t, Kind::Enum(tag));
    add(t.a, &t.enums, tag);
    tag.ty
}

// `Option<T>`, which `what` gives: `v.pop()`, `first(m)`
fn option_of(t: *Types, x: *Ty, what: [u8], pos: Pos) -> Result<*Ty, Fault> {
    if let Named::Generic(g) = named(t, "Option") && g.ours { return instance(t, g, keep(t.a, [x][..]), pos); }
    fail(pos, format(room, t.a, "`{}` gives the `Option<T>` that every program has, but this one defines an `Option` of its own: rename that", what))
}

// `x` is the type of a value in a definition and `got` the one that was given for it: what do the
// parameters in `x` stand for?
fn learn(x: *Type, got: *Ty, args: [TypeArg]) {
    match x {
        Type::Named(n, _) => {
            if got.kind == Kind::Void || got.kind == Kind::Never { return; }      // no types for a value
            let i = arg_named(args, n);
            if i >= 0 { if args[i].ty == null { args[i].ty = got; } }
        }
        Type::Ptr(e) => if let Kind::Ptr(g) = got.kind { learn(e, g, args); },
        Type::Slice(e) => if let Kind::Slice(g) = got.kind { learn(e, g, args); },
        Type::List(e) => if let Kind::List(g) = got.kind { learn(e, g, args); },
        Type::Array(e, _) => if let Kind::Array(g, _) = got.kind { learn(e, g, args); },
        Type::Fn(ps, r) => if let Kind::FnPtr(gs, g) = got.kind {
            for i in 0..min(ps.len, gs.len) { learn(ps[i], gs[i], args); }
            if let Some(e) = r { learn(e, g, args); }
        },
        Type::Of(n, all, _) => {
            let of = of_ty(got);
            if of.g == null { return; }
            if generic_name(of.g) == n { for i in 0..min(all.len, of.list.len) { learn(all[i], of.list[i], args); } }
        }
        Type::Never | Type::Unit => {}
    }
}

// ---- what names mean

fn named(t: *Types, n: [u8]) -> Named { match map::get(&t.names, n) { Some(x) => x[0], None => Named::Nothing } }
fn is_generic(t: *Types, n: [u8]) -> bool { match named(t, n) { Named::Generic(_) => true, _ => false } }
fn const_named(t: *Types, n: [u8]) -> *Known { match map::get(&t.consts, n) { Some(x) => x, None => null } }

// The struct that `n` means in `n { .. }`, itself or by a `type`. `exp` tells the types for the parameters, if
// it is this struct.
fn struct_named(t: *Types, n: [u8], exp: *Ty) -> Which {
    match named(t, n) {
        Named::Alias(x) => match x {
            Type::Named(m, _) => struct_named(t, m, exp),
            Type::Of(..) => match resolve_ty(t, x) {
                Ok(ty) => if let Kind::Struct(_) = ty.kind { Which::Known(ty, 0) } else { Which::No },
                Err(_) => Which::No,
            },
            _ => Which::No,
        },
        Named::Struct(s) => Which::Known(s.ty, 0),
        Named::Generic(g) => {
            if g.s == null { return Which::No; }
            if exp != null { if of_ty(exp).g == g { return Which::Known(exp, 0); } }
            Which::Open(g, 0)
        }
        _ => Which::No,
    }
}

// `Enum::Variant`, in the same way
fn variant_named(t: *Types, name: [u8], variant: [u8], exp: *Ty, pos: Pos) -> Result<Which, Fault> {
    let mut e: *EnumTag = null;
    let mut open: *Generic = null;
    match named(t, name) {
        Named::Alias(x) => match x {
            Type::Named(n, _) => return variant_named(t, n, variant, exp, pos),
            Type::Of(..) => if let Kind::Enum(tag) = resolve_ty(t, x)?.kind { e = tag; },
            _ => {}
        },
        Named::Enum(tag) => e = tag,
        Named::Generic(g) => if g.e != null { open = g; e = g.tag; },
        _ => {}
    }
    if e == null { return wrong(t, pos, "unknown enum `{}`", name); }
    for v in e.variants, k in 0.. {
        if v.name != variant { continue; }
        if open == null { return Ok(Which::Known(e.ty, k)); }
        if exp != null { if of_ty(exp).g == open { return Ok(Which::Known(exp, k)); } }
        return Ok(Which::Open(open, k));
    }
    wrong(t, pos, "enum `{}` has no variant `{}`", name, variant)
}

// a type that values can have
fn resolve_ty(t: *Types, x: *Type) -> Result<*Ty, Fault> { resolve_in(t, x, none()) }

// the same, where these types stand for the parameters
fn resolve_in(t: *Types, x: *Type, args: [TypeArg]) -> Result<*Ty, Fault> {
    let ty = resolve_any(t, x, args)?;
    if let Kind::Struct(s) = ty.kind && s.def.opaque && let Type::Named(n, pos) = x { return wrong(t, pos, "only the name of `{}` is known (`struct {};`): it can only be used as `*{}`", n, n, n); }
    Ok(ty)
}

fn resolve_list(t: *Types, all: [*Type], args: [TypeArg]) -> Result<[*Ty], Fault> {
    let out = room::<*Ty>(t.a, all.len);
    for mut to in out, x in all { to = resolve_in(t, x, args)?; }
    Ok(out)
}
// what a function returns
fn resolve_ret(t: *Types, x: Option<*Type>, args: [TypeArg]) -> Result<*Ty, Fault> { match x { Some(r) => resolve_in(t, r, args), None => Ok(t.unit) } }

fn is_named(x: *Type, name: [u8]) -> bool { match x { Type::Named(n, _) => n == name, _ => false } }

// is the last parameter of the function the `Format` that every program has?
fn takes_format(t: *Types, f: *FnDef) -> bool {
    if f.c_abi || f.params.len == 0 || holds(f.types, "Format") { return false; }
    is_named(f.params[f.params.len - 1].ty, "Format") && named(t, "Format") == Named::Nothing
}

fn params_ty(t: *Types, f: *FnDef, args: [TypeArg]) -> Result<[*Ty], Fault> {
    let out = room::<*Ty>(t.a, f.params.len);
    let text = takes_format(t, f);
    for mut to in out, p in f.params, i in 1.. { to = if text && i == out.len { t.text } else { resolve_in(t, p.ty, args)? }; }
    Ok(out)
}

// a type that a pointer can point to
fn resolve_any(t: *Types, x: *Type, args: [TypeArg]) -> Result<*Ty, Fault> {
    Ok(match x {
        Type::Ptr(e) => if is_named(e, "void") { ptr_to(t, t.void) } else { ptr_to(t, resolve_any(t, e, args)?) },
        Type::Array(e, n) => { let elem = resolve_in(t, e, args)?; array_of(t, elem, array_len(t, n, args)?) }
        Type::Slice(e) => slice_of_ty(t, resolve_in(t, e, args)?),
        Type::List(e) => list_of(t, resolve_in(t, e, args)?),
        Type::Fn(ps, r) => { let params = resolve_list(t, ps, args)?; fn_of_ty(t, params, resolve_ret(t, r, args)?) }
        Type::Never => t.never,
        Type::Unit => t.unit,
        Type::Of(n, all, pos) => {
            let list = resolve_list(t, all, args)?;
            let Named::Generic(g) = named(t, n) else { return wrong(t, pos, "`{}` is not a type with types as parameters", n); };
            instance(t, g, list, pos)?
        }
        Type::Named(n, pos) => {
            let i = arg_named(args, n);
            if i >= 0 {
                if args[i].ty == null { return wrong(t, pos, "the type `{}` is not known here", n); }
                return Ok(args[i].ty);
            }
            match n {
                "i8" => t.i8,
                "i16" => t.i16,
                "u8" => t.u8,
                "u16" => t.u16,
                "u32" => t.u32,
                "u64" => t.u64,
                "i32" => t.i32,
                "i64" => t.i64,
                "f32" => t.f32,
                "f64" => t.f64,
                "bool" => t.bool,
                "void" => return fail(pos, "`void` is only used as `*void` (a function that returns nothing has no `->`)"),
                "f32x4" => vec_of(t, Lane::F32, 4),
                "f32x8" => vec_of(t, Lane::F32, 8),
                "i32x4" => vec_of(t, Lane::I32, 4),
                "i32x8" => vec_of(t, Lane::I32, 8),
                "m32x4" => vec_of(t, Lane::Mask, 4),
                "m32x8" => vec_of(t, Lane::Mask, 8),
                _ => match named(t, n) {
                    Named::Enum(e) => e.ty,
                    Named::Generic(g) => return wrong(t, pos, "write the types: `{}`", written_generic(t, g)),
                    Named::Struct(s) => s.ty,
                    Named::Alias(y) => return resolve_any(t, y, none()),
                    Named::Nothing => {
                        if n == "Format" { return fail(pos, "a `Format` can only be the last parameter of an `fn` that is not `extern`: it is there until that returns"); }
                        return wrong(t, pos, "unknown type `{}`", n);
                    }
                },
            }
        }
    })
}

// does the type `x` lead back to the alias `name`?
fn names_itself(t: *Types, x: *Type, name: [u8], deep: i64) -> bool {
    match x {
        Type::Named(n, _) => {
            if n == name { return true; }
            if deep == 0 { return false; }
            if let Named::Alias(y) = named(t, n) { names_itself(t, y, name, deep - 1) } else { false }
        }
        Type::Ptr(e) | Type::Array(e, _) | Type::Slice(e) | Type::List(e) => names_itself(t, e, name, deep),
        Type::Fn(ps, r) => {
            for e in ps { if names_itself(t, e, name, deep) { return true; } }
            match r { Some(e) => names_itself(t, e, name, deep), None => false }
        }
        Type::Of(_, all, _) => { for e in all { if names_itself(t, e, name, deep) { return true; } } false }
        Type::Never | Type::Unit => false,
    }
}

// The names in a type of a definition with parameters, whose types are not known. `used` gets the parameters.
fn check_names(t: *Types, x: *Type, params: [[u8]], used: *[[u8]]) -> Result<(), Fault> {
    match x {
        Type::Named(n, _) => {
            if holds(params, n) { if !holds(used[0], n) { add(t.a, used, n); } return Ok(()); }
            resolve_any(t, x, none())?;
        }
        Type::Never | Type::Unit => {}
        Type::Ptr(e) => if !is_named(e, "void") { check_names(t, e, params, used)?; },
        Type::Array(e, _) | Type::Slice(e) | Type::List(e) => check_names(t, e, params, used)?,
        Type::Fn(ps, r) => {
            for e in ps { check_names(t, e, params, used)?; }
            if let Some(e) = r { check_names(t, e, params, used)?; }
        }
        Type::Of(n, all, pos) => {
            let Named::Generic(g) = named(t, n) else { return wrong(t, pos, "`{}` is not a type with types as parameters", n); };
            check_count(t, g, all.len, pos)?;
            for e in all { check_names(t, e, params, used)?; }
        }
    }
    Ok(())
}

// ---- constants

// what `is_flexible` asks, for the value of a constant (`or_size`: it can have `size_of`)
fn only_names(t: *Types, what: Asked, n: [u8]) -> bool {
    if what != Asked::Untyped { return false; }
    let c = const_named(t, n);
    c != null && c.untyped != null
}
fn or_size(t: *Types, what: Asked, n: [u8]) -> bool { if what == Asked::Builtin { n == "size_of" } else { only_names(t, what, n) } }

// Evaluate one `const` after the constants it names. False: it needs `size_of`, and the structs are not laid
// out yet.
struct ConstNames { a: *Arena, names: [[u8]], sizes: bool }
fn const_names(c: *ConstNames, e: *Expr) {
    match e.kind {
        ExprKind::Var(n) => add(c.a, &c.names, n),
        ExprKind::Call { name, .. } => if name == "size_of" { c.sizes = true; },
        _ => {}
    }
}
fn eval_const(t: *Types, s: *ConstState, all: *map::Map<ConstState>, laid_out: bool) -> Result<bool, Fault> {
    let d = s.def;
    if const_named(t, d.name) != null { return Ok(true); }
    if s.busy { return wrong(t, d.pos, "constant `{}` is defined by itself", d.name); }
    s.busy = true;
    let mut found = ConstNames { a: t.a, .. };
    walk_expr(d.value, &found, const_names);
    let mut ready = laid_out || !found.sizes;
    for n in found.names {
        if let Some(x) = map::get(all, n) && !eval_const(t, x, all, laid_out)? { ready = false; }
    }
    s.busy = false;
    if !ready { return Ok(false); }
    let Some(x) = d.ty else {
        let v = const_expr(t, d.value, null, none())?;
        if !is_flexible(d.value, t, only_names) || !(is_int(v.ty) || is_float(v.ty)) {
            return wrong(t, d.pos, "write the type: `const {}: {} = ..` (without one, only numbers without a type can be the value)", d.name, type_name(t, v.ty));
        }
        map::get_or_add(&t.consts, d.name, Known { ty: v.ty, v: v.v, untyped: d.value });
        return Ok(true);
    };
    let ty = resolve_ty(t, x)?;
    if !(is_int(ty) || is_float(ty) || ty == t.bool || is_plain(ty)) {
        return fail(d.pos, "a constant is a number, a `bool` or an enum without values (use a `static` for anything else)");
    }
    let v = constant(t, d.value, ty)?;
    map::get_or_add(&t.consts, d.name, Known { ty: ty, v: v, .. });
    Ok(true)
}

// the value of a constant expression that must have type `want`
fn constant(t: *Types, e: *Expr, want: *Ty) -> Result<Const, Fault> {
    let v = const_expr(t, e, want, none())?;
    if v.ty != want { return wrong(t, e.pos, "constant: expected `{}`, found `{}`", type_name(t, want), type_name(t, v.ty)); }
    Ok(v.v)
}

// the N of `[T; N]`: any integer type
fn array_len(t: *Types, e: *Expr, args: [TypeArg]) -> Result<u32, Fault> {
    let v = const_expr(t, e, null, args)?;
    if let Const::Int(n) = v.v && is_int(v.ty) {
        if n >= 1 && n <= 1 << 24 { return Ok(n as u32); }
        return wrong(t, e.pos, "array length must be from 1 to 16777216, found {}", n);
    }
    wrong(t, e.pos, "array length must be an integer, found `{}`", type_name(t, v.ty))
}

fn known(ty: *Ty, v: Const) -> Result<Known, Fault> { Ok(Known { ty: ty, v: v, .. }) }
fn known_float(ty: *Ty, x: f64) -> Result<Known, Fault> { known(ty, Const::Float(if ty.kind == Kind::F32 { x as f32 as f64 } else { x })) }
fn known_int(t: *Types, v: i64, suffix: Option<Num>, d: Digits, exp: *Ty, pos: Pos) -> Result<Known, Fault> {
    let mut ty = own_type(t, d);
    if exp != null { if is_int(exp) { ty = exp; } }
    if let Some(n) = suffix { ty = num_ty(t, n); }
    let Some(x) = int_literal(v, ty, d) else { return wrong(t, pos, "{} does not fit in {}", v, type_name(t, ty)); };
    known(ty, Const::Int(x))
}

// the nearest value of the type
fn float_to_int(x: f64, ty: *Ty) -> i64 {
    if ty.kind == Kind::U64 { return x as u64 as i64; }
    let n = x as i64;
    let bits = bits_of(ty);
    if bits == 64 { return n; }
    let all = 1i64 << bits;
    if is_unsigned(ty) { max(min(n, all - 1), 0) } else { max(min(n, all / 2 - 1), -(all / 2)) }
}

// Evaluate a constant expression, by the typing and the arithmetic of run-time code. `args`: what the types that
// are parameters stand for where it is written.
fn const_expr(t: *Types, e: *Expr, exp: *Ty, args: [TypeArg]) -> Result<Known, Fault> {
    let int_exp: *Ty = if exp == null { null } else if is_int(exp) { exp } else { null };
    match &e.kind {
        ExprKind::Int(v, suffix, d) => known_int(t, v, suffix, d, exp, e.pos),
        ExprKind::Float(v, suffix) => {
            let mut ty = t.f64;
            if exp != null { if is_float(exp) { ty = exp; } }
            if let Some(n) = suffix { ty = num_ty(t, n); }
            known_float(ty, v)
        }
        ExprKind::Bool(b) => known(t.bool, Const::Bool(b)),
        ExprKind::Var(n) => {
            let c = const_named(t, n);
            if c != null {
                if c.untyped == null { return Ok(c[0]); }
                return match const_expr(t, c.untyped, exp, none()) { Ok(v) => Ok(v), Err(x) => fail(e.pos, x.why) };
            }
            if !t.laid_out { return wrong(t, e.pos, "`{}` is not a constant, or needs `size_of` (which the length of an array in a struct cannot use)", n); }
            wrong(t, e.pos, "`{}` is not a constant", n)
        }
        ExprKind::Call { name, type_args, args: given } => {
            if name != "size_of" || given.len > 0 || type_args.len != 1 { return not_constant(e); }
            if !t.laid_out { return fail(e.pos, "the length of an array in a struct cannot use `size_of`"); }
            let x = resolve_in(t, type_args[0], args)?;
            let ty = if int_exp != null { int_exp } else { t.i64 };
            known(ty, Const::Int(wrap(bytes_of(x) as i64, ty)))
        }
        ExprKind::Variant(x) => {
            if let Which::Known(ty, k) = variant_named(t, x.ty, x.name, null, e.pos)? && let Kind::Enum(tag) = ty.kind && tag.plain && x.form == Form::Unit { return known(ty, Const::Int(tag.variants[k].number)); }
            fail(e.pos, "a constant can only be an enum without values")
        }
        ExprKind::Unary(op, x) => {
            if op == UnOp::Neg && let ExprKind::Int(v, suffix, Digits::Decimal) = x.kind { return known_int(t, -v, suffix, Digits::Decimal, exp, e.pos); }
            let v = const_expr(t, x, exp, args)?;
            if !is_plain(v.ty) {
                match v.v {
                    Const::Int(n) => return known(v.ty, Const::Int(wrap(if op == UnOp::Neg { -n } else { !n }, v.ty))),
                    Const::Float(n) => if op == UnOp::Neg { return known(v.ty, Const::Float(-n)); },
                    Const::Bool(b) => if op == UnOp::Not { return known(v.ty, Const::Bool(!b)); },
                }
            }
            wrong(t, e.pos, "cannot apply {} to `{}`", op, type_name(t, v.ty))
        }
        ExprKind::Cast(x, to) => {
            let ty = resolve_in(t, to, args)?;
            let v = const_expr(t, x, null, args)?;
            let mut from = v.ty;
            if let Kind::Enum(tag) = from.kind && is_int(ty) { from = tag.tag; }       // its number
            if from == ty { return known(ty, v.v); }
            match v.v {
                Const::Int(n) => {
                    if is_int(ty) { return known(ty, Const::Int(wrap(n, ty))); }
                    if ty.kind == Kind::F32 { return known(ty, Const::Float(if from.kind == Kind::U64 { n as u64 as f32 } else { n as f32 } as f64)); }
                    if ty.kind == Kind::F64 { return known(ty, Const::Float(if from.kind == Kind::U64 { n as u64 as f64 } else { n as f64 })); }
                }
                Const::Bool(b) => if is_int(ty) { return known(ty, Const::Int(b as i64)); },
                Const::Float(n) => {
                    if is_float(ty) { return known_float(ty, n); }
                    if is_int(ty) { return known(ty, Const::Int(float_to_int(n, ty))); }
                }
            }
            wrong(t, e.pos, "cannot cast `{}` to `{}`", type_name(t, from), type_name(t, ty))
        }
        ExprKind::Binary(op, a, b) => {
            let want = if compares(op) { null } else { exp };
            let mut l = Known { .. };
            let mut r = Known { .. };
            if is_flexible(a, t, or_size) && !is_flexible(b, t, or_size) {
                r = const_expr(t, b, want, args)?;
                l = const_expr(t, a, r.ty, args)?;
            } else {
                l = const_expr(t, a, want, args)?;
                r = const_expr(t, b, l.ty, args)?;
            }
            if l.ty != r.ty { return wrong(t, e.pos, "operands of {} differ: `{}` vs `{}` (use `as` to convert)", op, type_name(t, l.ty), type_name(t, r.ty)); }
            const_binop(t, op, l.ty, l.v, r.v, e.pos)
        }
        _ => not_constant(e),
    }
}
fn not_constant(e: *Expr) -> Result<Known, Fault> { fail(e.pos, "a constant is needed here: literals, consts, operators, `as` and `size_of`") }


fn compared<T>(op: BinOp, a: T, b: T) -> bool {
    match op {
        BinOp::Eq => a == b,
        BinOp::Ne => a != b,
        BinOp::Lt => a < b,
        BinOp::Le => a <= b,
        BinOp::Gt => a > b,
        _ => a >= b,
    }
}

fn const_binop(t: *Types, op: BinOp, ty: *Ty, l: Const, r: Const, pos: Pos) -> Result<Known, Fault> {
    let plain = is_plain(ty);
    match l {
        Const::Int(a) => if let Const::Int(b) = r {
            let unsigned = is_unsigned(ty);
            if plain && op != BinOp::Eq && op != BinOp::Ne { return not_defined(t, op, ty, pos); }
            if compares(op) { return known(t.bool, Const::Bool(if unsigned { compared(op, a as u64, b as u64) } else { compared(op, a, b) })); }
            let x = match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::BitAnd => a & b,
                BinOp::BitOr => a | b,
                BinOp::BitXor => a ^ b,
                BinOp::Div | BinOp::Rem => {
                    let div = op == BinOp::Div;
                    if b == 0 { return fail(pos, "division by zero in a constant"); }
                    if unsigned {
                        (if div { a as u64 / b as u64 } else { a as u64 % b as u64 }) as i64
                    } else if b == -1 {
                        // the one overflow, MIN / -1, is an error at run time too
                        if div && a != 0 && wrap(-a, ty) == a { return fail(pos, "overflow in a constant division"); }
                        if div { -a } else { 0 }
                    } else if div { a / b } else { a % b }
                }
                BinOp::Shl | BinOp::Shr => {
                    if b < 0 || b >= bits_of(ty) { return wrong(t, pos, "cannot shift `{}` by {}", type_name(t, ty), b); }
                    if op == BinOp::Shl { a << b } else if unsigned { (a as u64 >> b as u64) as i64 } else { a >> b }
                }
                _ => return not_defined(t, op, ty, pos),
            };
            return known(ty, Const::Int(wrap(x, ty)));
        },
        Const::Float(a) => if let Const::Float(b) = r {
            if compares(op) { return known(t.bool, Const::Bool(compared(op, a, b))); }
            return known_float(ty, match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div => a / b,
                _ => return not_defined(t, op, ty, pos),
            });
        },
        Const::Bool(a) => if let Const::Bool(b) = r {
            return known(ty, Const::Bool(match op {
                BinOp::And | BinOp::BitAnd => a & b,
                BinOp::Or | BinOp::BitOr => a | b,
                BinOp::Eq => a == b,
                BinOp::Ne | BinOp::BitXor => a != b,
                _ => return not_defined(t, op, ty, pos),
            }));
        },
    }
    not_defined(t, op, ty, pos)
}
fn not_defined<T>(t: *Types, op: BinOp, ty: *Ty, pos: Pos) -> Result<T, Fault> { wrong(t, pos, "{} is not defined for `{}`", op, type_name(t, ty)) }

// ---- layout

fn bytes_of(x: *Ty) -> u32 {
    match x.kind {
        Kind::Unit | Kind::Never | Kind::Void => 0,
        Kind::Bool | Kind::U8 | Kind::I8 => 1,
        Kind::I16 | Kind::U16 => 2,
        Kind::I32 | Kind::U32 | Kind::F32 => 4,
        Kind::I64 | Kind::U64 | Kind::F64 | Kind::Ptr(_) | Kind::FnPtr(..) => 8,
        Kind::Slice(_) | Kind::Format => 16,
        Kind::List(_) => 24,
        Kind::Struct(s) => s.info.size,
        Kind::Enum(e) => e.info.size,
        Kind::Vec(_, n) => n * 4,
        Kind::Array(e, n) => bytes_of(e) * n,
    }
}
fn align_of(x: *Ty) -> u32 {
    match x.kind {
        Kind::Unit | Kind::Never | Kind::Void => 1,
        Kind::Slice(_) | Kind::Format | Kind::List(_) => 8,
        Kind::Struct(s) => s.info.align,
        Kind::Enum(e) => e.info.align,
        Kind::Array(e, _) => align_of(e),
        _ => bytes_of(x),
    }
}
fn round_up(n: u32, to: u32) -> u32 { if to == 0 { n } else { (n + to - 1) / to * to } }

fn mach_bytes(m: Mach) -> u32 {
    match m { Mach::I8 => 1, Mach::I16 => 2, Mach::I32 | Mach::F32 => 4, Mach::I64 | Mach::F64 => 8, Mach::F32X4 | Mach::I32X4 | Mach::I64X2 | Mach::I8X16 => 16 }
}

// for a type whose values are one value of the machine
fn scalar_of(x: *Ty) -> Option<Mach> {
    Some(match x.kind {
        Kind::Bool | Kind::U8 | Kind::I8 => Mach::I8,
        Kind::I16 | Kind::U16 => Mach::I16,
        Kind::I32 | Kind::U32 => Mach::I32,
        Kind::I64 | Kind::U64 | Kind::Ptr(_) | Kind::FnPtr(..) => Mach::I64,
        Kind::F32 => Mach::F32,
        Kind::F64 => Mach::F64,
        Kind::Enum(e) => { if !e.plain { return None; } return scalar_of(e.tag); }
        _ => return None,
    })
}

// the values of the machine in a type, in the order in which they are declared
fn leaves(a: *Arena, x: *Ty, base: u32, out: *[Leaf]) {
    if let Some(m) = scalar_of(x) { add(a, out, Leaf { at: base, m: m }); return; }
    match x.kind {
        Kind::Struct(s) => { for f in s.info.fields { leaves(a, f.ty, base + f.at, out); } }
        Kind::Vec(l, n) => { for k in 0..n / 4 { add(a, out, Leaf { at: base + 16 * k, m: if l == Lane::F32 { Mach::F32X4 } else { Mach::I32X4 } }); } }
        Kind::Array(e, n) => { for k in 0..n { leaves(a, e, base + k * bytes_of(e), out); } }
        Kind::Slice(_) | Kind::Format => { for k in 0..2u32 { add(a, out, Leaf { at: base + 8 * k, m: Mach::I64 }); } }
        Kind::List(_) => { for k in 0..3u32 { add(a, out, Leaf { at: base + 8 * k, m: Mach::I64 }); } }
        Kind::Enum(e) => {
            leaves(a, e.tag, base, out);
            for s in e.info.slots { add(a, out, Leaf { at: base + s.at, m: s.m }); }
        }
        _ => {}
    }
}
fn leaf_count(x: *Ty) -> i64 {
    match x.kind {
        Kind::Struct(s) => s.info.leaves,
        Kind::Unit | Kind::Never | Kind::Void => 0,
        Kind::Vec(_, n) => n as i64 / 4,
        Kind::Slice(_) | Kind::Format => 2,
        Kind::List(_) => 3,
        Kind::Enum(e) => if e.plain { 1 } else { 1 + e.info.slots.len },
        Kind::Array(e, n) => leaf_count(e) * n as i64,
        _ => 1,
    }
}

// Compute the layout of a struct or an enum, after those that it holds by value.
fn lay_out(t: *Types, x: *Ty) -> Result<(), Fault> {
    match x.kind {
        Kind::Struct(s) => {
            if s.done { return Ok(()); }
            if s.busy { return wrong(t, s.def.pos, "struct `{}` contains itself by value (use a pointer)", s.name); }
            s.busy = true;
            t.busy += 1;
            let r = lay_out_fields(t, s.name, s.def.fields, s.def.pos, 0, type_args_of(t.a, s.def.params, s.of.list));
            s.busy = false;
            t.busy -= 1;
            s.info = r?;
            s.info.opaque = s.def.opaque;
            s.done = true;
        }
        Kind::Enum(e) => {
            if e.done { return Ok(()); }
            if e.busy { return wrong(t, e.def.pos, "enum `{}` contains itself by value (use a pointer)", e.name); }
            e.busy = true;
            t.busy += 1;
            let r = lay_out_variants(t, e);
            e.busy = false;
            t.busy -= 1;
            e.info = r?;
            e.done = true;
        }
        _ => {}
    }
    Ok(())
}

// how a variant is written; those of `Option` and `Result` need no name before them
fn variant_name(a: *Arena, d: *EnumDef, v: [u8]) -> [u8] {
    if owner(v) == Some(d.name) { v } else { format(room, a, "{}::{}", d.name, v) }
}

fn lay_out_variants(t: *Types, e: *EnumTag) -> Result<EnumInfo, Fault> {
    let args = type_args_of(t.a, e.def.params, e.of.list);
    let tag = bytes_of(e.tag);
    let mut i = EnumInfo { variants: room(t.a, e.def.variants.len), align: tag, .. };
    let mut all: [Leaf] = none();
    for mut to in i.variants, v in e.def.variants { to = lay_out_fields(t, variant_name(t.a, e.def, v.name), v.fields, v.pos, tag, args)?; }
    for v in i.variants {
        i.align = max(i.align, v.align);
        i.size = max(i.size, v.size);
        for f in v.fields { leaves(t.a, f.ty, f.at, &all); }
    }
    i.size = round_up(i.size, i.align);
    i.slots = slots(t.a, all);
    Ok(i)
}

// The registers that hold the values of any variant. Machine values are aligned to their size, so two that
// overlap lie one inside the other: the larger one is a slot.
fn slots(a: *Arena, all: [Leaf]) -> [Leaf] {
    for i in 1..all.len {
        let x = all[i];
        let mut k = i;
        while k > 0 && (all[k - 1].at > x.at || all[k - 1].at == x.at && mach_bytes(all[k - 1].m) < mach_bytes(x.m)) { all[k] = all[k - 1]; k -= 1; }
        all[k] = x;
    }
    let mut out: [Leaf] = none();
    let mut i = 0;
    while i < all.len {
        let s = all[i];
        let end = s.at + mach_bytes(s.m);
        let mut same = true;            // do all in it have this type and place?
        while i < all.len && all[i].at < end { if all[i].at != s.at || all[i].m != s.m { same = false; } i += 1; }
        if same { add(a, &out, s); continue; }
        match mach_bytes(s.m) {
            16 => { add(a, &out, Leaf { at: s.at, m: Mach::I64 }); add(a, &out, Leaf { at: s.at + 8, m: Mach::I64 }); }
            8 => add(a, &out, Leaf { at: s.at, m: Mach::I64 }),
            4 => add(a, &out, Leaf { at: s.at, m: Mach::I32 }),
            2 => add(a, &out, Leaf { at: s.at, m: Mach::I16 }),
            _ => add(a, &out, Leaf { at: s.at, m: Mach::I8 }),
        }
    }
    out
}

// fields one after another, from offset `start` on (after the tag of an enum)
fn lay_out_fields(t: *Types, name: [u8], list: [Field], pos: Pos, start: u32, args: [TypeArg]) -> Result<StructInfo, Fault> {
    let fields = room::<FieldInfo>(t.a, list.len);
    let mut s = StructInfo { name: name, fields: fields, align: max(start, 1), .. };
    let mut at = start;
    for mut to in fields, f in list, i in 0.. {
        for x in fields[..i] { if x.name == f.name { return wrong(t, pos, "field `{}` defined twice", f.name); } }
        let ty = resolve_in(t, f.ty, args)?;
        // a struct or enum held by value (directly or as array elements) is laid out first
        let mut inner = ty;
        while let Kind::Array(e, _) = inner.kind { inner = e; }
        lay_out(t, inner)?;
        at = round_up(at, align_of(ty));
        to = FieldInfo { name: f.name, ty: ty, at: at, leaf: s.leaves };
        at += bytes_of(ty);
        s.align = max(s.align, align_of(ty));
        s.leaves += leaf_count(ty);
    }
    s.size = round_up(at, s.align);
    Ok(s)
}

fn lay_out_pending(t: *Types) -> Result<(), Fault> {
    while t.pending.len > 0 {
        let x = t.pending[t.pending.len - 1];
        t.pending = t.pending[..t.pending.len - 1];
        if let Err(e) = lay_out(t, x) {
            add(t.a, &t.pending, x);        // reported to whoever needs it next, too
            return Err(e);
        }
    }
    Ok(())
}

// the field number of each `name: value` in a literal; without a final `..` (`rest`) every field must be given
fn match_fields(t: *Types, s: *StructInfo, given: [FieldValue], rest: bool, pos: Pos) -> Result<[i64], Fault> {
    let out = room::<i64>(t.a, given.len);
    let there = room::<bool>(t.a, s.fields.len);
    for mut to in out, g in given {
        to = -1;
        for f in s.fields, k in 0.. { if f.name == g.name { to = k; break; } }
        if to < 0 { return wrong(t, g.value.pos, "struct `{}` has no field `{}`", s.name, g.name); }
        if there[to] { return wrong(t, g.value.pos, "field `{}` given twice", g.name); }
        there[to] = true;
    }
    if !rest {
        for f in s.fields, is in there { if !is { return wrong(t, pos, "missing field `{}` in `{}` (end the literal with `..` to make the other fields zero)", f.name, s.name); } }
    }
    Ok(out)
}

// a variant has to be written in the form in which it was declared
fn check_form(t: *Types, v: *StructInfo, form: Form, pos: Pos) -> Result<(), Fault> {
    let mut declared = Form::Unit;
    if v.fields.len > 0 { declared = if is_digit(v.fields[0].name[0]) { Form::Tuple } else { Form::Named }; }
    if declared == form { return Ok(()); }
    let how = match declared { Form::Unit => "", Form::Tuple => "(..)", Form::Named => " { .. }" };
    wrong(t, pos, "write `{}{}`: the variant {}", v.name, how, if declared == Form::Unit { "has no values" } else { "has values" })
}

// the field numbers of the values given for a variant
fn variant_fields(t: *Types, v: *StructInfo, form: Form, given: [FieldValue], rest: bool, pos: Pos) -> Result<[i64], Fault> {
    check_form(t, v, form, pos)?;
    if form == Form::Tuple && given.len != v.fields.len { return wrong(t, pos, "`{}` has {} value(s), {} given", v.name, v.fields.len, given.len); }
    match_fields(t, v, given, rest, pos)
}

// ---- all of them

fn is_int_literal(e: *Expr) -> bool {
    match e.kind {
        ExprKind::Int(..) => true,
        ExprKind::Unary(UnOp::Neg, x) => match x.kind { ExprKind::Int(..) => true, _ => false },
        _ => false,
    }
}

// The tags count up from 0, or from the last one written. Without a type the tag is a byte if all fit in one,
// otherwise an i32.
fn number_variants(t: *Types, d: *EnumDef, e: *EnumTag) -> Result<(), Fault> {
    let mut want: *Ty = null;
    if let Some(x) = d.tag {
        want = resolve_ty(t, x)?;
        if !is_int(want) && let Type::Named(_, pos) = x { return wrong(t, pos, "the tag of an enum is an integer, found `{}`", type_name(t, want)); }
    }
    if d.variants.len == 0 { return wrong(t, d.pos, "enum `{}` has no variants", d.name); }
    let all = room::<Numbered>(t.a, d.variants.len);
    let mut next = 0;
    let mut low = 0;
    let mut high = 0;
    e.plain = true;
    for v in d.variants, mut to in all, i in 0.. {
        if let Some(x) = v.value {
            if !is_int_literal(x) { return fail(x.pos, "the number of a variant is an integer literal"); }
            if let Const::Int(n) = constant(t, x, if want != null { want } else { t.i64 })? { next = n; }
        }
        for x in all[..i] { if x.name == v.name { return wrong(t, v.pos, "variant `{}` defined twice", v.name); } }
        for x in all[..i] { if x.number == next { return wrong(t, v.pos, "`{}` and `{}` have the same number, {}", x.name, v.name, next); } }
        to = Numbered { name: v.name, number: next };
        if want != null { if wrap(next, want) != next { return wrong(t, v.pos, "the number of `{}` does not fit in `{}`", v.name, type_name(t, want)); } }
        low = if i == 0 { next } else { min(low, next) };
        high = if i == 0 { next } else { max(high, next) };
        if v.fields.len > 0 { e.plain = false; }
        next += 1;
    }
    e.name = d.name;
    e.def = d;
    e.variants = all;
    e.tag = want;
    if want != null { return Ok(()); }
    if low >= 0 && high <= 255 { e.tag = t.u8; return Ok(()); }
    e.tag = t.i32;
    if low >= -0x8000_0000 && high <= 0x7FFF_FFFF { return Ok(()); }
    wrong(t, d.pos, "the numbers of `{}` do not fit in an i32: write the type, `enum {}: i64`", d.name, d.name)
}

fn name_type(t: *Types, name: [u8], what: Named, pos: Pos) -> Result<(), Fault> {
    if named(t, name) != Named::Nothing { return wrong(t, pos, "{} `{}` defined twice", if let Named::Struct(_) = what { "struct" } else { "type" }, name); }
    map::get_or_add(&t.names, name, what);
    Ok(())
}

// `enum Option<T> { None, Some(T) }` and `enum Result<T, E> { Ok(T), Err(E) }`, which every program has
fn our_enum(a: *Arena, name: [u8], params: [[u8]], variants: [[u8]], of: [[u8]]) -> *EnumDef {
    let pos = Pos { line: 1, col: 1, file: 0 };
    let all = room::<VariantDef>(a, variants.len);
    for mut v in all, n in variants, p in of {
        v = VariantDef { name: n, pos: pos, .. };
        if p.len > 0 { v.fields = keep(a, [Field { name: "0", ty: keep_one(a, Type::Named(p, pos)) }][..]); }
    }
    keep_one(a, EnumDef { name: name, params: keep(a, params), variants: all, pos: pos, .. })
}

fn add_generics(t: *Types) -> Result<(), Fault> {
    for g in t.generics { if g.e != null { number_variants(t, g.e, g.tag)?; } }
    let result = our_enum(t.a, "Result", ["T", "E"][..], ["Ok", "Err"][..], ["T", "E"][..]);
    let option = our_enum(t.a, "Option", ["T"][..], ["None", "Some"][..], ["", "T"][..]);
    // a program may have a type of its own with this name
    for d in [option, result] {
        if named(t, d.name) != Named::Nothing { continue; }
        let g = keep_one(t.a, Generic { e: d, tag: room::<EnumTag>(t.a, 1).ptr, ours: true, .. });
        map::get_or_add(&t.names, d.name, Named::Generic(g));
        number_variants(t, d, g.tag)?;
        add(t.a, &t.generics, g);
    }
    // what is wrong with one is reported even if it is never used
    for g in t.generics {
        let mut used: [[u8]] = none();
        for k in 0..parts_of(g) { for f in fields_of(g, k) { check_names(t, f.ty, params_of(g), &used)?; } }
        for p in params_of(g) {
            if holds(used, p) { continue; }
            return wrong(t, if g.e != null { g.e.pos } else { g.s.pos }, "no {} of `{}` uses `{}`", if g.e != null { "variant" } else { "field" }, written_generic(t, g), p);
        }
    }
    Ok(())
}

fn new_types(a: *Arena) -> *Types {
    let t = keep_one(a, Types { a: a, .. });
    t.unit = new_ty(t, Kind::Unit);
    t.never = new_ty(t, Kind::Never);
    t.bool = new_ty(t, Kind::Bool);
    t.void = new_ty(t, Kind::Void);
    t.text = new_ty(t, Kind::Format);
    t.i8 = new_ty(t, Kind::I8);
    t.i16 = new_ty(t, Kind::I16);
    t.i32 = new_ty(t, Kind::I32);
    t.i64 = new_ty(t, Kind::I64);
    t.u8 = new_ty(t, Kind::U8);
    t.u16 = new_ty(t, Kind::U16);
    t.u32 = new_ty(t, Kind::U32);
    t.u64 = new_ty(t, Kind::U64);
    t.f32 = new_ty(t, Kind::F32);
    t.f64 = new_ty(t, Kind::F64);
    t
}

fn build_types(t: *Types, p: *Program) -> Result<(), Fault> {
    let a = t.a;
    // the names first: a type can be used before it is defined
    for mut d in p.structs {
        if d.params.len > 0 { continue; }
        let ty = add_struct(t, StructTag { name: d.name, def: &d, .. });
        if let Kind::Struct(s) = ty.kind { name_type(t, d.name, Named::Struct(s), d.pos)?; }
    }
    for mut d in p.enums {
        if d.params.len > 0 { continue; }
        let ty = add_enum(t, EnumTag { name: d.name, def: &d, .. });
        if let Kind::Enum(e) = ty.kind { name_type(t, d.name, Named::Enum(e), d.pos)?; }
    }
    for mut d in p.enums { if d.params.len > 0 { add(a, &t.generics, keep_one(a, Generic { e: &d, tag: room::<EnumTag>(a, 1).ptr, .. })); } }
    for mut d in p.structs { if d.params.len > 0 { add(a, &t.generics, keep_one(a, Generic { s: &d, .. })); } }
    for g in t.generics { name_type(t, generic_name(g), Named::Generic(g), if g.e != null { g.e.pos } else { g.s.pos })?; }
    for d in p.types { name_type(t, d.name, Named::Alias(d.ty), d.pos)?; }
    for d in p.types { if names_itself(t, d.ty, d.name, p.types.len) { return wrong(t, d.pos, "type `{}` is defined by itself", d.name); } }
    let plain = t.enums;
    for e in plain { number_variants(t, e.def, e)?; }
    add_generics(t)?;

    // Array lengths in structs need the constants, `size_of` in a constant needs the structs: constants without
    // `size_of` first, then the structs, then the others.
    let mut all: map::Map<ConstState> = map::Map { .. };
    defer map::release(&all);
    for mut c in p.consts {
        if let Some(_) = map::get(&all, c.name) { return wrong(t, c.pos, "`{}` defined twice", c.name); }
        map::get_or_add(&all, c.name, ConstState { def: &c, busy: false });
    }
    for mut c in all.all { eval_const(t, &c.value, &all, false)?; }
    for d in p.structs { if d.params.len == 0 && let Named::Struct(s) = named(t, d.name) { lay_out(t, s.ty)?; } }
    for e in plain { lay_out(t, e.ty)?; }
    lay_out_pending(t)?;
    t.laid_out = true;
    for mut c in all.all { eval_const(t, &c.value, &all, true)?; }
    Ok(())
}

fn release_types(t: *Types) {
    map::release(&t.names);
    map::release(&t.consts);
}
