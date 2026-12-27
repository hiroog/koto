// The parser of mame, the script language of mame.k: tokens -> tree. It also finds out which variable each name means.
//   A statement ends at a `;`, or at the end of the line. Inside of ( ) a line end means nothing.
use "arena.k";
use "names.k" as names;
use "mame_lexer.k";
use "mame_ast.k";
use "mame_value.k";

// The variables outside of every block. They stay from one line to the next where lines are typed in.
struct Globals {
    names: names::Map<Global>,
    values: Vec<Value>,
}
struct Global { at: i32, declared: bool }       // at: in `values`

fn global_named(g: *Globals, texts: *Arena, name: [u8]) -> *Global {
    let n = g.values.len as i32;
    let x = names::get_or_keep(&g.names, texts, name, Global { at: n, declared: false });
    if x.at == n { g.values.push(Value::Unset); }
    x
}

fn declare_builtins(g: *Globals, texts: *Arena) {
    for b in BUILTINS {
        let x = global_named(g, texts, b.name);
        x.declared = true;
        g.values[x.at as i64] = Value::Builtin(b.which);
    }
}

struct Use { name: [u8], pos: Pos }

struct Parser {
    a: *Arena,
    tokens: [Token],
    at: i64,
    globals: *Globals,
    open: i32,                  // so many ( are open
    nested: i32,                // so many calls of the parser are inside of each other
    later: Vec<Use>,            // names that are not declared yet: a function may use what comes after it
}

const DEEPEST: i32 = 200;       // more would be too much for the stack of the parser, and of what goes over the tree

fn tok(p: *Parser) -> Tok { p.tokens[p.at].tok }
fn pos(p: *Parser) -> Pos { p.tokens[p.at].pos }
fn next(p: *Parser) { if p.at + 1 < p.tokens.len { p.at += 1; } }
fn accept(p: *Parser, t: Tok) -> bool {
    if tok(p) != t { return false; }
    next(p);
    true
}
// does the line end before the next token, where that counts?
fn line_ends(p: *Parser) -> bool { p.open == 0 && p.tokens[p.at].first }

fn found(p: *Parser) -> [u8] { if tok(p) == Tok::Eof { "the end" } else { format(room, p.a, "`{}`", p.tokens[p.at].text) } }
fn expect(p: *Parser, t: Tok, text: [u8]) -> Result<(), Fault> {
    if accept(p, t) { return Ok(()); }
    fail(p.a, pos(p), "expected {}, found {}", text, found(p))
}
fn name(p: *Parser) -> Result<[u8], Fault> {
    let Tok::Name(s) = tok(p) else { return fail(p.a, pos(p), "expected a name, found {}", found(p)); };
    next(p);
    Ok(s)
}

// ---- expressions

fn node(p: *Parser, pos: Pos, kind: ExprKind) -> Result<*Expr, Fault> {
    let mut depth = 0;
    match kind {
        ExprKind::Unary(_, x) => depth = x.depth,
        ExprKind::Binary(_, x, y) | ExprKind::And(x, y) | ExprKind::Or(x, y) => depth = max(x.depth, y.depth),
        ExprKind::Call(f, args) => { depth = f.depth; for x in args { depth = max(depth, x[0].depth); } }
        _ => {}
    }
    if depth >= 2 * DEEPEST { return fail(p.a, pos, "this expression is too long: give a name to a part of it"); }
    Ok(keep_one(p.a, Expr { kind: kind, pos: pos, depth: depth + 1 }))
}

fn go_in(p: *Parser) -> Result<(), Fault> {
    p.nested += 1;
    if p.nested > DEEPEST { fail(p.a, pos(p), "too many things inside of each other") } else { Ok(()) }
}

struct Infix { level: i32, bin: Bin }

// how strongly the operator holds its two sides together; 0: it is none
fn infix(t: Tok) -> Infix {
    match t {
        Tok::OrOr => Infix { level: 1, .. },
        Tok::AndAnd => Infix { level: 2, .. },
        Tok::EqEq => Infix { level: 3, bin: Bin::Eq },
        Tok::Ne => Infix { level: 3, bin: Bin::Ne },
        Tok::Lt => Infix { level: 4, bin: Bin::Lt },
        Tok::Le => Infix { level: 4, bin: Bin::Le },
        Tok::Gt => Infix { level: 4, bin: Bin::Gt },
        Tok::Ge => Infix { level: 4, bin: Bin::Ge },
        Tok::Plus => Infix { level: 5, bin: Bin::Add },
        Tok::Minus => Infix { level: 5, bin: Bin::Sub },
        Tok::Star => Infix { level: 6, bin: Bin::Mul },
        Tok::Slash => Infix { level: 6, bin: Bin::Div },
        Tok::Percent => Infix { level: 6, bin: Bin::Rem },
        _ => Infix { .. },
    }
}

fn expr(p: *Parser) -> Result<*Expr, Fault> { binary(p, 1) }

// what is held together by operators of `level` or more
fn binary(p: *Parser, level: i32) -> Result<*Expr, Fault> {
    go_in(p)?;
    let mut left = unary(p)?;
    loop {
        let t = tok(p);
        let op = infix(t);
        if op.level < level || line_ends(p) { break; }
        let at = pos(p);
        next(p);
        let right = binary(p, op.level + 1)?;
        left = node(p, at, match t {
            Tok::AndAnd => ExprKind::And(left, right),
            Tok::OrOr => ExprKind::Or(left, right),
            _ => ExprKind::Binary(op.bin, left, right),
        })?;
    }
    p.nested -= 1;
    Ok(left)
}

fn unary(p: *Parser) -> Result<*Expr, Fault> {
    let at = pos(p);
    let op = match tok(p) { Tok::Minus => Un::Neg, Tok::Bang => Un::Not, _ => return postfix(p) };
    next(p);
    go_in(p)?;
    let x = unary(p)?;
    p.nested -= 1;
    node(p, at, ExprKind::Unary(op, x))
}

fn postfix(p: *Parser) -> Result<*Expr, Fault> {
    let mut x = primary(p)?;
    loop {
        if line_ends(p) { return Ok(x); }
        let at = pos(p);
        match tok(p) {
            Tok::LParen => { let args = list(p, Tok::RParen, "`)`")?; x = node(p, at, ExprKind::Call(x, args))?; }
            _ => return Ok(x),
        }
    }
}

// from the opening bracket to the closing one
fn list(p: *Parser, end: Tok, text: [u8]) -> Result<[*Expr], Fault> {
    let mut all = Vec<*Expr>::new();
    defer free(all.ptr);
    next(p);
    p.open += 1;
    while tok(p) != end {
        all.push(expr(p)?);
        if !accept(p, Tok::Comma) { break; }
    }
    p.open -= 1;
    expect(p, end, text)?;
    Ok(keep(p.a, all[..]))
}

fn primary(p: *Parser) -> Result<*Expr, Fault> {
    let at = pos(p);
    let kind = match tok(p) {
        Tok::Num(x) => ExprKind::Num(x),
        Tok::True => ExprKind::Bool(true),
        Tok::False => ExprKind::Bool(false),
        Tok::Nil => ExprKind::Nil,
        Tok::Name(s) => variable(p, s, at),
        Tok::LParen => {
            next(p);
            p.open += 1;
            let x = expr(p)?;
            p.open -= 1;
            expect(p, Tok::RParen, "`)`")?;
            return Ok(x);
        }
        _ => return fail(p.a, at, "expected a value, found {}", found(p)),
    };
    next(p);
    node(p, at, kind)
}

fn variable(p: *Parser, name: [u8], at: Pos) -> ExprKind {
    let g = global_named(p.globals, p.a, name);
    if !g.declared { p.later.push(Use { name: name, pos: at }); }
    ExprKind::Global(g.at)
}

// ---- statements

fn statement(p: *Parser) -> Result<Stmt, Fault> {
    let at = pos(p);
    let kind = match tok(p) {
        Tok::Let => let_statement(p)?,
        _ => simple_statement(p)?,
    };
    if !accept(p, Tok::Semi) && !p.tokens[p.at].first && tok(p) != Tok::Eof {
        return fail(p.a, pos(p), "expected `;` or the end of the line, found {}", found(p));
    }
    Ok(Stmt { kind: kind, pos: at })
}

fn let_statement(p: *Parser) -> Result<StmtKind, Fault> {
    next(p);
    let at = pos(p);
    let s = name(p)?;
    expect(p, Tok::Eq, "`=`")?;
    let value = expr(p)?;
    // (only now: in `let x = x + 1;` the second x is the one from before)
    let g = global_named(p.globals, p.a, s);
    g.declared = true;
    Ok(StmtKind::Let(node(p, at, ExprKind::Global(g.at))?, value))
}

fn simple_statement(p: *Parser) -> Result<StmtKind, Fault> {
    let x = expr(p)?;
    let at = pos(p);
    let op = match tok(p) {
        Tok::Eq => None,
        Tok::PlusEq => Some(Bin::Add),
        Tok::MinusEq => Some(Bin::Sub),
        Tok::StarEq => Some(Bin::Mul),
        Tok::SlashEq => Some(Bin::Div),
        _ => return Ok(StmtKind::Expr(x)),
    };
    match x.kind { ExprKind::Global(_) => {} _ => return fail(p.a, at, "only a variable can get a value") }
    next(p);
    let value = expr(p)?;
    Ok(match op { None => StmtKind::Set(x, value), Some(op) => StmtKind::Change(x, op, value) })
}

// A whole program. What it declares stays in `globals`.
fn parse(a: *Arena, globals: *Globals, text: [u8]) -> Result<[Stmt], Fault> {
    let mut p = Parser { a: a, tokens: tokens_of(a, text)?, globals: globals, .. };
    defer free(p.later.ptr);
    let mut all = Vec<Stmt>::new();
    defer free(all.ptr);
    while tok(&p) != Tok::Eof { all.push(statement(&p)?); }
    for u in p.later {
        if !global_named(globals, a, u.name).declared { return fail(a, u.pos, "there is no `{}`", u.name); }
    }
    Ok(keep(a, all[..]))
}
