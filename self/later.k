// The type of a number that is written without one, from how the variable is used later, in koto: src/codegen/later.rs,
// with the same names and order. The rules are told there. For body.k.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "check.k";
use "body.k";
use "calls.k";
use "../examples/arena.k";

// a number whose type is open: the variable, and which number in its type
struct Number { of: i64, k: i64 }

// Which numbers in a type are open. It has the form of the type, where pointers, arrays and slices have that of what
// is in them.
enum Open {
    Firm,                   // none
    Free,                   // only literals: it takes any type that is needed
    Number(Number),
    Args([Open]),           // of a struct or an enum with types as parameters: for each of these
}

struct Seen { ty: *Ty, open: Open }
struct Given { n: Number, ty: *Ty, pos: Pos }          // the type of a number, and where it is needed
struct Later {
    count: i64,             // the variables without a type, so far in this round
    seen: [Seen],           // for each of them: its type in the last round that got there
    given: [Given],         // what earlier rounds found
    found: [Given],         // what this round found
    clash: Option<Given>,   // the last place that needs another type than the one given
}
// a variable without a type: its number, and the type that it is known to get, or null
struct Opened { k: i64, known: *Ty }

fn is_firm(x: Open) -> bool { match x { Open::Firm => true, _ => false } }
fn same_number(x: Number, y: Number) -> bool { x.of == y.of && x.k == y.k }
fn given_for(all: [Given], n: Number) -> *Given { for mut x in all { if same_number(x.n, n) { return &x; } } null }

fn same_open(x: Open, y: Open) -> bool {
    match x {
        Open::Firm => is_firm(y),
        Open::Free => match y { Open::Free => true, _ => false },
        Open::Number(n) => match y { Open::Number(m) => same_number(n, m), _ => false },
        Open::Args(all) => {
            let Open::Args(others) = y else { return false; };
            if all.len != others.len { return false; }
            for a in all, b in others { if !same_open(a, b) { return false; } }
            true
        }
    }
}

// of two values that have the same type
fn both(a: *Arena, x: Open, y: Open) -> Open {
    if let Open::Free = x { return y; }
    if let Open::Free = y { return x; }
    match x {
        Open::Number(_) => if let Open::Number(_) = y { x } else { Open::Firm },
        Open::Args(all) => {
            let Open::Args(others) = y else { return Open::Firm; };
            if all.len != others.len { return Open::Firm; }
            let out = room::<Open>(a, all.len);
            for mut to in out, p in all, q in others { to = both(a, p, q); }
            Open::Args(out)
        }
        _ => Open::Firm,
    }
}

// where the type that is needed does not reach the literals
fn part(x: Open) -> Open { if let Open::Free = x { Open::Firm } else { x } }

// the numbers in it, in order
fn numbers_in(a: *Arena, x: Open, out: *[Number]) {
    match x {
        Open::Firm | Open::Free => {}
        Open::Number(n) => add(a, out, n),
        Open::Args(all) => { for y in all { numbers_in(a, y, out); } }
    }
}
fn has_number_of(x: Open, k: i64) -> bool {
    match x {
        Open::Firm | Open::Free => false,
        Open::Number(n) => n.of == k,
        Open::Args(all) => { for y in all { if has_number_of(y, k) { return true; } } false }
    }
}

fn index_of(all: [[u8]], name: [u8]) -> i64 { for x in all, i in 0.. { if x == name { return i; } } -1 }

// `t` is the type of a value in a definition with these parameters, and `x` that of the one that was given for it:
// what is open in the parameters?
fn learn_open(a: *Arena, x: Open, t: *Type, params: [[u8]], out: [Open]) {
    match t {
        Type::Named(n, _) => { let i = index_of(params, n); if i >= 0 { out[i] = both(a, out[i], x); } }
        Type::Ptr(e) | Type::Slice(e) | Type::List(e) | Type::Array(e, _) => learn_open(a, x, e, params, out),
        Type::Of(_, list, _) => {
            for e in list, i in 0.. {
                match x {
                    Open::Args(all) => learn_open(a, if i < all.len { all[i] } else { Open::Firm }, e, params, out),
                    Open::Free => {}
                    _ => learn_open(a, Open::Firm, e, params, out),
                }
            }
        }
        Type::Fn(ps, r) => {
            for e in ps { learn_open(a, Open::Firm, e, params, out); }
            if let Some(e) = r { learn_open(a, Open::Firm, e, params, out); }
        }
        Type::Never | Type::Unit => {}
    }
}

// what is open in a part of the type `t` of a definition, where `all` is that for its parameters
fn open_part(a: *Arena, t: *Type, params: [[u8]], all: [Open]) -> Open {
    match t {
        Type::Named(n, _) => { let i = index_of(params, n); if i >= 0 { all[i] } else { Open::Firm } }
        Type::Ptr(e) | Type::Slice(e) | Type::List(e) | Type::Array(e, _) => open_part(a, e, params, all),
        Type::Of(_, list, _) => {
            let out = room::<Open>(a, list.len);
            for mut to in out, e in list { to = open_part(a, e, params, all); }
            Open::Args(out)
        }
        Type::Fn(..) | Type::Never | Type::Unit => Open::Firm,
    }
}

// a name in a pattern
struct OpenName { name: [u8], ty: *Ty, open: Open }

// The next round, with what this one found.
fn again(c: *Check) {
    let l = &c.later;
    for x in l.found { add(c.a, &l.given, x); }
    l.found = none();
    l.count = 0;
    l.clash = None;
}

// for an error in the last round: where a type in it comes from
fn explain(c: *Check, e: *Fault) {
    if let Some(x) = c.later.clash {
        if x.pos.file == e.pos.file && x.pos.line == e.pos.line { e.why = format(room, c.a, "{}{}", e.why, reason(c, x.n, e.pos)); }
    }
}
fn reason(c: *Check, n: Number, from: Pos) -> [u8] {
    let g = given_for(c.later.given, n);
    format(room, c.a, " (the number has the type `{}` because of its use {})", show(c, g.ty), place_of(c, g.pos, from))
}

fn is_number(x: *Ty) -> bool { is_int(x) || is_float(x) }

// Is `want` the type `have` with other numbers in it?
fn numbers_differ(have: *Ty, want: *Ty) -> bool { have != want && alike(have, want) }
fn alike(have: *Ty, want: *Ty) -> bool {
    if have == want || is_int(have) && is_int(want) || is_float(have) && is_float(want) { return true; }
    match have.kind {
        Kind::Ptr(h) => if let Kind::Ptr(w) = want.kind { return alike(h, w); },
        Kind::Slice(h) => if let Kind::Slice(w) = want.kind { return alike(h, w); },
        Kind::List(h) => if let Kind::List(w) = want.kind { return alike(h, w); },
        Kind::Array(h, n) => if let Kind::Array(w, m) = want.kind { return n == m && alike(h, w); },
        _ => {}
    }
    let hs = of_ty(have);
    let ws = of_ty(want);
    if hs.g == null || hs.g != ws.g { return false; }
    for h in hs.list, w in ws.list { if !alike(h, w) { return false; } }
    true
}

// The numbers in `have` that are other ones in `want`, of which `numbers_differ` holds. false: one of them is not open.
fn differences(a: *Arena, have: *Ty, want: *Ty, open: Open, out: *[Given]) -> bool {
    if have == want { return true; }
    match have.kind {
        Kind::Ptr(h) => if let Kind::Ptr(w) = want.kind { return differences(a, h, w, open, out); },
        Kind::Slice(h) => if let Kind::Slice(w) = want.kind { return differences(a, h, w, open, out); },
        Kind::List(h) => if let Kind::List(w) = want.kind { return differences(a, h, w, open, out); },
        Kind::Array(h, _) => if let Kind::Array(w, _) = want.kind { return differences(a, h, w, open, out); },
        _ => {}
    }
    match open {
        Open::Number(n) => {
            if !is_number(want) { return false; }
            add(a, out, Given { n: n, ty: want, .. });
            true
        }
        Open::Args(all) => {
            let hs = of_ty(have);
            let ws = of_ty(want);
            if hs.g == null || ws.g == null { return false; }
            for i in 0..min(all.len, min(hs.list.len, ws.list.len)) { if !differences(a, hs.list[i], ws.list[i], all[i], out) { return false; } }
            true
        }
        _ => false,
    }
}

// `x` with the types that its open numbers were given
fn with_given(c: *Check, x: *Ty, open: Open) -> *Ty {
    if is_firm(open) { return x; }
    if let Open::Free = open { return x; }
    match x.kind {
        Kind::Ptr(e) => return ptr_to(c.t, with_given(c, e, open)),
        Kind::Slice(e) => return slice_of_ty(c.t, with_given(c, e, open)),
        Kind::List(e) => return list_of(c.t, with_given(c, e, open)),
        Kind::Array(e, n) => return array_of(c.t, with_given(c, e, open), n),
        _ => {}
    }
    match open {
        Open::Number(n) => { let g = given_for(c.later.given, n); if g != null { g.ty } else { x } }
        Open::Args(all) => {
            let of = of_ty(x);
            if of.g == null { return x; }
            let list = room::<*Ty>(c.a, min(of.list.len, all.len));
            for mut to in list, i in 0.. { to = with_given(c, of.list[i], all[i]); }
            match instance(c.t, of.g, list, Pos { line: 1, col: 1, file: 0 }) { Ok(y) => y, Err(_) => x }
        }
        _ => x,
    }
}

// the value of a block that has no names of its own
fn only_tail(b: Block) -> Option<*Expr> { if b.stmts.len == 0 { b.tail } else { None } }

// A new variable without a type comes now: its number, for `opened`, and the type that it is known to get.
fn open_number(c: *Check) -> Opened {
    let l = &c.later;
    let k = l.count;
    l.count += 1;
    if k >= l.seen.len || l.given.len == 0 { return Opened { k: k, known: null }; }
    let s = l.seen[k];
    let mut all: [Number] = none();
    numbers_in(c.a, s.open, &all);
    // (what comes from other variables has its type without this)
    for n in all { if n.of == k && given_for(l.given, n) != null { return Opened { k: k, known: with_given(c, s.ty, s.open) }; } }
    Opened { k: k, known: null }
}

// The variable has the type `ty`, which is that of all `values`: what is open in it?
fn opened(c: *Check, k: i64, values: [*Expr], ty: *Ty) -> Open {
    let mut open = open_in(c, values, none());
    let mut n = 0;
    name_numbers(c, k, &n, ty, &open);
    let l = &c.later;
    while l.seen.len <= k { add(c.a, &l.seen, Seen { ty: c.t.unit, open: Open::Firm }); }
    l.seen[k] = if has_number_of(open, k) { Seen { ty: ty, open: open } } else { Seen { ty: c.t.unit, open: Open::Firm } };
    open
}

// the numbers that come only from literals get names
fn name_numbers(c: *Check, k: i64, n: *i64, ty: *Ty, open: *Open) {
    match open[0] { Open::Firm | Open::Number(_) => return, _ => {} }
    match ty.kind {
        Kind::Ptr(e) | Kind::Slice(e) | Kind::List(e) | Kind::Array(e, _) => { name_numbers(c, k, n, e, open); return; }
        _ => {}
    }
    if let Open::Free = open[0] {
        if is_number(ty) {
            let number = Number { of: k, k: n[0] };
            n[0] += 1;
            // (a character is a `u8`)
            open[0] = if ty == c.t.i64 || ty == c.t.f64 || given_for(c.later.given, number) != null { Open::Number(number) } else { Open::Firm };
            return;
        }
    }
    let of = of_ty(ty);
    if of.g == null { open[0] = Open::Firm; return; }
    let mut all = room::<Open>(c.a, of.list.len);
    if let Open::Args(old) = open[0] { all = keep(c.a, old); } else { for mut x in all { x = Open::Free; } }
    for i in 0..min(of.list.len, all.len) { name_numbers(c, k, n, of.list[i], &all[i]); }
    open[0] = Open::Args(all);
}

fn ends_with(s: [u8], end: [u8]) -> bool { s.len >= end.len && s[s.len - end.len..] == end }

// an error in the first value of variable `o`, whose type may be known from a later use
fn first_value_error<T>(c: *Check, e: Fault, o: Opened) -> Result<T, Fault> {
    if o.known == null { return Err(e); }
    let mut all: [Number] = none();
    numbers_in(c.a, c.later.seen[o.k].open, &all);
    let mut first: *Given = null;
    let mut about: *Given = null;       // the one that the error is about
    for n in all {
        let g = given_for(c.later.given, n);
        if g == null { continue; }
        if first == null { first = g; }
        if about == null && ends_with(e.why, show(c, g.ty)) { about = g; }
    }
    if about == null { about = first; }
    if about == null { return Err(e); }
    halt(c, e.pos, "{}{}", e.why, reason(c, about.n, e.pos))
}

fn open_named(names: [OpenName], n: [u8]) -> *OpenName {
    let mut found: *OpenName = null;
    for mut x in names { if x.name == n { found = &x; } }
    found
}

// What is open in the type of `e`? (A number that has got its type in an earlier round counts as well: see `need`.)
fn open_with(c: *Check, e: *Expr, names: [OpenName]) -> Open {
    let a = c.a;
    match e.kind {
        ExprKind::Var(n) => {
            let x = open_named(names, n);
            if x != null { return x.open; }
            if !is_untyped(c, n) { let l = lookup(c, n); return if l != null { l.open } else { Open::Firm }; }
        }
        ExprKind::AddrOf(x) | ExprKind::Index(x, _) | ExprKind::SliceOf(x, _, _) => return part(open_with(c, x, names)),
        ExprKind::Field(x, f) => {
            let open = part(open_with(c, x, names));
            return if is_firm(open) { open } else { open_field(c, x, f, open, names) };
        }
        // the value of `Some` or `Ok`
        ExprKind::Try(x) => return match open_with(c, x, names) { Open::Args(all) => part(all[0]), _ => Open::Firm },
        ExprKind::Match(on, arms) => if !flexible(c, e) {
            let open = part(open_with(c, on, names));
            let mut ty = c.t.unit;
            if !is_firm(open) { let x = type_with(c, on, names); if x != null { ty = x; } }
            let mut all = Open::Free;
            for mut arm in arms {
                if is_firm(all) { return all; }
                let mut inner: [OpenName] = none();
                for x in names { add(a, &inner, x); }
                open_names(c, &arm.pat, ty, open, &inner);
                all = both(a, all, open_with(c, arm.body, inner));
            }
            return all;
        },
        ExprKind::Block(b) => {
            // leaves, so it has no value
            if b.tail == None && b.stmts.len > 0 { match b.stmts[b.stmts.len - 1] { Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_) => return Open::Free, _ => {} } }
            if let Some(x) = only_tail(b) { return open_with(c, x, names); }
        }
        ExprKind::Unary(_, x) | ExprKind::ArrayRepeat(x, _) => return open_with(c, x, names),
        ExprKind::ArrayLit(all) => return open_in(c, all, names),
        ExprKind::Binary(op, l, r) => return if gives_bool(op) { Open::Firm } else { open_in(c, [l, r][..], names) },
        ExprKind::If { then, els, .. } => {
            if let Some(x) = els { if let Some(y) = only_tail(then) { return open_in(c, [y, x][..], names); } }
        }
        ExprKind::Chain(x, els) => if let Some(y) = els { return open_in(c, [x, y][..], names); },
        ExprKind::Call { name, args, .. } => if is_builtin(c, name) {
            match name {
                "sqrt" | "abs" | "floor" => if args.len == 1 { return open_with(c, args[0], names); },
                "min" | "max" => if args.len == 2 { return open_in(c, args, names); },
                _ => {}
            }
        },
        ExprKind::StructLit { name, fields, .. } => return match struct_named(c.t, name, null) {
            Which::Open(g, _) => open_args(c, g, 0, fields, names),
            _ => Open::Firm,
        },
        ExprKind::Variant(x) => return match variant_named(c.t, x.ty, x.name, null, e.pos) {
            Ok(Which::Open(g, k)) => open_args(c, g, k, x.fields, names),
            _ => Open::Firm,
        },
        _ => {}
    }
    if flexible(c, e) { Open::Free } else { Open::Firm }
}

// of several that have one type
fn open_in(c: *Check, all: [*Expr], names: [OpenName]) -> Open {
    let mut open = Open::Free;
    for x in all { if is_firm(open) { return open; } open = both(c.a, open, open_with(c, x, names)); }
    open
}

// of `Struct { .. }` or `Enum::Variant(..)`, number k of `g`
fn open_args(c: *Check, g: *Generic, k: i64, given: [FieldValue], names: [OpenName]) -> Open {
    let out = room::<Open>(c.a, params_of(g).len);
    for mut x in out { x = Open::Free; }
    for f in given {
        let t = field_named(fields_of(g, k), f.name);
        if t != null { learn_open(c.a, open_with(c, f.value, names), t, params_of(g), out); }
    }
    Open::Args(out)
}

// `x.f`, where `open` is what is open in `x`
fn open_field(c: *Check, x: *Expr, f: [u8], open: Open, names: [OpenName]) -> Open {
    let mut ty = type_with(c, x, names);
    if ty == null { return Open::Firm; }
    if let Kind::Ptr(e) = ty.kind { ty = e; }
    match ty.kind {
        Kind::Slice(_) | Kind::List(_) => if f == "ptr" { return open; },
        Kind::Struct(s) => if let Open::Args(all) = open {
            if s.of.g == null { return Open::Firm; }
            let t = field_named(fields_of(s.of.g, 0), f);
            if t != null { return open_part(c.a, t, params_of(s.of.g), all); }
        },
        _ => {}
    }
    Open::Firm
}

// `type_of`, with names that are not in the scopes yet
fn type_with(c: *Check, e: *Expr, names: [OpenName]) -> *Ty {
    if names.len == 0 { return type_of(c, e); }
    let ExprKind::Var(n) = e.kind else { return null; };
    let x = open_named(names, n);
    if x != null { x.ty } else { type_of(c, e) }
}

// (they hide other names)
fn hide_names(c: *Check, p: *Pattern, out: *[OpenName]) {
    match p {
        Pattern::Name(n, _) => add(c.a, out, OpenName { name: n, ty: c.t.unit, open: Open::Firm }),
        Pattern::Variant(v) => { for mut f in v.fields { hide_names(c, &f.pat, out); } }
        Pattern::Or(all) => { for mut x in all { hide_names(c, &x.pat, out); } }
        _ => {}
    }
}

// The names in the pattern `p` for a value of the type `x`, and what is open in their types.
fn open_names(c: *Check, p: *Pattern, x: *Ty, open: Open, out: *[OpenName]) {
    match p {
        Pattern::Name(n, _) => add(c.a, out, OpenName { name: n, ty: x, open: open }),
        Pattern::Variant(v) => {
            let mut ty = x;
            if let Kind::Ptr(e) = x.kind { ty = e; }
            let of = of_ty(ty);
            if let Open::Args(all) = open {
                if let Ok(Which::Known(found, k)) = variant_named(c.t, v.ty, v.name, ty, Pos { line: 1, col: 1, file: 0 }) {
                    if of.g != null {
                        let Kind::Enum(e) = found.kind else { return; };
                        for mut f in v.fields {
                            let t = field_named(fields_of(of.g, k), f.name);
                            let i = field_in(&e.info.variants[k], f.name);
                            if t != null && i >= 0 { open_names(c, &f.pat, e.info.variants[k].fields[i].ty, open_part(c.a, t, params_of(of.g), all), out); }
                        }
                        return;
                    }
                }
            }
            hide_names(c, p, out);
        }
        Pattern::Or(ps) => {
            // a name has a value in each of them: it is open only if that is the same number
            let mut all: [OpenName] = none();
            for mut q in ps {
                let mut own: [OpenName] = none();
                open_names(c, &q.pat, x, open, &own);
                for n in own {
                    let old = open_named(all, n.name);
                    if old == null { add(c.a, &all, n); } else if !same_open(old.open, n.open) { old.open = Open::Firm; }
                }
            }
            for n in all { add(c.a, out, n); }
        }
        _ => {}
    }
}

// the same for the variables that were made for `p`, which was compared with a value of the type `ty`
fn open_locals(c: *Check, p: *Pattern, ty: *Ty, open: Open, locals: [*Local]) {
    if is_firm(open) { return; }
    let mut names: [OpenName] = none();
    open_names(c, p, ty, open, &names);
    for n in names { for l in locals { if l.name == n.name { l.open = n.open; } } }
}

// may the type of `e` still change with how its numbers are used?
fn is_open(c: *Check, e: *Expr) -> bool {
    let mut all: [Number] = none();
    numbers_in(c.a, open_with(c, e, none()), &all);
    for n in all { if given_for(c.later.given, n) == null { return true; } }
    false
}

// `e` has the type `have`, and `want` is needed at `at`: is that because of open numbers in `e`? Then it is noted. Not
// if a number got its type already: then this is an error.
fn need(c: *Check, e: *Expr, have: *Ty, want: *Ty, at: Pos) -> bool {
    if !numbers_differ(have, want) { return false; }
    let mut list: [Given] = none();
    if !differences(c.a, have, want, open_with(c, e, none()), &list) { return false; }
    let l = &c.later;
    for x in list, i in 0.. {
        if given_for(l.given, x.n) != null { l.clash = Some(Given { n: x.n, ty: null, pos: at }); return false; }
        let f = given_for(l.found, x.n);
        if f != null { if f.ty != x.ty { return false; } }
        for y in list[..i] { if same_number(x.n, y.n) && x.ty != y.ty { return false; } }
    }
    for x in list { if given_for(l.found, x.n) == null { add(c.a, &l.found, Given { n: x.n, ty: x.ty, pos: at }); } }
    true
}

// `have` is the type of the value of `e`, and `want` is needed
fn needed(c: *Check, e: *Expr, have: *Ty, want: *Ty) -> *Ty { if need(c, e, have, want, e.pos) { want } else { have } }

// the value of type `got` must have the type `want` that `first` has
fn like(c: *Check, first: *Expr, want: *Ty, got: *Ty, at: Pos) -> *Ty { if got != want && need(c, first, want, got, at) { want } else { got } }

// The value of `e`, which must have the type `want` that `first` has. If it has another one, that may tell what
// `first` is.
fn expr_like(c: *Check, e: *Expr, want: *Ty, first: *Expr) -> Result<*Ty, Fault> {
    let locals = c.locals;
    match expr(c, e, want) {
        Ok(got) => Ok(if c.term { got } else { like(c, first, want, got, e.pos) }),
        Err(x) => {
            // `n = if c { 1 } else { x }`: `want` was already wrong inside of `e`
            c.locals = locals;
            let got = type_of(c, e);
            if got != null { need(c, first, want, got, e.pos); }
            Err(x)
        }
    }
}
