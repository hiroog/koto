// The parser of the compiler, in koto: tokens -> syntax tree (ast.k). It gives what src/parser.rs gives,
// errors too (tests/parser.rs compares the two), and its functions have the same names and order.
use "lexer.k";
use "ast.k";
use "lists.k";
use "../examples/arena.k";

struct Parser {
    a: *Arena,                  // the tree goes there
    toks: [Token],
    i: i64,
    halved: Vec<Halved>,        // what `close_angle` split, to go back to it
    deferred: Option<i64>,      // inside a `defer`: how many loops of its own are around this place
}
struct Halved { at: i64, whole: Tok }

fn is_utf8(s: [u8]) -> bool {
    let mut i = 0;
    while i < s.len {
        let c = s[i];
        if c < 0x80 { i += 1; continue; }
        // how many bytes follow, and the smallest and the largest that the first of them can be
        let mut more = 1;
        let mut low = 0x80u8;
        let mut high = 0xBFu8;
        match c {
            0xC2..=0xDF => {}
            0xE0..=0xEF => { more = 2; if c == 0xE0 { low = 0xA0; } if c == 0xED { high = 0x9F; } }
            0xF0..=0xF4 => { more = 3; if c == 0xF0 { low = 0x90; } if c == 0xF4 { high = 0x8F; } }
            _ => return false,
        }
        if i + more >= s.len || s[i + 1] < low || s[i + 1] > high { return false; }
        for k in 2..more + 1 { if s[i + k] < 0x80 || s[i + k] > 0xBF { return false; } }
        i += more + 1;
    }
    true
}

// a token in a message: Semi, Ident("x"), Int(1, Some("u8"), Decimal)
fn shown_tok(a: *Arena, t: Tok) -> [u8] {
    match t {
        Tok::Ident(s) => format(room, a, "Ident(\"{}\")", s),
        Tok::Int(n, num, digits) => format(room, a, "Int({}, {}, {})", n, shown_num(a, num), digits),
        Tok::Float(x, num) => format(room, a, "Float({}, {})", shown_float(a, x), shown_num(a, num)),
        Tok::Str(s) => {
            let mut all = Vec<u8>::new();
            defer free(all.ptr);
            for c in s, i in 0.. { if i > 0 { all.append(", "); } all.format("{}", c); }
            format(room, a, "Str([{}])", all[..])
        }
        _ => format(room, a, "{}", t),
    }
}
// 5.0, 1.5e-9, 1e16: as `{:?}` in Rust; `{}` has neither the `.0` nor an exponent (a literal is not negative)
fn shown_float(a: *Arena, x: f64) -> [u8] {
    let s = format(room, a, "{}", x);
    if s == "inf" { return s; }
    if x != 0.0 && (x >= 1e16 || x < 1e-4) {
        let small = x < 1.0;
        let mut from = 0;                       // the first digit that is not 0
        while s[from] == '0' || s[from] == '.' { from += 1; }
        let mut end = s.len;
        while !small && s[end - 1] == '0' { end -= 1; }
        let power = if small { 1 - from } else { s.len - 1 };       // 0.00015: `from` is 5, and it is 1.5e-4
        return format(room, a, "{}{}{}e{}", s[from..from + 1], if end > from + 1 { "." } else { "" }, s[from + 1..end], power);
    }
    for c in s { if c == '.' { return s; } }
    format(room, a, "{}.0", s)
}
fn shown_num(a: *Arena, num: Option<Num>) -> [u8] {
    let Some(n) = num else { return "None"; };
    let name = format(room, a, "{}", n);
    for mut c in name { c = c | 0x20; }         // I32 -> i32
    format(room, a, "Some(\"{}\")", name)
}

// With `use "arena.k" as arena;` in the file, `arena::release` is one name from here on, and can
// be wherever `release` can. Everywhere else `a::b` is a variant of the enum `a`.
// (The tokens move together in their place.)
fn join_names(a: *Arena, toks: [Token]) -> [Token] {
    let mut files: [[u8]] = none();
    for i in 3..toks.len {
        let Tok::Ident("use") = toks[i - 3].tok else { continue; };
        let Tok::Str(_) = toks[i - 2].tok else { continue; };
        if toks[i - 1].tok != Tok::As { continue; }
        if let Tok::Ident(name) = toks[i].tok { add(a, &files, name); }
    }
    if files.len == 0 { return toks; }
    let mut n = 0;
    for t in toks {
        if let Tok::Ident(name) = t.tok && n >= 2 && toks[n - 1].tok == Tok::ColonColon && let Tok::Ident(file) = toks[n - 2].tok && holds(files, file) {
            n -= 1;
            toks[n - 1].tok = Tok::Ident(format(room, a, "{}::{}", file, name));
            continue;
        }
        toks[n] = t;
        n += 1;
    }
    toks[..n]
}

// The tree of a file from all its tokens (`lex`). It changes them, and points to the texts in them.
fn parse(a: *Arena, toks: [Token]) -> Result<Program, Fault> {
    let mut p = Parser { a: a, toks: join_names(a, toks), .. };
    defer free(p.halved.ptr);
    program(&p)
}

fn stop<T>(p: *Parser, pos: Pos, why: Format) -> Result<T, Fault> { fail(pos, format(room, p.a, why)) }
fn found(p: *Parser) -> [u8] { shown_tok(p.a, peek(p)[0]) }

inline fn peek(p: *Parser) -> *Tok { &p.toks[p.i].tok }
fn peek_at(p: *Parser, n: i64) -> *Tok { &p.toks[min(p.i + n, p.toks.len - 1)].tok }
fn here(p: *Parser) -> Pos { p.toks[p.i].pos }
fn bump(p: *Parser) { if p.i < p.toks.len - 1 { p.i += 1; } }
fn at(p: *Parser, t: Tok) -> bool { peek(p)[0] == t }
fn eat(p: *Parser, t: Tok) -> bool {
    let is = at(p, t);
    if is { bump(p); }
    is
}
fn expect(p: *Parser, t: Tok) -> Result<(), Fault> {
    if eat(p, t) { return Ok(()); }
    stop(p, here(p), "expected {}, found {}", t, found(p))
}
fn ident(p: *Parser) -> Result<[u8], Fault> {
    let Tok::Ident(s) = peek(p)[0] else { return stop(p, here(p), "expected identifier, found {}", found(p)); };
    if has_file(s) { return stop(p, here(p), "expected a name without a file, found `{}`", s); }
    bump(p);
    Ok(s)
}

// the name of something that is defined here
fn new_name(p: *Parser) -> Result<[u8], Fault> {
    let pos = here(p);
    let name = ident(p)?;
    if let Some(of) = owner(name) { return stop(p, pos, "`{}` is a variant of `{}` and cannot be a name", name, of); }
    Ok(name)
}

fn program(p: *Parser) -> Result<Program, Fault> {
    let mut all = Program { .. };
    loop {
        match peek(p) {
            Tok::Eof => return Ok(all),
            Tok::Struct => add(p.a, &all.structs, struct_def(p)?),
            Tok::Enum => add(p.a, &all.enums, enum_def(p)?),
            Tok::Fn | Tok::Inline => add(p.a, &all.fns, fn_def(p)?),
            Tok::Extern => match extern_def(p)? {
                Ok(f) => add(p.a, &all.fns, f),
                Err(e) => add(p.a, &all.externs, e),
            },
            Tok::Const => add(p.a, &all.consts, const_def(p)?),
            Tok::Static => add(p.a, &all.statics, static_def(p)?),
            Tok::Ident("type") => add(p.a, &all.types, type_def(p)?),
            Tok::Ident("use") => {
                let u = use_def(p)?;
                if let Some(name) = u.alias {
                    for x in all.uses {
                        // (one for each target can have the same name)
                        let both = x.target == None || u.target == None || x.target == u.target;
                        if x.alias == u.alias && both { return stop(p, u.pos, "two files are called `{}` here", name); }
                    }
                }
                add(p.a, &all.uses, u);
            }
            _ => return stop(p, here(p), "expected `fn`, `struct`, `enum`, `extern`, `const`, `static`, `type` or `use`, found {}", found(p)),
        }
    }
}

fn ty(p: *Parser) -> Result<*Type, Fault> {
    if eat(p, Tok::Star) { return Ok(keep_one(p.a, Type::Ptr(ty(p)?))); }
    if eat(p, Tok::LBracket) {
        // [T; N], or the slice [T]
        let elem = ty(p)?;
        if eat(p, Tok::RBracket) { return Ok(keep_one(p.a, Type::Slice(elem))); }
        expect(p, Tok::Semi)?;
        let n = expr(p, false)?;
        expect(p, Tok::RBracket)?;
        return Ok(keep_one(p.a, Type::Array(elem, n)));
    }
    if eat(p, Tok::Fn) {
        // fn(T1, T2) -> R
        expect(p, Tok::LParen)?;
        let mut params: [*Type] = none();
        while !at(p, Tok::RParen) {
            add(p.a, &params, ty(p)?);
            if !eat(p, Tok::Comma) { break; }
        }
        expect(p, Tok::RParen)?;
        return Ok(keep_one(p.a, Type::Fn(params, ret(p)?)));
    }
    let pos = here(p);
    let name = if let Tok::Ident(s) = peek(p) { bump(p); s } else { ident(p)? };       // also `file::name`
    if name == "Vec" && eat(p, Tok::Lt) {
        let elem = ty(p)?;
        close_angle(p)?;
        return Ok(keep_one(p.a, Type::List(elem)));
    }
    if eat(p, Tok::Lt) { return Ok(keep_one(p.a, Type::Of(name, type_args(p)?, pos))); }
    Ok(keep_one(p.a, Type::Named(name, pos)))
}

// `T, U>`, after the `<`
fn type_args(p: *Parser) -> Result<[*Type], Fault> {
    let mut args: [*Type] = none();
    loop {
        add(p.a, &args, type_arg(p)?);
        if !eat(p, Tok::Comma) { break; }
    }
    close_angle(p)?;
    Ok(args)
}

// a type for a parameter: also `()`
fn type_arg(p: *Parser) -> Result<*Type, Fault> {
    if at(p, Tok::LParen) && peek_at(p, 1)[0] == Tok::RParen {
        bump(p);
        bump(p);
        return Ok(keep_one(p.a, Type::Unit));
    }
    ty(p)
}

// what a function returns: `-> T`, `-> !` or nothing
fn ret(p: *Parser) -> Result<Option<*Type>, Fault> {
    if !eat(p, Tok::Arrow) { return Ok(None); }
    Ok(Some(if eat(p, Tok::Bang) { keep_one(p.a, Type::Never) } else { ty(p)? }))
}

// the `>` after a type; the first half of `>>` and `>=` is one too
fn close_angle(p: *Parser) -> Result<(), Fault> {
    let whole = peek(p)[0];
    let rest = match whole {
        Tok::Shr => Tok::Gt,
        Tok::Ge => Tok::Eq,
        _ => return expect(p, Tok::Gt),
    };
    p.toks[p.i].tok = rest;
    p.halved.push(Halved { at: p.i, whole: whole });
    Ok(())
}

// The type after `as`. In `x as T < y` the `<` compares: it only starts a list of types
// if there is one, and no operand after it.
fn cast_ty(p: *Parser) -> Result<*Type, Fault> {
    let start = p.i;
    let mut stars = 0;
    while peek_at(p, stars)[0] == Tok::Star { stars += 1; }
    let Tok::Ident(name) = peek_at(p, stars)[0] else { return ty(p); };
    if name == "Vec" || peek_at(p, stars + 1)[0] != Tok::Lt { return ty(p); }
    p.halved.len = 0;
    let whole = ty(p);
    if let Ok(_) = whole {
        match peek(p) {
            Tok::Ident(_) | Tok::Int(..) | Tok::Float(..) | Tok::LParen => {}
            _ => return whole,
        }
    }
    // go back to the `<`
    while let Some(h) = p.halved.pop() { p.toks[h.at].tok = h.whole; }
    p.i = start + stars + 1;
    let mut t = keep_one(p.a, Type::Named(name, p.toks[start + stars].pos));
    for _ in 0..stars { t = keep_one(p.a, Type::Ptr(t)); }
    Ok(t)
}

// `: T`, if it is there
fn some_ty(p: *Parser) -> Result<Option<*Type>, Fault> {
    if eat(p, Tok::Colon) { Ok(Some(ty(p)?)) } else { Ok(None) }
}
// `= value`, if it is there
fn some_value(p: *Parser) -> Result<Option<*Expr>, Fault> {
    if eat(p, Tok::Eq) { Ok(Some(expr(p, false)?)) } else { Ok(None) }
}

fn type_def(p: *Parser) -> Result<TypeDef, Fault> {
    let pos = here(p);
    bump(p);
    let name = new_name(p)?;
    expect(p, Tok::Eq)?;
    let t = ty(p)?;
    expect(p, Tok::Semi)?;
    Ok(TypeDef { name: name, ty: t, pos: pos })
}

// `use "file.k";`, `use "file.k" as name;`, both also with `from "a.h", "b.h"`, and then with `for linux`
fn use_def(p: *Parser) -> Result<UseDef, Fault> {
    let mut u = UseDef { pos: here(p), .. };
    bump(p);
    u.path = file_name(p)?;
    if eat(p, Tok::As) {
        let pos = here(p);
        let name = new_name(p)?;
        if name == "Vec" || is_builtin(name) { return stop(p, pos, "`{}` is there in every program and cannot be the name of a file", name); }
        u.alias = Some(name);
    }
    if at(p, Tok::Ident("from")) {
        loop {
            bump(p);
            add(p.a, &u.headers, file_name(p)?);
            if !at(p, Tok::Comma) { break; }
        }
    }
    if eat(p, Tok::For) {
        let pos = here(p);
        let name = ident(p)?;
        u.target = target_named(name);
        if u.target == None { return stop(p, pos, "unknown target `{}`: there are `windows` and `linux`", name); }
    }
    expect(p, Tok::Semi)?;
    Ok(u)
}

// as it is written in a `use` and after `--target=`
fn target_named(name: [u8]) -> Option<Target> {
    match name { "windows" => Some(Target::Windows), "linux" => Some(Target::Linux), _ => None }
}

// BUILTIN in src/bind_names.rs
fn is_builtin(name: [u8]) -> bool {
    match name {
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" | "bool" | "void" | "Option" | "Result" | "Format" => true,
        "f32x4" | "f32x8" | "i32x4" | "i32x8" | "m32x4" | "m32x8" => true,
        "print" | "format" | "sqrt" | "abs" | "floor" | "min" | "max" | "clock" | "flush_denormals" | "args" | "alloc" | "free" | "size_of" => true,
        "splat" | "select" | "any" | "all" | "first" | "bits" | "hsum" | "shuffle" => true,
        _ => false,
    }
}

fn file_name(p: *Parser) -> Result<[u8], Fault> {
    let pos = here(p);
    let Tok::Str(s) = peek(p)[0] else { return stop(p, pos, "expected a file name in quotes, found {}", found(p)); };
    bump(p);
    if is_utf8(s) { Ok(s) } else { fail(pos, "a file name must be UTF-8") }
}

fn struct_def(p: *Parser) -> Result<StructDef, Fault> {
    let mut s = StructDef { pos: here(p), .. };
    bump(p);
    s.name = new_name(p)?;
    s.params = type_params(p)?;
    if s.params.len == 0 && eat(p, Tok::Semi) { s.opaque = true; } else { s.fields = field_defs(p)?; }
    Ok(s)
}

// `<T, U>` after the name of what is defined, if it is there
fn type_params(p: *Parser) -> Result<[[u8]], Fault> {
    let mut params: [[u8]] = none();
    if !eat(p, Tok::Lt) { return Ok(params); }
    loop {
        let pos = here(p);
        let name = new_name(p)?;
        if holds(params, name) { return stop(p, pos, "`{}` is there twice", name); }
        add(p.a, &params, name);
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::Gt)?;
    Ok(params)
}

// `{ a: T, b: T }`
fn field_defs(p: *Parser) -> Result<[Field], Fault> {
    let mut s = StructDef { .. };
    expect(p, Tok::LBrace)?;
    while !at(p, Tok::RBrace) {
        let name = ident(p)?;
        expect(p, Tok::Colon)?;
        add(p.a, &s.fields, Field { name: name, ty: ty(p)? });
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RBrace)?;
    Ok(s.fields)
}

// the name of a value without one: 0, 1, ..
fn nth(p: *Parser, n: i64) -> [u8] { format(room, p.a, "{}", n) }

fn enum_def(p: *Parser) -> Result<EnumDef, Fault> {
    let mut e = EnumDef { pos: here(p), .. };
    bump(p);
    e.name = new_name(p)?;
    e.params = type_params(p)?;
    e.tag = some_ty(p)?;
    expect(p, Tok::LBrace)?;
    while !at(p, Tok::RBrace) {
        let mut v = VariantDef { pos: here(p), .. };
        v.name = ident(p)?;
        if at(p, Tok::LBrace) {
            v.fields = field_defs(p)?;
        } else if eat(p, Tok::LParen) {
            while !at(p, Tok::RParen) {
                add(p.a, &v.fields, Field { name: nth(p, v.fields.len), ty: ty(p)? });
                if !eat(p, Tok::Comma) { break; }
            }
            expect(p, Tok::RParen)?;
        }
        v.value = some_value(p)?;
        add(p.a, &e.variants, v);
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RBrace)?;
    Ok(e)
}

fn const_def(p: *Parser) -> Result<ConstDef, Fault> {
    let pos = here(p);
    bump(p);
    let name = new_name(p)?;
    let t = some_ty(p)?;
    expect(p, Tok::Eq)?;
    let value = expr(p, false)?;
    expect(p, Tok::Semi)?;
    Ok(ConstDef { name: name, ty: t, value: value, pos: pos })
}

// `static [mut] name: T;` (zeros) or `static [mut] name: T = constant;`
fn static_def(p: *Parser) -> Result<StaticDef, Fault> {
    let pos = here(p);
    bump(p);
    let mutable = eat(p, Tok::Mut);
    let name = new_name(p)?;
    expect(p, Tok::Colon)?;
    let t = ty(p)?;
    let init = some_value(p)?;
    expect(p, Tok::Semi)?;
    Ok(StaticDef { name: name, mutable: mutable, ty: t, init: init, pos: pos })
}

// `extern ["lib"] fn f(..) -> T;` declares a C function;
// `extern fn f(..) -> T { .. }` defines a koto function with the C calling convention
fn extern_def(p: *Parser) -> Result<Result<FnDef, ExternDef>, Fault> {
    let pos = here(p);
    bump(p);
    let mut lib: Option<[u8]> = None;
    if let Tok::Str(s) = peek(p) {
        bump(p);
        if !is_utf8(s) { return fail(pos, "library name must be UTF-8"); }
        lib = Some(s);
    }
    expect(p, Tok::Fn)?;
    let name = new_name(p)?;
    if at(p, Tok::Lt) { return fail(here(p), "an `extern fn` cannot have types as parameters"); }
    let all = params(p)?;
    let back = ret(p)?;
    if at(p, Tok::LBrace) {
        if lib != None { return fail(pos, "a function with a body cannot name a library (write `extern fn name(..) { .. }`)"); }
        return Ok(Ok(FnDef { c_abi: true, name: name, params: all, ret: back, body: block(p)?, pos: pos, .. }));
    }
    expect(p, Tok::Semi)?;
    Ok(Err(ExternDef { lib: lib, name: name, params: all, ret: back, pos: pos }))
}

fn params(p: *Parser) -> Result<[Param], Fault> {
    let mut f = FnDef { .. };
    expect(p, Tok::LParen)?;
    while !at(p, Tok::RParen) {
        let mutable = eat(p, Tok::Mut);
        let name = new_name(p)?;
        expect(p, Tok::Colon)?;
        add(p.a, &f.params, Param { name: name, mutable: mutable, ty: ty(p)? });
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RParen)?;
    Ok(f.params)
}

fn fn_def(p: *Parser) -> Result<FnDef, Fault> {
    let mut f = FnDef { pos: here(p), .. };
    f.inlined = eat(p, Tok::Inline);
    expect(p, Tok::Fn)?;
    f.name = new_name(p)?;
    f.types = type_params(p)?;
    f.params = params(p)?;
    f.ret = ret(p)?;
    f.body = block(p)?;
    Ok(f)
}

fn node(p: *Parser, kind: ExprKind, pos: Pos) -> *Expr { keep_one(p.a, Expr { kind: kind, pos: pos }) }

fn one_stmt(p: *Parser, s: Stmt) -> [Stmt] { keep(p.a, [s][..]) }

// `{ s }` as an expression
fn only(p: *Parser, s: Stmt, pos: Pos) -> *Expr {
    node(p, ExprKind::Block(Block { stmts: one_stmt(p, s), tail: None }), pos)
}

// after `for`: one range `i in a..b`, or names for the elements of slices and arrays that
// are gone over side by side, with `i in a..` for a number that goes along. `rev` before all of it: the
// last one comes first. (It is a name anywhere else, and also in `for rev in ..`.)
fn at_rev(p: *Parser) -> bool {
    if let Tok::Ident(n) = peek(p)[0] && n == "rev" { match peek_at(p, 1)[0] { Tok::Ident(_) | Tok::Mut => true, _ => false } } else { false }
}
fn for_loop(p: *Parser, pos: Pos) -> Result<Stmt, Fault> {
    let mut items: [ForItem] = none();
    let mut endless = true;
    let rev = at_rev(p);
    if rev { bump(p); }
    loop {
        let start = here(p);
        if items.len > 0 && at_rev(p) { return fail(start, "`rev` turns all of the loop around: write it once, after `for`"); }
        let mutable = eat(p, Tok::Mut);
        let name = new_name(p)?;
        expect(p, Tok::In)?;
        let mut over = expr(p, true)?;
        let number = eat(p, Tok::DotDot);
        if number && mutable { return stop(p, start, "`{}` counts the elements and cannot be `mut`", name); }
        if number && !at(p, Tok::Comma) && !at(p, Tok::LBrace) {
            let end = expr(p, true)?;
            if items.len > 0 || at(p, Tok::Comma) {
                return stop(p, start, "next to other names, a range has no end: `{} in a..` (the elements decide how many there are)", name);
            }
            return Ok(Stmt::For { rev: rev, var: name, start: over, end: end, body: loop_body(p)?, pos: pos });
        }
        for x in items { if x.name == name { return stop(p, start, "`{}` is there twice in this `for`", name); } }
        if !number {
            // written as a slice of all of it, so that a local array is kept in memory
            over = node(p, ExprKind::SliceOf(over, None, None), over.pos);
            endless = false;
        }
        add(p.a, &items, ForItem { name: name, mutable: mutable, over: over, number: number, pos: start });
        if !eat(p, Tok::Comma) { break; }
    }
    if endless { return fail(pos, "this `for` has no end: write `a..b`, or go over a slice or an array as well"); }
    Ok(Stmt::ForEach { rev: rev, items: items, body: loop_body(p)?, pos: pos })
}

// after `match`
fn match_arms(p: *Parser, pos: Pos) -> Result<*Expr, Fault> {
    let on = expr(p, true)?;
    expect(p, Tok::LBrace)?;
    let mut arms: [Arm] = none();
    while !at(p, Tok::RBrace) {
        eat(p, Tok::Pipe);
        let start = here(p);
        let pat = pattern(p, false)?;
        if at(p, Tok::If) { return fail(here(p), "a pattern has no condition: write an `if` in the arm"); }
        expect(p, Tok::FatArrow)?;
        let to = here(p);
        // `{ .. }` ends the arm; anything else needs a `,` before the next one
        if at(p, Tok::LBrace) {
            add(p.a, &arms, Arm { pat: pat, pos: start, body: block_expr(p)? });
            eat(p, Tok::Comma);
            continue;
        }
        let body = match peek(p) {
            Tok::Break => { may_leave(p, "break")?; bump(p); only(p, Stmt::Break(to), to) }
            Tok::Continue => { may_leave(p, "continue")?; bump(p); only(p, Stmt::Continue(to), to) }
            Tok::Return => {
                may_leave(p, "return")?;
                bump(p);
                let v = if at(p, Tok::Comma) || at(p, Tok::RBrace) { None } else { Some(expr(p, false)?) };
                only(p, Stmt::Return(v, to), to)
            }
            _ => {
                let e = expr(p, false)?;
                if let Some(op) = assign_op(p) { only(p, Stmt::Assign { target: e, op: op, value: expr(p, false)?, pos: to }, to) } else { e }
            }
        };
        add(p.a, &arms, Arm { pat: pat, pos: start, body: body });
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RBrace)?;
    Ok(node(p, ExprKind::Match(on, arms), pos))
}

// `inside`: for a value of a variant, where a word is a name for the value
fn pattern(p: *Parser, inside: bool) -> Result<Pattern, Fault> {
    let mut pos = here(p);
    let first = one_pattern(p, inside)?;
    if !at(p, Tok::Pipe) { return Ok(first); }
    let mut any: [OnePattern] = none();
    add(p.a, &any, OnePattern { pat: first, pos: pos });
    while eat(p, Tok::Pipe) {
        pos = here(p);
        add(p.a, &any, OnePattern { pat: one_pattern(p, inside)?, pos: pos });
    }
    Ok(Pattern::Or(any))
}

fn one_pattern(p: *Parser, inside: bool) -> Result<Pattern, Fault> {
    if inside && eat(p, Tok::Mut) { return Ok(Pattern::Name(new_name(p)?, true)); }
    let word = if let Tok::Ident(w) = peek(p) { w } else { "" };
    if word == "_" { bump(p); return Ok(Pattern::Any); }
    let long = peek_at(p, 1)[0] == Tok::ColonColon;
    let mut v = VariantPat { ty: word, .. };
    let mut short = false;
    if !long && let Some(of) = owner(word) { v.ty = of; short = true; }
    if word.len == 0 || !short && !long {
        if inside && word.len > 0 {
            match peek_at(p, 1) {
                Tok::Comma | Tok::Pipe | Tok::RParen | Tok::RBrace => { bump(p); return Ok(Pattern::Name(word, false)); }
                _ => {}
            }
        }
        let from = unary(p, true)?;
        let last = at(p, Tok::DotDotEq);
        if last || at(p, Tok::DotDot) {
            bump(p);
            return Ok(Pattern::Range(from, unary(p, true)?, last));
        }
        return Ok(Pattern::Value(from));
    }
    if !short { bump(p); bump(p); }
    v.name = ident(p)?;
    let end = match peek(p) {
        Tok::LParen => { v.form = Form::Tuple; Tok::RParen }
        Tok::LBrace => { v.form = Form::Named; Tok::RBrace }
        _ => return Ok(Pattern::Variant(keep_one(p.a, v))),
    };
    bump(p);
    while !at(p, end) {
        if eat(p, Tok::DotDot) { v.rest = true; break; }
        let mut f = FieldPattern { pos: here(p), .. };
        if v.form == Form::Tuple {
            f.name = nth(p, v.fields.len);
            f.pat = pattern(p, true)?;
        } else {
            // `mut x`, `x`, or `x: pattern`
            let mutable = eat(p, Tok::Mut);
            f.name = ident(p)?;
            f.pat = if !mutable && eat(p, Tok::Colon) { pattern(p, true)? } else { Pattern::Name(f.name, mutable) };
        }
        add(p.a, &v.fields, f);
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, end)?;
    Ok(Pattern::Variant(keep_one(p.a, v)))
}

// does the pattern of a variant start here? (Otherwise `let` is followed by a new name.)
fn at_variant(p: *Parser) -> bool {
    let Tok::Ident(w) = peek(p)[0] else { return false; };
    owner(w) != None || peek_at(p, 1)[0] == Tok::ColonColon
}

// after `let`: `pattern [: T] = init else { .. };`
fn let_else(p: *Parser, pos: Pos) -> Result<Stmt, Fault> {
    let mut l = LetElse { pat_pos: here(p), pos: pos, .. };
    l.pat = pattern(p, false)?;
    l.ty = some_ty(p)?;
    expect(p, Tok::Eq)?;
    l.init = expr(p, false)?;
    let brace = p.toks[p.i - 1].tok == Tok::RBrace;
    l.els_pos = here(p);
    if !eat(p, Tok::Else) { return fail(l.els_pos, "a `let` with a pattern needs an `else` for all other values: `let Some(x) = .. else { return; };`"); }
    if brace { return fail(l.els_pos, "write what is before this `else` in parentheses: it looks like the `else` of an `if`"); }
    l.els = block(p)?;
    expect(p, Tok::Semi)?;
    Ok(Stmt::LetElse(keep_one(p.a, l)))
}

// One condition of an `if` or a `while`: `pat = on` after a `let`, or only `on`. `start` is where it starts, `at` where
// the pattern does.
struct Cond { on: *Expr, pat: Option<Pattern>, start: Pos, at: Pos }

fn no_let<T>(pos: Pos) -> Result<T, Fault> {
    fail(pos, "a `let` in a condition is only for `if` and `while`, alone or next to others with `&&` between them (no `||`, and no `( )` around it)")
}

// After `if` or `while`: one condition, or some joined by `&&`. Those without a `let` between them are one expression,
// so there is more than one only if there is a `let`.
fn conditions(p: *Parser) -> Result<[Cond], Fault> {
    let mut all: [Cond] = none();
    let mut and = here(p);                      // the `&&` before this one
    loop {
        let start = here(p);
        if eat(p, Tok::Let) {
            let at = here(p);
            let pat = pattern(p, false)?;
            expect(p, Tok::Eq)?;
            add(p.a, &all, Cond { on: binary(p, AND, true)?, pat: Some(pat), start: start, at: at });
        } else {
            let e = binary(p, AND, true)?;
            let joined = all.len > 0 && is_plain(all[all.len - 1]);
            if joined {
                let last = &all[all.len - 1];
                last.on = node(p, ExprKind::Binary(BinOp::And, last.on, e), and);
            } else { add(p.a, &all, Cond { on: e, pat: None, start: start, at: start }); }
        }
        and = here(p);
        if !eat(p, Tok::AndAnd) { break; }
    }
    if at(p, Tok::OrOr) {
        if all.len > 1 || !is_plain(all[0]) { return no_let(here(p)); }
        all[0].on = operators(p, all[0].on, 0, true)?;
    }
    Ok(all)
}
fn is_plain(c: Cond) -> bool { match c.pat { Some(_) => false, None => true } }

// More than one condition, and what follows if all of them are met.
// `a && let P = x && b { then }` is `if a { match x { P => if b { then } else otherwise, _ => otherwise } } else otherwise`
fn chain(p: *Parser, all: [Cond], then: Block, start: Pos) -> *Expr {
    let mut e = node(p, ExprKind::Block(then), start);
    for i in 0..all.len {
        let c = all[all.len - 1 - i];
        let otherwise = node(p, ExprKind::Otherwise, c.start);
        let kind = if let Some(pat) = c.pat {
            let arms = [Arm { pat: pat, pos: c.at, body: e }, Arm { pat: Pattern::Else, pos: c.start, body: otherwise }];
            ExprKind::Match(c.on, keep(p.a, arms[..]))
        } else {
            let inner = match e.kind { ExprKind::Block(b) => b, _ => Block { tail: Some(e), .. } };
            ExprKind::If { cond: c.on, then: inner, els: Some(otherwise) }
        };
        e = node(p, kind, c.start);
    }
    e
}

// after `if`
fn if_expr(p: *Parser, pos: Pos, ns: bool) -> Result<*Expr, Fault> {
    let all = conditions(p)?;
    if all.len > 1 {
        let start = here(p);
        let inner = chain(p, all, block(p)?, start);
        return Ok(node(p, ExprKind::Chain(inner, else_part(p, ns)?), pos));
    }
    if let Some(pat) = all[0].pat { return if_let(p, all[0], pat, pos, ns); }
    let then = block(p)?;
    Ok(node(p, ExprKind::If { cond: all[0].on, then: then, els: else_part(p, ns)? }, pos))
}

// after `while`
fn while_loop(p: *Parser, pos: Pos) -> Result<Stmt, Fault> {
    let all = conditions(p)?;
    if all.len > 1 {
        // `loop { if .. && .. { a } else { break } }`
        let start = here(p);
        let inner = chain(p, all, loop_body(p)?, start);
        let round = node(p, ExprKind::Chain(inner, Some(only(p, Stmt::Break(pos), pos))), pos);
        return Ok(Stmt::Loop { body: Block { stmts: one_stmt(p, Stmt::Expr(round)), tail: None } });
    }
    if let Some(pat) = all[0].pat { return while_let(p, all[0], pat, pos); }
    Ok(Stmt::While { cond: all[0].on, body: loop_body(p)? })
}

// `if let pattern = value { a } else { b }` is `match value { pattern => a, _ => b }`
fn if_let(p: *Parser, c: Cond, pat: Pattern, pos: Pos, ns: bool) -> Result<*Expr, Fault> {
    let then = block_expr(p)?;
    let after = here(p);
    let els = if let Some(e) = else_part(p, ns)? { e } else { node(p, ExprKind::Block(Block { .. }), after) };
    let arms = [Arm { pat: pat, pos: c.at, body: then }, Arm { pat: Pattern::Else, pos: els.pos, body: els }];
    Ok(node(p, ExprKind::Match(c.on, keep(p.a, arms[..])), pos))
}

// `while let pattern = value { a }` is `loop { match value { pattern => a, _ => break } }`
fn while_let(p: *Parser, c: Cond, pat: Pattern, pos: Pos) -> Result<Stmt, Fault> {
    let start = here(p);
    let body = node(p, ExprKind::Block(loop_body(p)?), start);
    let arms = [Arm { pat: pat, pos: c.at, body: body }, Arm { pat: Pattern::Else, pos: pos, body: only(p, Stmt::Break(pos), pos) }];
    let round = node(p, ExprKind::Match(c.on, keep(p.a, arms[..])), pos);
    Ok(Stmt::Loop { body: Block { stmts: one_stmt(p, Stmt::Expr(round)), tail: None } })
}

// the `else` of an `if`, if there is one
fn else_part(p: *Parser, ns: bool) -> Result<Option<*Expr>, Fault> {
    if !eat(p, Tok::Else) { return Ok(None); }
    Ok(Some(if at(p, Tok::If) { primary(p, ns)? } else { block_expr(p)? }))
}

// `=` (None), `+=`, ..
fn assign_op(p: *Parser) -> Option<Option<BinOp>> {
    let op = match peek(p) {
        Tok::Eq => None,
        Tok::PlusEq => Some(BinOp::Add),
        Tok::MinusEq => Some(BinOp::Sub),
        Tok::StarEq => Some(BinOp::Mul),
        Tok::SlashEq => Some(BinOp::Div),
        _ => return None,
    };
    bump(p);
    Some(op)
}

fn block_expr(p: *Parser) -> Result<*Expr, Fault> {
    let pos = here(p);
    Ok(node(p, ExprKind::Block(block(p)?), pos))
}

fn block(p: *Parser) -> Result<Block, Fault> {
    expect(p, Tok::LBrace)?;
    let mut b = Block { .. };
    let mut last_defer: Option<Pos> = None;     // the last statement, if it is one
    loop {
        let pos = here(p);
        if at(p, Tok::RBrace) { break; }
        last_defer = if at(p, Tok::Defer) { Some(pos) } else { None };
        if let Some(s) = stmt(p, &b.tail)? { add(p.a, &b.stmts, s); } else { break; }
    }
    if let Some(pos) = last_defer {
        return fail(pos, "nothing follows this `defer` in its block, so it would run right here: a `defer` waits for the end of the `{ }` that it is in");
    }
    expect(p, Tok::RBrace)?;
    Ok(b)
}

// One statement; None if it was the value of the block, which goes to `tail`.
fn stmt(p: *Parser, tail: *Option<*Expr>) -> Result<Option<Stmt>, Fault> {
    let pos = here(p);
    match peek(p) {
        Tok::Let => {
            bump(p);
            let mutable = eat(p, Tok::Mut);
            if !mutable && at_variant(p) { return Ok(Some(let_else(p, pos)?)); }
            let name = new_name(p)?;
            let t = some_ty(p)?;
            expect(p, Tok::Eq)?;
            let init = expr(p, false)?;
            expect(p, Tok::Semi)?;
            return Ok(Some(Stmt::Let { name: name, mutable: mutable, ty: t, init: init, pos: pos }));
        }
        Tok::While => { bump(p); return Ok(Some(while_loop(p, pos)?)); }
        Tok::Loop => { bump(p); return Ok(Some(Stmt::Loop { body: loop_body(p)? })); }
        Tok::For => { bump(p); return Ok(Some(for_loop(p, pos)?)); }
        Tok::Break => { may_leave(p, "break")?; bump(p); expect(p, Tok::Semi)?; return Ok(Some(Stmt::Break(pos))); }
        Tok::Continue => { may_leave(p, "continue")?; bump(p); expect(p, Tok::Semi)?; return Ok(Some(Stmt::Continue(pos))); }
        Tok::Return => {
            may_leave(p, "return")?;
            bump(p);
            let v = if at(p, Tok::Semi) { None } else { Some(expr(p, false)?) };
            expect(p, Tok::Semi)?;
            return Ok(Some(Stmt::Return(v, pos)));
        }
        Tok::Defer => { bump(p); return Ok(Some(defer_stmt(p, pos)?)); }
        _ => {}
    }
    let mut e = null as *Expr;
    if at(p, Tok::If) || at(p, Tok::Match) || at(p, Tok::LBrace) {
        // like Rust: the statement ends after the `}`, and `-x` or `&x` is the next one
        e = primary(p, false)?;
        match peek(p) {
            Tok::Dot | Tok::Question => e = operators(p, postfix(p, e)?, 0, false)?,
            Tok::Minus | Tok::Amp | Tok::LBracket => return Ok(Some(Stmt::Ended(e))),
            _ => if at(p, Tok::As) || binop_info(peek(p)) != None {
                return fail(here(p), "a statement that starts with `if`, `match` or `{` ends after its `}`: write `( )` around it to go on with its value");
            },
        }
    } else {
        e = expr(p, false)?;
    }
    if let Some(op) = assign_op(p) {
        let value = expr(p, false)?;
        expect(p, Tok::Semi)?;
        return Ok(Some(Stmt::Assign { target: e, op: op, value: value, pos: pos }));
    }
    if eat(p, Tok::Semi) { return Ok(Some(Stmt::Expr(e))); }
    if at(p, Tok::RBrace) { tail[0] = Some(e); return Ok(None); }
    if has_block(e) { return Ok(Some(Stmt::Expr(e))); }
    stop(p, here(p), "expected `;`, found {}", found(p))
}

fn has_block(e: *Expr) -> bool {
    match e.kind { ExprKind::If { .. } | ExprKind::Chain(..) | ExprKind::Match(..) | ExprKind::Block(_) => true, _ => false }
}

fn loop_body(p: *Parser) -> Result<Block, Fault> {
    let outer = p.deferred;
    if let Some(n) = outer { p.deferred = Some(n + 1); }
    let body = block(p);
    p.deferred = outer;
    body
}

// A `defer` runs while its block is being left, so it cannot go somewhere else.
fn may_leave(p: *Parser, word: [u8]) -> Result<(), Fault> {
    if let Some(loops) = p.deferred && (loops == 0 || word == "return" || word == "?") {
        return stop(p, here(p), "`{}` cannot leave a `defer`: it runs when its block is already being left", word);
    }
    Ok(())
}

// after `defer`: one expression or assignment, or a block
fn defer_stmt(p: *Parser, pos: Pos) -> Result<Stmt, Fault> {
    let outer = p.deferred;
    p.deferred = Some(0);
    match peek(p) {
        Tok::Return => may_leave(p, "return")?,
        Tok::Break => may_leave(p, "break")?,
        Tok::Continue => may_leave(p, "continue")?,
        _ => {}
    }
    let mut body = Block { .. };
    if at(p, Tok::LBrace) {
        body = block(p)?;
        eat(p, Tok::Semi);
    } else {
        let start = here(p);
        let e = expr(p, false)?;
        let mut ended = false;                  // `if` and `match` need no `;`
        let s = if let Some(op) = assign_op(p) {
            Stmt::Assign { target: e, op: op, value: expr(p, false)?, pos: start }
        } else {
            ended = match e.kind { ExprKind::If { .. } | ExprKind::Chain(..) | ExprKind::Match(..) => true, _ => false };
            Stmt::Expr(e)
        };
        if !eat(p, Tok::Semi) && !ended { expect(p, Tok::Semi)?; }
        body.stmts = one_stmt(p, s);
    }
    p.deferred = outer;
    Ok(Stmt::Defer(keep_one(p.a, body), pos))
}

// `no_struct`: disallow `Name { .. }` literals (conditions of if/while/for), like Rust.
fn expr(p: *Parser, no_struct: bool) -> Result<*Expr, Fault> { binary(p, 0, no_struct) }

struct OpInfo { op: BinOp, prec: i32 }
const AND: i32 = 2;              // how tightly `&&` binds
fn info(op: BinOp, prec: i32) -> Option<OpInfo> { Some(OpInfo { op: op, prec: prec }) }

fn binop_info(t: *Tok) -> Option<OpInfo> {
    match t {
        Tok::OrOr => info(BinOp::Or, 1),
        Tok::AndAnd => info(BinOp::And, AND),
        Tok::EqEq => info(BinOp::Eq, 3),
        Tok::Ne => info(BinOp::Ne, 3),
        Tok::Lt => info(BinOp::Lt, 3),
        Tok::Le => info(BinOp::Le, 3),
        Tok::Gt => info(BinOp::Gt, 3),
        Tok::Ge => info(BinOp::Ge, 3),
        Tok::Pipe => info(BinOp::BitOr, 4),
        Tok::Caret => info(BinOp::BitXor, 5),
        Tok::Amp => info(BinOp::BitAnd, 6),
        Tok::Shl => info(BinOp::Shl, 7),
        Tok::Shr => info(BinOp::Shr, 7),
        Tok::Plus => info(BinOp::Add, 8),
        Tok::Minus => info(BinOp::Sub, 8),
        Tok::Star => info(BinOp::Mul, 9),
        Tok::Slash => info(BinOp::Div, 9),
        Tok::Percent => info(BinOp::Rem, 9),
        _ => None,
    }
}

// precedence climbing; all binary operators are left-associative
fn binary(p: *Parser, min_prec: i32, ns: bool) -> Result<*Expr, Fault> { operators(p, unary(p, ns)?, min_prec, ns) }

// `e`, and the `as` and binary operators after it
fn operators(p: *Parser, e: *Expr, min_prec: i32, ns: bool) -> Result<*Expr, Fault> {
    let mut left = e;
    while at(p, Tok::As) {
        let pos = here(p);
        bump(p);
        left = node(p, ExprKind::Cast(left, cast_ty(p)?), pos);
    }
    while let Some(o) = binop_info(peek(p)) {
        if o.prec <= min_prec { break; }
        let pos = here(p);
        bump(p);
        left = node(p, ExprKind::Binary(o.op, left, binary(p, o.prec, ns)?), pos);
    }
    Ok(left)
}

fn unary(p: *Parser, ns: bool) -> Result<*Expr, Fault> {
    let pos = here(p);
    match peek(p) {
        Tok::Amp => { bump(p); Ok(node(p, ExprKind::AddrOf(unary(p, ns)?), pos)) }
        Tok::Minus => { bump(p); Ok(node(p, ExprKind::Unary(UnOp::Neg, unary(p, ns)?), pos)) }
        Tok::Bang => { bump(p); Ok(node(p, ExprKind::Unary(UnOp::Not, unary(p, ns)?), pos)) }
        _ => postfix(p, primary(p, ns)?),
    }
}

fn postfix(p: *Parser, start: *Expr) -> Result<*Expr, Fault> {
    let mut e = start;
    loop {
        let pos = here(p);
        match peek(p) {
            Tok::Dot => { bump(p); e = node(p, ExprKind::Field(e, ident(p)?), pos); }
            Tok::LBracket => {
                bump(p);
                let from = if at(p, Tok::DotDot) { None } else { Some(expr(p, false)?) };
                let kind = if eat(p, Tok::DotDot) {
                    ExprKind::SliceOf(e, from, if at(p, Tok::RBracket) { None } else { Some(expr(p, false)?) })
                } else {
                    let Some(k) = from else { return Ok(e); };          // (it is there: no `..`)
                    ExprKind::Index(e, k)
                };
                expect(p, Tok::RBracket)?;
                e = node(p, kind, pos);
            }
            Tok::Question => { may_leave(p, "?")?; bump(p); e = node(p, ExprKind::Try(e), pos); }
            // `obj.v.Method(..)`, `table[i](..)`, `get()(..)`; not after `if {}` / `{}`,
            // where `(` starts the next statement
            Tok::LParen => {
                if has_block(e) { return Ok(e); }
                bump(p);
                let args = call_args(p)?;
                e = node(p, match e.kind {
                    ExprKind::Var(name) => ExprKind::Call { name: name, args: args, .. },       // `(f)(..)`
                    _ => ExprKind::CallPtr(e, args),
                }, pos);
            }
            _ => return Ok(e),
        }
    }
}

// call arguments, after the `(`
fn call_args(p: *Parser) -> Result<[*Expr], Fault> {
    let mut args: [*Expr] = none();
    while !at(p, Tok::RParen) {
        add(p.a, &args, expr(p, false)?);
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RParen)?;
    Ok(args)
}

// does `{ field: value }` start here?
fn at_fields(p: *Parser) -> bool {
    if !at(p, Tok::LBrace) { return false; }
    match peek_at(p, 1) {
        Tok::RBrace | Tok::DotDot => true,
        Tok::Ident(_) => peek_at(p, 2)[0] == Tok::Colon,
        _ => false,
    }
}

// `{ a: x, b: y, .. }`; rest: there is a `..`
struct Fields { all: [FieldValue], rest: bool }
fn fields(p: *Parser) -> Result<Fields, Fault> {
    let mut f = Fields { .. };
    expect(p, Tok::LBrace)?;
    while !at(p, Tok::RBrace) {
        // `..` last: every field not written is zero
        if eat(p, Tok::DotDot) { f.rest = true; break; }
        let name = ident(p)?;
        expect(p, Tok::Colon)?;
        add(p.a, &f.all, FieldValue { name: name, value: expr(p, false)? });
        if !eat(p, Tok::Comma) { break; }
    }
    expect(p, Tok::RBrace)?;
    Ok(f)
}

// after `ty::name`
fn variant(p: *Parser, of: [u8], list: Option<*Type>, name: [u8], pos: Pos, ns: bool) -> Result<*Expr, Fault> {
    let mut v = VariantLit { ty: of, list: list, name: name, .. };
    if eat(p, Tok::LParen) {
        v.form = Form::Tuple;
        for x in call_args(p)? { add(p.a, &v.fields, FieldValue { name: nth(p, v.fields.len), value: x }); }
    } else if !ns && at_fields(p) {
        let f = fields(p)?;
        v.form = Form::Named;
        v.fields = f.all;
        v.rest = f.rest;
    }
    Ok(node(p, ExprKind::Variant(keep_one(p.a, v)), pos))
}

// after `[`: [a, b, c] or [x; N]
fn array(p: *Parser, pos: Pos) -> Result<*Expr, Fault> {
    let first = expr(p, false)?;
    if eat(p, Tok::Semi) {
        let n = expr(p, false)?;
        expect(p, Tok::RBracket)?;
        return Ok(node(p, ExprKind::ArrayRepeat(first, n), pos));
    }
    let mut elems: [*Expr] = none();
    add(p.a, &elems, first);
    while eat(p, Tok::Comma) {
        if at(p, Tok::RBracket) { break; }
        add(p.a, &elems, expr(p, false)?);
    }
    expect(p, Tok::RBracket)?;
    Ok(node(p, ExprKind::ArrayLit(elems), pos))
}

// what a name starts, after it
fn named(p: *Parser, name: [u8], pos: Pos, ns: bool) -> Result<*Expr, Fault> {
    let path = at(p, Tok::ColonColon);
    if path && let Tok::Ident(_) = peek_at(p, 1) {
        bump(p);
        return variant(p, name, None, ident(p)?, pos, ns);
    }
    // `Vec<T>::new()`: here, too, `Vec<` starts a type
    if name == "Vec" && eat(p, Tok::Lt) {
        let elem = ty(p)?;
        close_angle(p)?;
        expect(p, Tok::ColonColon)?;
        return variant(p, "Vec<T>", Some(keep_one(p.a, Type::List(elem))), ident(p)?, pos, true);
    }
    if let Some(of) = owner(name) {
        if path { return stop(p, pos, "`{}` takes no type here: give the variable one, `let x: {}<..> = ..`", name, of); }
        return variant(p, of, None, name, pos, true);
    }
    // call: name(...) or name::<T, U>(...)
    let mut types: [*Type] = none();
    if path && peek_at(p, 1)[0] == Tok::Lt {
        bump(p);
        bump(p);
        types = type_args(p)?;
        if !at(p, Tok::LParen) { return fail(here(p), "expected `(` after type argument"); }
    }
    if eat(p, Tok::LParen) { return Ok(node(p, ExprKind::Call { name: name, type_args: types, args: call_args(p)? }, pos)); }
    if !ns && at_fields(p) {
        let f = fields(p)?;
        return Ok(node(p, ExprKind::StructLit { name: name, fields: f.all, rest: f.rest }, pos));
    }
    Ok(node(p, ExprKind::Var(name), pos))
}

fn primary(p: *Parser, ns: bool) -> Result<*Expr, Fault> {
    let pos = here(p);
    let t = peek(p);
    if t[0] == Tok::LBrace { return block_expr(p); }
    bump(p);
    let kind = match t {
        Tok::Int(v, num, digits) => ExprKind::Int(v, num, digits),
        Tok::Float(v, num) => ExprKind::Float(v, num),
        Tok::Str(s) => ExprKind::Str(s),
        Tok::True => ExprKind::Bool(true),
        Tok::False => ExprKind::Bool(false),
        Tok::Null => ExprKind::Null,
        Tok::LParen => {
            // `()`: no value, as an empty block
            if eat(p, Tok::RParen) { return Ok(node(p, ExprKind::Block(Block { .. }), pos)); }
            let e = expr(p, false)?;
            expect(p, Tok::RParen)?;
            return Ok(e);
        }
        Tok::LBracket => return array(p, pos),
        Tok::If => return if_expr(p, pos, ns),
        Tok::Match => return match_arms(p, pos),
        Tok::Ident(name) => return named(p, name, pos, ns),
        Tok::Let => return no_let(pos),
        _ => return stop(p, pos, "expected expression, found {}", shown_tok(p.a, t[0])),
    };
    Ok(node(p, kind, pos))
}
