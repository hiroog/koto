// Which definition each name means, in koto. It gives what src/names.rs gives, errors too (tests/names.rs
// compares the two), and its functions have the same names and order. The rules are told there.
// The names in the tree are changed in their place.
use "lexer.k";
use "ast.k";
use "parser.k";
use "../examples/arena.k";
use "../examples/names.k" as map;

struct Def {
    file: u32,
    renamed: Option<[u8]>,      // its name in the whole program, if it is not the one that is written
    constant: bool,
}
type Table = map::Map<[Def]>;

// something that a file defines
struct Defined { name: [u8], pos: Pos, constant: bool }

fn name_of(d: Def, written: [u8]) -> [u8] { match d.renamed { Some(to) => to, None => written } }

// what is in a table for a name
fn defs(t: *Table, name: [u8]) -> [Def] { match map::get(t, name) { Some(list) => list[0], None => none() } }

fn defined<T>(a: *Arena, to: *[Defined], all: [T], constant: bool) {
    for d in all { add(a, to, Defined { name: d.name, pos: d.pos, constant: constant }); }
}

// The two names in `ExprKind::Call` are `local?global`, if they differ: that of a local variable, which is
// called if it is a function pointer, and that of the function that is called if it is not.

fn resolve(a: *Arena, p: *Program) -> Result<(), Fault> {
    let mut links = 0;
    for l in p.links { links += l.len; }
    if p.files.len == 1 && links == 0 { return Ok(()); }

    let mut own: [Defined] = none();
    defined(a, &own, p.consts, true);
    defined(a, &own, p.statics, false);
    defined(a, &own, p.externs, false);
    defined(a, &own, p.fns, false);
    let mut all_types: [Defined] = none();
    defined(a, &all_types, p.types, false);
    defined(a, &all_types, p.structs, false);
    defined(a, &all_types, p.enums, false);
    // one's own `Option` replaces the one that every program has, in all files
    let mut own_types: [Defined] = none();
    for d in all_types { if !is_builtin(d.name) { add(a, &own_types, d); } }
    for l in p.links, file in 0u32.. {
        for link in l {
            for list in [own, own_types] {
                for d in list {
                    if d.pos.file == file && link.alias == Some(d.name) {
                        return fail(d.pos, format(room, a, "`{}` is also the name of a file here (`use .. as {}`)", d.name, d.name));
                    }
                }
            }
        }
    }

    let names = labels(a, p.files);
    let mut values = table(a, own);
    defer map::release(&values);
    let mut types = table(a, own_types);
    defer map::release(&types);
    let mut same = Same { .. };
    defer map::release(&same);
    rename_defs(a, &types, names, &same);

    let mut w = Walk { a: a, files: p.files, links: p.links, values: &values, types: &types, .. };
    defer { free(w.locals.ptr); free(w.changed.ptr); }
    // the types of C functions first: they say which declarations are the same
    let mut several: [*ExternDef] = none();
    for mut e in p.externs { if defs(&values, e.name).len > 1 { add(a, &several, &e); } }
    if several.len > 0 {
        // (what is looked up here is types, and constants in the length of an array)
        rename_defs(a, &values, names, &same);
        for mut d in p.types {
            ty(&w, d.ty)?;
            define(&w, &types, &d.name, d.pos);
        }
        for d in several { signature(&w, d)?; }
        same_externs(a, several, p.types, &same);
        // the tree as it was
        while let Some(c) = w.changed.pop() { c.at[0] = c.old; }
        for mut e in values.all { for mut d in e.value { d.renamed = None; } }
    }
    rename_defs(a, &values, names, &same);
    program_names(&w, p)
}

fn program_names(w: *Walk, p: *Program) -> Result<(), Fault> {
    for mut d in p.types {
        ty(w, d.ty)?;
        define(w, w.types, &d.name, d.pos);
    }
    for mut d in p.structs {
        w.params = d.params;
        for f in d.fields { ty(w, f.ty)?; }
        define(w, w.types, &d.name, d.pos);
    }
    for mut d in p.enums {
        w.params = d.params;
        if let Some(t) = d.tag { ty(w, t)?; }
        for v in d.variants {
            for f in v.fields { ty(w, f.ty)?; }
            some_expr(w, v.value)?;
        }
        define(w, w.types, &d.name, d.pos);
    }
    w.params = none();
    for mut d in p.consts {
        if let Some(t) = d.ty { ty(w, t)?; }
        expr(w, d.value)?;
        define(w, w.values, &d.name, d.pos);
    }
    for mut d in p.statics {
        ty(w, d.ty)?;
        some_expr(w, d.init)?;
        define(w, w.values, &d.name, d.pos);
    }
    for mut d in p.externs {
        signature(w, &d)?;
        define(w, w.values, &d.name, d.pos);
    }
    for mut d in p.fns {
        w.params = d.types;
        for mut x in d.params {
            ty(w, x.ty)?;
            local(w, &x.name, d.pos);
        }
        if let Some(t) = d.ret { ty(w, t)?; }
        block(w, &d.body)?;
        w.locals.len = 0;
        define(w, w.values, &d.name, d.pos);
    }
    Ok(())
}

// the name of a file without its directory and `.k`
fn stem(path: [u8]) -> [u8] {
    let mut from = path.len;
    while from > 0 && path[from - 1] != '/' && path[from - 1] != '\\' && path[from - 1] != ':' { from -= 1; }
    let name = path[from..];
    let mut n = name.len - 1;
    while n > 0 && name[n] != '.' { n -= 1; }
    if n > 0 { name[..n] } else { name }
}

// the names of the files, as they are put before the names in them
fn labels(a: *Arena, files: [SourceFile]) -> [[u8]] {
    let all = room::<[u8]>(a, files.len);
    for mut to in all, f in files, k in 0.. {
        to = stem(f.path);
        for other in files, j in 0.. {
            if j != k && stem(other.path) == stem(f.path) {
                to = f.path;
                while to.len >= 2 && to[to.len - 2..] == ".k" { to = to[..to.len - 2]; }
                break;
            }
        }
    }
    all
}

fn table(a: *Arena, all: [Defined]) -> Table {
    let mut t = Table { .. };
    for x in all {
        let list = map::get_or_add(&t, x.name, none());
        let mut there = false;
        for d in list[0] { if d.file == x.pos.file { there = true; } }
        if !there { add(a, list, Def { file: x.pos.file, renamed: None, constant: x.constant }); }
    }
    t
}

fn rename_defs(a: *Arena, t: *Table, labels: [[u8]], same: *Same) {
    for mut e in t.all {
        let twins = match map::get(same, e.key) { Some(list) => list[0], None => none() };
        // In a file that does not see it, a name like `min` is the function that every program has.
        let builtin = is_builtin(e.key);
        let mut one = true;
        // the name as it is: for that of the program, and what is the same as that
        let mut program: Option<u32> = None;
        for d in e.value {
            let file = first(twins, d.file);
            if file != e.value[0].file { one = false; }
            if d.file == 0 { program = Some(file); }
        }
        if e.key == "main" || !builtin && one { continue; }
        for mut d in e.value {
            let file = first(twins, d.file);
            if builtin || program != Some(file) { d.renamed = Some(format(room, a, "{}::{}", labels[file], e.key)); }
        }
    }
}

// For the name of a C function: each file that declares it with the same types as an earlier file, and
// that file.
struct Twin { file: u32, first: u32 }
type Same = map::Map<[Twin]>;

fn first(twins: [Twin], file: u32) -> u32 {
    for t in twins { if t.file == file { return t.first; } }
    file
}

fn same_externs(a: *Arena, externs: [*ExternDef], aliases: [TypeDef], same: *Same) {
    let mut seen: map::Map<[*ExternDef]> = map::Map { .. };     // one for each list of types
    defer map::release(&seen);
    for e in externs {
        let list = map::get_or_add(&seen, e.name, none());
        let twins = map::get_or_add(same, e.name, none());
        let file = e.pos.file;
        let mut there = first(twins[0], file) != file;
        for x in list[0] { if x.pos.file == file { there = true; } }
        if there { continue; }          // a second one in the same file has to be the same (code generation tells)
        let mut c = Compare { aliases: aliases, .. };
        defer free(c.going_on.ptr);
        let mut like: Option<*ExternDef> = None;
        for x in list[0] { if same_signature(&c, x, e) { like = Some(x); break; } }
        match like {
            Some(x) => add(a, twins, Twin { file: file, first: x.pos.file }),
            None => add(a, list, e),
        }
    }
}

// Whether two types are the same, by the names that they have in the whole program. Where that cannot be
// told here, they are: then they get one name, and code generation, which knows the types, does not accept
// two declarations with that name if they differ.
struct Compare {
    aliases: [TypeDef],
    going_on: Vec<Pair>,        // an alias that leads to itself ends here
}
struct Pair { a: [u8], b: [u8], other: *Type }       // other: what a name is compared with, if that has none

fn same_signature(c: *Compare, a: *ExternDef, b: *ExternDef) -> bool {
    if a.params.len != b.params.len { return false; }
    for x in a.params, y in b.params { if !same_types(c, x.ty, y.ty) { return false; } }
    same_rets(c, a.ret, b.ret)
}

fn same_rets(c: *Compare, a: Option<*Type>, b: Option<*Type>) -> bool {
    let Some(x) = a else { return is_nothing(b); };
    let Some(y) = b else { return is_nothing(a); };
    same_types(c, x, y)
}
fn is_nothing(t: Option<*Type>) -> bool { match t { None | Some(Type::Unit) => true, _ => false } }

fn alias_of(c: *Compare, t: *Type) -> Option<*Type> {
    if let Type::Named(name, _) = t { for d in c.aliases { if d.name == name { return Some(d.ty); } } }
    None
}

fn same_lists(c: *Compare, a: [*Type], b: [*Type]) -> bool {
    if a.len != b.len { return false; }
    for x in a, y in b { if !same_types(c, x, y) { return false; } }
    true
}

fn same_types(c: *Compare, a: *Type, b: *Type) -> bool {
    // (src/names.rs looks only at two names, and does not end for `type A = B; type B = A;` and a `*i64`)
    let mut now = Pair { .. };
    if let Type::Named(x, _) = a { now.a = x; } else { now.other = a; }
    if let Type::Named(y, _) = b { now.b = y; } else { now.other = b; }
    if now.a.len > 0 || now.b.len > 0 {
        if now.a == now.b { return true; }
        for p in c.going_on { if p.a == now.a && p.b == now.b && p.other == now.other { return true; } }
        c.going_on.push(now);
    }
    let to_a = alias_of(c, a);
    let to_b = alias_of(c, b);
    if to_a != None || to_b != None {
        return same_types(c, match to_a { Some(t) => t, None => a }, match to_b { Some(t) => t, None => b });
    }
    match a {
        Type::Never => b[0] == Type::Never,
        Type::Unit => b[0] == Type::Unit,
        Type::Of(x, xs, _) => if let Type::Of(y, ys, _) = b { x == y && same_lists(c, xs, ys) } else { false },
        Type::Ptr(x) => if let Type::Ptr(y) = b { same_types(c, x, y) } else { false },
        Type::Slice(x) => if let Type::Slice(y) = b { same_types(c, x, y) } else { false },
        Type::List(x) => if let Type::List(y) = b { same_types(c, x, y) } else { false },
        Type::Array(x, n) => {
            let Type::Array(y, m) = b else { return false; };
            if let ExprKind::Int(i, _, _) = n.kind { if let ExprKind::Int(j, _, _) = m.kind { if i != j { return false; } } }
            same_types(c, x, y)
        }
        Type::Fn(xs, x) => if let Type::Fn(ys, y) = b { same_lists(c, xs, ys) && same_rets(c, x, y) } else { false },
        Type::Named(..) => false,
    }
}

struct Local { name: [u8], to: Option<[u8]> }       // and what it is called instead (see `local`)
struct Change { at: *[u8], old: [u8] }
struct Found { name: [u8], constant: bool }

struct Walk {
    a: *Arena,
    files: [SourceFile],
    links: [[Link]],
    values: *Table,
    types: *Table,
    locals: Vec<Local>,
    params: [[u8]],             // the types that are parameters of what is being looked at
    changed: Vec<Change>,       // every name in the tree that is another one now
}

fn halt<T>(w: *Walk, pos: Pos, why: Format) -> Result<T, Fault> { fail(pos, format(room, w.a, why)) }

fn change(w: *Walk, name: *[u8], to: [u8]) {
    w.changed.push(Change { at: name, old: name[0] });
    name[0] = to;
}

fn define(w: *Walk, t: *Table, name: *[u8], pos: Pos) {
    for d in defs(t, name[0]) {
        if d.file == pos.file { if let Some(to) = d.renamed { change(w, name, to); } return; }
    }
}

// What `name` in the file of `pos` means: its name in the whole program, and whether it is a constant.
// None: no file defines it.
fn find(w: *Walk, t: *Table, name: [u8], pos: Pos) -> Result<Option<Found>, Fault> {
    let links = w.links[pos.file];
    for i in 1..name.len {
        if name[i] != ':' || name[i - 1] != ':' { continue; }
        let n = name[i + 1..];
        for l in links {
            if l.alias != Some(name[..i - 1]) { continue; }
            if l.file == NOT_READ { return Ok(Some(Found { name: name, constant: true })); }       // as it is; it may be a constant
            for d in defs(t, n) { if d.file == l.file { return Ok(Some(Found { name: name_of(d, n), constant: d.constant })); } }
            let what = if t == w.types { "type" } else { "function, constant or static" };
            return halt(w, pos, "there is no {} `{}` in {}", what, n, w.files[l.file].path);
        }
        return Ok(None);
    }
    let list = defs(t, name);
    for d in list { if d.file == pos.file { return Ok(Some(Found { name: name_of(d, name), constant: d.constant })); } }
    let mut seen: Option<Def> = None;
    for d in list {
        let mut here = false;
        for l in links { if l.file == d.file && l.alias == None { here = true; } }
        if !here { continue; }
        // (a C function that several files declare is one function)
        if let Some(one) = seen {
            if one.renamed != d.renamed {
                return halt(w, pos, "`{}` is in {} and in {}: write `use \"..\" as file;` for one of them, and `file::{}`", name, w.files[one.file].path, w.files[d.file].path, name);
            }
        } else { seen = Some(d); }
    }
    let Some(d) = seen else { return Ok(None); };
    Ok(Some(Found { name: name_of(d, name), constant: d.constant }))
}

// The same, where a name has to be there: one that is only in files which are not used here is an error.
// `koto bind` and code generation tell of a name that is nowhere.
fn rename(w: *Walk, t: *Table, name: *[u8], pos: Pos) -> Result<(), Fault> {
    let n = name[0];
    if let Some(f) = find(w, t, n, pos)? {
        if f.name != n { change(w, name, f.name); }
        return Ok(());
    }
    let list = defs(t, n);
    if list.len == 0 || is_builtin(n) { return Ok(()); }
    let links = w.links[pos.file];
    // for `koto bind`: it can be in the file that is to be written, although another file has the same
    // name (`::name` is not taken for that one)
    for l in links { if l.file == NOT_READ && l.alias == None { change(w, name, format(room, w.a, "::{}", n)); return Ok(()); } }
    for d in list {
        for l in links { if l.file == d.file { if let Some(file) = l.alias { return halt(w, pos, "unknown name `{}`: write `{}::{}`", n, file, n); } } }
    }
    halt(w, pos, "`{}` is in {}, which this file does not `use`", n, w.files[list[0].file].path)
}

// A new local variable. Code generation would take it for a constant of the same name in a file that is not
// used here: then the variable gets another name.
fn local(w: *Walk, name: *[u8], pos: Pos) {
    let n = name[0];
    let mut hidden = false;
    for d in defs(w.values, n) { if d.constant && d.renamed == None { hidden = true; } }
    if hidden { if let Ok(Some(f)) = find(w, w.values, n, pos) { if f.name == n { hidden = false; } } }
    if !hidden { w.locals.push(Local { name: n, to: None }); return; }
    let to = format(room, w.a, "{}'", n);
    w.locals.push(Local { name: n, to: Some(to) });
    change(w, name, to);
}

fn lookup(w: *Walk, name: [u8]) -> Option<Local> {
    let mut i = w.locals.len;
    while i > 0 { i -= 1; if w.locals[i].name == name { return Some(w.locals[i]); } }
    None
}

fn tys(w: *Walk, all: [*Type]) -> Result<(), Fault> { for t in all { ty(w, t)?; } Ok(()) }

fn ty(w: *Walk, t: *Type) -> Result<(), Fault> {
    match t {
        Type::Never | Type::Unit => Ok(()),
        Type::Named(mut name, pos) => if holds(w.params, name) { Ok(()) } else { rename(w, w.types, &name, pos) },
        Type::Of(mut name, args, pos) => { rename(w, w.types, &name, pos)?; tys(w, args) }
        Type::Ptr(x) => ty(w, x),
        Type::Slice(x) => ty(w, x),
        Type::List(x) => ty(w, x),
        Type::Array(x, n) => { ty(w, x)?; expr(w, n) }
        Type::Fn(params, ret) => { tys(w, params)?; if let Some(r) = ret { ty(w, r)?; } Ok(()) }
    }
}

fn signature(w: *Walk, d: *ExternDef) -> Result<(), Fault> {
    for x in d.params { ty(w, x.ty)?; }
    if let Some(t) = d.ret { ty(w, t)?; }
    Ok(())
}

fn block(w: *Walk, b: *Block) -> Result<(), Fault> {
    let outer = w.locals.len;
    for mut s in b.stmts { stmt(w, &s)?; }
    some_expr(w, b.tail)?;
    w.locals.len = outer;
    Ok(())
}

fn stmt(w: *Walk, s: *Stmt) -> Result<(), Fault> {
    let outer = w.locals.len;
    match s {
        Stmt::Let { mut name, ty: t, init, pos, .. } => {
            if let Some(t) = t { ty(w, t)?; }
            expr(w, init)?;
            local(w, &name, pos);
        }
        Stmt::LetElse(l) => {
            if let Some(t) = l.ty { ty(w, t)?; }
            expr(w, l.init)?;
            block(w, &l.els)?;
            pattern(w, &l.pat, l.pat_pos)?;
        }
        Stmt::Assign { target, value, .. } => { expr(w, target)?; expr(w, value)?; }
        Stmt::Expr(e) => expr(w, e)?,
        Stmt::Ended(e) => expr(w, e)?,
        Stmt::While { cond, mut body } => { expr(w, cond)?; block(w, &body)?; }
        Stmt::Loop { mut body } => block(w, &body)?,
        Stmt::Defer(body, _) => block(w, body)?,
        Stmt::For { mut var, start, end, mut body, pos } => {
            expr(w, start)?;
            expr(w, end)?;
            local(w, &var, pos);
            block(w, &body)?;
            w.locals.len = outer;
        }
        Stmt::ForEach { items, mut body, .. } => {
            for x in items { expr(w, x.over)?; }
            for mut x in items { local(w, &x.name, x.pos); }
            block(w, &body)?;
            w.locals.len = outer;
        }
        Stmt::Return(e, _) => some_expr(w, e)?,
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
    Ok(())
}

fn pattern(w: *Walk, p: *Pattern, pos: Pos) -> Result<(), Fault> {
    match p {
        Pattern::Any | Pattern::Else => {}
        // always a new variable
        Pattern::Name(mut name, _) => {
            if let Some(f) = find(w, w.values, name, pos)? {
                if f.constant { return halt(w, pos, "`{}` is a constant, but a name in here is a new variable: write another name, and compare it in the arm (`if x == {} {{ .. }}`)", name, name); }
                if has_file(name) { return halt(w, pos, "`{}` cannot be the name of a new variable", name); }
            }
            local(w, &name, pos);
        }
        Pattern::Value(x) => expr(w, x)?,
        Pattern::Range(x, y, _) => { expr(w, x)?; expr(w, y)?; }
        Pattern::Variant(v) => {
            rename(w, w.types, &v.ty, pos)?;
            for mut f in v.fields { pattern(w, &f.pat, f.pos)?; }
        }
        Pattern::Or(all) => { for mut x in all { pattern(w, &x.pat, x.pos)?; } }
    }
    Ok(())
}

fn call(w: *Walk, name: *[u8], pos: Pos) -> Result<(), Fault> {
    let n = name[0];
    let Some(l) = lookup(w, n) else { return rename(w, w.values, name, pos); };
    let variable = match l.to { Some(to) => to, None => n };
    // (`find`: if no function is seen from here, only the variable can be meant)
    if let Some(f) = find(w, w.values, n, pos)? {
        if f.name != variable { change(w, name, format(room, w.a, "{}?{}", variable, f.name)); return Ok(()); }
    }
    if variable != n { change(w, name, variable); }
    Ok(())
}

fn exprs(w: *Walk, all: [*Expr]) -> Result<(), Fault> { for x in all { expr(w, x)?; } Ok(()) }
fn some_expr(w: *Walk, e: Option<*Expr>) -> Result<(), Fault> { match e { Some(x) => expr(w, x), None => Ok(()) } }

fn expr(w: *Walk, e: *Expr) -> Result<(), Fault> {
    let pos = e.pos;
    match &e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) => {}
        ExprKind::Var(mut name) => match lookup(w, name) {
            Some(l) => if let Some(to) = l.to { change(w, &name, to); },
            None => rename(w, w.values, &name, pos)?,
        },
        ExprKind::Binary(_, a, b) => { expr(w, a)?; expr(w, b)?; }
        ExprKind::Index(a, b) => { expr(w, a)?; expr(w, b)?; }
        ExprKind::ArrayRepeat(a, b) => { expr(w, a)?; expr(w, b)?; }
        ExprKind::Unary(_, x) => expr(w, x)?,
        ExprKind::Try(x) => expr(w, x)?,
        ExprKind::AddrOf(x) => expr(w, x)?,
        ExprKind::Field(x, _) => expr(w, x)?,
        ExprKind::Call { mut name, type_args, args } => { call(w, &name, pos)?; tys(w, type_args)?; exprs(w, args)?; }
        ExprKind::CallPtr(f, args) => { expr(w, f)?; exprs(w, args)?; }
        ExprKind::SliceOf(x, from, to) => { expr(w, x)?; some_expr(w, from)?; some_expr(w, to)?; }
        ExprKind::StructLit { mut name, fields, .. } => { rename(w, w.types, &name, pos)?; for f in fields { expr(w, f.value)?; } }
        ExprKind::Variant(v) => { rename(w, w.types, &v.ty, pos)?; for f in v.fields { expr(w, f.value)?; } }
        ExprKind::Cast(x, t) => { expr(w, x)?; ty(w, t)?; }
        ExprKind::If { cond, mut then, els } => { expr(w, cond)?; block(w, &then)?; some_expr(w, els)?; }
        ExprKind::Match(on, arms) => {
            expr(w, on)?;
            let outer = w.locals.len;
            for mut a in arms {
                pattern(w, &a.pat, a.pos)?;
                expr(w, a.body)?;
                w.locals.len = outer;
            }
        }
        ExprKind::Block(mut b) => block(w, &b)?,
        ExprKind::ArrayLit(all) => exprs(w, all)?,
    }
    Ok(())
}
