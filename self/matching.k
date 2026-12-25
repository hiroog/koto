// `match`, `let .. else`, `?` and `==` of enums, in koto: the second half of src/codegen/matching.rs, with the same
// names and order. The rules are told there. For body.k.
//
// No code is made here, but which patterns are never reached, what is missing, and in how many places an arm starts
// come from the order in which the values are compared: so the comparisons are gone through in the same way.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "check.k";
use "later.k";
use "body.k";
use "calls.k";
use "../examples/arena.k";

// Where a value is inside the matched one, from the outside in: for each step the variant and the number of the value
// in it, as one number (see `step`).
type Path = [i64];
fn step(variant: i64, field: i64) -> i64 { variant << 32 | field }
fn step_variant(x: i64) -> i64 { x >> 32 }
fn step_field(x: i64) -> i64 { x & 0xFFFF_FFFF }

// A pattern with its types looked up. A name takes every value, like `_` (see `PatName`).
enum Pat {
    Any,
    Range(i64, i64),            // integers and `bool`: first and last, as `ordered` gives them
    Variant(i64, [FieldPat]),   // its number, and the values of it that matter
    Text([u8]),                 // of a `[u8]`
    Or([Joined]),
}
struct FieldPat { field: i64, pat: *Pat }
struct Joined { pat: *Pat, pos: Pos }

// one of the patterns joined by `|`, or the only one
struct Alternative { pat: *Pat, pos: Option<Pos> }

// a name in a pattern
struct PatName {
    name: [u8],
    mutable: bool,
    ty: *Ty,
    path: Path,
    pos: Pos,
    of: Option<Pos>,            // the pattern that it is in, if that is one of several joined by `|`
    spot: [Spot],               // then: the path as offsets and types. Where they are the same, so is the value
}
struct Spot { at: u32, ty: *Ty }

// What is left to test for an arm, left to right. `used`: the patterns that lead to it.
struct Test { path: Path, pat: *Pat }
struct Row { tests: [Test], arm: i64, used: [Pos] }

// an enum found on the way, with the pointers to it followed
struct Found { path: Path, place: Place }

// what a comparison so far says, for the message about a missing arm
enum Fact { Variant(*EnumTag, i64), Value([u8]) }
struct Told { path: Path, fact: Fact }

// comparisons that go on with these rows
struct Node { rows: [Row], known: [Found], facts: [Told] }

// Where an arm starts: the names that have a value here. An arm has several of these if patterns joined by `|` find the
// values of its names in different places.
struct Entry { names: [i64] }

struct Tree {
    nodes: [*Node],
    done: i64,                  // the first nodes: they have been gone through
    pos: Pos,
    names: [[PatName]],
    entries: [[Entry]],         // of the arms
    used: [Pos],                // the patterns that some value reaches
    missing: [[u8]],
}

struct OnePat { pat: *Pattern, pos: Pos }

fn same_pos(x: Pos, y: Pos) -> bool { x.line == y.line && x.col == y.col }
fn has_pos(all: [Pos], x: Pos) -> bool { for y in all { if same_pos(x, y) { return true; } } false }

// a new list with one more
fn with_one<T>(a: *Arena, list: [T], x: T) -> [T] {
    let to = room::<T>(a, list.len + 1);
    memcpy(to.ptr, list.ptr, list.len * size_of::<T>());
    to[list.len] = x;
    to
}

fn same_place(x: Place, y: Place) -> bool { x.at == y.at && x.ty == y.ty && x.mutable == y.mutable && x.name == y.name && x.off == y.off && x.ids == y.ids }
fn has_found(all: [Found], x: Found) -> bool { for y in all { if y.path == x.path && same_place(y.place, x.place) { return true; } } false }
fn found_in_both(a: *Arena, x: [Found], y: [Found]) -> [Found] {
    let mut out: [Found] = none();
    for f in x { if has_found(y, f) { add(a, &out, f); } }
    out
}

// a way into the arm of `row`
fn arrive(c: *Check, tree: *Tree, row: Row) {
    let a = c.a;
    for p in row.used { if !has_pos(tree.used, p) { add(a, &tree.used, p); } }
    let all = tree.names[row.arm];
    let mut names: [i64] = none();
    for n in all, k in 0.. {
        let here = match n.of { Some(of) => has_pos(row.used, of), None => true };
        if here { add(a, &names, k); }
    }
    if names.len < all.len {
        // in one order, however each of the patterns has them
        for i in 1..names.len {
            let x = names[i];
            let mut k = i;
            while k > 0 && first_named(all, names[k - 1]) > first_named(all, x) { names[k] = names[k - 1]; k -= 1; }
            names[k] = x;
        }
    }
    for e in tree.entries[row.arm] {
        let mut same = true;
        for i in 0..min(e.names.len, names.len) {
            let x = e.names[i];
            let y = names[i];
            if x != y && !same_spots(all[x].spot, all[y].spot) { same = false; }
        }
        if same { return; }
    }
    add(a, &tree.entries[row.arm], Entry { names: names });
}
fn first_named(all: [PatName], n: i64) -> i64 { for x in all, i in 0.. { if x.name == all[n].name { return i; } } n }
fn same_spots(x: [Spot], y: [Spot]) -> bool {
    if x.len != y.len { return false; }
    for p in x, q in y { if p.at != q.at || p.ty != q.ty { return false; } }
    true
}

fn same_used(x: [Pos], y: [Pos]) -> bool {
    if x.len != y.len { return false; }
    for p in x, q in y { if !same_pos(p, q) { return false; } }
    true
}
fn same_rows(x: [Row], y: [Row]) -> bool {
    if x.len != y.len { return false; }
    for p in x, q in y {
        if p.arm != q.arm || p.tests.len != q.tests.len || !same_used(p.used, q.used) { return false; }
        for s in p.tests, t in q.tests { if s.pat != t.pat || s.path != t.path { return false; } }
    }
    true
}

// is there a node with the same rows that can be used when this is known as well?
fn shared(c: *Check, tree: *Tree, rows: [Row], known: [Found]) -> bool {
    for n in tree.nodes, k in 0.. {
        if !same_rows(n.rows, rows) { continue; }
        if k >= tree.done { n.known = found_in_both(c.a, n.known, known); }
        let mut all = true;
        for x in n.known { if !has_found(known, x) { all = false; } }
        if all { return true; }
    }
    false
}

// ---- what the comparisons lead to, for each pattern, and the names in it
struct Ways { root: Place, names: [[PatName]], entries: [[Entry]] }

// ---- `==`

fn compares_as_bytes(x: *Ty) -> bool {
    if is_int(x) || is_plain(x) { return true; }
    match x.kind { Kind::Bool | Kind::Ptr(_) | Kind::FnPtr(..) => true, _ => false }
}

// why values of this type, which are in a variant, cannot be compared; empty if they can
fn not_compared(c: *Check, x: *Ty) -> [u8] {
    if is_full_enum(x) { return variants_not_compared(c, x, -1); }
    if is_text_ptr(x) { return "this would compare addresses, not text"; }
    if let Kind::Slice(e) = x.kind {
        if is_text_ptr(e) { return "this would compare addresses, not text"; }
        if compares_as_bytes(e) { return ""; }
    }
    if is_float(x) || x.kind == Kind::Unit || compares_as_bytes(x) { "" } else { "`==` cannot compare all values" }
}

// the same for variant `k` of an enum, or for all (-1), with the one that is to blame
fn variants_not_compared(c: *Check, x: *Ty, k: i64) -> [u8] {
    let Kind::Enum(e) = x.kind else { return ""; };
    for v in e.info.variants, i in 0.. {
        if k >= 0 && k != i { continue; }
        for f in v.fields {
            let why = not_compared(c, f.ty);
            if why.len == 0 { continue; }
            for b in why { if b == ':' { return why; } }
            return format(room, c.a, "{}: `{}` has a `{}`", why, v.name, show(c, f.ty));
        }
    }
    ""
}

// `a == b` for enums with values. `k`: that of `b`, if it is written there; then no other one is looked at.
fn same_enums(c: *Check, x: *Ty, k: i64, pos: Pos) -> Result<(), Fault> {
    let why = variants_not_compared(c, x, k);
    if why.len > 0 { return halt(c, pos, "{} (use `match`)", why); }
    Ok(())
}

// ---- match

fn match_expr(c: *Check, on: *Expr, arms: [Arm], want: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let place = matched(c, on, pos)?;
    if place.at == At::Gone { return Ok(c.t.never); }
    let open = open_value(c, on, place);
    let pats = room::<OnePat>(c.a, arms.len);
    for mut to in pats, mut a in arms { to = OnePat { pat: &a.pat, pos: a.pos }; }
    let ways = compare(c, place, pats, None, pos)?;

    let exp = if want != null { want } else { type_of_arms(c, arms, ways.names) };
    let mut result: *Ty = null;
    for mut arm in arms, names in ways.names, entries in ways.entries, k in 0.. {
        let new = enter_arm(c, ways.root, names, entries, false)?;
        open_locals(c, &arm.pat, open.ty, open.open, new);
        let outer = c.locals;
        for l in new { add_local(c, l); }
        let mut got = expr(c, arm.body, if result != null { result } else { exp })?;
        c.locals = outer;
        if c.term { continue; }
        if result == null { result = got; continue; }
        if got != result { for first in arms[..k] { got = like(c, first.body, result, got, arm.body.pos); } }
        if got == result { continue; }
        if let Pattern::Else = arm.pat {
            if let ExprKind::Block(b) = arm.body.kind { if b.stmts.len == 0 && b.tail == None { return halt(c, pos, "`if` without `else` must have type `()`, found `{}`", show(c, result)); } }
            return halt(c, pos, "`if` branches differ: `{}` vs `{}`", show(c, result), show(c, got));
        }
        return halt(c, arm.body.pos, "the arms of this `match` differ: `{}` vs `{}`", show(c, result), show(c, got));
    }
    c.term = result == null;
    Ok(if result == null { c.t.never } else { result })
}

// what is open in the value `e` that patterns are compared with, which is at `place`, and its type
struct OpenValue { ty: *Ty, open: Open }
fn open_value(c: *Check, e: *Expr, place: Place) -> OpenValue {
    let open = part(open_with(c, e, none()));
    if is_firm(open) { OpenValue { ty: c.t.unit, open: open } } else { OpenValue { ty: place.ty, open: open } }
}

// the value of `on`, not copied if it has a place; Gone if the code there does not go on
fn looked_at(c: *Check, on: *Expr) -> Result<Place, Fault> {
    let mut p = Place { .. };
    if is_place(on) { p = place(c, on)?; } else {
        let v = pop_of(c, on);
        if v != null { p = popped(c, v, on.pos)?; } else { p = value(expr(c, on, null)?); }
    }
    if c.term { return Ok(Place { .. }); }
    Ok(p)
}

// the value that patterns are compared with; Gone if the code there does not go on
fn matched(c: *Check, on: *Expr, pos: Pos) -> Result<Place, Fault> {
    let mut p = looked_at(c, on)?;
    if p.at == At::Gone { return Ok(p); }
    if let Kind::Ptr(e) = p.ty.kind { if let Kind::Enum(_) = e.kind { p = follow(p); } }
    if is_int(p.ty) || is_bytes(p.ty) || p.ty == c.t.bool { return Ok(p); }
    if let Kind::Enum(_) = p.ty.kind { return Ok(p); }
    halt(c, on.pos, "`match` works on enums, integers, `bool` and text (`[u8]`), found `{}`", show(c, p.ty))
}

// Go through the comparisons that lead to the first pattern that takes the value. `other`: the place of an `else`, one
// more way, for what no pattern takes.
fn compare(c: *Check, from: Place, arms: [OnePat], other: Option<Pos>, pos: Pos) -> Result<Ways, Fault> {
    let a = c.a;
    let mut root = from;
    // nothing is compared, but the element is taken
    if root.at == At::Popped { if let Pattern::Any = arms[0].pat[0] { root.at = At::Val; } }
    if root.at != At::Popped { root.ids = new_ids(c, if root.at == At::Mem { 1 } else { leaf_count(root.ty) }); }
    let ty = root.ty;
    let mut names: [[PatName]] = none();
    let mut marks: [Pos] = none();
    let mut rows: [Row] = none();
    for x in arms, arm in 0.. {
        let mut found: [PatName] = none();
        let mut joined = false;
        match x.pat { Pattern::Or(_) => joined = true, Pattern::Else => {} _ => add(a, &marks, x.pos) }
        let p = pattern(c, x.pat, ty, x.pos, none(), &found, &marks)?;
        for mut n in found { if n.of != None { n.spot = spot(c, ty, n.path); } }
        add(a, &names, found);
        let mut row = Row { arm: arm, .. };
        if !is_any(p) { row.tests = with_one(a, none(), Test { path: none(), pat: p }); }
        if let Pat::Or(_) = p[0] {} else { row.used = with_one(a, none(), x.pos); }
        add(a, &rows, row);
    }
    if let Some(at) = other {
        add(a, &names, none());
        add(a, &rows, Row { tests: none(), arm: arms.len, used: with_one(a, none(), at) });
    }
    let mut tree = Tree { pos: pos, names: names, entries: room(a, names.len), .. };
    decide(c, &tree, rows, with_one(a, none(), Found { path: none(), place: root }), none())?;
    while tree.done < tree.nodes.len {
        let n = tree.nodes[tree.done][0];
        tree.done += 1;
        decide(c, &tree, n.rows, n.known, n.facts)?;
    }
    for p in marks { if !has_pos(tree.used, p) { return fail(p, "never reached: the patterns above take all of its values"); } }
    if tree.missing.len > 0 {
        let list = keep(a, tree.missing[..min(tree.missing.len, 12)]);
        for mut m in list { m = format(room, a, "`{}`", m); }
        return halt(c, pos, "this `match` does not handle {}{} (`_ => ..` takes all others)", joined(a, list, ", "), if tree.missing.len > 12 { ", .." } else { "" });
    }
    Ok(Ways { root: root, names: names, entries: tree.entries })
}

// `let pattern = init else { .. };`: compared like a `match` with one arm and `_`. What follows the `let` is the arm.
fn let_else(c: *Check, l: *LetElse) -> Result<(), Fault> {
    let mut p = Place { .. };
    let mut open = OpenValue { ty: c.t.unit, open: Open::Firm };
    if let Some(t) = l.ty {
        let want = resolve(c, t)?;
        let got = expr(c, l.init, want)?;
        expect_ty(c, l.init.pos, want, got, "initializer")?;
        if c.term { return Ok(()); }
        p = value(got);
    } else {
        p = matched(c, l.init, l.pos)?;
        if p.at == At::Gone { return Ok(()); }
        open = open_value(c, l.init, p);
    }
    let pats = room::<OnePat>(c.a, 1);
    pats[0] = OnePat { pat: &l.pat, pos: l.pat_pos };
    let ways = compare(c, p, pats, Some(l.els_pos), l.pos)?;
    c.term = false;
    block(c, l.els, null)?;
    if !c.term { return fail(l.els_pos, "this `else` must leave: end it with `return`, `break` or `continue`"); }
    let new = enter_arm(c, ways.root, ways.names[0], ways.entries[0], true)?;
    open_locals(c, &l.pat, open.ty, open.open, new);
    for x in new { add_local(c, x); }
    Ok(())
}

// `x?`: the value of `Some` or `Ok`; `None` and `Err` are returned, in the type of this function.
fn try_expr(c: *Check, on: *Expr, pos: Pos) -> Result<*Ty, Fault> {
    let p = looked_at(c, on)?;
    if p.at == At::Gone { return Ok(c.t.never); }
    if !ours(p.ty) { return halt(c, pos, "`?` works on `Option<T>` and `Result<T, E>`, found `{}`", show(c, p.ty)); }
    let of = of_ty(p.ty);
    let name = of.g.e.name;
    let to = c.ret;
    if !is_ours(to, name) {
        let what: [u8] = if to == c.t.unit { "nothing" } else { format(room, c.a, "`{}`", show(c, to)) };
        return halt(c, pos, "`?` on `{}` needs a function that returns `{}`, this one returns {}", name, name, what);
    }
    if name == "Result" {
        let wanted = of_ty(to).list[1];
        if wanted != of.list[1] { return halt(c, pos, "`?` returns the error as it is: it is `{}`, and the function returns `{}`", show(c, of.list[1]), show(c, wanted)); }
    }
    go(c, Exit::Return);
    c.term = false;
    Ok(of.list[0])
}

// the numbers of a type in their order, which for a `u64` is not that of the i64 in which they are kept
fn ordered(ty: *Ty, x: i64) -> i64 { if ty.kind == Kind::U64 { x ^ 1i64 << 63 } else { x } }
fn number(c: *Check, ty: *Ty, x: i64) -> [u8] {
    if ty.kind == Kind::Bool { return if x != 0 { "true" } else { "false" }; }
    if ty.kind == Kind::U64 { format(room, c.a, "{}", ordered(ty, x) as u64) } else { format(room, c.a, "{}", x) }
}

fn is_any(p: *Pat) -> bool { match p { Pat::Any => true, _ => false } }
fn new_pat(c: *Check, p: Pat) -> Result<*Pat, Fault> { Ok(keep_one(c.a, p)) }

fn constant_in(c: *Check, e: *Expr, ty: *Ty) -> Result<i64, Fault> {
    if let ExprKind::Var(n) = e.kind { if const_named(c.t, n) == null { return halt(c, e.pos, "`{}` is not a constant (`_` takes every other value)", n); } }
    if !(is_int(ty) || ty == c.t.bool || is_plain(ty)) { return halt(c, e.pos, "a pattern cannot compare a `{}`: give it a name, and look at it in the arm", show(c, ty)); }
    no_hidden_const(c, e)?;
    let v = const_expr(c.t, e, ty, c.type_args)?;
    if v.ty != ty { return halt(c, e.pos, "pattern: expected `{}`, found `{}`", show(c, ty), show(c, v.ty)); }
    Ok(match v.v { Const::Int(x) => ordered(ty, x), Const::Bool(b) => b as i64, Const::Float(_) => 0 })
}

// Look up the types in a pattern for the value at `path`, and collect the names in it.
fn pattern(c: *Check, p: *Pattern, ty: *Ty, pos: Pos, path: Path, names: *[PatName], marks: *[Pos]) -> Result<*Pat, Fault> {
    let a = c.a;
    match p {
        Pattern::Any | Pattern::Else => new_pat(c, Pat::Any),
        Pattern::Name(n, mutable) => {
            if const_named(c.t, n) != null { return halt(c, pos, "`{}` is a constant, but a name in here is a new variable: write another name, and compare it in the arm (`if x == {} {{ .. }}`)", n, n); }
            for x in names[0] { if x.name == n { return halt(c, pos, "`{}` is there twice in this pattern", n); } }
            add(a, names, PatName { name: n, mutable: mutable, ty: ty, path: path, pos: pos, .. });
            new_pat(c, Pat::Any)
        }
        Pattern::Value(e) => {
            // `()`
            if let ExprKind::Block(b) = e.kind { if ty == c.t.unit && b.stmts.len == 0 && b.tail == None { return new_pat(c, Pat::Any); } }
            if let ExprKind::Str(s) = e.kind { if is_bytes(ty) { return new_pat(c, Pat::Text(s)); } }
            let x = constant_in(c, e, ty)?;
            if let Kind::Enum(tag) = ty.kind { for v in tag.variants, k in 0.. { if v.number == x { return new_pat(c, Pat::Variant(k, none())); } } }
            new_pat(c, Pat::Range(x, x))
        }
        Pattern::Range(from, to, last) => {
            if !is_int(ty) { return halt(c, pos, "a range is a pattern for integers, not for `{}`", show(c, ty)); }
            let low = constant_in(c, from, ty)?;
            let high = constant_in(c, to, ty)?;
            if low > high || !last && low == high { return fail(pos, "this range is empty"); }
            new_pat(c, Pat::Range(low, if last { high } else { high - 1 }))
        }
        Pattern::Variant(v) => {
            let mut to = ty;
            if let Kind::Ptr(e) = ty.kind { to = e; }
            let mut k = 0;
            match variant_named(c.t, v.ty, v.name, to, pos)? {
                Which::Known(x, n) => { if x != to { return halt(c, pos, "pattern: expected `{}`, found `{}`", show(c, ty), show(c, x)); } k = n; }
                Which::Open(g, _) => return halt(c, pos, "pattern: expected `{}`, found `{}`", show(c, ty), written_generic(c.t, g)),
                Which::No => {}
            }
            let Kind::Enum(e) = to.kind else { return new_pat(c, Pat::Any); };
            let info = &e.info.variants[k];
            check_fields(c, v, info, pos)?;
            let mut fields: [FieldPat] = none();
            for mut f in v.fields {
                let i = field_in(info, f.name);
                let q = pattern(c, &f.pat, info.fields[i].ty, f.pos, with_one(a, path, step(k, i)), names, marks)?;
                if !is_any(q) { add(a, &fields, FieldPat { field: i, pat: q }); }
            }
            new_pat(c, Pat::Variant(k, fields))
        }
        Pattern::Or(ps) => {
            let mut all: [Joined] = none();
            let mut first: [PatName] = none();          // the names in the first of them
            let mut others: [PatName] = none();
            for mut q in ps, k in 0.. {
                add(a, marks, q.pos);
                let mut own: [PatName] = none();
                add(a, &all, Joined { pat: pattern(c, &q.pat, ty, q.pos, path, &own, marks)?, pos: q.pos });
                for n in own { for x in names[0] { if x.name == n.name { return halt(c, n.pos, "`{}` is there twice in this pattern", n.name); } } }
                for mut n in own { if n.of == None { n.of = Some(q.pos); } }
                if k == 0 { first = own; continue; }
                same_names(c, first, ps[0].pos, own, q.pos)?;
                for n in own { add(a, &others, n); }
            }
            for n in first { add(a, names, n); }
            for n in others { add(a, names, n); }
            new_pat(c, Pat::Or(all))
        }
    }
}

fn pat_named(all: [PatName], name: [u8]) -> *PatName { for mut x in all { if x.name == name { return &x; } } null }

// Patterns joined by `|` lead to one arm: each has to give all of its names, with one type.
fn same_names(c: *Check, first: [PatName], first_at: Pos, own: [PatName], at: Pos) -> Result<(), Fault> {
    for n in first { if pat_named(own, n.name) == null { return halt(c, at, "patterns joined by `|` name the same values: `{}` is missing in this one", n.name); } }
    for n in own { if pat_named(first, n.name) == null { return halt(c, first_at, "patterns joined by `|` name the same values: `{}` is missing in this one", n.name); } }
    for n in own {
        let x = pat_named(first, n.name);
        if x.ty != n.ty { return halt(c, n.pos, "a name has one type in patterns joined by `|`: `{}` is `{}`, and here `{}`", n.name, show(c, x.ty), show(c, n.ty)); }
        if x.mutable != n.mutable { return halt(c, n.pos, "`{}` is `mut` in only some of the patterns joined by `|`", n.name); }
    }
    Ok(())
}

// see `PatName`
fn spot(c: *Check, ty: *Ty, path: Path) -> [Spot] {
    let out = room::<Spot>(c.a, path.len);
    let mut x = ty;
    for mut to in out, s in path {
        if let Kind::Ptr(e) = x.kind { x = e; }
        let Kind::Enum(e) = x.kind else { return out; };
        let f = &e.info.variants[step_variant(s)].fields[step_field(s)];
        to = Spot { at: f.at, ty: f.ty };
        x = f.ty;
    }
    out
}

fn check_fields(c: *Check, p: *VariantPat, v: *StructInfo, pos: Pos) -> Result<(), Fault> {
    check_form(c.t, v, p.form, pos)?;
    let n = v.fields.len;
    if p.form == Form::Tuple && (p.fields.len > n || p.fields.len < n && !p.rest) { return halt(c, pos, "`{}` has {} value(s), {} named (`..` leaves out the last ones)", v.name, n, p.fields.len); }
    let there = room::<bool>(c.a, n);
    for f in p.fields {
        let i = field_in(v, f.name);
        if i < 0 { return halt(c, f.pos, "`{}` has no field `{}`", v.name, f.name); }
        if there[i] { return halt(c, f.pos, "`{}` is there twice in this pattern", f.name); }
        there[i] = true;
    }
    if !p.rest { for f in v.fields, is in there { if !is { return halt(c, pos, "field `{}` of `{}` is not in the pattern (`..` leaves out the others)", f.name, v.name); } } }
    Ok(())
}

// the patterns joined by `|`
fn alternatives(a: *Arena, p: *Pat, at: Option<Pos>, out: *[Alternative]) {
    if let Pat::Or(all) = p { for x in all { alternatives(a, x.pat, Some(x.pos), out); } } else { add(a, out, Alternative { pat: p, pos: at }); }
}

// one outcome of a comparison
enum Value { Other, Variant(i64), Text([u8]), Number(i64) }
fn takes(p: *Pat, v: Value) -> bool {
    match v {
        Value::Other => false,
        Value::Variant(k) => match p { Pat::Variant(n, _) => n == k, _ => false },
        Value::Text(s) => match p { Pat::Text(t) => t == s, _ => false },
        Value::Number(x) => match p { Pat::Range(low, high) => low <= x && x <= high, _ => false },
    }
}

// the rows that are left when the value at `path` is `v`
fn left(a: *Arena, rows: [Row], looks: [[Alternative]], path: Path, v: Value) -> [Row] {
    let mut out: [Row] = none();
    for row in rows, all in looks {
        if all.len == 0 { add(a, &out, row); }
        for x in all {
            if !is_any(x.pat) && !takes(x.pat, v) { continue; }
            let mut tests: [Test] = none();
            let mut whole = true;       // it takes the value whatever is in it
            if let Pat::Variant(_, fields) = x.pat { whole = fields.len == 0; }
            for t in row.tests {
                if t.path != path { add(a, &tests, t); continue; }
                if let Pat::Variant(k, fields) = x.pat { for f in fields { add(a, &tests, Test { path: with_one(a, path, step(k, f.field)), pat: f.pat }); } }
            }
            add(a, &out, Row { tests: tests, arm: row.arm, used: if let Some(at) = x.pos { with_one(a, row.used, at) } else { row.used } });
            if whole { break; }
        }
    }
    out
}

struct Way { rows: [Row], facts: [Told], key: [i64] }       // key: of numbers, which rows take it
struct Part { range: i64, low: i64, high: i64 }

// Go through the comparisons that find the first row whose tests all hold. What the first row looks at first is
// compared once, for all rows; then each outcome goes on with the rows that are left.
fn decide(c: *Check, tree: *Tree, rows: [Row], before: [Found], facts: [Told]) -> Result<(), Fault> {
    let a = c.a;
    if rows[0].tests.len == 0 { arrive(c, tree, rows[0]); return Ok(()); }
    let path = rows[0].tests[0].path;
    let mut known = before;
    let ty = look(c, &known, path, tree.done).ty;
    let looks = room::<[Alternative]>(a, rows.len);
    for mut to in looks, r in rows { for t in r.tests { if t.path == path { alternatives(a, t.pat, None, &to); } } }
    // `x | y`: nothing to compare, and the second is never reached
    if is_any(looks[0][0].pat) { return decide(c, tree, left(a, rows, looks, path, Value::Other), known, facts); }

    // the outcomes, in the order in which they are written, and one of the values of no outcome
    let mut ways: [Way] = none();
    let mut others: [[Told]] = none();
    let mut whole = false;              // an enum or a `bool`: all values can be listed
    if let Kind::Enum(e) = ty.kind {
        whole = true;
        let seen = room::<bool>(a, e.variants.len);
        for all in looks { for x in all { if let Pat::Variant(k, _) = x.pat {
            if seen[k] { continue; }
            seen[k] = true;
            add(a, &ways, Way { rows: left(a, rows, looks, path, Value::Variant(k)), facts: with_one(a, facts, Told { path: path, fact: Fact::Variant(e, k) }), .. });
        } } }
        for is in seen, k in 0.. { if !is { add(a, &others, with_one(a, facts, Told { path: path, fact: Fact::Variant(e, k) })); } }
    } else if is_bytes(ty) {
        let mut texts: [[u8]] = none();
        for all in looks { for x in all { if let Pat::Text(s) = x.pat {
            if holds(texts, s) { continue; }
            add(a, &texts, s);
            add(a, &ways, Way { rows: left(a, rows, looks, path, Value::Text(s)), facts: with_one(a, facts, Told { path: path, fact: Fact::Value(format(room, a, "\"{}\"", s)) }), .. });
        } } }
        add(a, &others, with_one(a, facts, Told { path: path, fact: Fact::Value("_") }));
    } else {
        whole = ty == c.t.bool;
        numbers(c, rows, looks, path, ty, facts, &ways, &others);
    }

    for w in ways { way(c, tree, w.rows, known, w.facts); }
    let rest = left(a, rows, looks, path, Value::Other);
    if rest.len > 0 {
        // a last `_` also takes what is no variant
        if others.len > 0 || rest[0].tests.len == 0 {
            // `A | B`: all that is left for these rows
            let list = room::<[u8]>(a, others.len);
            for mut to in list, f in others { to = missing(a, path, f); }
            way(c, tree, rest, known, with_one(a, facts, Told { path: path, fact: Fact::Value(joined(a, list, " | ")) }));
            return Ok(());
        }
    }
    if others.len == 0 { return Ok(()); }
    if path.len == 0 && !whole { return halt(c, tree.pos, "a `match` on `{}` needs an arm `_ => ..` for all other values", show(c, ty)); }
    for f in others { add(a, &tree.missing, missing(a, none(), f)); }
    Ok(())
}

// the outcomes for an integer or a `bool`: cut the numbers where a pattern starts or ends
fn numbers(c: *Check, rows: [Row], looks: [[Alternative]], path: Path, ty: *Ty, facts: [Told], ways: *[Way], others: *[[Told]]) {
    let a = c.a;
    let mut ranges: [Part] = none();
    let mut cuts: [i64] = none();
    let mut top = false;                // a range ends with the last number of all
    for all in looks { for x in all { if let Pat::Range(low, high) = x.pat {
        add(a, &ranges, Part { range: 0, low: low, high: high });
        add_cut(a, &cuts, low);
        if high == 0x7FFF_FFFF_FFFF_FFFF { top = true; } else { add_cut(a, &cuts, high + 1); }
    } } }
    let mut parts: [Part] = none();
    for low in cuts, i in 0.. {
        if i + 1 == cuts.len && !top { break; }
        let r = range_of(ranges, low);
        if r < 0 { continue; }
        // in the order of the ranges
        let new = Part { range: r, low: low, high: low };        // (`high` is not needed from here)
        add(a, &parts, new);
        let mut k = parts.len - 1;
        while k > 0 && parts[k - 1].range > r { parts[k] = parts[k - 1]; k -= 1; }
        parts[k] = new;
    }
    for p in parts {
        let mut key: [i64] = none();
        for all in looks, r in 0.. { for x in all { if takes(x.pat, Value::Number(p.low)) { add(a, &key, r); break; } } }
        let rest = left(a, rows, looks, path, Value::Number(p.low));
        let mut old: *Way = null;
        for mut w in ways[0] { if w.key == key { old = &w; break; } }
        if old == null {
            add(a, ways, Way { rows: rest, facts: with_one(a, facts, Told { path: path, fact: Fact::Value(number(c, ty, p.low)) }), key: key });
            continue;
        }
        for i in 0..min(old.rows.len, rest.len) {
            let mut used = old.rows[i].used;
            for u in rest[i].used { used = with_one(a, used, u); }
            old.rows[i].used = used;
        }
    }
    if ty == c.t.bool {
        for x in 0..2 { if range_of(ranges, x) < 0 { add(a, others, with_one(a, facts, Told { path: path, fact: Fact::Value(number(c, ty, x)) })); } }
        return;
    }
    // an example (all numbers are never listed: an integer always needs a `_`)
    let bits = bits_of(ty);
    let mut low = 1i64 << 63;
    let mut high = !low;
    if bits < 64 {
        low = if is_unsigned(ty) { 0 } else { -(1i64 << bits - 1) };
        high = if is_unsigned(ty) { (1i64 << bits) - 1 } else { (1i64 << bits - 1) - 1 };
    }
    let mut tries: [i64] = none();
    add(a, &tries, ordered(ty, 0));
    for x in cuts { add(a, &tries, x); if x != 1i64 << 63 { add(a, &tries, x - 1); } }
    let mut example: [u8] = "_";
    for x in tries { if x >= low && x <= high && range_of(ranges, x) < 0 { example = number(c, ty, x); break; } }
    add(a, others, with_one(a, facts, Told { path: path, fact: Fact::Value(example) }));
}
// into the list, which is sorted and has each number once
fn add_cut(a: *Arena, cuts: *[i64], x: i64) {
    for y in cuts[0] { if x == y { return; } }
    add(a, cuts, x);
    let mut k = cuts.len - 1;
    while k > 0 && cuts[0][k - 1] > x { cuts[0][k] = cuts[0][k - 1]; k -= 1; }
    cuts[0][k] = x;
}
fn range_of(ranges: [Part], x: i64) -> i64 { for r in ranges, i in 0.. { if r.low <= x && x <= r.high { return i; } } -1 }

// Where to go with these rows: into the arm of the first if it has no tests left, otherwise to a node that goes on
// with them.
fn way(c: *Check, tree: *Tree, rows: [Row], known: [Found], facts: [Told]) {
    if rows[0].tests.len == 0 { arrive(c, tree, rows[0]); return; }
    if !shared(c, tree, rows, known) { add(c.a, &tree.nodes, keep_one(c.a, Node { rows: rows, known: known, facts: facts })); }
}

// A new value gets a number. Two places are the same if their numbers are: only then can two ways go on together
// (`shared`), as in Rust, where these are values of Cranelift.
fn new_id(c: *Check) -> i64 { c.last_id += 1; -c.last_id }
fn new_ids(c: *Check, n: i64) -> [i64] { let all = room::<i64>(c.a, n); for mut x in all { x = new_id(c); } all }

// The value at `path`; of a pointer to an enum: the enum. `here`: the node.
fn look(c: *Check, known: *[Found], path: Path, here: i64) -> Place {
    for f in known[0] { if f.path == path { return f.place; } }
    let from = look(c, known, path[..path.len - 1], here);
    let mut p = value_in(c, from, path[path.len - 1], here);
    if let Kind::Ptr(e) = p.ty.kind { if let Kind::Enum(_) = e.kind {
        let ids = if p.at == At::Val { keep(c.a, p.ids[..1]) } else { new_ids(c, 1) };
        p = follow(p);
        p.ids = ids;
    } }
    if let Kind::Enum(_) = p.ty.kind { known[0] = with_one(c.a, known[0], Found { path: path, place: p }); }
    p
}

// one value of a variant
fn value_in(c: *Check, from: Place, at: i64, here: i64) -> Place {
    let Kind::Enum(e) = from.ty.kind else { return from; };
    let f = &e.info.variants[step_variant(at)].fields[step_field(at)];
    let mut p = from;
    p.ty = f.ty;
    if from.at == At::Mem { p.off += f.at; return p; }
    p = value(f.ty);
    if from.at == At::Popped { p.ids = new_ids(c, leaf_count(f.ty)); return p; }
    // out of the slots: a value that has one for itself is that one, others are put together anew
    let mut all: [Leaf] = none();
    leaves(c.a, f.ty, f.at, &all);
    p.ids = room(c.a, all.len);
    for mut to in p.ids, l in all {
        let mut k = e.info.slots.len - 1;
        while k > 0 && e.info.slots[k].at > l.at { k -= 1; }
        // (what is in registers is read again in each node)
        to = if e.info.slots[k].m != l.m { new_id(c) } else if from.at == At::Val { from.ids[k + 1] } else { here << 32 | k };
    }
    p
}

// a pattern for what no arm handles
fn missing(a: *Arena, path: Path, facts: [Told]) -> [u8] {
    let mut fact = Fact::Value("_");
    for f in facts { if f.path == path { fact = f.fact; break; } }
    let mut v: *StructInfo = null;
    let mut variant = 0;
    match fact {
        Fact::Value(x) => return x,
        Fact::Variant(e, k) => { v = &e.info.variants[k]; variant = k; }
    }
    let mut parts: [[u8]] = none();
    let mut looked = false;
    for f in v.fields, i in 0.. {
        let at = with_one(a, path, step(variant, i));
        let mut told = false;
        for x in facts { if x.path == at { told = true; } }
        if told { looked = true; }
        let x = missing(a, at, facts);
        if is_digit(f.name[0]) { add(a, &parts, x); } else if told { add(a, &parts, format(room, a, "{}: {}", f.name, x)); }
    }
    if !looked { return v.name; }
    let list = joined(a, parts, ", ");
    if v.fields[0].name == "0" { return format(room, a, "{}({})", v.name, list); }
    format(room, a, "{} {{ {}{} }}", v.name, list, if parts.len < v.fields.len { ", .." } else { "" })
}

// Start an arm: its names. A plain name gets the value that is there when the arm starts; `mut name` is the place
// itself. With `copies` (`let .. else`) all are variables of their own, and `mut` is an error.
fn enter_arm(c: *Check, root: Place, names: [PatName], entries: [Entry], copies: bool) -> Result<[*Local], Fault> {
    let mut out: [*Local] = none();
    let several = entries.len > 1;
    for e in entries, i in 0.. {
        for k in e.names {
            let n = &names[k];
            let is_address = name_value(c, root, n, copies, several)?;
            if !several { add(c.a, &out, name_local(c, n, is_address)); }
        }
    }
    // each entry hands the values to the arm (of a `mut` name: the address)
    if several { for k in entries[0].names { add(c.a, &out, name_local(c, &names[k], names[k].mutable)); } }
    c.term = false;
    Ok(out)
}

// Is it the address of its place that the name gets? That is so if it is `mut` and the value is in memory.
// `in_memory`: if it is not, it is put there.
fn name_value(c: *Check, root: Place, n: *PatName, copies: bool, in_memory: bool) -> Result<bool, Fault> {
    let mut known = with_one(c.a, none(), Found { path: none(), place: root });
    let from = look(c, &known, n.path[..n.path.len - 1], 0);
    let p = value_in(c, from, n.path[n.path.len - 1], 0);
    if !n.mutable { return Ok(false); }
    if copies { return halt(c, n.pos, "no `mut` in the pattern of a `let .. else`: `{}` is a copy, so write `let mut {} = {};` after it", n.name, n.name, n.name); }
    if p.at != At::Mem { return Ok(in_memory); }
    if !p.mutable { return halt(c, n.pos, "`{}` cannot be `mut`: declare `{}` with `{}`", n.name, p.name, how_mutable(c, p.name)); }
    Ok(true)
}

fn name_local(c: *Check, n: *PatName, is_address: bool) -> *Local {
    if is_address { return keep_one(c.a, Local { name: n.name, ty: n.ty, mutable: true, mem: true, element: true, open: Open::Firm, .. }); }
    bind(c, n.name, n.ty, n.mutable)
}

// The type of the first arm that has one of its own, when nothing is expected.
fn type_of_arms(c: *Check, arms: [Arm], names: [[PatName]]) -> *Ty {
    if arms.len == 0 { return null; }
    if !flexible(c, arms[0].body) { return null; }          // the first arm gives it
    for arm in arms, all in names {
        if let ExprKind::Block(b) = arm.body.kind { if b.stmts.len > 0 { continue; } }
        let outer = c.locals;
        for n in all { add_local(c, keep_one(c.a, Local { name: n.name, ty: n.ty, open: Open::Firm, .. })); }
        let ty = if flexible(c, arm.body) { null } else { type_of(c, arm.body) };
        c.locals = outer;
        if ty != null { return ty; }
    }
    null
}
