// Questions about a syntax tree that need no types, in koto: the last part of src/codegen.rs. For types.k and check.k.
use "ast.k";
use "lexer.k";

// Calls `f` for every expression in a block or an expression, the outer one first.
fn walk_block<C>(b: Block, c: C, f: fn(C, *Expr)) {
    for s in b.stmts {
        match s {
            Stmt::Let { init, .. } => walk_expr(init, c, f),
            Stmt::LetElse(l) => { walk_expr(l.init, c, f); walk_block(l.els, c, f); }
            Stmt::Assign { target, value, .. } => { walk_expr(target, c, f); walk_expr(value, c, f); }
            Stmt::Expr(e) | Stmt::Ended(e) | Stmt::Return(Some(e), _) => walk_expr(e, c, f),
            Stmt::While { cond, body } => { walk_expr(cond, c, f); walk_block(body, c, f); }
            Stmt::Loop { body } => walk_block(body, c, f),
            Stmt::Defer(body, _) => walk_block(body[0], c, f),
            Stmt::For { start, end, body, .. } => { walk_expr(start, c, f); walk_expr(end, c, f); walk_block(body, c, f); }
            Stmt::ForEach { items, body, .. } => { for x in items { walk_expr(x.over, c, f); } walk_block(body, c, f); }
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    walk_some(b.tail, c, f);
}
fn walk_some<C>(e: Option<*Expr>, c: C, f: fn(C, *Expr)) { if let Some(x) = e { walk_expr(x, c, f); } }
fn walk_all<C>(all: [*Expr], c: C, f: fn(C, *Expr)) { for x in all { walk_expr(x, c, f); } }
fn walk_values<C>(all: [FieldValue], c: C, f: fn(C, *Expr)) { for x in all { walk_expr(x.value, c, f); } }

fn walk_expr<C>(e: *Expr, c: C, f: fn(C, *Expr)) {
    f(c, e);
    match e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) | ExprKind::Var(_) | ExprKind::Otherwise => {}
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => { walk_expr(a, c, f); walk_expr(b, c, f); }
        ExprKind::SliceOf(x, a, b) => { walk_expr(x, c, f); walk_some(a, c, f); walk_some(b, c, f); }
        ExprKind::Unary(_, x) | ExprKind::Field(x, _) | ExprKind::Cast(x, _) | ExprKind::Try(x) | ExprKind::AddrOf(x) | ExprKind::ArrayRepeat(x, _) => walk_expr(x, c, f),
        ExprKind::Call { args, .. } => walk_all(args, c, f),
        ExprKind::ArrayLit(all) => walk_all(all, c, f),
        ExprKind::CallPtr(callee, args) => { walk_expr(callee, c, f); walk_all(args, c, f); }
        ExprKind::StructLit { fields, .. } => walk_values(fields, c, f),
        ExprKind::If { cond, then, els } => { walk_expr(cond, c, f); walk_block(then, c, f); walk_some(els, c, f); }
        ExprKind::Variant(v) => walk_values(v.fields, c, f),
        ExprKind::Match(on, arms) => { walk_expr(on, c, f); for a in arms { walk_expr(a.body, c, f); } }
        ExprKind::Chain(x, els) => { walk_expr(x, c, f); walk_some(els, c, f); }
        ExprKind::Block(b) => walk_block(b, c, f),
    }
}

// What a name can be asked: is it the builtin function here, a `const` without a type, a struct or an enum with
// parameters?
enum Asked { Builtin, Untyped, Generic }

// Is `e` made only of literals without a suffix, so that it takes whatever type its context needs? (`None` takes the
// type that is needed as well.)
fn is_flexible<C>(e: *Expr, c: C, is: fn(C, Asked, [u8]) -> bool) -> bool {
    match e.kind {
        ExprKind::Int(_, suffix, _) | ExprKind::Float(_, suffix) => suffix == None,
        ExprKind::Null | ExprKind::Otherwise => true,
        ExprKind::Var(n) => is(c, Asked::Untyped, n),
        ExprKind::Unary(_, x) | ExprKind::ArrayRepeat(x, _) => is_flexible(x, c, is),
        ExprKind::Binary(op, a, b) => !gives_bool(op) && is_flexible(a, c, is) && is_flexible(b, c, is),
        ExprKind::ArrayLit(all) => all_flexible(all, c, is),
        ExprKind::StructLit { name, fields, .. } => is(c, Asked::Generic, name) && flexible_values(fields, c, is),
        ExprKind::Variant(v) => is(c, Asked::Generic, v.ty) && flexible_values(v.fields, c, is),
        ExprKind::Block(b) => some_flexible(b.tail, c, is),
        ExprKind::Match(_, arms) => { for a in arms { if !is_flexible(a.body, c, is) { return false; } } true }
        ExprKind::If { then, els, .. } => some_flexible(then.tail, c, is) && some_flexible(els, c, is),
        ExprKind::Chain(x, els) => is_flexible(x, c, is) && some_flexible(els, c, is),
        ExprKind::Call { name, type_args, args } => match name {
            "size_of" => is(c, Asked::Builtin, name),
            "sqrt" | "abs" | "floor" | "min" | "max" => all_flexible(args, c, is) && is(c, Asked::Builtin, name),
            "splat" => type_args.len == 0 && all_flexible(args, c, is) && is(c, Asked::Builtin, name),
            "select" => args.len == 3 && all_flexible(args[1..], c, is) && is(c, Asked::Builtin, name),
            _ => false,
        },
        _ => false,
    }
}
fn some_flexible<C>(e: Option<*Expr>, c: C, is: fn(C, Asked, [u8]) -> bool) -> bool { match e { Some(x) => is_flexible(x, c, is), None => false } }
fn all_flexible<C>(all: [*Expr], c: C, is: fn(C, Asked, [u8]) -> bool) -> bool { for x in all { if !is_flexible(x, c, is) { return false; } } true }
fn flexible_values<C>(all: [FieldValue], c: C, is: fn(C, Asked, [u8]) -> bool) -> bool { for x in all { if !is_flexible(x.value, c, is) { return false; } } true }

fn compares(op: BinOp) -> bool { match op { BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => true, _ => false } }
fn gives_bool(op: BinOp) -> bool { compares(op) || op == BinOp::And || op == BinOp::Or }

// Can the function return in here? (A `defer` cannot.)
fn block_returns(b: Block) -> bool { for s in b.stmts { if stmt_returns(s) { return true; } } some_returns(b.tail) }
fn some_returns(e: Option<*Expr>) -> bool { match e { Some(x) => expr_returns(x), None => false } }
fn all_return(all: [*Expr]) -> bool { for x in all { if expr_returns(x) { return true; } } false }
fn values_return(all: [FieldValue]) -> bool { for x in all { if expr_returns(x.value) { return true; } } false }
fn stmt_returns(s: Stmt) -> bool {
    match s {
        Stmt::Return(..) => true,
        Stmt::Let { init, .. } => expr_returns(init),
        Stmt::LetElse(l) => expr_returns(l.init) || block_returns(l.els),
        Stmt::Assign { target, value, .. } => expr_returns(target) || expr_returns(value),
        Stmt::Expr(e) | Stmt::Ended(e) => expr_returns(e),
        Stmt::While { cond, body } => expr_returns(cond) || block_returns(body),
        Stmt::Loop { body } => block_returns(body),
        Stmt::For { start, end, body, .. } => expr_returns(start) || expr_returns(end) || block_returns(body),
        Stmt::ForEach { items, body, .. } => { for x in items { if expr_returns(x.over) { return true; } } block_returns(body) }
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Defer(..) => false,
    }
}
fn expr_returns(e: *Expr) -> bool {
    match e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) | ExprKind::Var(_) | ExprKind::Otherwise => false,
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => expr_returns(a) || expr_returns(b),
        ExprKind::SliceOf(x, a, b) => expr_returns(x) || some_returns(a) || some_returns(b),
        ExprKind::Unary(_, x) | ExprKind::Field(x, _) | ExprKind::Cast(x, _) | ExprKind::AddrOf(x) | ExprKind::ArrayRepeat(x, _) => expr_returns(x),
        ExprKind::Try(_) => true,
        ExprKind::Call { args, .. } => all_return(args),
        ExprKind::ArrayLit(all) => all_return(all),
        ExprKind::CallPtr(callee, args) => expr_returns(callee) || all_return(args),
        ExprKind::StructLit { fields, .. } => values_return(fields),
        ExprKind::If { cond, then, els } => expr_returns(cond) || block_returns(then) || some_returns(els),
        ExprKind::Variant(v) => values_return(v.fields),
        ExprKind::Match(on, arms) => { if expr_returns(on) { return true; } for a in arms { if expr_returns(a.body) { return true; } } false }
        ExprKind::Chain(x, els) => expr_returns(x) || some_returns(els),
        ExprKind::Block(b) => block_returns(b),
    }
}

// The two names in `ExprKind::Call`, if they differ: that of a local variable, which is called if it is a function
// pointer, and that of the function that is called if it is not (`local?global`, see names.k).
fn local_name(n: [u8]) -> [u8] { for x in n, i in 0.. { if x == '?' { return n[..i]; } } n }
fn global_name(n: [u8]) -> [u8] { for x in n, i in 0.. { if x == '?' { return n[i + 1..]; } } n }
