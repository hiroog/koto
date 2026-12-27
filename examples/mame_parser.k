// The parser of mame, the script language of mame.k: tokens -> tree. It also finds out which variable each name means.
//   A statement ends at a `;`, or at the end of the line. Inside of ( ), [ ] and the { } of a dict a line end means nothing.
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

// A function that is being read, or the program itself (`outer` is null)
struct Scope {
    outer: *Scope,
    vars: Vec<*Var>,            // those that can be seen here; a later one hides one with the same name
    ups: Vec<Up>,
    blocks: i32,                // so many are open: in the program, a variable outside of all of them is a global one
    loops: i32,
}

struct Parser {
    scope: *Scope,
    a: *Arena,
    tokens: [Token],
    at: i64,
    globals: *Globals,
    open: i32,                  // so many of the brackets are open in which a line end means nothing
    nested: i32,                // so many things are inside of each other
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
fn name_of_var(p: *Parser) -> Result<[u8], Fault> {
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
        ExprKind::List(all) | ExprKind::Dict(all) => { for x in all { depth = max(depth, x[0].depth); } }
        ExprKind::Index(x, y) => depth = max(x.depth, y.depth),
        ExprKind::Slice(x, from, to) => {
            depth = x.depth;
            if from != null { depth = max(depth, from.depth); }
            if to != null { depth = max(depth, to.depth); }
        }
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
            Tok::LBracket => x = index(p, x, at)?,
            Tok::Dot => {
                next(p);
                let name = node(p, pos(p), ExprKind::Str(name_of_var(p)?))?;
                x = node(p, at, ExprKind::Index(x, name))?;
            }
            _ => return Ok(x),
        }
    }
}

// a[i], a[i..k], a[i..], a[..k], a[..]
fn index(p: *Parser, x: *Expr, at: Pos) -> Result<*Expr, Fault> {
    next(p);
    p.open += 1;
    let mut from: *Expr = null;
    let mut to: *Expr = null;
    if tok(p) != Tok::DotDot { from = expr(p)?; }
    let slice = accept(p, Tok::DotDot);
    if slice && tok(p) != Tok::RBracket { to = expr(p)?; }
    p.open -= 1;
    expect(p, Tok::RBracket, "`]`")?;
    node(p, at, if slice { ExprKind::Slice(x, from, to) } else { ExprKind::Index(x, from) })
}

// {name: 1, "any text": 2, 3: 4, (a + b): 5}
fn dict(p: *Parser) -> Result<[*Expr], Fault> {
    let mut all = Vec<*Expr>::new();
    defer free(all.ptr);
    next(p);
    p.open += 1;
    while tok(p) != Tok::RBrace {
        let at = pos(p);
        if let Tok::Name(s) = tok(p) { next(p); all.push(node(p, at, ExprKind::Str(s))?); } else { all.push(primary(p)?); }
        expect(p, Tok::Colon, "`:`")?;
        all.push(expr(p)?);
        if !accept(p, Tok::Comma) { break; }
    }
    p.open -= 1;
    expect(p, Tok::RBrace, "`}`")?;
    Ok(keep(p.a, all[..]))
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
        Tok::Str(s) => ExprKind::Str(s),
        Tok::LBracket => { let all = list(p, Tok::RBracket, "`]`")?; return node(p, at, ExprKind::List(all)); }
        Tok::LBrace => { let all = dict(p)?; return node(p, at, ExprKind::Dict(all)); }
        Tok::True => ExprKind::Bool(true),
        Tok::False => ExprKind::Bool(false),
        Tok::Nil => ExprKind::Nil,
        Tok::Name(s) => variable(p, s, at),
        Tok::Fn => { next(p); let f = function(p, "", at)?; return node(p, at, ExprKind::Fn(f)); }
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

// ---- names

fn var_named(s: *Scope, name: [u8]) -> *Var {
    for rev v in s.vars { if v.name == name { return v; } }
    null
}

// which of the `ups` of a function a name is, or -1
fn up_named(s: *Scope, name: [u8]) -> i32 {
    if s.outer == null { return -1; }
    let mut new = Up { local: var_named(s.outer, name), up: -1 };
    if new.local != null { new.local.captured = true; } else {
        new.up = up_named(s.outer, name);
        if new.up < 0 { return -1; }
    }
    for u in s.ups, i in 0i32.. { if u.local == new.local && u.up == new.up { return i; } }
    s.ups.push(new);
    s.ups.len as i32 - 1
}

fn variable(p: *Parser, name: [u8], at: Pos) -> ExprKind {
    let v = var_named(p.scope, name);
    if v != null { return ExprKind::Local(v); }
    let up = up_named(p.scope, name);
    if up >= 0 { return ExprKind::Up(up); }
    let g = global_named(p.globals, p.a, name);
    if !g.declared { p.later.push(Use { name: name, pos: at }); }
    ExprKind::Global(g.at)
}

// a place on the stack for a new variable of this function: above those that can be seen
fn new_var(p: *Parser, name: [u8]) -> *Var {
    let s = p.scope;
    let v = keep_one(p.a, Var { name: name, slot: s.vars.len as i32, captured: false });
    s.vars.push(v);
    v
}

fn declare(p: *Parser, name: [u8], at: Pos) -> Result<*Expr, Fault> {
    if p.scope.outer != null || p.scope.blocks > 0 { return node(p, at, ExprKind::Local(new_var(p, name))); }
    let g = global_named(p.globals, p.a, name);
    g.declared = true;
    node(p, at, ExprKind::Global(g.at))
}

// ---- functions and statements

// from the ( on; the name is only for messages
fn function(p: *Parser, name: [u8], at: Pos) -> Result<*FnDef, Fault> {
    let mut s = Scope { outer: p.scope, .. };
    defer { free(s.vars.ptr); free(s.ups.ptr); }
    let old = p.scope;
    let open = p.open;
    p.scope = &s;
    defer { p.scope = old; p.open = open; }
    if tok(p) != Tok::LParen { return fail(p.a, pos(p), "expected `(`, found {}", found(p)); }
    next(p);
    p.open = 1;
    while tok(p) != Tok::RParen {
        new_var(p, name_of_var(p)?);
        if !accept(p, Tok::Comma) { break; }
    }
    p.open = 0;
    expect(p, Tok::RParen, "`)`")?;
    let params = keep(p.a, s.vars[..]);
    let body = block(p)?;
    Ok(keep_one(p.a, FnDef { name: name, params: params, ups: keep(p.a, s.ups[..]), body: body, pos: at }))
}

// { .. }: what is declared in it is gone after it
fn block(p: *Parser) -> Result<[Stmt], Fault> {
    let mut all = Vec<Stmt>::new();
    defer free(all.ptr);
    expect(p, Tok::LBrace, "`{`")?;
    go_in(p)?;
    let s = p.scope;
    let vars = s.vars.len;
    s.blocks += 1;
    while tok(p) != Tok::RBrace {
        if tok(p) == Tok::Eof { return fail(p.a, pos(p), "expected `}}`, found the end"); }
        all.push(statement(p)?);
    }
    next(p);
    s.blocks -= 1;
    s.vars.len = vars;
    p.nested -= 1;
    Ok(keep(p.a, all[..]))
}
fn block_statement(p: *Parser) -> Result<*Stmt, Fault> {
    let at = pos(p);
    Ok(keep_one(p.a, Stmt { kind: StmtKind::Block(block(p)?), pos: at }))
}
fn loop_body(p: *Parser) -> Result<*Stmt, Fault> {
    p.scope.loops += 1;
    let body = block_statement(p)?;
    p.scope.loops -= 1;
    Ok(body)
}

fn statement(p: *Parser) -> Result<Stmt, Fault> {
    let at = pos(p);
    let kind = match tok(p) {
        // these end with a `}`, and need nothing after it
        Tok::LBrace => return Ok(Stmt { kind: StmtKind::Block(block(p)?), pos: at }),
        Tok::If => return if_statement(p),
        Tok::While => {
            next(p);
            let condition = expr(p)?;
            return Ok(Stmt { kind: StmtKind::While(condition, loop_body(p)?), pos: at });
        }
        Tok::For => return for_statement(p),
        Tok::Fn => {
            if let Tok::Name(name) = p.tokens[p.at + 1].tok {
                next(p);
                let to = declare(p, name, pos(p))?;         // (it can call itself)
                next(p);
                return Ok(Stmt { kind: StmtKind::Fn(to, function(p, name, at)?), pos: at });
            }
            simple_statement(p)?
        }
        Tok::Let => let_statement(p)?,
        Tok::Break | Tok::Continue => {
            if p.scope.loops == 0 { return fail(p.a, at, "there is no loop around this"); }
            let leave = tok(p) == Tok::Break;
            next(p);
            if leave { StmtKind::Break } else { StmtKind::Continue }
        }
        Tok::Return => {
            if p.scope.outer == null { return fail(p.a, at, "there is no function around this"); }
            next(p);
            StmtKind::Return(if ends(p) { null } else { expr(p)? })
        }
        _ => simple_statement(p)?,
    };
    if !ends(p) { return fail(p.a, pos(p), "expected `;` or the end of the line, found {}", found(p)); }
    accept(p, Tok::Semi);
    Ok(Stmt { kind: kind, pos: at })
}
fn ends(p: *Parser) -> bool { p.tokens[p.at].first || match tok(p) { Tok::Semi | Tok::RBrace | Tok::Eof => true, _ => false } }

fn if_statement(p: *Parser) -> Result<Stmt, Fault> {
    let at = pos(p);
    next(p);
    let condition = expr(p)?;
    let then = block_statement(p)?;
    let mut other: *Stmt = null;
    if accept(p, Tok::Else) {
        if tok(p) == Tok::If {
            go_in(p)?;
            other = keep_one(p.a, if_statement(p)?);
            p.nested -= 1;
        } else { other = block_statement(p)?; }
    }
    Ok(Stmt { kind: StmtKind::If(condition, then, other), pos: at })
}

// While it runs, the stack has the next number and the end, or a list (or the like) and the place in it; and above them the
// variables, which are new ones each time.
fn for_statement(p: *Parser) -> Result<Stmt, Fault> {
    let at = pos(p);
    next(p);
    let name = name_of_var(p)?;
    let second: [u8] = if accept(p, Tok::Comma) { name_of_var(p)? } else { "" };
    expect(p, Tok::In, "`in`")?;
    let from = expr(p)?;
    let s = p.scope;
    let vars = s.vars.len;
    if second.len > 0 || tok(p) != Tok::DotDot {
        new_var(p, "");
        new_var(p, "");
        let k = if second.len > 0 { new_var(p, name) } else { null };
        let v = new_var(p, if second.len > 0 { second } else { name });
        let body = loop_body(p)?;
        s.vars.len = vars;
        return Ok(Stmt { kind: StmtKind::Each(k, v, from, body), pos: at });
    }
    next(p);
    let to = expr(p)?;
    new_var(p, "");
    new_var(p, "");
    let v = new_var(p, name);
    let body = loop_body(p)?;
    s.vars.len = vars;
    Ok(Stmt { kind: StmtKind::Range(v, from, to, body), pos: at })
}

fn let_statement(p: *Parser) -> Result<StmtKind, Fault> {
    next(p);
    let at = pos(p);
    let s = name_of_var(p)?;
    expect(p, Tok::Eq, "`=`")?;
    let value = expr(p)?;
    // (only now: in `let x = x + 1;` the second x is the one from before)
    Ok(StmtKind::Let(declare(p, s, at)?, value))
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
    match x.kind { ExprKind::Global(_) | ExprKind::Local(_) | ExprKind::Up(_) | ExprKind::Index(..) => {} _ => return fail(p.a, at, "only a variable or a[..] can get a value") }
    next(p);
    let value = expr(p)?;
    Ok(match op { None => StmtKind::Set(x, value), Some(op) => StmtKind::Change(x, op, value) })
}

// A whole program. What it declares stays in `globals`.
fn parse(a: *Arena, globals: *Globals, text: [u8]) -> Result<[Stmt], Fault> {
    let mut s = Scope { .. };
    defer free(s.vars.ptr);
    let mut p = Parser { scope: &s, a: a, tokens: tokens_of(a, text)?, globals: globals, .. };
    defer free(p.later.ptr);
    let mut all = Vec<Stmt>::new();
    defer free(all.ptr);
    while tok(&p) != Tok::Eof { all.push(statement(&p)?); }
    for u in p.later {
        if !global_named(globals, a, u.name).declared { return fail(a, u.pos, "there is no `{}`", u.name); }
    }
    Ok(keep(a, all[..]))
}
