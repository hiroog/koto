// The bodies of functions: statements, places and expressions. In koto, what `FnCx` in src/codegen.rs does without the
// machine code, with the same names and order (the rules are told there). calls.k has operators and calls, matching.k
// `match`, generic.k functions with types as parameters, later.k numbers whose type is found later.
//
// An expression gives its type. Where the code does not go on, that is `!` and `c.term` is set.
use "lexer.k";
use "ast.k";
use "lists.k";
use "types.k";
use "walk.k";
use "check.k";
use "later.k";
use "generic.k";
use "matching.k";
use "calls.k";
use "../examples/arena.k";
use "../examples/names.k" as map;

struct Local {
    next: *Local,               // the one before
    name: [u8],
    ty: *Ty,
    mutable: bool,
    mem: bool,                  // in memory, not in registers: its address is taken, or it is indexed by a variable
    element: bool,              // an element in a `for`, or a value in a pattern
    func: *Func,                // a koto function that was given
    known: bool,                // only that function: it is no value
    open: Open,                 // the numbers in its type that are written without one
}

enum At {
    Gone,                       // no place: the code there does not go on
    Vars,                       // registers
    Mem,
    Lane,                       // of a vector in registers
    Val,                        // a temporary value
    Popped,                     // `v.pop()`, only while patterns or `?` look at it
}
struct Place {
    at: At,
    ty: *Ty,
    mutable: bool,
    name: [u8],                 // of the variable, if it has one
    off: u32,                   // where patterns look: which value it is (see `new_id` in matching.k)
    ids: [i64],
}
fn value(ty: *Ty) -> Place { Place { at: At::Val, ty: ty, .. } }
fn in_memory(ty: *Ty) -> Place { Place { at: At::Mem, ty: ty, mutable: true, .. } }
// a part of `p`
fn part_of(p: Place, ty: *Ty) -> Place { let mut q = p; q.ty = ty; q }

// What `x[..]` and `for _ in x` go over. Neither `n` nor `len`: a pointer.
struct Elements { elem: *Ty, n: Option<i64>, len: bool, ro: bool, name: [u8], unnamed: bool }       // elem: null if the code does not go on

struct Loop { cont: i64, exit: i64, breaks: i64, defers: i64 }
enum Exit { Nowhere, Return, Jump(i64, i64) }           // in a loop: with so many `defer`s still waiting
struct Deferred { body: *Block, locals: *Local, exits: [Exit] }
struct Inlined { f: *Func, pos: Pos }

// ---- names

fn resolve(c: *Check, x: *Type) -> Result<*Ty, Fault> { resolve_in(c.t, x, c.type_args) }

fn expect_ty(c: *Check, pos: Pos, want: *Ty, got: *Ty, what: [u8]) -> Result<(), Fault> {
    if want == got || got == c.t.never { return Ok(()); }
    halt(c, pos, "{}: expected `{}`, found `{}`{}", what, show(c, want), show(c, got), hint_for(want, got))
}
fn hint_for(want: *Ty, got: *Ty) -> [u8] {
    if let Kind::Slice(w) = want.kind {
        match got.kind {
            Kind::Array(g, _) => if g == w { return " (`x[..]` is a slice of the whole array `x`)"; },
            Kind::Ptr(g) => if g == w { return " (`p[0..n]` is a slice of `n` elements)"; },
            Kind::List(g) => if g == w { return " (`v[..]` is a slice of the elements of a `Vec`)"; },
            Kind::Slice(g) => if let Kind::List(x) = g.kind { if x == w { return " (of a pointer to a `Vec`, `v[0][a..b]` is a slice of the elements)"; } },
            _ => {}
        }
    }
    if let Kind::Ptr(w) = want.kind { if let Kind::Slice(g) = got.kind { if g == w { return " (`s.ptr` is the pointer in a slice `s`)"; } } }
    if ours(got) { if of_ty(got).list[0] == want { return " (get the value out with `?`, `let .. else` or `match`)"; } }
    ""
}

// one step of an access path from a local
enum Step { Field([u8]), Index, Payload }       // Payload: `match x { V(mut a) => .. }`: a is a place in x
// `name` with this path needs memory (if the path stays inside of the value)
struct MemUse { name: [u8], path: [Step] }

fn path_in_value(c: *Check, x: *Ty, path: [Step]) -> bool {
    let mut ty = x;
    for s in path {
        if let Kind::Vec(..) = ty.kind { ty = lane_ty(c.t, ty); continue; }
        match s {
            Step::Payload => { if let Kind::Enum(_) = ty.kind { return true; } return false; }
            Step::Index => { let Kind::Array(e, _) = ty.kind else { return false; }; ty = e; }
            Step::Field(f) => match ty.kind {
                Kind::List(_) => { if f != "len" { return false; } ty = c.t.i64; }
                Kind::Struct(x) => { let i = field_in(&x.info, f); if i < 0 { return false; } ty = x.info.fields[i].ty; }
                _ => return false,
            },
        }
    }
    true
}
fn field_in(s: *StructInfo, name: [u8]) -> i64 { for f in s.fields, i in 0.. { if f.name == name { return i; } } -1 }

struct Uses { c: *Check, all: [MemUse] }
fn mem_uses(c: *Check, body: Block) -> [MemUse] {
    let mut u = Uses { c: c, all: none() };
    walk_block(body, &u, mem_use);
    u.all
}
fn mem_use(u: *Uses, e: *Expr) {
    match e.kind {
        ExprKind::AddrOf(x) => add_use(u, x, None),
        ExprKind::Index(b, i) => if const_index(u.c, i) == None { add_use(u, b, Some(Step::Index)); },
        ExprKind::SliceOf(b, _, _) => add_use(u, b, Some(Step::Index)),
        ExprKind::Match(on, arms) => {
            for mut a in arms { if has_names(&a.pat, true) { add_use(u, on, Some(Step::Payload)); return; } }
        }
        _ => {}
    }
}
fn add_use(u: *Uses, e: *Expr, last: Option<Step>) {
    let a = u.c.a;
    let mut path: [Step] = none();
    let Some(name) = root_path(a, e, &path) else { return; };
    if let Some(s) = last { add(a, &path, s); }
    add(a, &u.all, MemUse { name: name, path: path });
}
fn root_path(a: *Arena, e: *Expr, path: *[Step]) -> Option<[u8]> {
    match e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Field(b, f) => { let n = root_path(a, b, path)?; add(a, path, Step::Field(f)); Some(n) }
        ExprKind::Index(b, _) => { let n = root_path(a, b, path)?; add(a, path, Step::Index); Some(n) }
        _ => None,
    }
}
// does the pattern have names (that are `mut`)?
fn has_names(p: *Pattern, only_mut: bool) -> bool {
    match p {
        Pattern::Name(_, mutable) => mutable || !only_mut,
        Pattern::Variant(v) => { for mut f in v.fields { if has_names(&f.pat, only_mut) { return true; } } false }
        Pattern::Or(all) => { for mut x in all { if has_names(&x.pat, only_mut) { return true; } } false }
        _ => false,
    }
}

// an index known at compile time: a literal or a constant
fn const_index(c: *Check, e: *Expr) -> Option<i64> {
    match e.kind {
        ExprKind::Int(k, _, _) => Some(k),
        ExprKind::Var(n) => {
            let k = const_named(c.t, n);
            if k == null { return None; }
            match k.v { Const::Int(x) => if is_int(k.ty) { Some(x) } else { None }, _ => None }
        }
        _ => None,
    }
}

// a new local
fn bind(c: *Check, name: [u8], ty: *Ty, mutable: bool) -> *Local {
    let mut mem = false;
    if ty != c.t.text { for u in c.uses { if u.name == name && path_in_value(c, ty, u.path) { mem = true; break; } } }
    keep_one(c.a, Local { name: name, ty: ty, mutable: mutable, mem: mem, .. })
}
fn add_local(c: *Check, l: *Local) { l.next = c.locals; c.locals = l; }
fn lookup(c: *Check, name: [u8]) -> *Local {
    let mut l = c.locals;
    while l != null { if l.name == name { return l; } l = l.next; }
    null
}
fn known_local(c: *Check, name: [u8], ty: *Ty, f: *Func) -> *Local { keep_one(c.a, Local { name: name, ty: ty, func: f, known: true, .. }) }

fn is_unknown(f: *Func) -> bool { f.def == null && !f.c }
// the first parameter that is a function which has to be given by its name, and is not given
fn missing_fn(f: *Func) -> i64 {
    for x in f.params, k in 0.. {
        let mut given = false;
        if k < f.given.len { given = f.given[k] != null; }
        if !given && only_by_name(x) { return k; }
    }
    -1
}

// ---- functions

fn function(c: *Check, f: *Func) -> Result<(), Fault> {
    let def = f.def;
    c.def = def;
    c.type_args = f.type_args;
    c.ret = f.ret;
    c.used = f.used;
    c.expanded = none();
    c.inside = none();
    c.loops = none();
    c.defers = none();
    c.locals = null;
    c.as_arg = false;
    c.term = false;
    c.uses = mem_uses(c, def.body);
    for p in def.params, ty in f.params, i in 0.. {
        if i < f.given.len { if f.given[i] != null { add_local(c, known_local(c, p.name, ty, f.given[i])); continue; } }
        let l = bind(c, p.name, ty, p.mutable);
        // only the types are checked here: any function of this type
        if let Kind::FnPtr(ps, r) = ty.kind { if def.inlined || f.by_name && only_by_name(ty) { l.func = keep_one(c.a, Func { name: p.name, params: ps, ret: r, .. }); } }
        add_local(c, l);
    }
    let v = block_to(c, def.body, f.ret, Exit::Return)?;
    if !c.term { ends_with_value(c, f, v)?; }
    Ok(())
}
// the body ends, with a value of the type `v`
fn ends_with_value(c: *Check, f: *Func, v: *Ty) -> Result<(), Fault> {
    let pos = if let Some(x) = f.def.body.tail { x.pos } else { f.def.pos };
    if f.ret == c.t.never { return halt(c, pos, "function `{}` must not return (`-> !`): end it with a `loop` without `break`, or a call that does not return", f.def.name); }
    if v != f.ret { return halt(c, pos, "function `{}` must return `{}`, but its body ends with `{}`", f.name, show(c, f.ret), show(c, v)); }
    Ok(())
}

fn has_exit(all: [Exit], x: Exit) -> bool { for y in all { if x == y { return true; } } false }

// leave for `to`, by way of the last `defer` that waits inside of it
fn go(c: *Check, to: Exit) {
    let outside = match to { Exit::Jump(_, n) => n, _ => 0 };
    if c.defers.len > outside {
        let d = c.defers[c.defers.len - 1];
        if !has_exit(d.exits, to) { add(c.a, &d.exits, to); }
    }
    c.term = true;
}

fn run_deferred(c: *Check, d: *Deferred) -> Result<(), Fault> {
    let hidden = c.locals;
    c.locals = d.locals;
    let v = block(c, d.body[0], null)?;
    if let Some(x) = d.body.tail { dropped(c, v, x)?; }
    c.locals = hidden;
    Ok(())
}

// The end of a block with `defer`s, those after the first `from`. A `defer` is checked once for each way that leads
// through it, as code is made for each.
fn end_deferred(c: *Check, from: i64, v: *Ty, to: Exit) -> Result<(), Fault> {
    let mut then = to;
    if v != (if to == Exit::Return { c.ret } else { c.t.unit }) { then = Exit::Nowhere; }
    let mut unseen = c.defers.len;              // those from here on have been checked
    while !c.term && unseen > from {
        let d = c.defers[unseen - 1];
        // from here on it is the same as for a `return` (or `continue`)
        if then != Exit::Nowhere && has_exit(d.exits, then) { c.term = true; break; }
        run_deferred(c, d)?;
        unseen -= 1;
    }
    let term = c.term;
    while c.defers.len > from {
        let d = c.defers[c.defers.len - 1];
        c.defers = c.defers[..c.defers.len - 1];
        for x in d.exits {
            c.term = false;
            run_deferred(c, d)?;
            if !c.term { go(c, x); }
        }
        if d.exits.len == 0 && c.defers.len < unseen { c.term = false; run_deferred(c, d)?; }       // it never runs
    }
    c.term = term;
    Ok(())
}

fn block(c: *Check, b: Block, exp: *Ty) -> Result<*Ty, Fault> { block_to(c, b, exp, Exit::Nowhere) }

// `then`: where the program goes after the block, if that is known
fn block_to(c: *Check, b: Block, exp: *Ty, then: Exit) -> Result<*Ty, Fault> {
    let locals = c.locals;
    let defers = c.defers.len;
    for s in b.stmts {
        if c.term { break; }
        stmt(c, s)?;
    }
    let mut v = c.t.unit;
    if !c.term { if let Some(x) = b.tail { v = expr(c, x, exp)?; } }
    if c.term { v = c.t.never; }
    if c.defers.len > defers { end_deferred(c, defers, v, then)?; }
    c.locals = locals;
    Ok(if c.term { c.t.never } else { v })
}

// the body of a loop: how many `break`s are in it
fn round(c: *Check, body: Block) -> Result<i64, Fault> {
    let id = new_id(c);
    let defers = c.defers.len;
    add(c.a, &c.loops, Loop { cont: id, exit: new_id(c), breaks: 0, defers: defers });
    let v = block_to(c, body, null, Exit::Jump(id, defers))?;
    let done = c.loops[c.loops.len - 1];
    c.loops = c.loops[..c.loops.len - 1];
    if let Some(x) = body.tail { dropped(c, v, x)?; }
    Ok(done.breaks)
}

// The value of `e`, of type `ty`, is not used: not allowed for a `Result`.
fn dropped(c: *Check, ty: *Ty, e: *Expr) -> Result<(), Fault> {
    if !is_ours(ty, "Result") { return Ok(()); }
    halt(c, end_of(e), "this `{}` may be an `Err`, and nothing looks at it: hand it on with `?`, use `match` or `if let`, or write `let _ = ..;` to ignore it", show(c, ty))
}
// where the value is written
fn end_of(e: *Expr) -> Pos {
    match e.kind {
        ExprKind::Block(b) => if let Some(x) = b.tail { return end_of(x); },
        ExprKind::If { then, .. } => if let Some(x) = then.tail { return end_of(x); },
        ExprKind::Match(_, arms) => if arms.len > 0 { return end_of(arms[0].body); },
        ExprKind::Chain(x, _) => return end_of(x),
        _ => {}
    }
    e.pos
}

// ---- statements

fn not_range<T>(c: *Check, pos: Pos, ty: *Ty) -> Result<T, Fault> { halt(c, pos, "for-range must be over integers, found `{}`", show(c, ty)) }

fn stmt(c: *Check, s: Stmt) -> Result<(), Fault> {
    let t = c.t;
    match s {
        Stmt::Let { name, mutable, ty, init, pos } => {
            let mut declared: *Ty = null;
            let mut o = Opened { .. };
            if let Some(x) = ty { declared = resolve(c, x)?; } else { o = open_number(c); }
            let v = match expr(c, init, if declared != null { declared } else { o.known }) { Ok(v) => v, Err(e) => return first_value_error(c, e, o) };
            if c.term { return Ok(()); }
            if declared != null { expect_ty(c, init.pos, declared, v, format(room, c.a, "initializer of `{}`", name))?; }
            if v == t.unit && c.type_args.len == 0 { return halt(c, pos, "`{}` would have type `()`", name); }      // (a `T` may be `()`)
            let l = bind(c, name, v, mutable);
            if declared == null { l.open = opened(c, o.k, [init][..], v); }
            add_local(c, l);
        }
        Stmt::LetElse(l) => let_else(c, l)?,
        Stmt::Assign { target, op, value, pos } => {
            let p = place(c, target)?;
            if p.at == At::Gone { return fail(target.pos, "left side of assignment is not assignable"); }
            if c.term { return Ok(()); }
            assignable(c, p, target.pos, pos)?;
            let mut v = expr_like(c, value, p.ty, target)?;
            if c.term { return Ok(()); }
            if let Some(x) = op { v = binop_values(c, x, p.ty, v, pos)?; }
            expect_ty(c, value.pos, p.ty, v, "assignment")?;
        }
        Stmt::Expr(e) => { let v = expr(c, e, null)?; dropped(c, v, e)?; }
        Stmt::Ended(e) => {
            let v = expr(c, e, null)?;
            dropped(c, v, e)?;
            if !c.term && v != t.unit { return halt(c, e.pos, "this statement ends after its `}}`, and its value (`{}`) would be lost: write `( )` around it to go on with the value, or `;` after it", show(c, v)); }
        }
        Stmt::While { cond, body } => {
            let v = expr(c, cond, t.bool)?;
            if c.term { return Ok(()); }
            expect_ty(c, cond.pos, t.bool, v, "while condition")?;
            round(c, body)?;
            c.term = false;
        }
        Stmt::Loop { body } => { let breaks = round(c, body)?; c.term = breaks == 0; }
        Stmt::For { var, start, end, body, pos } => {
            // an untyped literal start takes the type of the end
            let o = open_number(c);
            let mut s = t.never;
            let mut e = t.never;
            if o.known != null {
                s = match expr(c, start, o.known) { Ok(v) => v, Err(x) => return first_value_error(c, x, o) };
                e = match expr(c, end, o.known) { Ok(v) => v, Err(x) => return first_value_error(c, x, o) };
            } else if is_untyped_literal(start) && !is_untyped_literal(end) {
                e = expr(c, end, null)?;
                if c.term { return Ok(()); }
                s = expr(c, start, e)?;
            } else {
                s = expr(c, start, type_from(c, start, end))?;
                if c.term { return Ok(()); }
                e = expr_like(c, end, s, start)?;
            }
            if c.term { return Ok(()); }
            if !is_int(s) { return not_range(c, pos, s); }
            expect_ty(c, end.pos, s, e, "range end")?;
            let open = opened(c, o.k, [start, end][..], s);
            let outer = c.locals;
            add_local(c, keep_one(c.a, Local { name: var, ty: s, open: open, .. }));
            round(c, body)?;
            c.locals = outer;
            c.term = false;
        }
        Stmt::ForEach { items, body, .. } => for_each(c, items, body)?,
        Stmt::Break(pos) | Stmt::Continue(pos) => {
            if c.loops.len == 0 { return fail(pos, "`break`/`continue` outside of a loop"); }
            let l = &c.loops[c.loops.len - 1];
            let is_break = match s { Stmt::Break(_) => true, _ => false };
            if is_break { l.breaks += 1; }
            go(c, Exit::Jump(if is_break { l.exit } else { l.cont }, l.defers));
        }
        Stmt::Defer(body, _) => add(c.a, &c.defers, keep_one(c.a, Deferred { body: body, locals: c.locals, exits: none() })),
        Stmt::Return(e, pos) => {
            let mut v = t.unit;
            let mut at = pos;
            if let Some(x) = e { v = expr(c, x, c.ret)?; at = x.pos; }
            if c.term { return Ok(()); }
            expect_ty(c, at, c.ret, v, "return value")?;
            go(c, Exit::Return);
        }
    }
    Ok(())
}

fn for_each(c: *Check, items: [ForItem], body: Block) -> Result<(), Fault> {
    let mut names: [*Local] = none();
    let mut first: Option<Elements> = None;
    for it in items {
        let o = open_number(c);
        if it.number {
            let v = match expr(c, it.over, o.known) { Ok(v) => v, Err(e) => return first_value_error(c, e, o) };
            if c.term { return Ok(()); }
            if !is_int(v) { return not_range(c, it.over.pos, v); }
            let open = opened(c, o.k, [it.over][..], v);
            add(c.a, &names, keep_one(c.a, Local { name: it.name, ty: v, open: open, .. }));
            continue;
        }
        let ExprKind::SliceOf(base, _, _) = it.over.kind else { continue; };
        let e = match elements(c, base, true, o.known, "a `for` goes over arrays, slices and ranges (`a..b`)") { Ok(e) => e, Err(x) => return first_value_error(c, x, o) };
        if e.elem == null { return Ok(()); }
        sized(c, e.elem, base.pos)?;
        if it.mutable && e.ro { return halt(c, it.pos, "`{}` cannot be `mut`: declare `{}` with `{}`", it.name, e.name, how_mutable(c, e.name)); }
        if it.mutable && e.unnamed { return halt(c, it.pos, "`{}` cannot be `mut`: the array has no name, so nothing could read what is stored in it", it.name); }
        if !e.len && e.n == None {
            if has_length(e.elem) { return halt(c, base.pos, "this is a pointer to a `{}`: go over what it points to (`p[0]`)", show(c, e.elem)); }
            return fail(base.pos, "a pointer does not know how many elements there are: go over a slice of it (`p[0..n]`)");
        }
        if let Some(f) = first {
            if let Some(n) = f.n { if let Some(m) = e.n { if n != m { return halt(c, base.pos, "this `for` goes over {} elements, but here the length is {}", n, m); } } }
        } else { first = Some(e); }
        let open = opened(c, o.k, [base][..], e.elem);
        add(c.a, &names, keep_one(c.a, Local { name: it.name, ty: e.elem, mutable: it.mutable, mem: true, element: true, open: open, .. }));
    }
    let outer = c.locals;
    for l in names { add_local(c, l); }
    round(c, body)?;
    c.locals = outer;
    c.term = false;
    Ok(())
}

fn assignable(c: *Check, p: Place, at: Pos, pos: Pos) -> Result<(), Fault> {
    if p.at == At::Val { return fail(at, "cannot assign to a temporary value"); }
    if p.at == At::Popped || p.mutable { return Ok(()); }
    halt(c, pos, "cannot assign to `{}`: declare it with `{}`", p.name, if p.at == At::Mem { how_mutable(c, p.name) } else { "let mut" })
}

// how to declare the immutable `name` to make it assignable
fn how_mutable(c: *Check, name: [u8]) -> [u8] {
    let l = lookup(c, name);
    if l == null { return "static mut"; }
    if l.element { "for mut" } else { "let mut" }
}

// ---- places (things that can be read and assigned)

fn is_place(e: *Expr) -> bool {
    match e.kind {
        ExprKind::Var(_) | ExprKind::Index(..) => true,
        ExprKind::Field(b, _) => is_place(b),
        _ => false,
    }
}

fn place(c: *Check, e: *Expr) -> Result<Place, Fault> {
    let t = c.t;
    match e.kind {
        ExprKind::Var(name) => {
            let l = lookup(c, name);
            if l != null {
                if l.known { return halt(c, e.pos, "`{}` is a koto function here, not a value: it can be called, or given to an `fn` that is not `extern`", name); }
                if l.ty == t.text { return halt(c, e.pos, "`{}` is a `Format`: it can only stand where a format string does, for a `{{}}`, or as the argument for another `Format`", name); }
                return Ok(Place { at: if l.mem { At::Mem } else { At::Vars }, ty: l.ty, mutable: l.mutable, name: name, .. });
            }
            let s = static_named(c, name);
            if s != null { return Ok(Place { at: At::Mem, ty: s.ty, mutable: s.mutable, name: name, .. }); }
            let k = const_named(t, name);
            if k != null { return Ok(value(k.ty)); }
            let f = fn_named(c, name);
            if f == null { return halt(c, e.pos, "unknown variable `{}`", name); }
            if !f.c { return halt(c, e.pos, "`{}` uses koto's own calling convention; only an `extern fn` can be used as a function pointer (an `fn` that is not `extern` can take any function as an argument)", name); }
            Ok(value(fn_of_ty(t, f.params, f.ret)))
        }
        ExprKind::Field(base, name) => {
            let p = place(c, base)?;
            if p.at == At::Gone { return Ok(p); }
            field_place(c, p, name, e.pos)
        }
        ExprKind::Index(base, idx) => {
            let mut p = Place { .. };
            if is_place(base) {
                p = place(c, base)?;
                if p.at == At::Gone { return Ok(p); }
            } else {
                p = value(expr(c, base, null)?);
                if c.term { return Ok(Place { .. }); }
            }
            let mut elem = p.ty;
            match p.ty.kind {
                Kind::Vec(_, n) => {
                    if let ExprKind::Int(k, _, _) = idx.kind { if k >= 0 && k < n as i64 { return Ok(lane_place(c, p)); } }
                    return halt(c, idx.pos, "vector lane index must be a constant 0..{}", n - 1);
                }
                Kind::Array(x, n) => return array_index(c, p, x, n, idx),
                Kind::Ptr(x) | Kind::Slice(x) | Kind::List(x) => elem = x,
                _ => return halt(c, base.pos, "only pointers, arrays and slices can be indexed, found `{}`", show(c, p.ty)),
            }
            sized(c, elem, base.pos)?;
            let i = expr(c, idx, t.i64)?;
            if c.term { return Ok(Place { .. }); }
            if !is_int(i) { return halt(c, idx.pos, "index must be an integer, found `{}`", show(c, i)); }
            Ok(in_memory(elem))
        }
        _ => Ok(Place { .. }),
    }
}

// (for errors: such a thing knows how many elements it has, a pointer to it does not)
fn has_length(x: *Ty) -> bool { match x.kind { Kind::Array(..) | Kind::Slice(_) | Kind::List(_) => true, _ => false } }

// An argument. Only here can it be a slice of an array that has no name.
fn arg(c: *Check, e: *Expr, want: *Ty) -> Result<*Ty, Fault> {
    c.as_arg = match e.kind { ExprKind::SliceOf(base, _, _) => !is_place(base), _ => false };
    expr(c, e, want)
}

// The elements that `base` has or points to. `other` is the error for a value without elements. `unnamed`: an array may
// be a value; its elements are of the type `want`, if that is known.
fn elements(c: *Check, base: *Expr, unnamed: bool, want: *Ty, other: [u8]) -> Result<Elements, Fault> {
    let mut p = Place { .. };
    if is_place(base) { p = place(c, base)?; } else {
        let mut exp: *Ty = null;
        if unnamed && want != null {
            match base.kind {
                ExprKind::ArrayLit(all) => exp = array_of(c.t, want, all.len as u32),
                ExprKind::ArrayRepeat(_, n) => { if let Ok(n) = array_len(c.t, n, c.type_args) { exp = array_of(c.t, want, n); } }
                _ => {}
            }
        }
        p = value(expr(c, base, exp)?);
        if c.term { p = Place { .. }; }
    }
    if p.at == At::Gone { return Ok(Elements { .. }); }
    match p.ty.kind {
        Kind::Array(e, n) => {
            if unnamed && p.at == At::Val { return Ok(Elements { elem: e, n: Some(n as i64), unnamed: true, .. }); }
            if p.at != At::Mem { return fail(base.pos, "cannot take a slice of a temporary array, except as an argument (store it in a variable first)"); }
            Ok(Elements { elem: e, n: Some(n as i64), ro: !p.mutable, name: p.name, .. })
        }
        Kind::Slice(e) | Kind::List(e) => Ok(Elements { elem: e, len: true, .. }),
        Kind::Ptr(e) => { sized(c, e, base.pos)?; Ok(Elements { elem: e, .. }) }
        _ => halt(c, base.pos, "{}, found `{}`", other, show(c, p.ty)),
    }
}

// one end of a slice: its value, if that is known
struct End { given: bool, known: Option<i64> }
fn slice_end(c: *Check, e: Option<*Expr>, otherwise: Option<i64>) -> Result<End, Fault> {
    let Some(x) = e else { return Ok(End { given: false, known: otherwise }); };
    let v = expr(c, x, c.t.i64)?;
    if c.term { return Ok(End { .. }); }
    if !is_int(v) { return halt(c, x.pos, "the ends of a slice must be integers, found `{}`", show(c, v)); }
    let mut known = const_index(c, x);
    if let Err(_) = no_hidden_const(c, x) { known = None; }
    Ok(End { given: true, known: known })
}

// `x[from..to]`
fn slice_of(c: *Check, base: *Expr, from: Option<*Expr>, to: Option<*Expr>, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let as_arg = c.as_arg;
    c.as_arg = false;
    let mut want: *Ty = null;
    if exp != null { if let Kind::Slice(x) = exp.kind { want = x; } }
    let e = elements(c, base, as_arg, want, "only arrays, slices and pointers have slices")?;
    if e.elem == null { return Ok(c.t.never); }
    if e.n == None && !e.len && to == None {
        if has_length(e.elem) { return halt(c, pos, "this is a pointer to a `{}`: take the slice of what it points to (`p[0][a..]`)", show(c, e.elem)); }
        return fail(pos, "a pointer does not know how many elements there are: write where the slice ends (`p[0..n]`)");
    }
    let a = slice_end(c, from, Some(0))?;
    if c.term { return Ok(c.t.never); }
    let b = slice_end(c, to, e.n)?;
    if c.term { return Ok(c.t.never); }
    if let Some(low) = a.known { if let Some(high) = b.known {
        let mut bad = low < 0 || low > high;
        let mut of: [u8] = "";
        if let Some(n) = e.n { if high > n { bad = true; } of = format(room, c.a, " for `[{}; {}]`", show(c, e.elem), n); }
        if bad { return halt(c, pos, "range {}..{} is out of bounds{}", low, high, of); }
    } }
    Ok(slice_of_ty(c.t, e.elem))
}

// what the pointer `p` points to
fn follow(p: Place) -> Place { let Kind::Ptr(e) = p.ty.kind else { return p; }; in_memory(e) }

// `base.name`: a struct field or a vector lane; through a pointer, `p.x` means `p[0].x`
fn field_place(c: *Check, from: Place, name: [u8], pos: Pos) -> Result<Place, Fault> {
    let mut p = from;
    if let Kind::Ptr(e) = p.ty.kind { match e.kind { Kind::Struct(_) | Kind::Vec(..) | Kind::Slice(_) | Kind::List(_) => p = follow(p), _ => {} } }
    match p.ty.kind {
        Kind::Vec(..) => match name {
            "x" | "y" | "z" | "w" => Ok(lane_place(c, p)),
            _ => halt(c, pos, "vector `{}` has no lane `{}` (lanes: x y z w or [k])", show(c, p.ty), name),
        },
        Kind::List(e) => match name {
            "ptr" => Ok(value(ptr_to(c.t, e))),
            "len" => Ok(part_of(p, c.t.i64)),
            "cap" => Ok(value(c.t.i64)),
            _ => halt(c, pos, "a `Vec` has `.ptr`, `.len` and `.cap`, no `{}`", name),
        },
        // read-only: a different slice is made with `s[a..b]`
        Kind::Slice(e) => match name {
            "ptr" => Ok(value(ptr_to(c.t, e))),
            "len" => Ok(value(c.t.i64)),
            _ => halt(c, pos, "a slice has `.ptr` and `.len`, no `{}`", name),
        },
        Kind::Enum(_) => halt(c, pos, "`{}` is an enum: get at its values with `match`", show(c, p.ty)),
        Kind::Struct(s) => {
            let i = field_in(&s.info, name);
            if i >= 0 { return Ok(part_of(p, s.info.fields[i].ty)); }
            if s.info.opaque { return halt(c, pos, "the fields of `{}` are not known (`struct {};`)", s.info.name, s.info.name); }
            halt(c, pos, "struct `{}` has no field `{}`", s.info.name, name)
        }
        _ => halt(c, pos, "`{}` has no field `{}` (not a struct)", show(c, p.ty), name),
    }
}

// Array lengths and constant indices are found by name, without looking at the locals: a local with the name of a
// constant must not silently mean the constant.
struct Hidden { c: *Check, found: *Expr }
fn no_hidden_const(c: *Check, e: *Expr) -> Result<(), Fault> {
    let mut h = Hidden { c: c, found: null };
    walk_expr(e, &h, is_hidden);
    if h.found == null { return Ok(()); }
    let ExprKind::Var(n) = h.found.kind else { return Ok(()); };
    halt(c, h.found.pos, "the variable `{}` hides the constant `{}` here: rename it", n, n)
}
fn is_hidden(h: *Hidden, e: *Expr) { if let ExprKind::Var(n) = e.kind { if const_named(h.c.t, n) != null && lookup(h.c, n) != null { h.found = e; } } }

// `a[i]` on an array: a variable index needs it in memory
fn array_index(c: *Check, p: Place, elem: *Ty, n: u32, idx: *Expr) -> Result<Place, Fault> {
    if let Some(k) = const_index(c, idx) {
        no_hidden_const(c, idx)?;
        if k < 0 || k >= n as i64 { return halt(c, idx.pos, "index {} is out of bounds for `[{}; {}]`", k, show(c, elem), n); }
        return Ok(part_of(p, elem));
    }
    if p.at != At::Mem { return fail(idx.pos, "a temporary array can only be indexed by a constant (store it in a variable first)"); }
    let i = expr(c, idx, c.t.i64)?;
    if c.term { return Ok(Place { .. }); }
    if !is_int(i) { return halt(c, idx.pos, "index must be an integer, found `{}`", show(c, i)); }
    Ok(part_of(p, elem))
}

fn lane_place(c: *Check, p: Place) -> Place {
    let mut q = part_of(p, lane_ty(c.t, p.ty));
    if p.at == At::Vars { q.at = At::Lane; }
    q
}

// ---- expressions

// `exp` is the type the context wants, or null: it types literals, and any `*T` becomes `*void` where that is wanted
fn expr(c: *Check, e: *Expr, exp: *Ty) -> Result<*Ty, Fault> {
    let mut v = expr_as_written(c, e, exp)?;
    if exp != null {
        if let Kind::Ptr(w) = exp.kind { if let Kind::Ptr(_) = v.kind { if w == c.t.void { v = exp; } } }
        if exp != v { v = needed(c, e, v, exp); }
    }
    if c.log != null { c.log.format("{}:{}:{} {}\n", e.pos.file, e.pos.line, e.pos.col, show(c, v)); }
    Ok(v)
}

// does this name mean a `const` without a type here?
fn is_untyped(c: *Check, name: [u8]) -> bool {
    let k = const_named(c.t, name);
    if k == null { return false; }
    k.untyped != null && lookup(c, name) == null
}

fn expr_as_written(c: *Check, e: *Expr, exp: *Ty) -> Result<*Ty, Fault> {
    let t = c.t;
    if let ExprKind::Var(n) = e.kind {
        if is_untyped(c, n) {
            // like a literal: in all lanes where a vector is wanted
            let lane = if exp != null { lane_ty(t, exp) } else { null };
            let k = const_expr(t, e, if lane != null { lane } else { exp }, none())?;
            return Ok(if lane != null && lane == k.ty { exp } else { k.ty });
        }
    }
    if is_place(e) {
        let p = place(c, e)?;
        return Ok(if c.term { t.never } else { p.ty });
    }
    match e.kind {
        ExprKind::Int(v, suffix, digits) => int_lit(c, v, suffix, digits, exp, e.pos),
        ExprKind::Float(_, suffix) => {
            if let Some(s) = suffix { return Ok(num_ty(t, s)); }
            if exp == null { return Ok(t.f64); }
            if let Kind::Vec(l, _) = exp.kind { if l == Lane::F32 { return Ok(exp); } }
            Ok(if is_float(exp) { exp } else { t.f64 })
        }
        ExprKind::Str(_) => {
            if exp != null { if is_bytes(exp) { return Ok(exp); } }
            Ok(ptr_to(t, t.u8))
        }
        ExprKind::Bool(_) => Ok(t.bool),
        ExprKind::Null => {
            if exp == null { return fail(e.pos, "the pointer type of `null` is not known here (write `null as *T`, or give the variable a type)"); }
            match exp.kind { Kind::Ptr(_) | Kind::FnPtr(..) => Ok(exp), _ => halt(c, e.pos, "`null` is a pointer, but `{}` is needed here", show(c, exp)) }
        }
        ExprKind::Var(_) | ExprKind::Index(..) => Ok(t.never),
        ExprKind::SliceOf(base, from, to) => slice_of(c, base, from, to, exp, e.pos),
        ExprKind::Field(base, name) => {
            // field of a non-place value
            let v = expr(c, base, null)?;
            if c.term { return Ok(t.never); }
            Ok(field_place(c, value(v), name, e.pos)?.ty)
        }
        ExprKind::AddrOf(x) => {
            if let ExprKind::SliceOf(..) = x.kind { return fail(e.pos, "a slice is written without `&`: `x[..]`"); }
            if !is_place(x) { return fail(e.pos, "`&` needs a variable, a field or an element"); }
            let p = place(c, x)?;
            if c.term { return Ok(t.never); }
            match p.at {
                At::Mem => Ok(ptr_to(t, p.ty)),
                At::Vars | At::Lane => halt(c, e.pos, "cannot take the address of `{}` (a `for` loop variable lives in a register)", p.name),
                _ => fail(e.pos, "cannot take the address of a temporary value (a constant or a call result)"),
            }
        }
        ExprKind::ArrayLit(all) => {
            let mut ty: *Ty = null;
            if exp != null { if let Kind::Array(x, n) = exp.kind {
                if n as i64 != all.len { return wrong_count(c, e.pos, n, all.len); }
                ty = x;
            } }
            // no type from outside: the first element that has one of its own gives it
            if ty == null { for x in all[1..] { if !flexible(c, x) { ty = type_from(c, all[0], x); break; } } }
            for x in all {
                let v = if ty != null { expr_like(c, x, ty, all[0])? } else { expr(c, x, null)? };
                if c.term { return Ok(t.never); }
                if ty != null { expect_ty(c, x.pos, ty, v, "array element")?; } else { ty = v; }
            }
            Ok(array_of(t, ty, all.len as u32))
        }
        ExprKind::ArrayRepeat(x, n) => {
            let mut want: *Ty = null;
            if exp != null { if let Kind::Array(w, _) = exp.kind { want = w; } }
            let v = expr(c, x, want)?;
            if c.term { return Ok(t.never); }
            if want != null { expect_ty(c, x.pos, want, v, "array element")?; }
            no_hidden_const(c, n)?;
            Ok(array_of(t, v, array_len(t, n, c.type_args)?))
        }
        ExprKind::Unary(op, x) => {
            // `-128` is one literal (so it fits in i8), not the negation of 128
            if op == UnOp::Neg { if let ExprKind::Int(v, suffix, digits) = x.kind { if digits == Digits::Decimal { return int_lit(c, -v, suffix, digits, exp, e.pos); } } }
            let v = expr(c, x, exp)?;
            if c.term { return Ok(t.never); }
            let ok = match v.kind {
                Kind::Vec(l, _) => if op == UnOp::Neg { l != Lane::Mask } else { l != Lane::F32 },
                Kind::Bool => op == UnOp::Not,
                _ => is_int(v) || is_float(v) && op == UnOp::Neg,
            };
            if !ok { return halt(c, e.pos, "cannot apply {} to `{}`", op, show(c, v)); }
            Ok(v)
        }
        ExprKind::Binary(op, l, r) => binary(c, op, l, r, exp, e.pos),
        ExprKind::Cast(x, to) => {
            let to = resolve(c, to)?;
            let v = expr(c, x, match x.kind { ExprKind::Null => to, _ => null })?;
            if c.term { return Ok(t.never); }
            cast(c, v, to, e.pos)
        }
        ExprKind::StructLit { name, fields, rest } => {
            let mut early = Inferred { .. };        // the values, if they had to tell the types
            match struct_named(t, name, exp) {
                Which::Known(x, _) => { if let Kind::Struct(s) = x.kind { if !s.def.opaque { early.ty = x; } } }
                Which::Open(g, _) => { early = infer_struct(c, g, fields, rest, e.pos)?; if early.ty == null { return Ok(t.never); } }
                Which::No => {}
            }
            if early.ty == null { return halt(c, e.pos, "unknown struct `{}`", name); }
            let Kind::Struct(s) = early.ty.kind else { return Ok(t.never); };
            for k in match_fields(t, &s.info, fields, rest, e.pos)?, f in fields, i in 0.. {
                let want = s.info.fields[k].ty;
                let v = if early.values.len > 0 { early.values[i] } else { expr(c, f.value, want)? };
                if c.term { return Ok(t.never); }
                expect_ty(c, f.value.pos, want, v, format(room, c.a, "field `{}`", f.name))?;
            }
            Ok(early.ty)
        }
        ExprKind::Variant(x) => {
            if x.ty == "Vec" { match named(t, "Vec") { Named::Enum(_) => {} _ => return new_list(c, x, exp, e.pos) } }
            variant_value(c, x, exp, e.pos)
        }
        ExprKind::Match(on, arms) => match_expr(c, on, arms, exp, e.pos),
        ExprKind::Try(x) => try_expr(c, x, e.pos),
        ExprKind::Block(b) => block(c, b, exp),
        ExprKind::If { cond, then, els } => if_expr(c, cond, then, els, exp, e.pos),
        ExprKind::Chain(x, els) => chain(c, x, els, exp, e.pos),
        ExprKind::Otherwise => { c.missed = true; c.term = true; Ok(t.never) }
        ExprKind::Call { name, type_args, args } => call(c, name, type_args, args, exp, e.pos),
        ExprKind::CallPtr(callee, args) => {
            let mut name: [u8] = "function pointer";
            if let ExprKind::Field(base, m) = callee.kind {
                if is_list(c, base) { return list_method(c, base, m, args, e.pos); }
                name = m;
            }
            let f = expr(c, callee, null)?;
            if c.term { return Ok(t.never); }
            let Kind::FnPtr(ps, r) = f.kind else { return halt(c, e.pos, "only function pointers can be called, found `{}`", show(c, f)); };
            call_pointer(c, name, ps, r, args, e.pos)
        }
    }
}

// `Enum::Variant(..)`
fn variant_value(c: *Check, x: *VariantLit, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let mut early = Inferred { .. };
    let mut k = 0;
    match variant_named(c.t, x.ty, x.name, exp, pos)? {
        Which::Known(ty, n) => { early.ty = ty; k = n; }
        Which::Open(g, n) => { early = infer_variant(c, g, n, x, pos)?; k = n; }
        Which::No => {}
    }
    if early.ty == null { return Ok(c.t.never); }
    let Kind::Enum(e) = early.ty.kind else { return Ok(c.t.never); };
    let v = &e.info.variants[k];
    for f in variant_fields(c.t, v, x.form, x.fields, x.rest, pos)?, g in x.fields, i in 0.. {
        let want = v.fields[f].ty;
        let got = if early.values.len > 0 { early.values[i] } else { expr(c, g.value, want)? };
        if c.term { return Ok(c.t.never); }
        expect_ty(c, g.value.pos, want, got, if x.form == Form::Tuple { format(room, c.a, "value of `{}`", v.name) } else { format(room, c.a, "field `{}`", v.fields[f].name) })?;
    }
    Ok(early.ty)
}

// what `p[i]` and `p + i` step over must have a size
fn sized(c: *Check, elem: *Ty, pos: Pos) -> Result<(), Fault> {
    if elem == c.t.void { return fail(pos, "a `*void` has no elements: convert it first (`p as *T`)"); }
    if let Kind::Struct(s) = elem.kind { if s.def.opaque { return halt(c, pos, "the size of `{}` is not known (`struct {};`)", show(c, elem), show(c, elem)); } }
    Ok(())
}

fn int_lit(c: *Check, v: i64, suffix: Option<Num>, digits: Digits, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let mut ty = own_type(c.t, digits);
    let mut whole: *Ty = null;                  // in all lanes of this
    if let Some(s) = suffix { ty = num_ty(c.t, s); } else if exp != null {
        if is_int(exp) { ty = exp; }
        if let Kind::Vec(l, _) = exp.kind { if l == Lane::I32 { ty = c.t.i32; whole = exp; } }
    }
    if int_literal(v, ty, digits) == None { return halt(c, pos, "{} does not fit in {}", v, show(c, ty)); }
    Ok(if whole != null { whole } else { ty })
}

fn if_expr(c: *Check, cond: *Expr, then: Block, els: Option<*Expr>, want: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let v = expr(c, cond, c.t.bool)?;
    if c.term { return Ok(c.t.never); }
    expect_ty(c, cond.pos, c.t.bool, v, "if condition")?;
    let mut exp = want;
    if exp == null { if let Some(x) = then.tail { if let Some(y) = els { exp = type_from(c, x, y); } } }
    let got = block(c, then, exp)?;
    or_else(c, got, then.tail, els, exp, pos)
}

// Conditions with a `let` among them: `x` does the comparing, and has the value if all are met.
fn chain(c: *Check, x: *Expr, els: Option<*Expr>, want: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let mut exp = want;
    if exp == null { if let Some(y) = els { exp = type_from(c, x, y); } }
    let outer = c.missed;
    c.missed = false;
    let got = expr(c, x, exp)?;
    let missed = c.missed;
    c.missed = outer;
    if !missed { return Ok(got); }              // the first condition does not go on
    or_else(c, got, Some(x), els, exp, pos)
}

// The rest of an `if`: its first block has the type `got`, and that comes from `first`.
fn or_else(c: *Check, got: *Ty, first: Option<*Expr>, els: Option<*Expr>, exp: *Ty, pos: Pos) -> Result<*Ty, Fault> {
    let mut result: *Ty = null;
    let then_term = c.term;
    if !then_term { result = got; }
    c.term = false;
    let mut second = c.t.unit;
    if let Some(x) = els { second = expr(c, x, if result != null { result } else { exp })?; }
    if let Some(x) = first { if result != null && result != second { second = like(c, x, result, second, pos); } }
    if c.term {
        c.term = then_term;
        return Ok(if then_term { c.t.never } else { result });
    }
    if result != null && result != second {
        if els == None { return halt(c, pos, "`if` without `else` must have type `()`, found `{}`", show(c, result)); }
        return halt(c, pos, "`if` branches differ: `{}` vs `{}`", show(c, result), show(c, second));
    }
    Ok(second)
}

// ---- the types of expressions that are not checked yet

fn is_builtin(c: *Check, name: [u8]) -> bool { lookup(c, name) == null && static_named(c, name) == null && fn_named(c, name) == null }
fn asked(c: *Check, what: Asked, n: [u8]) -> bool {
    match what { Asked::Builtin => is_builtin(c, n), Asked::Untyped => is_untyped(c, n), Asked::Generic => is_generic(c.t, n) }
}
fn flexible(c: *Check, e: *Expr) -> bool { is_flexible(e, c, asked) }

// The type for `e` when it is flexible and the operand `other`, which must have the same type, is not.
fn type_from(c: *Check, e: *Expr, other: *Expr) -> *Ty { if flexible(c, e) && !flexible(c, other) { type_of(c, other) } else { null } }

// The type `e` will have when nothing is expected of it, or null if that is only known by checking it.
fn type_of(c: *Check, e: *Expr) -> *Ty { let ty = type_if_any(c, e); if ty == c.t.never { null } else { ty } }
fn type_of_some(c: *Check, e: Option<*Expr>) -> *Ty { match e { Some(x) => type_of(c, x), None => null } }

fn elem_of(x: *Ty) -> *Ty { match x.kind { Kind::Ptr(e) | Kind::Array(e, _) | Kind::Slice(e) | Kind::List(e) => e, _ => null } }

// the type that a name stands for as a function that is called
fn vector_named(c: *Check, name: [u8], pos: Pos) -> *Ty {
    let named = Type::Named(name, pos);
    if let Ok(x) = resolve_ty(c.t, &named) { if let Kind::Vec(..) = x.kind { return x; } }
    null
}

fn type_if_any(c: *Check, e: *Expr) -> *Ty {
    let t = c.t;
    match e.kind {
        ExprKind::Int(_, suffix, _) | ExprKind::Float(_, suffix) => match suffix { Some(s) => num_ty(t, s), None => null },
        ExprKind::Bool(_) => t.bool,
        ExprKind::Str(_) => ptr_to(t, t.u8),
        ExprKind::Null => null,
        ExprKind::Var(n) => {
            let l = lookup(c, n);
            if l != null { return l.ty; }
            if is_untyped(c, n) { return null; }
            let s = static_named(c, n);
            if s != null { return s.ty; }
            let k = const_named(t, n);
            if k != null { return k.ty; }
            let f = fn_named(c, n);
            if f == null { return null; }
            if f.open { null } else { fn_of_ty(t, f.params, f.ret) }
        }
        ExprKind::Field(b, f) => {
            let mut ty = type_of(c, b);
            if ty == null { return null; }
            if let Kind::Ptr(x) = ty.kind { ty = x; }
            match ty.kind {
                Kind::Struct(s) => { let i = field_in(&s.info, f); if i >= 0 { s.info.fields[i].ty } else { null } }
                Kind::Slice(x) | Kind::List(x) => if f == "ptr" { ptr_to(t, x) } else { t.i64 },
                _ => lane_ty(t, ty),
            }
        }
        ExprKind::Index(b, _) => {
            let ty = type_of(c, b);
            if ty == null { return null; }
            let elem = elem_of(ty);
            if elem != null { elem } else { lane_ty(t, ty) }
        }
        ExprKind::SliceOf(b, _, _) => {
            let ty = type_of(c, b);
            if ty == null { return null; }
            let elem = elem_of(ty);
            if elem != null { slice_of_ty(t, elem) } else { null }
        }
        ExprKind::AddrOf(x) => { let ty = type_of(c, x); if ty != null { ptr_to(t, ty) } else { null } }
        ExprKind::Try(x) => {
            let ty = type_of(c, x);
            if ty == null { return null; }
            if let Kind::Enum(_) = ty.kind { if of_ty(ty).list.len > 0 { return of_ty(ty).list[0]; } }
            null
        }
        ExprKind::Unary(_, x) => type_of(c, x),
        ExprKind::Binary(op, l, r) => {
            if op == BinOp::And || op == BinOp::Or { return t.bool; }
            let side = type_of(c, if flexible(c, l) { r } else { l });
            if side == null || !compares(op) { return side; }
            match side.kind { Kind::Vec(_, n) => vec_of(t, Lane::Mask, n), _ => t.bool }
        }
        ExprKind::Cast(_, x) => match resolve(c, x) { Ok(ty) => ty, Err(_) => null },
        ExprKind::StructLit { name, fields, .. } => match struct_named(t, name, null) {
            Which::Known(ty, _) => ty,
            Which::Open(g, _) => infer(c, g, 0, fields, e.pos),
            Which::No => null,
        },
        ExprKind::Variant(x) => match variant_named(t, x.ty, x.name, null, e.pos) {
            Ok(Which::Known(ty, _)) => ty,
            Ok(Which::Open(g, k)) => infer(c, g, k, x.fields, e.pos),
            _ => null,
        },
        // an arm without names of its own
        ExprKind::Match(_, arms) => {
            for mut a in arms {
                if has_names(&a.pat, false) || flexible(c, a.body) { continue; }
                let ty = type_of(c, a.body);
                if ty != null { return ty; }
            }
            null
        }
        ExprKind::ArrayLit(all) => {
            for x in all {
                if flexible(c, x) { continue; }
                let ty = type_of(c, x);
                return if ty != null { array_of(t, ty, all.len as u32) } else { null };
            }
            null
        }
        ExprKind::ArrayRepeat(x, n) => {
            let ty = type_of(c, x);
            if ty == null { return null; }
            match array_len(t, n, c.type_args) { Ok(n) => array_of(t, ty, n), Err(_) => null }
        }
        // the tail of a block may name the block's own variables
        ExprKind::Block(b) => if b.stmts.len == 0 { type_of_some(c, b.tail) } else { null },
        ExprKind::If { then, els, .. } => {
            if let Some(x) = then.tail { if then.stmts.len == 0 && !flexible(c, x) { return type_of(c, x); } }
            type_of_some(c, els)
        }
        ExprKind::Chain(x, els) => {
            let ty = if flexible(c, x) { null } else { type_of(c, x) };
            if ty != null { ty } else { type_of_some(c, els) }
        }
        ExprKind::Otherwise => null,
        ExprKind::CallPtr(f, _) => {
            let v = pop_of(c, e);
            if v != null {
                let mut ty = type_of(c, v);
                if let Kind::Ptr(x) = ty.kind { ty = x; }
                return match option_of(t, elem_of(ty), e.pos) { Ok(x) => x, Err(_) => null };
            }
            let ty = type_of(c, f);
            if ty == null { return null; }
            match ty.kind { Kind::FnPtr(_, r) => r, _ => null }
        }
        ExprKind::Call { name, type_args, args } => type_of_named(c, local_name(name), global_name(name), type_args, args, e.pos),
    }
}

fn type_of_named(c: *Check, local: [u8], name: [u8], type_args: [*Type], args: [*Expr], pos: Pos) -> *Ty {
    let t = c.t;
    let l = lookup(c, local);
    if l != null || !is_builtin(c, name) {
        let mut ty: *Ty = null;
        let s = static_named(c, name);
        if l != null { ty = l.ty; } else if s != null { ty = s.ty; }
        if ty != null { if let Kind::FnPtr(_, r) = ty.kind { return r; } }
        let f = fn_named(c, name);
        if f == null { return null; }
        return if f.open { type_of_call(c, f, type_args, args) } else { f.ret };
    }
    let mut to: *Ty = null;
    if type_args.len > 0 { if let Ok(x) = resolve(c, type_args[0]) { to = x; } }
    match name {
        "alloc" => if to != null { ptr_to(t, to) } else { null },
        "splat" => to,
        "clock" => t.f64,
        "args" => slice_of_ty(t, slice_of_ty(t, t.u8)),
        "format" => if gives_room(c, args) { slice_of_ty(t, t.u8) } else { t.i64 },
        "any" | "all" => t.bool,
        "hsum" => { let ty = type_of_arg(c, args, 0); if ty != null { lane_ty(t, ty) } else { null } }
        "sqrt" | "abs" | "floor" | "shuffle" => type_of_arg(c, args, 0),
        "min" | "max" => { let ty = type_of_arg(c, args, 0); if ty != null { ty } else { type_of_arg(c, args, 1) } }
        "select" => { let ty = type_of_arg(c, args, 1); if ty != null { ty } else { type_of_arg(c, args, 2) } }
        _ => vector_named(c, name, pos),
    }
}
fn type_of_arg(c: *Check, args: [*Expr], k: i64) -> *Ty {
    if k >= args.len { return null; }
    if flexible(c, args[k]) { null } else { type_of(c, args[k]) }
}

fn is_untyped_literal(e: *Expr) -> bool {
    match e.kind {
        ExprKind::Int(_, suffix, _) | ExprKind::Float(_, suffix) => suffix == None,
        ExprKind::Null => true,
        ExprKind::Unary(op, x) => op == UnOp::Neg && is_untyped_literal(x),
        _ => false,
    }
}
