// The names in a function that nothing declares, in koto: `Names::unknown_in` in src/bind_names.rs. It is for functions
// with types as parameters that nothing uses: of these only the names are checked.
use "lexer.k";
use "ast.k";
use "lists.k";
use "walk.k";
use "../examples/arena.k";

struct Wanted { name: [u8], pos: Pos }
struct Names {
    a: *Arena,
    p: *Program,
    params: [[u8]],         // the types that are parameters of the function
    locals: [[u8]],
    vars: [Wanted],
    maybe: [[u8]],          // names of new variables that could be constants
    found: Option<Wanted>,  // the first name that nothing declares
}

fn is_built_in(n: [u8]) -> bool {
    match n {
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" | "bool" | "void" | "Option" | "Result" | "Format" | "f32x4" | "f32x8" | "i32x4" | "i32x8" | "m32x4" | "m32x8" => true,
        "print" | "format" | "sqrt" | "abs" | "floor" | "min" | "max" | "clock" | "flush_denormals" | "args" | "alloc" | "free" | "size_of" | "splat" | "select" | "any" | "all" | "first" | "bits" | "hsum" | "shuffle" => true,
        _ => false,
    }
}
fn defines<T>(all: [T], n: [u8]) -> bool { for d in all { if d.name == n { return true; } } false }
fn is_declared(p: *Program, n: [u8]) -> bool {
    defines(p.types, n) || defines(p.structs, n) || defines(p.enums, n) || defines(p.consts, n) || defines(p.statics, n) || defines(p.externs, n) || defines(p.fns, n)
}

// `name` of `file::name`
fn last_part(n: [u8]) -> [u8] {
    let mut from = 0;
    for i in 1..n.len { if n[i - 1] == ':' && n[i] == ':' { from = i + 1; } }
    n[from..]
}

fn unknown_in(a: *Arena, p: *Program, f: *FnDef) -> Option<Wanted> {
    let mut n = Names { a: a, p: p, params: f.types, .. };
    for x in f.params { names_in_type(&n, x.ty); add(a, &n.locals, x.name); }
    if let Some(r) = f.ret { names_in_type(&n, r); }
    names_in_block(&n, f.body);
    for v in n.vars { if !holds(n.locals, v.name) { want(&n, v.name, v.pos); } }
    n.found
}

fn want(n: *Names, name: [u8], pos: Pos) {
    if n.found != None || is_built_in(name) || is_declared(n.p, name) || holds(n.maybe, last_part(name)) { return; }
    n.found = Some(Wanted { name: last_part(name), pos: pos });
}

fn names_in_type(n: *Names, t: *Type) {
    match t {
        Type::Never | Type::Unit => {}
        Type::Named(x, pos) => if !holds(n.params, x) { want(n, x, pos); },
        Type::Of(x, all, pos) => { want(n, x, pos); for e in all { names_in_type(n, e); } }
        Type::Ptr(e) | Type::Slice(e) | Type::List(e) => names_in_type(n, e),
        Type::Array(e, size) => { names_in_type(n, e); names_in(n, size); }
        Type::Fn(ps, r) => { for e in ps { names_in_type(n, e); } if let Some(e) = r { names_in_type(n, e); } }
    }
}

fn names_in_block(n: *Names, b: Block) {
    for s in b.stmts {
        match s {
            Stmt::Let { name, ty, init, .. } => {
                add(n.a, &n.locals, name);
                if let Some(t) = ty { names_in_type(n, t); }
                names_in(n, init);
            }
            Stmt::LetElse(l) => {
                if let Some(t) = l.ty { names_in_type(n, t); }
                names_in(n, l.init);
                names_in_pattern(n, &l.pat, l.pos);
                names_in_block(n, l.els);
            }
            Stmt::Assign { target, value, .. } => { names_in(n, target); names_in(n, value); }
            Stmt::Expr(e) | Stmt::Ended(e) | Stmt::Return(Some(e), _) => names_in(n, e),
            Stmt::While { cond, body } => { names_in(n, cond); names_in_block(n, body); }
            Stmt::Loop { body } => names_in_block(n, body),
            Stmt::Defer(body, _) => names_in_block(n, body[0]),
            Stmt::For { var, start, end, body, .. } => {
                add(n.a, &n.locals, var);
                names_in(n, start);
                names_in(n, end);
                names_in_block(n, body);
            }
            Stmt::ForEach { items, body, .. } => {
                for x in items { add(n.a, &n.locals, x.name); names_in(n, x.over); }
                names_in_block(n, body);
            }
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    names_in_some(n, b.tail);
}

fn names_in_pattern(n: *Names, p: *Pattern, pos: Pos) {
    match p {
        Pattern::Any | Pattern::Else => {}
        // A new name, but it is looked up if it is written like a constant.
        Pattern::Name(x, mutable) => {
            let mut small = false;
            for c in x { if c >= 'a' && c <= 'z' { small = true; } }
            if !mutable && (has_file(x) || !small) {
                add(n.a, &n.maybe, x);
                add(n.a, &n.vars, Wanted { name: x, pos: pos });
            } else { add(n.a, &n.locals, x); }
        }
        Pattern::Value(x) => names_in(n, x),
        Pattern::Range(x, y, _) => { names_in(n, x); names_in(n, y); }
        Pattern::Variant(v) => { for mut f in v.fields { names_in_pattern(n, &f.pat, f.pos); } }
        Pattern::Or(all) => { for mut x in all { names_in_pattern(n, &x.pat, x.pos); } }
    }
}

fn names_in_some(n: *Names, e: Option<*Expr>) { if let Some(x) = e { names_in(n, x); } }
fn names_in_all(n: *Names, all: [*Expr]) { for x in all { names_in(n, x); } }
fn names_in(n: *Names, e: *Expr) {
    match e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) => {}
        ExprKind::Var(x) => add(n.a, &n.vars, Wanted { name: x, pos: e.pos }),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::ArrayRepeat(a, b) => { names_in(n, a); names_in(n, b); }
        ExprKind::Unary(_, x) | ExprKind::Try(x) | ExprKind::AddrOf(x) | ExprKind::Field(x, _) => names_in(n, x),
        ExprKind::Call { name, type_args, args } => {
            add(n.a, &n.vars, Wanted { name: global_name(name), pos: e.pos });     // or a local function pointer
            for t in type_args { names_in_type(n, t); }
            names_in_all(n, args);
        }
        ExprKind::CallPtr(f, args) => { names_in(n, f); names_in_all(n, args); }
        ExprKind::SliceOf(x, a, b) => { names_in(n, x); names_in_some(n, a); names_in_some(n, b); }
        ExprKind::StructLit { name, fields, .. } => { want(n, name, e.pos); for f in fields { names_in(n, f.value); } }
        ExprKind::Cast(x, t) => { names_in(n, x); names_in_type(n, t); }
        ExprKind::If { cond, then, els } => { names_in(n, cond); names_in_block(n, then); names_in_some(n, els); }
        ExprKind::Variant(v) => { if let Some(t) = v.list { names_in_type(n, t); } for f in v.fields { names_in(n, f.value); } }
        ExprKind::Match(on, arms) => { names_in(n, on); for mut a in arms { names_in_pattern(n, &a.pat, a.pos); names_in(n, a.body); } }
        ExprKind::Chain(x, els) => { names_in(n, x); names_in_some(n, els); }
        ExprKind::Otherwise => {}
        ExprKind::Block(b) => names_in_block(n, b),
        ExprKind::ArrayLit(all) => names_in_all(n, all),
    }
}
