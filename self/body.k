// The bodies of functions: statements, places and expressions. In koto, what `FnCx` in src/codegen.rs does, with the same
// names and order (the rules are told there). calls.k has operators and calls, matching.k `match`, generic.k functions
// with types as parameters, later.k numbers whose type is found later; emit.k makes the instructions.
//
// The types are checked while the code is made. Where the code does not go on, an expression has the type `!`, and
// `c.term` is set.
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
use "clif.k";
use "emit.k";
use "../examples/arena.k";
use "../examples/names.k" as map;

struct Local {
    next: *Local,               // the one before
    name: [u8],
    ty: *Ty,
    mutable: bool,
    vars: [u32],                // the variables that hold it, one for each leaf
    mem: bool,                  // in memory, not in variables: its address is taken, or it is indexed by a variable
    addr: u32,                  // then: where
    element: bool,              // an element in a `for`, or a value in a pattern
    func: *Func,                // a koto function that was given
    known: bool,                // only that function: it is no value
    open: Open,                 // the numbers in its type that are written without one
}

// What `x[..]` and `for _ in x` go over: `n` or `len` elements at addr + off. Neither: a pointer.
struct Elements { elem: *Ty, addr: u32, off: u32, n: Option<i64>, len: Option<u32>, ro: bool, name: [u8], unnamed: bool }       // elem: null if the code does not go on

struct Loop { cont: u32, exit: u32, breaks: i64, defers: i64 }
enum Exit { Nowhere, Return, Jump(u32, i64) }           // in a loop: with so many `defer`s still waiting
// `return`, `?`, `break` and `continue` jump to a block that runs `body` and goes on from there, one for each destination.
struct WayOut { to: Exit, block: u32 }
struct Deferred { body: *Block, pos: Pos, locals: *Local, exits: [WayOut] }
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
            Kind::Slice(g) => if let Kind::List(x) = g.kind && x == w { return " (of a pointer to a `Vec`, `v[0][a..b]` is a slice of the elements)"; },
            _ => {}
        }
    }
    if let Kind::Ptr(w) = want.kind && let Kind::Slice(g) = got.kind && g == w { return " (`s.ptr` is the pointer in a slice `s`)"; }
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

// A new local with these values. It lives in variables unless the function needs it in memory (see `mem_uses`).
fn bind(c: *Check, name: [u8], ty: *Ty, vals: [u32], mutable: bool) -> *Local {
    let l = keep_one(c.a, Local { name: name, ty: ty, mutable: mutable, .. });
    if ty != c.t.text { for u in c.uses { if u.name == name && path_in_value(c, ty, u.path) { l.mem = true; break; } } }
    if l.mem { l.addr = put_in_slot(c, V { ty: ty, vals: vals }); return l; }
    l.vars = new_vars(c, ty);
    for v in l.vars, x in vals { cl_set(c.b, v, x); }
    l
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
fn missing_fn(c: *Check, f: *Func) -> i64 {
    for x in f.params, k in 0.. {
        let mut given = false;
        if k < f.given.len { given = f.given[k] != null; }
        if !given && only_by_name(c, x) { return k; }
    }
    -1
}

// ---- functions

fn function(c: *Check, f: *Func) -> Result<(), Fault> {
    let def = f.def;
    c.def = def;
    c.type_args = f.type_args;
    c.ret = f.ret;
    c.ret_to = None;
    c.has_ret_slot = false;
    c.inline_ret = None;
    c.used = f.used;
    c.expanded = none();
    c.inside = none();
    c.refs = none();
    c.texts = none();
    c.loops = none();
    c.defers = none();
    c.locals = null;
    c.as_arg = false;
    c.address_only = false;
    c.term = false;
    let entry = cl_block(c.b);
    cl_fn_params(c.b, entry);
    cl_switch(c.b, entry);
    cl_first_line(c.b);
    at_line(c, def.pos);
    let args = block_values(c, entry);
    c.uses = mem_uses(c, def.body);
    let mut k = 0;
    if ret_in_memory(c, f.ret) { c.ret_to = Some(args[0]); k = 1; }
    for p in def.params, ty in f.params, i in 0.. {
        let g = given_fn(f, i);
        if g != null { add_local(c, known_local(c, p.name, ty, g)); continue; }
        let n = leaf_count(ty);
        let l = bind(c, p.name, ty, args[k..k + n], p.mutable);
        // only the types are checked here: any function of this type
        if let Kind::FnPtr(ps, r) = ty.kind && (def.inlined || f.by_name && only_by_name(c, ty)) { l.func = keep_one(c.a, Func { name: p.name, params: ps, ret: r, id: NO_CODE, .. }); }
        k += n;
        add_local(c, l);
    }
    let v = block_to(c, def.body, f.ret, Exit::Return)?;
    if !c.term { ends_with_value(c, f, v.ty)?; give_back(c, v.vals); }
    cl_seal_all(c.b);
    Ok(())
}
// the body ends, with a value of the type `v`
fn ends_with_value(c: *Check, f: *Func, v: *Ty) -> Result<(), Fault> {
    let pos = if let Some(x) = f.def.body.tail { x.pos } else { f.def.pos };
    if f.ret == c.t.never { return halt(c, pos, "function `{}` must not return (`-> !`): end it with a `loop` without `break`, or a call that does not return", f.def.name); }
    if v != f.ret { return halt(c, pos, "function `{}` must return `{}`, but its body ends with `{}`", f.name, show(c, f.ret), show(c, v)); }
    Ok(())
}

// the `return` instruction, with the value of the function in registers or written for the caller
fn give_back(c: *Check, vals: [u32]) {
    if let Some(addr) = c.ret_to {
        write(c, in_memory(c.ret, addr), vals);
        cl_return(c.b, null, 0);
    } else { cl_return(c.b, vals.ptr, vals.len); }
}

fn way_out(d: *Deferred, to: Exit) -> Option<u32> { for x in d.exits { if x.to == to { return Some(x.block); } } None }

// leave for `to`, by way of the last `defer` that waits inside of it
fn go(c: *Check, to: Exit, vals: [u32]) {
    let outside = match to { Exit::Jump(_, n) => n, _ => 0 };
    let mut next = c.inline_ret;
    if let Exit::Jump(b, _) = to { next = Some(b); }
    if c.defers.len > outside {
        let d = c.defers[c.defers.len - 1];
        next = way_out(d, to);
        if next == None {
            let b = cl_block(c.b);
            if to == Exit::Return { block_takes(c, b, c.ret); }
            add(c.a, &d.exits, WayOut { to: to, block: b });
            next = Some(b);
        }
    }
    if let Some(b) = next { jump(c, b, vals); } else { give_back(c, vals); }
    c.term = true;
}

fn run_deferred(c: *Check, d: *Deferred) -> Result<(), Fault> {
    let hidden = c.locals;
    c.locals = d.locals;
    let outer = at_line(c, d.pos);
    let v = block(c, d.body[0], null)?;
    if let Some(x) = d.body.tail { dropped(c, v.ty, x)?; }
    cl_line(c.b, outer);
    c.locals = hidden;
    Ok(())
}

// The end of a block with `defer`s, those after the first `from`: they run, the last one first. Then come the blocks for
// what leaves from inside.
fn end_deferred(c: *Check, from: i64, v: V, to: Exit) -> Result<(), Fault> {
    let mut then = to;
    if v.ty != (if to == Exit::Return { c.ret } else { c.t.unit }) { then = Exit::Nowhere; }
    let mut unseen = c.defers.len;              // those from here on have been compiled
    while !c.term && unseen > from {
        let d = c.defers[unseen - 1];
        // from here on it is the same as for a `return` (or `continue`)
        if then != Exit::Nowhere && let Some(b) = way_out(d, then) { jump(c, b, v.vals); c.term = true; break; }
        run_deferred(c, d)?;
        unseen -= 1;
    }
    let mut after: Option<u32> = None;
    if !c.term {
        for d in c.defers[from..] { if d.exits.len > 0 { after = Some(cl_block(c.b)); break; } }
        if let Some(b) = after { jump(c, b, none()); }
    }
    let term = c.term;
    while c.defers.len > from {
        let d = c.defers[c.defers.len - 1];
        c.defers = c.defers[..c.defers.len - 1];
        for x in d.exits {
            enter(c, x.block);
            let vals = block_values(c, x.block);
            run_deferred(c, d)?;
            if !c.term { go(c, x.to, vals); }
        }
        if d.exits.len == 0 && c.defers.len < unseen {
            // it never runs (e.g. before a `loop` without `break`): only check it
            enter(c, cl_block(c.b));
            run_deferred(c, d)?;
            if !c.term { cl_trap(c.b); }
        }
    }
    c.term = term;
    if let Some(b) = after { enter(c, b); }
    Ok(())
}

fn block(c: *Check, b: Block, exp: *Ty) -> Result<V, Fault> { block_to(c, b, exp, Exit::Nowhere) }

// `then`: where the program goes after the block, if that is known
fn block_to(c: *Check, b: Block, exp: *Ty, then: Exit) -> Result<V, Fault> {
    let locals = c.locals;
    let defers = c.defers.len;
    for s in b.stmts {
        if c.term { break; }
        stmt(c, s)?;
    }
    let mut v = if c.term { never(c) } else { unit_value(c) };
    if !c.term && let Some(x) = b.tail { v = expr(c, x, exp)?; }
    if c.defers.len > defers { end_deferred(c, defers, v, then)?; }
    c.locals = locals;
    Ok(if c.term { never(c) } else { v })
}

// the body of a loop, which goes on at `cont`: how many `break`s are in it
fn round(c: *Check, body: Block, cont: u32, exit: u32) -> Result<i64, Fault> {
    let defers = c.defers.len;
    add(c.a, &c.loops, Loop { cont: cont, exit: exit, breaks: 0, defers: defers });
    let v = block_to(c, body, null, Exit::Jump(cont, defers))?;
    let done = c.loops[c.loops.len - 1];
    c.loops = c.loops[..c.loops.len - 1];
    if let Some(x) = body.tail { dropped(c, v.ty, x)?; }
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
        Stmt::Let { pos, .. } | Stmt::Assign { pos, .. } | Stmt::For { pos, .. } | Stmt::ForEach { pos, .. } | Stmt::Return(_, pos) => at_line(c, pos),
        _ => 0,
    };
    match s {
        Stmt::Let { name, mutable, ty, init, pos } => {
            let mut declared: *Ty = null;
            let mut o = Opened { .. };
            if let Some(x) = ty { declared = resolve(c, x)?; } else { o = open_number(c); }
            let v = match expr(c, init, if declared != null { declared } else { o.known }) { Ok(v) => v, Err(e) => return first_value_error(c, e, o) };
            if c.term { return Ok(()); }
            if declared != null { expect_ty(c, init.pos, declared, v.ty, format(room, c.a, "initializer of `{}`", name))?; }
            if v.ty == t.unit && c.type_args.len == 0 { return halt(c, pos, "`{}` would have type `()`", name); }      // (a `T` may be `()`)
            let l = bind(c, name, v.ty, v.vals, mutable);
            if declared == null { l.open = opened(c, o.k, [init][..], v.ty); }
            add_local(c, l);
        }
        Stmt::LetElse(l) => { at_line(c, l.pos); let_else(c, l)?; }
        Stmt::Assign { target, op, value, pos } => {
            let p = place(c, target)?;
            if p.at == At::Gone { return fail(target.pos, "left side of assignment is not assignable"); }
            if c.term { return Ok(()); }
            assignable(c, p, target.pos, pos)?;
            let mut v = expr_like(c, value, if op != None { lane_or(c, value, p.ty) } else { p.ty }, target)?;
            if c.term { return Ok(()); }
            if let Some(x) = op {
                v = in_all_lanes(c, value, v, p.ty);
                v = binop_values(c, x, read(c, p), v, pos)?;
            }
            expect_ty(c, value.pos, p.ty, v.ty, "assignment")?;
            write(c, p, v.vals);
        }
        Stmt::Expr(e) => { let v = expr(c, e, null)?; dropped(c, v.ty, e)?; }
        Stmt::Ended(e) => {
            let v = expr(c, e, null)?;
            dropped(c, v.ty, e)?;
            if !c.term && v.ty != t.unit { return halt(c, e.pos, "this statement ends after its `}}`, and its value (`{}`) would be lost: write `( )` around it to go on with the value, or `;` after it", show(c, v.ty)); }
        }
        Stmt::While { cond, body } => {
            let header = cl_block(c.b);
            let inside = cl_block(c.b);
            let exit = cl_block(c.b);
            jump(c, header, none());
            enter(c, header);
            let v = expr(c, cond, t.bool)?;
            if c.term { return Ok(()); }
            expect_ty(c, cond.pos, t.bool, v.ty, "while condition")?;
            branch(c, v.vals[0], inside, exit);
            enter(c, inside);
            round(c, body, header, exit)?;
            if !c.term { jump(c, header, none()); }
            enter(c, exit);
        }
        Stmt::Loop { body } => {
            let inside = cl_block(c.b);
            let exit = cl_block(c.b);
            jump(c, inside, none());
            enter(c, inside);
            let breaks = round(c, body, inside, exit)?;
            if !c.term { jump(c, inside, none()); }
            if breaks > 0 { enter(c, exit); } else { c.term = true; }
        }
        Stmt::For { rev, var, start, end, body, pos } => {
            // an untyped literal start takes the type of the end
            let o = open_number(c);
            let mut s = never(c);
            let mut e = s;
            if o.known != null {
                s = match expr(c, start, o.known) { Ok(v) => v, Err(x) => return first_value_error(c, x, o) };
                e = match expr(c, end, o.known) { Ok(v) => v, Err(x) => return first_value_error(c, x, o) };
            } else if is_untyped_literal(start) && !is_untyped_literal(end) {
                e = expr(c, end, null)?;
                if c.term { return Ok(()); }
                s = expr(c, start, e.ty)?;
            } else {
                s = expr(c, start, type_from(c, start, end))?;
                if c.term { return Ok(()); }
                e = expr_like(c, end, s.ty, start)?;
            }
            if c.term { return Ok(()); }
            if !is_int(s.ty) { return not_range(c, pos, s.ty); }
            expect_ty(c, end.pos, s.ty, e.ty, "range end")?;
            let open = opened(c, o.k, [start, end][..], s.ty);
            let i = list1(c, cl_var(c.b, mach(s.ty)));
            cl_set(c.b, i[0], if rev { e.vals[0] } else { s.vals[0] });
            let k = count(c, rev, i, if is_unsigned(s.ty) { Cmp::Ult } else { Cmp::Slt }, if rev { s.vals[0] } else { e.vals[0] });
            let outer = c.locals;
            add_local(c, keep_one(c.a, Local { name: var, ty: s.ty, vars: i, open: open, .. }));
            count_on(c, k, i, body)?;
            c.locals = outer;
        }
        Stmt::ForEach { rev, items, body, .. } => for_each(c, rev, items, body)?,
        Stmt::Break(pos) | Stmt::Continue(pos) => {
            if c.loops.len == 0 { return fail(pos, "`break`/`continue` outside of a loop"); }
            let l = &c.loops[c.loops.len - 1];
            let is_break = match s { Stmt::Break(_) => true, _ => false };
            if is_break { l.breaks += 1; }
            go(c, Exit::Jump(if is_break { l.exit } else { l.cont }, l.defers), none());
        }
        Stmt::Defer(body, pos) => add(c.a, &c.defers, keep_one(c.a, Deferred { body: body, pos: pos, locals: c.locals, exits: none() })),
        Stmt::Return(e, pos) => {
            let mut v = unit_value(c);
            let mut at = pos;
            if let Some(x) = e { v = expr(c, x, c.ret)?; at = x.pos; }
            if c.term { return Ok(()); }
            expect_ty(c, at, c.ret, v.ty, "return value")?;
            go(c, Exit::Return, v.vals);
        }
    }
    Ok(())
}

// while counter < end { body; add 1 to all counters }: `count` starts the body, `count_on` makes it
// rev: while end < counter { take 1 from all counters; body }
struct Counting { rev: bool, header: u32, inc: u32, exit: u32 }
fn step_all(c: *Check, counters: [u32], by: i64) { for v in counters { cl_set(c.b, v, plus(c, cl_get(c.b, v), by)); } }
fn count(c: *Check, rev: bool, counters: [u32], cc: Cmp, end: u32) -> Counting {
    let header = cl_block(c.b);
    let inside = cl_block(c.b);
    let k = Counting { rev: rev, header: header, inc: cl_block(c.b), exit: cl_block(c.b) };
    jump(c, header, none());
    enter(c, header);
    let i = cl_get(c.b, counters[0]);
    branch(c, if rev { cl_icmp(c.b, cc, end, i) } else { cl_icmp(c.b, cc, i, end) }, inside, k.exit);
    enter(c, inside);
    if rev { step_all(c, counters, -1); }
    k
}
fn count_on(c: *Check, k: Counting, counters: [u32], body: Block) -> Result<(), Fault> {
    round(c, body, k.inc, k.exit)?;
    if !c.term { jump(c, k.inc, none()); }
    enter(c, k.inc);
    if !k.rev { step_all(c, counters, 1); }
    jump(c, k.header, none());
    enter(c, k.exit);
    Ok(())
}

// what one name of a `for` stands for: an element, or (e.elem is null) a number that is counted in `var`
struct Over { ty: *Ty, var: u32, from_zero: bool, e: Elements, open: Open }

fn for_each(c: *Check, rev: bool, items: [ForItem], body: Block) -> Result<(), Fault> {
    let mut over: [Over] = none();
    let mut first: Option<Elements> = None;
    let mut length = 0u32;                      // of the first
    let k = cl_var(c.b, Mach::I64);
    let mut counters = list1(c, k);
    for it in items {
        let o = open_number(c);
        if it.number {
            let v = match expr(c, it.over, o.known) { Ok(v) => v, Err(e) => return first_value_error(c, e, o) };
            if c.term { return Ok(()); }
            if !is_int(v.ty) { return not_range(c, it.over.pos, v.ty); }
            let var = cl_var(c.b, mach(v.ty));
            let from_zero = match it.over.kind { ExprKind::Int(n, _, _) => n == 0, _ => false };
            if !from_zero { cl_set(c.b, var, v.vals[0]); add(c.a, &counters, var); }
            let open = opened(c, o.k, [it.over][..], v.ty);
            add(c.a, &over, Over { ty: v.ty, var: var, from_zero: from_zero, open: open, .. });
            continue;
        }
        let ExprKind::SliceOf(base, _, _) = it.over.kind else { continue; };
        let e = match elements(c, base, true, o.known, "a `for` goes over arrays, slices and ranges (`a..b`)") { Ok(e) => e, Err(x) => return first_value_error(c, x, o) };
        if e.elem == null { return Ok(()); }
        sized(c, e.elem, base.pos)?;
        if it.mutable && e.ro { return halt(c, it.pos, "`{}` cannot be `mut`: declare `{}` with `{}`", it.name, e.name, how_mutable(c, e.name)); }
        if it.mutable && e.unnamed { return halt(c, it.pos, "`{}` cannot be `mut`: the array has no name, so nothing could read what is stored in it", it.name); }
        let mut len = 0u32;
        if let Some(x) = e.len { len = x; } else if let Some(n) = e.n { len = int(c, n); } else {
            if has_length(e.elem) { return halt(c, base.pos, "this is a pointer to a `{}`: go over what it points to (`p[0]`)", show(c, e.elem)); }
            return fail(base.pos, "a pointer does not know how many elements there are: go over a slice of it (`p[0..n]`)");
        }
        if let Some(f) = first {
            if let Some(n) = f.n && let Some(m) = e.n { if n != m { return halt(c, base.pos, "this `for` goes over {} elements, but here the length is {}", n, m); } } else { check_lengths(c, length, len, base.pos); }
        } else { first = Some(e); length = len; }
        let open = opened(c, o.k, [base][..], e.elem);
        add(c.a, &over, Over { ty: e.elem, e: e, open: open, .. });
    }
    let zero = int(c, 0);
    cl_set(c.b, k, if rev { length } else { zero });
    if rev { for v in counters[1..] {
        let start = cl_get(c.b, v);
        let m = cl_mach_of(c.b, start);
        cl_set(c.b, v, bin(c, Bin::Iadd, start, if m == Mach::I64 { length } else { cl_convert(c.b, Conv::Ireduce, m, length) }));
    } }
    let counting = count(c, rev, counters, Cmp::Slt, if rev { zero } else { length });
    let i = cl_get(c.b, k);
    let outer = c.locals;
    let mut names: [*Local] = none();
    for it in items, x in over {
        let l = keep_one(c.a, Local { name: it.name, ty: x.ty, open: x.open, .. });
        if x.e.elem == null {
            // `0..` is the loop's own counter, or its low bits: no second one to keep
            if x.from_zero { cl_set(c.b, x.var, if mach(x.ty) == Mach::I64 { i } else { cl_convert(c.b, Conv::Ireduce, mach(x.ty), i) }); }
            l.vars = list1(c, x.var);
        } else {
            let byte = times(c, i, bytes_of(x.ty) as i64);
            l.addr = bin(c, Bin::Iadd, x.e.addr, byte);
            if x.e.off != 0 { l.addr = plus(c, l.addr, x.e.off as i64); }
            l.mutable = it.mutable;
            l.mem = true;
            l.element = true;
        }
        add(c.a, &names, l);
    }
    for l in names { add_local(c, l); }
    count_on(c, counting, counters, body)?;
    c.locals = outer;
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
                return Ok(Place { at: if l.mem { At::Mem } else { At::Vars }, ty: l.ty, mutable: l.mutable, name: name, ids: l.vars, addr: l.addr, .. });
            }
            let s = static_named(c, name);
            if s != null { return Ok(Place { at: At::Mem, ty: s.ty, mutable: s.mutable, name: name, addr: cl_data_addr(c.b, cl_data_ref(c.b, s.id)), .. }); }
            let k = const_named(t, name);
            if k != null { return Ok(value(one(c, k.ty, const_value(c, k.ty, k.v)))); }
            let f = fn_named(c, name);
            if f == null { return halt(c, e.pos, "unknown variable `{}`", name); }
            if !f.c { return halt(c, e.pos, "`{}` uses koto's own calling convention; only an `extern fn` can be used as a function pointer (an `fn` that is not `extern` can take any function as an argument)", name); }
            Ok(value(one(c, fn_of_ty(t, f.params, f.ret), cl_fn_addr(c.b, func_ref(c, f.id)))))
        }
        ExprKind::Field(base, name) => {
            let p = base_place(c, base)?;
            if p.at == At::Gone { return Ok(p); }
            field_place(c, p, name, e.pos)
        }
        ExprKind::Index(base, idx) => {
            let mut p = Place { .. };
            if is_place(base) {
                p = base_place(c, base)?;
                if p.at == At::Gone { return Ok(p); }
            } else {
                p = value(expr(c, base, null)?);
                if c.term { return Ok(Place { .. }); }
            }
            let mut elem = p.ty;
            match p.ty.kind {
                Kind::Vec(_, n) => {
                    if let ExprKind::Int(k, _, _) = idx.kind && k >= 0 && k < n as i64 { return Ok(lane_place(c, p, k)); }
                    return halt(c, idx.pos, "vector lane index must be a constant 0..{}", n - 1);
                }
                Kind::Array(x, n) => return array_index(c, p, x, n, idx),
                Kind::Ptr(x) | Kind::Slice(x) | Kind::List(x) => elem = x,
                _ => { read(c, p); return halt(c, base.pos, "only pointers, arrays and slices can be indexed, found `{}`", show(c, p.ty)); }
            }
            let from = read(c, p).vals;
            sized(c, elem, base.pos)?;
            let i = expr(c, idx, t.i64)?;
            if c.term { return Ok(Place { .. }); }
            if !is_int(i.ty) { return halt(c, idx.pos, "index must be an integer, found `{}`", show(c, i.ty)); }
            let k = widen(c, i.ty, i.vals[0]);
            let pointer = from.len == 1;
            if !pointer { check_index(c, k, from[1], is_unsigned(i.ty), idx.pos); }
            let byte = times(c, k, bytes_of(elem) as i64);
            let addr = bin(c, Bin::Iadd, from[0], byte);
            if pointer { check_pointer(c, from[0], k, addr, bytes_of(elem), idx.pos); }
            Ok(in_memory(elem, addr))
        }
        _ => Ok(Place { .. }),
    }
}

// The place that a field or an element is taken of. If it holds a pointer or slice to follow, that is read, even in
// `&base.x` and `&base[i]`.
fn base_place(c: *Check, base: *Expr) -> Result<Place, Fault> {
    let outer = c.address_only;
    if outer {
        let ty = type_of(c, base);
        if ty != null { match ty.kind { Kind::Ptr(_) | Kind::Slice(_) | Kind::List(_) => c.address_only = false, _ => {} } }
    }
    let p = place(c, base);
    c.address_only = outer;
    p
}

// (for errors: such a thing knows how many elements it has, a pointer to it does not)
fn has_length(x: *Ty) -> bool { match x.kind { Kind::Array(..) | Kind::Slice(_) | Kind::List(_) => true, _ => false } }

// An argument. Only here can it be a slice of an array that has no name: that is put into memory which is there until
// this function returns.
fn arg(c: *Check, e: *Expr, want: *Ty) -> Result<V, Fault> {
    c.as_arg = match e.kind { ExprKind::SliceOf(base, _, _) => !is_place(base), _ => false };
    expr(c, e, want)
}

// The elements that `base` has or points to. `other` is the error for a value without elements. `unnamed`: an array that is
// a value is put into memory; its elements are of the type `want`, if that is known.
fn elements(c: *Check, base: *Expr, unnamed: bool, want: *Ty, other: [u8]) -> Result<Elements, Fault> {
    let mut p = Place { .. };
    if is_place(base) { p = base_place(c, base)?; } else {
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
            if unnamed && p.at == At::Val { return Ok(Elements { elem: e, addr: put_in_slot(c, read(c, p)), n: Some(n as i64), unnamed: true, .. }); }
            if p.at != At::Mem { return fail(base.pos, "cannot take a slice of a temporary array, except as an argument (store it in a variable first)"); }
            Ok(Elements { elem: e, addr: p.addr, off: p.off, n: Some(n as i64), ro: !p.mutable, name: p.name, .. })
        }
        Kind::Slice(e) | Kind::List(e) => { let s = read(c, p).vals; Ok(Elements { elem: e, addr: s[0], len: Some(s[1]), .. }) }
        Kind::Ptr(e) => { sized(c, e, base.pos)?; Ok(Elements { elem: e, addr: read_one(c, p), .. }) }
        _ => halt(c, base.pos, "{}, found `{}`", other, show(c, p.ty)),
    }
}

// one end of a slice, as a value and, if known at compile time, as a number
struct End { given: bool, x: u32, known: Option<i64> }
fn slice_end(c: *Check, e: Option<*Expr>, otherwise: Option<i64>) -> Result<End, Fault> {
    let Some(x) = e else { return Ok(End { known: otherwise, .. }); };
    let v = expr(c, x, c.t.i64)?;
    if c.term { return Ok(End { .. }); }
    if !is_int(v.ty) { return halt(c, x.pos, "the ends of a slice must be integers, found `{}`", show(c, v.ty)); }
    let mut known = const_index(c, x);
    if let Err(_) = no_hidden_const(c, x) { known = None; }
    Ok(End { given: true, x: widen(c, v.ty, v.vals[0]), known: known })
}

// `x[from..to]`
fn slice_of(c: *Check, base: *Expr, from: Option<*Expr>, to: Option<*Expr>, exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let as_arg = c.as_arg;
    c.as_arg = false;
    let mut want: *Ty = null;
    if exp != null && let Kind::Slice(x) = exp.kind { want = x; }
    let e = elements(c, base, as_arg, want, "only arrays, slices and pointers have slices")?;
    if e.elem == null { return Ok(never(c)); }
    if e.n == None && e.len == None && to == None {
        if has_length(e.elem) { return halt(c, pos, "this is a pointer to a `{}`: take the slice of what it points to (`p[0][a..]`)", show(c, e.elem)); }
        return fail(pos, "a pointer does not know how many elements there are: write where the slice ends (`p[0..n]`)");
    }
    let ptr = if e.off == 0 { e.addr } else { plus(c, e.addr, e.off as i64) };
    let a = slice_end(c, from, Some(0))?;
    if c.term { return Ok(never(c)); }
    let b = slice_end(c, to, e.n)?;
    if c.term { return Ok(never(c)); }
    let mut both = false;
    if let Some(low) = a.known && let Some(high) = b.known {
        both = true;
        let mut bad = low < 0 || low > high;
        let mut of: [u8] = "";
        if let Some(n) = e.n { if high > n { bad = true; } of = format(room, c.a, " for `[{}; {}]`", show(c, e.elem), n); }
        if bad { return halt(c, pos, "range {}..{} is out of bounds{}", low, high, of); }
    }
    let size = bytes_of(e.elem);
    if c.debug && (a.given || b.given) && !(both && e.n != None) {
        let low = if a.given { a.x } else { int(c, 0) };
        let mut len = e.len;
        if len == None && let Some(n) = e.n { len = Some(int(c, n)); }
        check_range(c, ptr, low, if b.given { Some(b.x) } else { None }, len, size, pos);
    }
    let mut end = b.x;
    if !b.given { end = if let Some(x) = e.len { x } else if let Some(n) = e.n { int(c, n) } else { 0 }; }
    let mut vals = list2(c, ptr, end);
    if a.given && a.known != Some(0) {
        let byte = times(c, a.x, size as i64);
        let start = bin(c, Bin::Iadd, ptr, byte);
        vals = list2(c, start, bin(c, Bin::Isub, end, a.x));
    }
    Ok(V { ty: slice_of_ty(c.t, e.elem), vals: vals })
}

// a part of a place: `n` leaves from `leaf` on, `off` bytes from its start
fn part_of(p: Place, ty: *Ty, off: u32, leaf: i64) -> Place {
    let mut q = p;
    q.ty = ty;
    if p.at == At::Mem { q.off += off; } else { q.ids = p.ids[leaf..leaf + leaf_count(ty)]; }
    q
}

// `base.name`: a struct field or a vector lane; through a pointer, `p.x` means `p[0].x`
fn field_place(c: *Check, from: Place, name: [u8], pos: Pos) -> Result<Place, Fault> {
    let mut p = from;
    if let Kind::Ptr(e) = p.ty.kind { match e.kind { Kind::Struct(_) | Kind::Vec(..) | Kind::Slice(_) | Kind::List(_) => p = follow(c, p, pos), _ => {} } }
    match p.ty.kind {
        Kind::Vec(..) => match name {
            "x" => Ok(lane_place(c, p, 0)),
            "y" => Ok(lane_place(c, p, 1)),
            "z" => Ok(lane_place(c, p, 2)),
            "w" => Ok(lane_place(c, p, 3)),
            _ => halt(c, pos, "vector `{}` has no lane `{}` (lanes: x y z w or [k])", show(c, p.ty), name),
        },
        Kind::List(e) => match name {
            "ptr" => Ok(value(one(c, ptr_to(c.t, e), read_one(c, list_part(c, p, 0))))),
            "len" => Ok(list_part(c, p, 1)),
            "cap" => Ok(value(read(c, list_part(c, p, 2)))),
            _ => halt(c, pos, "a `Vec` has `.ptr`, `.len` and `.cap`, no `{}`", name),
        },
        // read-only: a different slice is made with `s[a..b]`
        Kind::Slice(e) => match name {
            "ptr" => Ok(value(one(c, ptr_to(c.t, e), read(c, p).vals[0]))),
            "len" => Ok(value(one(c, c.t.i64, read(c, p).vals[1]))),
            _ => halt(c, pos, "a slice has `.ptr` and `.len`, no `{}`", name),
        },
        Kind::Enum(_) => halt(c, pos, "`{}` is an enum: get at its values with `match`", show(c, p.ty)),
        Kind::Struct(s) => {
            let i = field_in(&s.info, name);
            if i >= 0 { let f = &s.info.fields[i]; return Ok(part_of(p, f.ty, f.at, f.leaf)); }
            if s.info.opaque { return halt(c, pos, "the fields of `{}` are not known (`struct {};`)", s.info.name, s.info.name); }
            halt(c, pos, "struct `{}` has no field `{}`", s.info.name, name)
        }
        _ => halt(c, pos, "`{}` has no field `{}` (not a struct)", show(c, p.ty), name),
    }
}
// one of the three values of a `Vec`
fn list_part(c: *Check, p: Place, k: i64) -> Place { part_of(p, c.t.i64, 8 * k as u32, k) }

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
fn is_hidden(h: *Hidden, e: *Expr) { if let ExprKind::Var(n) = e.kind && const_named(h.c.t, n) != null && lookup(h.c, n) != null { h.found = e; } }

// `a[i]` on an array: a constant index selects registers or a fixed offset, a variable index needs it in memory
fn array_index(c: *Check, p: Place, elem: *Ty, n: u32, idx: *Expr) -> Result<Place, Fault> {
    if let Some(k) = const_index(c, idx) {
        no_hidden_const(c, idx)?;
        if k < 0 || k >= n as i64 { return halt(c, idx.pos, "index {} is out of bounds for `[{}; {}]`", k, show(c, elem), n); }
        return Ok(part_of(p, elem, k as u32 * bytes_of(elem), k * leaf_count(elem)));
    }
    if p.at != At::Mem { return fail(idx.pos, "a temporary array can only be indexed by a constant (store it in a variable first)"); }
    let i = expr(c, idx, c.t.i64)?;
    if c.term { return Ok(Place { .. }); }
    if !is_int(i.ty) { return halt(c, idx.pos, "index must be an integer, found `{}`", show(c, i.ty)); }
    let k = widen(c, i.ty, i.vals[0]);
    if c.debug { check_index(c, k, int(c, n as i64), is_unsigned(i.ty), idx.pos); }
    let byte = times(c, k, bytes_of(elem) as i64);
    let mut q = p;
    q.ty = elem;
    q.addr = bin(c, Bin::Iadd, p.addr, byte);
    Ok(q)
}

fn lane_place(c: *Check, p: Place, k: i64) -> Place {
    let ty = lane_ty(c.t, p.ty);
    let mut q = p;
    q.ty = ty;
    match p.at {
        At::Vars => { q.at = At::Lane; q.ids = p.ids[k / 4..k / 4 + 1]; q.lane = (k % 4) as u8; }
        At::Mem => q.off += 4 * k as u32,
        _ => q = value(one(c, ty, cl_lane(c.b, p.ids[k / 4], (k % 4) as u8))),
    }
    q
}

// ---- expressions

// `exp` is the type the context wants, or null: it types literals, and any `*T` becomes `*void` where that is wanted
fn expr(c: *Check, e: *Expr, exp: *Ty) -> Result<V, Fault> {
    let outer = at_line(c, e.pos);
    let address_only = c.address_only;
    c.address_only = false;
    let mut v = expr_as_written(c, e, exp)?;
    c.address_only = address_only;
    cl_line(c.b, outer);        // e.g. a call after the last of its arguments, on a later line
    if exp != null {
        if let Kind::Ptr(w) = exp.kind && let Kind::Ptr(_) = v.ty.kind && w == c.t.void { v.ty = exp; }
        if exp != v.ty { v = needed(c, e, v, exp); }
    }
    if c.log != null { c.log.format("{}:{}:{} {}\n", e.pos.file, e.pos.line, e.pos.col, show(c, v.ty)); }
    Ok(v)
}

// does this name mean a `const` without a type here?
fn is_untyped(c: *Check, name: [u8]) -> bool {
    let k = const_named(c.t, name);
    if k == null { return false; }
    k.untyped != null && lookup(c, name) == null
}

fn expr_as_written(c: *Check, e: *Expr, exp: *Ty) -> Result<V, Fault> {
    let t = c.t;
    if let ExprKind::Var(n) = e.kind && is_untyped(c, n) {
        // like a literal: in all lanes where a vector is wanted
        let lane = if exp != null { lane_ty(t, exp) } else { null };
        let k = const_expr(t, e, if lane != null { lane } else { exp }, none())?;
        let x = const_value(c, k.ty, k.v);
        return Ok(if lane != null && lane == k.ty { splat(c, exp, x) } else { one(c, k.ty, x) });
    }
    if is_place(e) {
        let p = place(c, e)?;
        return Ok(if c.term { never(c) } else { read(c, p) });
    }
    match e.kind {
        ExprKind::Int(v, suffix, digits) => int_lit(c, v, suffix, digits, exp, e.pos),
        ExprKind::Float(x, suffix) => {
            let mut ty = t.f64;
            // (the type of an integer after it, as in `9.0i32`, is not looked at)
            if let Some(Num::F32 | Num::F64) = suffix { ty = if suffix == Some(Num::F32) { t.f32 } else { t.f64 }; } else if exp != null {
                if let Kind::Vec(l, _) = exp.kind && l == Lane::F32 && suffix == None { return Ok(splat(c, exp, cl_f32(c.b, x as f32))); }
                if is_float(exp) { ty = exp; }
            }
            Ok(one(c, ty, if ty == t.f32 { cl_f32(c.b, x as f32) } else { cl_f64(c.b, x) }))
        }
        ExprKind::Str(s) => {
            // its value is the address, a *u8; where a `[u8]` is wanted, that and the length
            let p = text_data(c, s);
            if exp != null { if is_bytes(exp) { return Ok(V { ty: exp, vals: list2(c, p, int(c, s.len)) }); } }
            Ok(one(c, ptr_to(t, t.u8), p))
        }
        ExprKind::Bool(b) => Ok(one(c, t.bool, cl_int(c.b, Mach::I8, b as i64))),
        ExprKind::Null => {
            if exp == null { return fail(e.pos, "the pointer type of `null` is not known here (write `null as *T`, or give the variable a type)"); }
            match exp.kind { Kind::Ptr(_) | Kind::FnPtr(..) => Ok(one(c, exp, int(c, 0))), _ => halt(c, e.pos, "`null` is a pointer, but `{}` is needed here", show(c, exp)) }
        }
        ExprKind::Var(_) | ExprKind::Index(..) => Ok(never(c)),
        ExprKind::SliceOf(base, from, to) => slice_of(c, base, from, to, exp, e.pos),
        ExprKind::Field(base, name) => {
            // field of a non-place value
            let v = expr(c, base, null)?;
            if c.term { return Ok(never(c)); }
            Ok(read(c, field_place(c, value(v), name, e.pos)?))
        }
        ExprKind::AddrOf(x) => {
            if let ExprKind::SliceOf(..) = x.kind { return fail(e.pos, "a slice is written without `&`: `x[..]`"); }
            if !is_place(x) { return fail(e.pos, "`&` needs a variable, a field or an element"); }
            c.address_only = true;
            let p = place(c, x)?;
            c.address_only = false;
            if c.term { return Ok(never(c)); }
            match p.at {
                At::Mem => Ok(one(c, ptr_to(t, p.ty), if p.off == 0 { p.addr } else { plus(c, p.addr, p.off as i64) })),
                At::Vars | At::Lane => halt(c, e.pos, "cannot take the address of `{}` (a `for` loop variable lives in a register)", p.name),
                _ => fail(e.pos, "cannot take the address of a temporary value (a constant or a call result)"),
            }
        }
        ExprKind::ArrayLit(all) => {
            let mut ty: *Ty = null;
            if exp != null && let Kind::Array(x, n) = exp.kind {
                if n as i64 != all.len { return wrong_count(c, e.pos, n, all.len); }
                ty = x;
            }
            // no type from outside: the first element that has one of its own gives it
            if ty == null { for x in all[1..] { if !flexible(c, x) { ty = type_from(c, all[0], x); break; } } }
            let mut vals: [u32] = none();
            for x in all {
                let v = if ty != null { expr_like(c, x, ty, all[0])? } else { expr(c, x, null)? };
                if c.term { return Ok(never(c)); }
                if ty != null { expect_ty(c, x.pos, ty, v.ty, "array element")?; } else { ty = v.ty; }
                add_all(c, &vals, v.vals);
            }
            Ok(V { ty: array_of(t, ty, all.len as u32), vals: vals })
        }
        ExprKind::ArrayRepeat(x, n) => {
            let mut want: *Ty = null;
            if exp != null && let Kind::Array(w, _) = exp.kind { want = w; }
            let v = expr(c, x, want)?;
            if c.term { return Ok(never(c)); }
            if want != null { expect_ty(c, x.pos, want, v.ty, "array element")?; }
            no_hidden_const(c, n)?;
            let count = array_len(t, n, c.type_args)?;
            let vals = room::<u32>(c.a, count as i64 * v.vals.len);
            for mut to in vals, k in 0.. { to = v.vals[k % v.vals.len]; }
            Ok(V { ty: array_of(t, v.ty, count), vals: vals })
        }
        ExprKind::Unary(op, x) => {
            // `-128` is one literal (so it fits in i8), not the negation of 128
            if op == UnOp::Neg && let ExprKind::Int(v, suffix, digits) = x.kind && digits == Digits::Decimal { return int_lit(c, -v, suffix, digits, exp, e.pos); }
            let v = expr(c, x, exp)?;
            if c.term { return Ok(never(c)); }
            let ty = v.ty;
            let mut float = is_float(ty);
            let ok = match ty.kind {
                Kind::Vec(l, _) => { float = l == Lane::F32; if op == UnOp::Neg { l != Lane::Mask } else { !float } }
                Kind::Bool => op == UnOp::Not,
                _ => is_int(ty) || float && op == UnOp::Neg,
            };
            if !ok { return halt(c, e.pos, "cannot apply {} to `{}`", op, show(c, ty)); }
            if ty == t.bool { return Ok(one(c, ty, flip(c, v.vals[0]))); }
            let vals = room::<u32>(c.a, v.vals.len);
            for mut to in vals, y in v.vals { to = cl_un(c.b, if op == UnOp::Not { Un::Bnot } else if float { Un::Fneg } else { Un::Ineg }, y); }
            Ok(V { ty: ty, vals: vals })
        }
        ExprKind::Binary(op, l, r) => binary(c, op, l, r, exp, e.pos),
        ExprKind::Cast(x, to) => {
            let to = resolve(c, to)?;
            let v = expr(c, x, match x.kind { ExprKind::Null => to, _ => null })?;
            if c.term { return Ok(never(c)); }
            cast(c, v, to, e.pos)
        }
        ExprKind::StructLit { name, fields, rest } => {
            let mut early = Inferred { .. };        // the values, if they had to tell the types
            match struct_named(t, name, exp) {
                Which::Known(x, _) => { if let Kind::Struct(s) = x.kind && !s.def.opaque { early.ty = x; } }
                Which::Open(g, _) => { early = infer_struct(c, g, fields, rest, e.pos)?; if early.ty == null { return Ok(never(c)); } }
                Which::No => {}
            }
            if early.ty == null { return halt(c, e.pos, "unknown struct `{}`", name); }
            let Kind::Struct(s) = early.ty.kind else { return Ok(never(c)); };
            let got = room::<V>(c.a, s.info.fields.len);
            for k in match_fields(t, &s.info, fields, rest, e.pos)?, f in fields, i in 0.. {
                let want = s.info.fields[k].ty;
                let v = if early.values.len > 0 { early.values[i] } else { expr(c, f.value, want)? };
                if c.term { return Ok(never(c)); }
                expect_ty(c, f.value.pos, want, v.ty, format(room, c.a, "field `{}`", f.name))?;
                got[k] = v;
            }
            Ok(V { ty: early.ty, vals: all_values(c, &s.info, got) })
        }
        ExprKind::Variant(x) => {
            if x.list != None { return new_list(c, x, e.pos); }
            if x.ty == "Vec" { match named(t, "Vec") { Named::Enum(_) => {} _ => return new_list(c, x, e.pos) } }
            variant_value(c, x, exp, e.pos)
        }
        ExprKind::Match(on, arms) => match_expr(c, on, arms, exp, e.pos),
        ExprKind::Try(x) => try_expr(c, x, e.pos),
        ExprKind::Block(b) => block(c, b, exp),
        ExprKind::If { cond, then, els } => if_expr(c, cond, then, els, exp, e.pos),
        ExprKind::Chain(x, els) => chain(c, x, els, exp, e.pos),
        ExprKind::Otherwise => { c.missed = true; jump(c, c.otherwise, none()); c.term = true; Ok(never(c)) }
        ExprKind::Call { name, type_args, args } => call(c, name, type_args, args, exp, e.pos),
        ExprKind::CallPtr(callee, args) => {
            let mut name: [u8] = "function pointer";
            if let ExprKind::Field(base, m) = callee.kind {
                if is_list(c, base) { return list_method(c, base, m, args, e.pos); }
                name = m;
            }
            // the pointer is evaluated first, then the arguments
            let f = expr(c, callee, null)?;
            if c.term { return Ok(never(c)); }
            let Kind::FnPtr(ps, r) = f.ty.kind else { return halt(c, e.pos, "only function pointers can be called, found `{}`", show(c, f.ty)); };
            call_pointer(c, name, ps, r, args, e.pos, f.vals[0], "")
        }
    }
}

// the values of all fields; those that were not given (`..`) are zero
fn all_values(c: *Check, s: *StructInfo, got: [V]) -> [u32] {
    let mut vals: [u32] = none();
    for f in s.fields, v in got { if v.ty != null { add_all(c, &vals, v.vals); } else { zeros(c, f.ty, &vals); } }
    vals
}

// `Enum::Variant(..)`
fn variant_value(c: *Check, x: *VariantLit, exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let mut early = Inferred { .. };
    let mut k = 0;
    match variant_named(c.t, x.ty, x.name, exp, pos)? {
        Which::Known(ty, n) => { early.ty = ty; k = n; }
        Which::Open(g, n) => { early = infer_variant(c, g, n, x, pos)?; k = n; }
        Which::No => {}
    }
    if early.ty == null { return Ok(never(c)); }
    let Kind::Enum(e) = early.ty.kind else { return Ok(never(c)); };
    let v = &e.info.variants[k];
    let all = room::<V>(c.a, v.fields.len);
    for f in variant_fields(c.t, v, x.form, x.fields, x.rest, pos)?, g in x.fields, i in 0.. {
        let want = v.fields[f].ty;
        let got = if early.values.len > 0 { early.values[i] } else { expr(c, g.value, want)? };
        if c.term { return Ok(never(c)); }
        expect_ty(c, g.value.pos, want, got.ty, if x.form == Form::Tuple { format(room, c.a, "value of `{}`", v.name) } else { format(room, c.a, "field `{}`", v.fields[f].name) })?;
        all[f] = got;
    }
    Ok(pack(c, early.ty, k, all_values(c, v, all)))
}

// what `p[i]` and `p + i` step over must have a size
fn sized(c: *Check, elem: *Ty, pos: Pos) -> Result<(), Fault> {
    if elem == c.t.void { return fail(pos, "a `*void` has no elements: convert it first (`p as *T`)"); }
    if let Kind::Struct(s) = elem.kind && s.def.opaque { return halt(c, pos, "the size of `{}` is not known (`struct {};`)", show(c, elem), show(c, elem)); }
    Ok(())
}

fn int_lit(c: *Check, v: i64, suffix: Option<Num>, digits: Digits, exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let mut ty = own_type(c.t, digits);
    let mut whole: *Ty = null;                  // in all lanes of this
    if let Some(s) = suffix { ty = num_ty(c.t, s); } else if exp != null {
        if is_int(exp) { ty = exp; }
        if let Kind::Vec(l, _) = exp.kind && l == Lane::I32 { ty = c.t.i32; whole = exp; }
    }
    let Some(n) = int_literal(v, ty, digits) else { return halt(c, pos, "{} does not fit in {}", v, show(c, ty)); };
    let x = int_of(c, mach(ty), n);
    Ok(if whole != null { splat(c, whole, x) } else { one(c, ty, x) })
}

fn if_expr(c: *Check, cond: *Expr, then: Block, els: Option<*Expr>, want: *Ty, pos: Pos) -> Result<V, Fault> {
    let v = expr(c, cond, c.t.bool)?;
    if c.term { return Ok(never(c)); }
    expect_ty(c, cond.pos, c.t.bool, v.ty, "if condition")?;
    let yes = cl_block(c.b);
    let no = cl_block(c.b);
    let merge = cl_block(c.b);
    branch(c, v.vals[0], yes, no);
    let mut exp = want;
    if exp == null && let Some(x) = then.tail && let Some(y) = els { let from = type_from(c, x, y); if from != null { exp = from; } }
    enter(c, yes);
    let got = block(c, then, exp)?;
    or_else(c, got, then.tail, no, merge, els, exp, pos)
}

// Conditions with a `let` among them: `x` does the comparing, and has the value if all are met.
fn chain(c: *Check, x: *Expr, els: Option<*Expr>, want: *Ty, pos: Pos) -> Result<V, Fault> {
    let no = cl_block(c.b);
    let merge = cl_block(c.b);
    let mut exp = want;
    if exp == null && let Some(y) = els { exp = type_from(c, x, y); }
    let outer = c.missed;
    let outer_block = c.otherwise;
    c.missed = false;
    c.otherwise = no;
    let got = expr(c, x, exp)?;
    let missed = c.missed;
    c.missed = outer;
    c.otherwise = outer_block;
    if !missed { return Ok(got); }              // the first condition does not go on
    or_else(c, got, Some(x), no, merge, els, exp, pos)
}

// The rest of an `if`: its first block has the value `got`, and that comes from `first`.
fn or_else(c: *Check, got: V, first: Option<*Expr>, no: u32, merge: u32, els: Option<*Expr>, exp: *Ty, pos: Pos) -> Result<V, Fault> {
    let mut result: *Ty = null;
    let then_term = c.term;
    if !then_term { result = got.ty; block_takes(c, merge, result); jump(c, merge, got.vals); }
    enter(c, no);
    let mut second = unit_value(c);
    if let Some(x) = els { second = expr(c, x, if result != null { result } else { exp })?; }
    if let Some(x) = first && result != null && result != second.ty { second = like(c, x, result, second, pos); }
    if !c.term {
        if result == null { result = second.ty; block_takes(c, merge, result); }
        if result != second.ty {
            if els == None { return halt(c, pos, "`if` without `else` must have type `()`, found `{}`", show(c, result)); }
            return halt(c, pos, "`if` branches differ: `{}` vs `{}`", show(c, result), show(c, second.ty));
        }
        jump(c, merge, second.vals);
    } else if then_term { return Ok(never(c)); }
    enter(c, merge);
    Ok(V { ty: result, vals: block_values(c, merge) })
}

// ---- the types of expressions that are not checked yet

fn is_builtin(c: *Check, name: [u8]) -> bool { lookup(c, name) == null && static_named(c, name) == null && fn_named(c, name) == null }
fn asked(c: *Check, what: Asked, n: [u8]) -> bool {
    match what { Asked::Builtin => is_builtin(c, n), Asked::Untyped => is_untyped(c, n), Asked::Generic => is_generic(c.t, n) }
}
fn flexible(c: *Check, e: *Expr) -> bool { is_flexible(e, c, asked) }

// The type for `e` when it is flexible and the operand `other`, which must have the same type, is not.
fn type_from(c: *Check, e: *Expr, other: *Expr) -> *Ty { if flexible(c, e) && !flexible(c, other) { type_of(c, other) } else { null } }

// A number and a vector whose lanes have its type can be the two sides of an operator, of `min` and `max`, and the two
// values of `select`: the number is in all lanes then (`v - x`). See src/codegen.rs.
//
// `v` is the value of `e`, and `other` the type of the other side.
fn in_all_lanes(c: *Check, e: *Expr, v: V, other: *Ty) -> V {
    let lane = number_lane(c.t, other);
    if lane == null || c.term { return v; }
    let x = needed(c, e, v, lane);          // (`let k = 2.0; v * k`: `k` is an f32)
    if x.ty == lane { splat(c, other, x.vals[0]) } else { x }
}

// What `e` is expected to be where `exp` is: the type of the lanes, if that is a vector and `e` such a number.
fn lane_or(c: *Check, e: *Expr, exp: *Ty) -> *Ty {
    if exp == null { return null; }
    let lane = number_lane(c.t, exp);
    if lane != null && !flexible(c, e) && type_of(c, e) == lane { lane } else { exp }
}
fn from_or_lane(c: *Check, e: *Expr, other: *Expr, exp: *Ty) -> *Ty {
    let from = type_from(c, e, other);
    if from != null { from } else { lane_or(c, e, exp) }
}

// the type of an operator where one side has the type `ty`, and `other` is the other side
fn or_vector(c: *Check, ty: *Ty, other: *Expr) -> *Ty {
    let t = c.t;
    if ty != t.f32 && ty != t.i32 && ty != t.f64 && ty != t.i64 || flexible(c, other) { return ty; }
    let x = type_of(c, other);
    if x != null && number_lane(t, x) != null { x } else { ty }
}

// The type `e` will have when nothing is expected of it, or null if that is only known by checking it.
fn type_of(c: *Check, e: *Expr) -> *Ty { let ty = type_if_any(c, e); if ty == c.t.never { null } else { ty } }
fn type_of_some(c: *Check, e: Option<*Expr>) -> *Ty { match e { Some(x) => type_of(c, x), None => null } }

fn elem_of(x: *Ty) -> *Ty { match x.kind { Kind::Ptr(e) | Kind::Array(e, _) | Kind::Slice(e) | Kind::List(e) => e, _ => null } }

// the type that a name stands for as a function that is called
fn vector_named(c: *Check, name: [u8], pos: Pos) -> *Ty {
    let named = Type::Named(name, pos);
    if let Ok(x) = resolve_ty(c.t, &named) && let Kind::Vec(..) = x.kind { return x; }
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
            if let Kind::Enum(_) = ty.kind && of_ty(ty).list.len > 0 { return of_ty(ty).list[0]; }
            null
        }
        ExprKind::Unary(_, x) => type_of(c, x),
        ExprKind::Binary(op, l, r) => {
            if op == BinOp::And || op == BinOp::Or { return t.bool; }
            let first = !flexible(c, l);
            let mut side = type_of(c, if first { l } else { r });
            if first && side != null { side = or_vector(c, side, r); }
            if side == null || !compares(op) { return side; }
            match side.kind { Kind::Vec(_, n) => vec_of(t, Lane::Mask, n), _ => t.bool }
        }
        ExprKind::Cast(_, x) => match resolve(c, x) { Ok(ty) => ty, Err(_) => null },
        ExprKind::StructLit { name, fields, .. } => match struct_named(t, name, null) {
            Which::Known(ty, _) => ty,
            Which::Open(g, _) => infer(c, g, 0, fields, e.pos),
            Which::No => null,
        },
        ExprKind::Variant(x) => if let Some(list) = x.list { match resolve(c, list) { Ok(ty) => ty, Err(_) => null } } else { match variant_named(t, x.ty, x.name, null, e.pos) {
            Ok(Which::Known(ty, _)) => ty,
            Ok(Which::Open(g, k)) => infer(c, g, k, x.fields, e.pos),
            _ => null,
        } },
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
            if let Some(x) = then.tail && then.stmts.len == 0 && !flexible(c, x) { return type_of(c, x); }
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
                return match option_of(t, elem_of(ty), "pop", e.pos) { Ok(x) => x, Err(_) => null };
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
        if ty != null && let Kind::FnPtr(_, r) = ty.kind { return r; }
        let f = fn_named(c, name);
        if f == null { return null; }
        return if f.open { type_of_call(c, f, type_args, args) } else { f.ret };
    }
    let mut to: *Ty = null;
    if type_args.len > 0 && let Ok(x) = resolve(c, type_args[0]) { to = x; }
    match name {
        "alloc" => if to != null { ptr_to(t, to) } else { null },
        "splat" => to,
        "clock" => t.f64,
        "args" => slice_of_ty(t, slice_of_ty(t, t.u8)),
        "format" => if gives_room(c, args) { slice_of_ty(t, t.u8) } else { t.i64 },
        "any" | "all" | "flush_denormals" => t.bool,
        "first" => match option_of(t, t.i64, name, pos) { Ok(x) => x, Err(_) => null },
        "bits" => t.u32,
        "hsum" => { let ty = type_of_arg(c, args, 0); if ty != null { lane_ty(t, ty) } else { null } }
        "sqrt" | "abs" | "floor" | "shuffle" => type_of_arg(c, args, 0),
        "min" | "max" | "select" => {
            let first = if name == "select" { 1 } else { 0 };
            let ty = type_of_arg(c, args, first);
            if ty == null { return type_of_arg(c, args, first + 1); }
            if args.len == first + 2 { or_vector(c, ty, args[first + 1]) } else { ty }
        }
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
