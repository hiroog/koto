// The compiler of mame, the script language of mame.k: tree -> code for the machine of mame_vm.k.
use "arena.k";
use "mame_lexer.k";
use "mame_ast.k";
use "mame_value.k";

// What the machine can do. It has a stack: operators take their values from the top of it, and put the result there.
enum Op {
    Const,                      // n: which one
    Nil, True, False,
    Pop,                        // n: so many
    GetGlobal, SetGlobal,       // n: which one; setting takes the value
    LetGlobal,                  // the same, for one that may have no value yet
    Add, Sub, Mul, Div, Rem,
    Eq, Ne, Lt, Le, Gt, Ge,
    Neg, Not,
    AndJump, OrJump,            // if the top decides the result, go n further and leave it there; or else take it
    Call,                       // n: so many arguments, which lie above the function
    Return,
}
struct Code { op: Op, n: i32 }

struct Proto {
    name: [u8],
    code: [Code],
    lines: [i32],               // where each of them comes from
    consts: [Value],
    room: i32,                  // so many places on the stack
}

struct Maker {
    a: *Arena,
    code: Vec<Code>,
    lines: Vec<i32>,
    consts: Vec<Value>,
    line: i32,
    height: i32,                // so many values are on the stack now
    most: i32,
}

// `change`: how much higher the stack is after it
fn emit(m: *Maker, op: Op, n: i32, change: i32) {
    m.code.push(Code { op: op, n: n });
    m.lines.push(m.line);
    m.height += change;
    m.most = max(m.most, m.height);
}

fn constant(m: *Maker, v: Value) -> i32 {
    for x in m.consts, i in 0i32.. { if x == v { return i; } }
    m.consts.push(v);
    m.consts.len as i32 - 1
}

// A jump whose way is not known yet, and the end of that way: here.
fn jump(m: *Maker, op: Op, change: i32) -> i64 { emit(m, op, 0, change); m.code.len - 1 }
fn land(m: *Maker, from: i64) { m.code[from].n = (m.code.len - from - 1) as i32; }

fn op_of(b: Bin) -> Op {
    match b {
        Bin::Add => Op::Add, Bin::Sub => Op::Sub, Bin::Mul => Op::Mul, Bin::Div => Op::Div, Bin::Rem => Op::Rem,
        Bin::Eq => Op::Eq, Bin::Ne => Op::Ne, Bin::Lt => Op::Lt, Bin::Le => Op::Le, Bin::Gt => Op::Gt, Bin::Ge => Op::Ge,
    }
}

// leaves one value more on the stack
fn make_expr(m: *Maker, e: *Expr) {
    match e.kind {
        ExprKind::Nil => emit(m, Op::Nil, 0, 1),
        ExprKind::Bool(b) => emit(m, if b { Op::True } else { Op::False }, 0, 1),
        ExprKind::Num(x) => emit(m, Op::Const, constant(m, Value::Num(x)), 1),
        ExprKind::Global(n) => { m.line = e.pos.line; emit(m, Op::GetGlobal, n, 1); }
        ExprKind::Unary(op, x) => {
            make_expr(m, x);
            m.line = e.pos.line;
            emit(m, match op { Un::Neg => Op::Neg, Un::Not => Op::Not }, 0, 0);
        }
        ExprKind::Binary(op, x, y) => {
            make_expr(m, x);
            make_expr(m, y);
            m.line = e.pos.line;
            emit(m, op_of(op), 0, -1);
        }
        ExprKind::And(x, y) => either(m, Op::AndJump, x, y),
        ExprKind::Or(x, y) => either(m, Op::OrJump, x, y),
        ExprKind::Call(f, args) => {
            make_expr(m, f);
            for x in args { make_expr(m, x); }
            m.line = e.pos.line;
            emit(m, Op::Call, args.len as i32, -(args.len as i32));
        }
    }
}

fn either(m: *Maker, op: Op, x: *Expr, y: *Expr) {
    make_expr(m, x);
    let end = jump(m, op, -1);
    make_expr(m, y);
    land(m, end);
}

fn set(m: *Maker, to: *Expr) {
    match to.kind {
        ExprKind::Global(n) => emit(m, Op::SetGlobal, n, -1),
        _ => {}                             // (the parser lets nothing else through)
    }
}

fn make_stmt(m: *Maker, s: Stmt) {
    m.line = s.pos.line;
    match s.kind {
        StmtKind::Expr(x) => { make_expr(m, x); emit(m, Op::Pop, 1, -1); }
        StmtKind::Let(name, value) => {
            make_expr(m, value);
            if let ExprKind::Global(n) = name.kind { emit(m, Op::LetGlobal, n, -1); }
        }
        StmtKind::Set(to, value) => { make_expr(m, value); m.line = to.pos.line; set(m, to); }
        StmtKind::Change(to, op, value) => {
            make_expr(m, to);
            make_expr(m, value);
            m.line = to.pos.line;
            emit(m, op_of(op), 0, -1);
            set(m, to);
        }
    }
}

// The code of a whole program. Its result is the value of the last statement, if that is an expression.
fn compile(a: *Arena, name: [u8], program: [Stmt]) -> *Proto {
    let mut m = Maker { a: a, line: 1, .. };
    defer { free(m.code.ptr); free(m.lines.ptr); free(m.consts.ptr); }
    let mut result = false;
    for s in program, i in 1.. {
        if i == program.len && let StmtKind::Expr(x) = s.kind { make_expr(&m, x); result = true; } else { make_stmt(&m, s); }
    }
    if !result { emit(&m, Op::Nil, 0, 1); }
    emit(&m, Op::Return, 0, -1);
    keep_one(a, Proto { name: name, code: keep(a, m.code[..]), lines: keep(a, m.lines[..]), consts: keep(a, m.consts[..]), room: m.most })
}
