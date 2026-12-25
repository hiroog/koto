// `match`, `let .. else`, `?` and `==` of enums, in koto: the second half of src/codegen/matching.rs, with the same
// names and order. The rules are told there. For body.k.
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

// a block that goes on with these rows. known: on every way to it
struct Node { block: u32, rows: [Row], known: [Found], facts: [Told] }

// Where an arm starts: the names that have a value here. An arm has several of these if patterns joined by `|` find the
// values of its names in different places.
struct Entry { block: u32, names: [i64], known: [Found] }

// a `match` while its comparisons are made
struct Tree {
    nodes: [*Node],
    done: i64,                  // the first nodes: their code is there
    pos: Pos,
    blocks: [u32],              // of the arms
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

fn same_place(x: Place, y: Place) -> bool { x.at == y.at && x.ty == y.ty && x.mutable == y.mutable && x.name == y.name && x.addr == y.addr && x.off == y.off && x.lane == y.lane && x.ids == y.ids && x.popped == y.popped }
fn has_found(all: [Found], x: Found) -> bool { for y in all { if y.path == x.path && same_place(y.place, x.place) { return true; } } false }
fn found_in_both(a: *Arena, x: [Found], y: [Found]) -> [Found] {
    let mut out: [Found] = none();
    for f in x { if has_found(y, f) { add(a, &out, f); } }
    out
}

// a way into the arm of `row`
fn arrive(c: *Check, tree: *Tree, row: Row, known: [Found]) -> u32 {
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
    for mut e in tree.entries[row.arm] {
        let mut same = true;
        for i in 0..min(e.names.len, names.len) {
            let x = e.names[i];
            let y = names[i];
            if x != y && !same_spots(all[x].spot, all[y].spot) { same = false; }
        }
        // the same address on both ways was found before they parted
        if same { e.known = found_in_both(a, e.known, known); return e.block; }
    }
    let b = if tree.entries[row.arm].len == 0 { tree.blocks[row.arm] } else { cl_block(c.b) };
    add(a, &tree.entries[row.arm], Entry { block: b, names: names, known: known });
    b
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

// a node with the same rows that can be used when this is known as well
fn shared(c: *Check, tree: *Tree, rows: [Row], known: [Found]) -> Option<u32> {
    for n in tree.nodes, k in 0.. {
        if !same_rows(n.rows, rows) { continue; }
        if k >= tree.done { n.known = found_in_both(c.a, n.known, known); }
        let mut all = true;
        for x in n.known { if !has_found(known, x) { all = false; } }
        if all { return Some(n.block); }
    }
    None
}

// ---- what the comparisons lead to, for each pattern, and the names in it
struct Ways { names: [[PatName]], entries: [[Entry]] }

// ---- the values of a variant, in and out of the slots

fn int_mach(m: Mach) -> Mach { match m { Mach::F32 => Mach::I32, Mach::F64 => Mach::I64, _ => m } }
// bits as an integer of the same size
fn to_int(c: *Check, m: Mach, x: u32) -> u32 { if in_float_register(m) { cl_convert(c.b, Conv::Bitcast, int_mach(m), x) } else { x } }

// The value of variant `k` of the enum `ty`, whose values have these leaves: the tag and the slots.
fn pack(c: *Check, ty: *Ty, k: i64, vals: [u32]) -> V {
    let Kind::Enum(e) = ty.kind else { return unit_value(c); };
    let mut out = list1(c, int_of(c, mach(e.tag), e.variants[k].number));
    if e.plain { return V { ty: ty, vals: out }; }
    let mut all: [Leaf] = none();
    for f in e.info.variants[k].fields { leaves(c.a, f.ty, f.at, &all); }
    for s in e.info.slots {
        let size = mach_bytes(s.m);
        let mut acc: Option<u32> = None;
        for l in all, v in vals {
            let bytes = mach_bytes(l.m);
            if l.at >= s.at + size || l.at + bytes <= s.at { continue; }
            if l.m == s.m { acc = Some(v); break; }
            let mut x = v;
            if bytes == 16 {
                x = cl_convert(c.b, Conv::BitcastLittle, Mach::I64X2, x);
                x = cl_lane(c.b, x, ((s.at - l.at) / 8) as u8);
            } else {
                x = to_int(c, l.m, x);
                if bytes < size { x = cl_convert(c.b, Conv::Uextend, s.m, x); }
                if l.at > s.at { x = cl_imm(c.b, Imm::Ishl, x, (l.at - s.at) as i64 * 8); }
            }
            acc = Some(if let Some(y) = acc { bin(c, Bin::Bor, y, x) } else { x });
        }
        add(c.a, &out, if let Some(x) = acc { x } else { zero(c, s.m) });       // (or this variant does not use it)
    }
    V { ty: ty, vals: out }
}

// one value of a variant out of the slots; `vals` has the tag before them
fn unpack(c: *Check, e: *EnumTag, vals: [u32], l: Leaf) -> u32 {
    let mut k = e.info.slots.len - 1;
    while k > 0 && e.info.slots[k].at > l.at { k -= 1; }
    let s = e.info.slots[k];
    let mut x = vals[k + 1];
    if s.m == l.m { return x; }
    let bytes = mach_bytes(l.m);
    if bytes == 16 {
        x = cl_convert(c.b, Conv::ToVector, Mach::I64X2, x);
        x = cl_set_lane(c.b, x, vals[k + 2], 1);
        return cl_convert(c.b, Conv::BitcastLittle, l.m, x);
    }
    if l.at > s.at { x = cl_imm(c.b, Imm::Ushr, x, (l.at - s.at) as i64 * 8); }
    if bytes < mach_bytes(s.m) { x = cl_convert(c.b, Conv::Ireduce, match bytes { 1 => Mach::I8, 2 => Mach::I16, 4 => Mach::I32, _ => Mach::I64 }, x); }
    if in_float_register(l.m) { cl_convert(c.b, Conv::Bitcast, l.m, x) } else { x }
}

fn add_number(c: *Check, out: *[u8], x: i64) { for k in 0..8 { add(c.a, out, (x >> 8 * k & 255) as u8); } }

// The address of the name of the variant with this tag, for `{}`: `Semi`, and `Int(..)` or `Rect { .. }` where it has
// values (see koto_variant_name in rt/koto_rt.rs for how the names are laid out).
fn name_of_variant(c: *Check, ty: *Ty, tag: u32) -> u32 {
    let Kind::Enum(e) = ty.kind else { return tag; };
    let mut data: [u8] = none();
    let mut names: [u8] = none();
    add_number(c, &data, e.variants.len);
    for v in e.variants, k in 0.. {
        add_number(c, &data, v.number);
        add_number(c, &data, (1 + 2 * e.variants.len) * 8 + names.len);
        for x in v.name { add(c.a, &names, x); }
        if !e.plain { for x in how_written(&e.info.variants[k]) { add(c.a, &names, x); } }
        add(c.a, &names, 0);
    }
    for x in names { add(c.a, &data, x); }
    let mut all = 0u32;
    let mut there = false;
    for x in c.texts { if x.bytes == data { all = cl_data_addr(c.b, cl_data_ref(c.b, x.id)); there = true; break; } }
    if !there { all = text_data(c, data); }
    let t = widen(c, e.tag, tag);
    call_runtime(c, "koto_variant_name", [all, t][..], true)
}
fn how_written(v: *StructInfo) -> [u8] { if v.fields.len == 0 { "" } else if v.fields[0].name == "0" { "(..)" } else { " { .. }" } }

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

// `a == b` for enums with values: the same variant, and the values in it are the same. `k`: that of `b`, if it is written
// there; then no other one is looked at.
fn same_enums(c: *Check, a: V, b: V, k: i64, pos: Pos) -> Result<u32, Fault> {
    let why = variants_not_compared(c, a.ty, k);
    if why.len > 0 { return halt(c, pos, "{} (use `match`)", why); }
    let Kind::Enum(e) = a.ty.kind else { return Ok(0); };
    let unit = c.t.unit;
    let same = cl_icmp(c.b, Cmp::Eq, a.vals[0], b.vals[0]);
    let mut with_values: [i64] = none();
    for v in e.info.variants, i in 0.. {
        if k >= 0 && k != i { continue; }
        for f in v.fields { if f.ty != unit { add(c.a, &with_values, i); break; } }
    }
    if with_values.len == 0 { return Ok(same); }
    let done = cl_block(c.b);
    cl_param(c.b, done, Mach::I8);
    let blocks = room::<u32>(c.a, with_values.len);
    for mut x in blocks { x = cl_block(c.b); }
    if k >= 0 { branch_with(c, same, blocks[0], none(), done, [same][..]); } else {
        let which = cl_block(c.b);
        let others = cl_block(c.b);
        branch_with(c, same, which, none(), done, [same][..]);
        cl_switch(c.b, which);
        let mut cases: [Case] = none();
        for v in with_values, to in blocks { let n = tag_number(e, v); add(c.a, &cases, Case { low: n, high: n, to: to }); }
        dispatch(c, a.vals[0], e.tag, cases, others);
        cl_switch(c.b, others);
        let yes = cl_int(c.b, Mach::I8, 1);
        jump(c, done, [yes][..]);
    }
    for v in with_values, to in blocks {
        cl_switch(c.b, to);
        // first those that take one comparison, all of them; then each of the others only if all before it are the same
        let mut so_far: Option<u32> = None;
        for later in 0..2 {
            for f in e.info.variants[v].fields, i in 0.. {
                let mut long = is_full_enum(f.ty);
                if let Kind::Slice(_) = f.ty.kind { long = true; }
                if f.ty == unit || long != (later == 1) { continue; }
                if long && let Some(x) = so_far {
                    let next = cl_block(c.b);
                    branch_with(c, x, next, none(), done, [x][..]);
                    cl_switch(c.b, next);
                    so_far = None;
                }
                let px = value_in(c, value(a), step(v, i));
                let py = value_in(c, value(b), step(v, i));
                let x = read(c, px);
                let y = read(c, py);
                let mut r = 0u32;
                if let Kind::Slice(_) = f.ty.kind { r = same_slices(c, x, y, pos)?; } else if long { r = same_enums(c, x, y, -1, pos)?; } else if is_float(f.ty) { r = cl_fcmp(c.b, Fcmp::Eq, x.vals[0], y.vals[0]); } else { r = cl_icmp(c.b, Cmp::Eq, x.vals[0], y.vals[0]); }
                so_far = Some(if let Some(z) = so_far { bin(c, Bin::Band, z, r) } else { r });
            }
        }
        if let Some(x) = so_far { jump(c, done, [x][..]); }
    }
    cl_switch(c.b, done);
    Ok(cl_block_param(c.b, done, 0))
}

// ---- match

// The arms are written once each: the values are compared first (see `decide`), then the names of the arm get their values.
fn match_expr(c: *Check, on: *Expr, arms: [Arm], want: *Ty, pos: Pos) -> Result<V, Fault> {
    let place = matched(c, on, pos)?;
    if place.at == At::Gone { return Ok(never(c)); }
    let open = open_value(c, on, place);
    let pats = room::<OnePat>(c.a, arms.len);
    for mut to in pats, mut a in arms { to = OnePat { pat: &a.pat, pos: a.pos }; }
    let ways = compare(c, place, pats, None, pos)?;

    let exp = if want != null { want } else { type_of_arms(c, arms, ways.names) };
    let mut result: *Ty = null;
    let merge = cl_block(c.b);
    for mut arm in arms, names in ways.names, entries in ways.entries, k in 0.. {
        let new = enter_arm(c, names, entries, arm.pos, false)?;
        open_locals(c, &arm.pat, open.ty, open.open, new);
        let outer = c.locals;
        for l in new { add_local(c, l); }
        let mut got = expr(c, arm.body, if result != null { result } else { exp })?;
        c.locals = outer;
        if c.term { continue; }
        if result == null { result = got.ty; block_takes(c, merge, result); }
        if got.ty != result { for first in arms[..k] { got = like(c, first.body, result, got, arm.body.pos); } }
        if got.ty == result { jump(c, merge, got.vals); continue; }
        if let Pattern::Else = arm.pat {
            if let ExprKind::Block(b) = arm.body.kind && b.stmts.len == 0 && b.tail == None { return halt(c, pos, "`if` without `else` must have type `()`, found `{}`", show(c, result)); }
            return halt(c, pos, "`if` branches differ: `{}` vs `{}`", show(c, result), show(c, got.ty));
        }
        return halt(c, arm.body.pos, "the arms of this `match` differ: `{}` vs `{}`", show(c, result), show(c, got.ty));
    }
    if result == null { c.term = true; return Ok(never(c)); }
    enter(c, merge);
    Ok(V { ty: result, vals: block_values(c, merge) })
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
        if v != null { let outer = at_line(c, on.pos); p = popped(c, v, on.pos)?; cl_line(c.b, outer); } else { p = value(expr(c, on, null)?); }
    }
    if c.term { return Ok(Place { .. }); }
    Ok(p)
}

// the value that patterns are compared with; Gone if the code there does not go on
fn matched(c: *Check, on: *Expr, pos: Pos) -> Result<Place, Fault> {
    let mut p = looked_at(c, on)?;
    if p.at == At::Gone { return Ok(p); }
    if let Kind::Ptr(e) = p.ty.kind && let Kind::Enum(_) = e.kind { p = follow(c, p, pos); }
    if is_int(p.ty) || is_bytes(p.ty) || p.ty == c.t.bool { return Ok(p); }
    if let Kind::Enum(_) = p.ty.kind { return Ok(p); }
    halt(c, on.pos, "`match` works on enums, integers, `bool` and text (`[u8]`), found `{}`", show(c, p.ty))
}

// Make the comparisons that lead to the block of the first pattern that takes the value. `other`: the place of an `else`, one
// more way, for what no pattern takes.
fn compare(c: *Check, from: Place, arms: [OnePat], other: Option<Pos>, pos: Pos) -> Result<Ways, Fault> {
    let a = c.a;
    let mut root = from;
    // nothing is compared, but the element is taken
    if root.at == At::Popped && let Pattern::Any = arms[0].pat[0] { root = value(take_popped(c, root.popped)); }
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
    let blocks = room::<u32>(a, names.len);
    for mut b in blocks { b = cl_block(c.b); }
    let mut tree = Tree { pos: pos, blocks: blocks, names: names, entries: room(a, names.len), .. };
    decide(c, &tree, rows, with_one(a, none(), Found { path: none(), place: root }), none())?;
    while tree.done < tree.nodes.len {
        let n = tree.nodes[tree.done][0];
        tree.done += 1;
        cl_switch(c.b, n.block);
        at_line(c, pos);
        decide(c, &tree, n.rows, n.known, n.facts)?;
    }
    for p in marks { if !has_pos(tree.used, p) { return fail(p, "never reached: the patterns above take all of its values"); } }
    if tree.missing.len > 0 {
        let list = keep(a, tree.missing[..min(tree.missing.len, 12)]);
        for mut m in list { m = format(room, a, "`{}`", m); }
        return halt(c, pos, "this `match` does not handle {}{} (`_ => ..` takes all others)", joined(a, list, ", "), if tree.missing.len > 12 { ", .." } else { "" });
    }
    Ok(Ways { names: names, entries: tree.entries })
}

// `let pattern = init else { .. };`: compared like a `match` with one arm and `_`. What follows the `let` is the arm.
fn let_else(c: *Check, l: *LetElse) -> Result<(), Fault> {
    let mut p = Place { .. };
    let mut open = OpenValue { ty: c.t.unit, open: Open::Firm };
    if let Some(t) = l.ty {
        let want = resolve(c, t)?;
        let got = expr(c, l.init, want)?;
        expect_ty(c, l.init.pos, want, got.ty, "initializer")?;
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
    enter(c, ways.entries[1][0].block);
    block(c, l.els, null)?;
    if !c.term { return fail(l.els_pos, "this `else` must leave: end it with `return`, `break` or `continue`"); }
    let new = enter_arm(c, ways.names[0], ways.entries[0], l.pos, true)?;
    open_locals(c, &l.pat, open.ty, open.open, new);
    for x in new { add_local(c, x); }
    Ok(())
}

// `x?`: the value of `Some` or `Ok`; `None` and `Err` are returned, in the type of this function.
fn try_expr(c: *Check, on: *Expr, pos: Pos) -> Result<V, Fault> {
    let p = looked_at(c, on)?;
    if p.at == At::Gone { return Ok(never(c)); }
    if !ours(p.ty) { return halt(c, pos, "`?` works on `Option<T>` and `Result<T, E>`, found `{}`", show(c, p.ty)); }
    let of = of_ty(p.ty);
    let name = of.g.e.name;
    let to = c.ret;
    if !is_ours(to, name) {
        let what: [u8] = if to == c.t.unit { "nothing" } else { format(room, c.a, "`{}`", show(c, to)) };
        return halt(c, pos, "`?` on `{}` needs a function that returns `{}`, this one returns {}", name, name, what);
    }
    let result = name == "Result";
    if result {
        let wanted = of_ty(to).list[1];
        if wanted != of.list[1] { return halt(c, pos, "`?` returns the error as it is: it is `{}`, and the function returns `{}`", show(c, of.list[1]), show(c, wanted)); }
    }
    let good = if result { 0 } else { 1 };
    let bad = 1 - good;
    let on_way = cl_block(c.b);
    let out = cl_block(c.b);
    if p.at == At::Popped { branch_popped(c, p.popped, on_way, out); } else {
        let tag = read_tag(c, p);
        branch(c, cl_icmp_imm(c.b, Cmp::Eq, tag, good), on_way, out);
    }
    enter(c, out);
    let mut vals: [u32] = none();
    if result && same_slots(p.ty, to) { vals = read(c, p).vals; } else {        // the registers of an `Err` are the same in both types
        if result { vals = read(c, value_in(c, p, step(bad, 0))).vals; }
        vals = pack(c, to, bad, vals).vals;
    }
    go(c, Exit::Return, vals);
    enter(c, on_way);
    Ok(read(c, value_in(c, p, step(good, 0))))
}
fn same_slots(x: *Ty, y: *Ty) -> bool {
    let Kind::Enum(d) = x.kind else { return false; };
    let Kind::Enum(e) = y.kind else { return false; };
    if d.info.slots.len != e.info.slots.len { return false; }
    for s in d.info.slots, t in e.info.slots { if s.at != t.at || s.m != t.m { return false; } }
    true
}

fn read_tag(c: *Check, p: Place) -> u32 {
    let Kind::Enum(e) = p.ty.kind else { return 0; };
    match p.at {
        At::Mem => cl_load(c.b, mach(e.tag), p.addr, p.off as i32, false),
        At::Vars => cl_get(c.b, p.ids[0]),
        _ => read(c, p).vals[0],
    }
}
// the number of a variant, in the order of the type of the tag
fn tag_number(e: *EnumTag, k: i64) -> i64 { ordered(e.tag, e.variants[k].number) }

// the numbers of a type in their order, which for a `u64` is not that of the i64 in which they are kept
fn ordered(ty: *Ty, x: i64) -> i64 { if ty.kind == Kind::U64 { x ^ 1i64 << 63 } else { x } }
fn number(c: *Check, ty: *Ty, x: i64) -> [u8] {
    if ty.kind == Kind::Bool { return if x != 0 { "true" } else { "false" }; }
    if ty.kind == Kind::U64 { format(room, c.a, "{}", ordered(ty, x) as u64) } else { format(room, c.a, "{}", x) }
}

fn is_any(p: *Pat) -> bool { match p { Pat::Any => true, _ => false } }
fn new_pat(c: *Check, p: Pat) -> Result<*Pat, Fault> { Ok(keep_one(c.a, p)) }

fn constant_in(c: *Check, e: *Expr, ty: *Ty) -> Result<i64, Fault> {
    if let ExprKind::Var(n) = e.kind && const_named(c.t, n) == null { return halt(c, e.pos, "`{}` is not a constant (`_` takes every other value)", n); }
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
            if let ExprKind::Block(b) = e.kind && ty == c.t.unit && b.stmts.len == 0 && b.tail == None { return new_pat(c, Pat::Any); }
            if let ExprKind::Str(s) = e.kind && is_bytes(ty) { return new_pat(c, Pat::Text(s)); }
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

struct Way { ranges: [Part], rows: [Row], facts: [Told], key: [i64] }       // key: of numbers, which rows take it
struct Part { range: i64, low: i64, high: i64 }

// Make the comparisons that find the first row whose tests all hold. What the first row looks at first is
// compared once, for all rows; then each outcome goes on with the rows that are left.
fn decide(c: *Check, tree: *Tree, rows: [Row], before: [Found], facts: [Told]) -> Result<(), Fault> {
    let a = c.a;
    if rows[0].tests.len == 0 { jump(c, arrive(c, tree, rows[0], before), none()); return Ok(()); }
    let path = rows[0].tests[0].path;
    let mut known = before;
    let place = look(c, &known, path, Some(tree.pos));
    let ty = place.ty;
    let looks = room::<[Alternative]>(a, rows.len);
    for mut to in looks, r in rows { for t in r.tests { if t.path == path { alternatives(a, t.pat, None, &to); } } }
    // `x | y`: nothing to compare, and the second is never reached
    if is_any(looks[0][0].pat) { return decide(c, tree, left(a, rows, looks, path, Value::Other), known, facts); }

    // the outcomes, in the order in which they are written, and one of the values of no outcome
    let mut ways: [Way] = none();
    let mut others: [[Told]] = none();
    let mut texts: [[u8]] = none();
    let mut whole = false;              // an enum or a `bool`: all values can be listed
    if let Kind::Enum(e) = ty.kind {
        whole = true;
        let seen = room::<bool>(a, e.variants.len);
        for all in looks { for x in all { if let Pat::Variant(k, _) = x.pat {
            if seen[k] { continue; }
            seen[k] = true;
            let n = tag_number(e, k);
            add(a, &ways, Way { ranges: with_one(a, none(), Part { range: 0, low: n, high: n }), rows: left(a, rows, looks, path, Value::Variant(k)), facts: with_one(a, facts, Told { path: path, fact: Fact::Variant(e, k) }), .. });
        } } }
        for is in seen, k in 0.. { if !is { add(a, &others, with_one(a, facts, Told { path: path, fact: Fact::Variant(e, k) })); } }
    } else if is_bytes(ty) {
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

    // where each outcome leads
    let mut cases: [Case] = none();
    let blocks = room::<u32>(a, ways.len);      // of the texts
    for w in ways, mut to in blocks {
        to = way(c, tree, w.rows, known, w.facts);
        for r in w.ranges { add(a, &cases, Case { low: r.low, high: r.high, to: to }); }
    }
    let rest = left(a, rows, looks, path, Value::Other);
    let mut any: Option<u32> = None;
    let mut last = false;               // a last `_` also takes what is no variant
    if rest.len > 0 { last = others.len > 0 || rest[0].tests.len == 0; }
    if last {
        // `A | B`: all that is left for these rows
        let list = room::<[u8]>(a, others.len);
        for mut to in list, f in others { to = missing(a, path, f); }
        any = Some(way(c, tree, rest, known, with_one(a, facts, Told { path: path, fact: Fact::Value(joined(a, list, " | ")) })));
    } else if others.len > 0 {
        if path.len == 0 && !whole { return halt(c, tree.pos, "a `match` on `{}` needs an arm `_ => ..` for all other values", show(c, ty)); }
        for f in others { add(a, &tree.missing, missing(a, none(), f)); }
    }
    let otherwise = if let Some(b) = any { b } else { tree.blocks[0] };        // (or there is an error)
    if place.at == At::Popped {
        let mut some = otherwise;
        let mut nothing = otherwise;
        for x in cases { if x.low == 1 { some = x.to; } else { nothing = x.to; } }
        branch_popped(c, place.popped, some, nothing);
        return Ok(());
    }
    if is_bytes(ty) {
        dispatch_text(c, read(c, place), texts, blocks, otherwise);
        return Ok(());
    }
    // Without `_` all values are handled, so what is not any of the others is the last. With --debug the tag of an enum is
    // checked: memory may hold anything.
    let mut to = if any == None { cases[cases.len - 1].to } else { otherwise };
    let checked = any == None && c.debug && ty != c.t.bool;
    if checked { to = cl_block(c.b); }
    let mut tag = ty;
    let mut x = 0u32;
    let mut some: [Case] = none();
    for k in cases { if k.to != to { add(a, &some, k); } }
    if let Kind::Enum(e) = ty.kind { x = read_tag(c, place); tag = e.tag; } else { x = read_one(c, place); }
    dispatch(c, x, tag, some, to);
    if checked {
        cl_cold(c.b, to);
        cl_switch(c.b, to);
        let y = widen(c, tag, x);
        call_host(c, c.host.match_failed, [y][..]);
        cl_trap(c.b);
    }
    Ok(())
}

// Go to the block of the case that x is in. Four or more targets whose values lie close together: a table of jumps.
// Otherwise: comparisons, in the order in which they are written. (low, high: as `ordered` gives them)
struct Case { low: i64, high: i64, to: u32 }
struct Run { first: i64, low: i64, high: i64, to: u32 }
fn dispatch(c: *Check, x: u32, ty: *Ty, cases: [Case], other: u32) {
    // neighbours that go to the same block are one range
    let order = room::<i64>(c.a, cases.len);
    for i in 0..cases.len {
        let mut k = i;
        while k > 0 && cases[order[k - 1]].low > cases[i].low { order[k] = order[k - 1]; k -= 1; }
        order[k] = i;
    }
    let mut runs: [Run] = none();
    for k in order {
        let x = cases[k];
        if runs.len > 0 {
            let r = &runs[runs.len - 1];
            if r.to == x.to && r.high + 1 == x.low { r.high = x.high; r.first = min(k, r.first); continue; }
        }
        add(c.a, &runs, Run { first: k, low: x.low, high: x.high, to: x.to });
    }
    let m = mach(ty);
    if runs.len >= 4 {
        let low = runs[0].low;
        let n = (runs[runs.len - 1].high - low) as u64;
        if n < 16 * runs.len as u64 {
            let n = n as i64 + 1;
            let from = ordered(ty, low);
            let mut i = if from == 0 { x } else { plus(c, x, -from) };
            if m == Mach::I64 {
                let table = cl_block(c.b);
                branch(c, cl_icmp_imm_u(c.b, Cmp::Ult, i, n), table, other);
                cl_switch(c.b, table);
                i = cl_convert(c.b, Conv::Ireduce, Mach::I32, i);
            } else if m != Mach::I32 { i = cl_convert(c.b, Conv::Uextend, Mach::I32, i); }
            let to = room::<u32>(c.a, n);
            for mut b in to { b = other; }
            for r in runs { for mut b in to[r.low - low..r.high - low + 1] { b = r.to; } }
            cl_table_jump(c.b, i, other, to.ptr, to.len);
            return;
        }
    }
    for i in 1..runs.len {
        let r = runs[i];
        let mut k = i;
        while k > 0 && runs[k - 1].first > r.first { runs[k] = runs[k - 1]; k -= 1; }
        runs[k] = r;
    }
    for r in runs, k in 0.. {
        let from = ordered(ty, r.low);
        let mut is = 0u32;
        if r.low == r.high { is = cl_icmp_imm(c.b, Cmp::Eq, x, from); } else {
            // low <= x <= high in one comparison
            let i = if from == 0 { x } else { plus(c, x, -from) };
            is = cl_icmp_imm(c.b, Cmp::Ule, i, r.high - r.low);
        }
        let next = if k + 1 == runs.len { other } else { cl_block(c.b) };
        branch(c, is, r.to, next);
        if next == other { return; }
        cl_switch(c.b, next);
    }
    jump(c, other, none());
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
        let new = Part { range: r, low: low, high: if i + 1 < cuts.len { cuts[i + 1] - 1 } else { 0x7FFF_FFFF_FFFF_FFFF } };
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
            add(a, ways, Way { ranges: with_one(a, none(), p), rows: rest, facts: with_one(a, facts, Told { path: path, fact: Fact::Value(number(c, ty, p.low)) }), key: key });
            continue;
        }
        old.ranges = with_one(a, old.ranges, p);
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

// Where to go with these rows: into the arm of the first if it has no tests left, otherwise to a block that goes on
// with them.
fn way(c: *Check, tree: *Tree, rows: [Row], known: [Found], facts: [Told]) -> u32 {
    if rows[0].tests.len == 0 { return arrive(c, tree, rows[0], known); }
    if let Some(b) = shared(c, tree, rows, known) { return b; }
    let b = cl_block(c.b);
    add(c.a, &tree.nodes, keep_one(c.a, Node { block: b, rows: rows, known: known, facts: facts }));
    b
}

// The value at `path`; of a pointer to an enum: the enum. `check`: with --debug, check the pointers on the way (not needed
// again once they were followed).
fn look(c: *Check, known: *[Found], path: Path, check: Option<Pos>) -> Place {
    for f in known[0] { if f.path == path { return f.place; } }
    let from = look(c, known, path[..path.len - 1], check);
    let mut p = value_in(c, from, path[path.len - 1]);
    if let Kind::Ptr(e) = p.ty.kind && let Kind::Enum(_) = e.kind { p = if let Some(pos) = check { follow(c, p, pos) } else { in_memory(e, read_one(c, p)) }; }
    if let Kind::Enum(_) = p.ty.kind { known[0] = with_one(c.a, known[0], Found { path: path, place: p }); }
    p
}

// one value of a variant
fn value_in(c: *Check, from: Place, at: i64) -> Place {
    let Kind::Enum(e) = from.ty.kind else { return from; };
    let f = &e.info.variants[step_variant(at)].fields[step_field(at)];
    if from.at == At::Popped { return value(popped_value(c, from.popped)); }
    if from.at == At::Mem { let mut p = from; p.ty = f.ty; p.off += f.at; return p; }
    let slots = read(c, from).vals;
    let mut all: [Leaf] = none();
    leaves(c.a, f.ty, f.at, &all);
    let vals = room::<u32>(c.a, all.len);
    for mut to in vals, l in all { to = unpack(c, e, slots, l); }
    value(V { ty: f.ty, vals: vals })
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

// Start an arm, with its names. A plain name gets the value that is there when the arm starts; `mut name` is the place
// itself. With `copies` (`let .. else`) all are variables of their own, and `mut` is an error.
fn enter_arm(c: *Check, names: [PatName], entries: [Entry], pos: Pos, copies: bool) -> Result<[*Local], Fault> {
    let mut out: [*Local] = none();
    if entries.len == 1 {
        let mut e = entries[0];
        enter(c, e.block);
        at_line(c, pos);
        for k in e.names {
            let v = name_value(c, &names[k], &e.known, copies, false)?;
            add(c.a, &out, name_local(c, &names[k], v.is_address, v.vals));
        }
        return Ok(out);
    }
    // each entry hands the values to the arm (of a `mut` name: the address)
    let arm = cl_block(c.b);
    for k in entries[0].names { if names[k].mutable { cl_param(c.b, arm, Mach::I64); } else { block_takes(c, arm, names[k].ty); } }
    for mut e in entries {
        enter(c, e.block);
        at_line(c, pos);
        let mut vals: [u32] = none();
        for k in e.names { add_all(c, &vals, name_value(c, &names[k], &e.known, copies, true)?.vals); }
        jump(c, arm, vals);
    }
    enter(c, arm);
    let vals = block_values(c, arm);
    let mut at = 0;
    for k in entries[0].names {
        let n = if names[k].mutable { 1 } else { leaf_count(names[k].ty) };
        add(c.a, &out, name_local(c, &names[k], names[k].mutable, vals[at..at + n]));
        at += n;
    }
    Ok(out)
}

// The value for a name, or the address of its place, if it is `mut` and the value is in memory. `memory`: if it is not,
// it is put there.
struct NameValue { is_address: bool, vals: [u32] }
fn name_value(c: *Check, n: *PatName, known: *[Found], copies: bool, memory: bool) -> Result<NameValue, Fault> {
    let from = look(c, known, n.path[..n.path.len - 1], None);
    let p = value_in(c, from, n.path[n.path.len - 1]);
    if n.mutable {
        if copies { return halt(c, n.pos, "no `mut` in the pattern of a `let .. else`: `{}` is a copy, so write `let mut {} = {};` after it", n.name, n.name, n.name); }
        if p.at == At::Mem {
            if !p.mutable { return halt(c, n.pos, "`{}` cannot be `mut`: declare `{}` with `{}`", n.name, p.name, how_mutable(c, p.name)); }
            return Ok(NameValue { is_address: true, vals: list1(c, plus(c, p.addr, p.off as i64)) });
        }
    }
    // (`mut` in a value that is in no variable: a variable of its own as well)
    let v = read(c, p);
    if n.mutable && memory { return Ok(NameValue { is_address: true, vals: list1(c, put_in_slot(c, v)) }); }
    Ok(NameValue { is_address: false, vals: v.vals })
}

fn name_local(c: *Check, n: *PatName, is_address: bool, vals: [u32]) -> *Local {
    if is_address { return keep_one(c.a, Local { name: n.name, ty: n.ty, mutable: true, mem: true, addr: vals[0], element: true, open: Open::Firm, .. }); }
    bind(c, n.name, n.ty, vals, n.mutable)
}

// The type of the first arm that has one of its own, when nothing is expected.
fn type_of_arms(c: *Check, arms: [Arm], names: [[PatName]]) -> *Ty {
    if arms.len == 0 { return null; }
    if !flexible(c, arms[0].body) { return null; }          // the first arm gives it
    for arm in arms, all in names {
        if let ExprKind::Block(b) = arm.body.kind && b.stmts.len > 0 { continue; }
        let outer = c.locals;
        for n in all { add_local(c, keep_one(c.a, Local { name: n.name, ty: n.ty, open: Open::Firm, .. })); }
        let ty = if flexible(c, arm.body) { null } else { type_of(c, arm.body) };
        c.locals = outer;
        if ty != null { return ty; }
    }
    null
}
