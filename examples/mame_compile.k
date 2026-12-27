// The compiler of mame, the script language of mame.k: tree -> code for the machine of mame_vm.k.
use "arena.k";
use "mame_lexer.k";
use "mame_ast.k";
use "mame_value.k";
use "mame_code.k";
use "mame_heap.k";

struct Maker {
    a: *Arena,
    file: [u8],
    inner: Vec<*Proto>,
    loops: Vec<Loop>,
    code: Vec<Code>,
    lines: Vec<i32>,
    consts: Vec<Value>,
    line: i32,
    height: i32,                // so many values are on the stack now
    most: i32,
}
// a loop around what is made now: how high the stack is there, where the next round starts, and the first of its jumps out
struct Loop { height: i32, start: i64, outs: Vec<i64> }

// `change`: how much higher the stack is after it
fn emit(m: *Maker, op: Op, n: i32, change: i32) {
    m.code.push(Code { op: op, n: n });
    m.lines.push(m.line);
    m.height += change;
    m.most = max(m.most, m.height);
}

fn constant(m: *Maker, v: Value) -> i32 {
    // (not all of them, or a very long list of numbers would take very long)
    for i in max(m.consts.len - 100, 0)..m.consts.len { if equal(m.consts[i], v) { return i as i32; } }
    m.consts.push(v);
    m.consts.len as i32 - 1
}

// A jump whose way is not known yet, and the end of that way: here.
fn jump(m: *Maker, op: Op, change: i32) -> i64 { emit(m, op, 0, change); m.code.len - 1 }
fn land(m: *Maker, from: i64) { m.code[from].n = (m.code.len - from - 1) as i32; }

fn jump_back(m: *Maker, to: i64) { emit(m, Op::Jump, (to - m.code.len - 1) as i32, 0); }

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
        ExprKind::Str(s) => emit(m, Op::Const, constant(m, Value::Str(lasting_str(m.a, s))), 1),
        ExprKind::List(all) => make_all(m, Op::List, all, e.pos),
        ExprKind::Dict(all) => make_all(m, Op::Dict, all, e.pos),
        ExprKind::Index(x, i) => {
            make_expr(m, x);
            make_expr(m, i);
            m.line = e.pos.line;
            emit(m, Op::Index, 0, -1);
        }
        ExprKind::Slice(x, from, to) => {
            make_expr(m, x);
            if from == null { emit(m, Op::Nil, 0, 1); } else { make_expr(m, from); }
            if to == null { emit(m, Op::Nil, 0, 1); } else { make_expr(m, to); }
            m.line = e.pos.line;
            emit(m, Op::Slice, 0, -2);
        }
        ExprKind::Global(n) => { m.line = e.pos.line; emit(m, Op::GetGlobal, n, 1); }
        ExprKind::Local(v) => emit(m, if v.captured { Op::GetCell } else { Op::GetLocal }, v.slot, 1),
        ExprKind::Up(n) => emit(m, Op::GetUp, n, 1),
        ExprKind::Fn(f) => make_fn(m, f),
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

fn make_all(m: *Maker, op: Op, all: [*Expr], pos: Pos) {
    for x in all { make_expr(m, x); }
    m.line = pos.line;
    emit(m, op, all.len as i32, 1 - all.len as i32);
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
        ExprKind::Local(v) => emit(m, if v.captured { Op::SetCell } else { Op::SetLocal }, v.slot, -1),
        ExprKind::Up(n) => emit(m, Op::SetUp, n, -1),
        _ => {}                             // (the parser lets nothing else through)
    }
}

// a new variable: its value is on the top of the stack, which is its place if it is no global one
fn make_var(m: *Maker, to: *Expr) {
    match to.kind {
        ExprKind::Global(n) => emit(m, Op::LetGlobal, n, -1),
        ExprKind::Local(v) => if v.captured { emit(m, Op::NewCell, v.slot, 0); },
        _ => {}
    }
}

fn make_fn(m: *Maker, f: *FnDef) {
    let mut inner = Maker { a: m.a, file: m.file, line: f.pos.line, height: f.params.len as i32, .. };
    defer release_maker(&inner);
    for v in f.params { if v.captured { emit(&inner, Op::NewCell, v.slot, 0); } }
    for s in f.body { make_stmt(&inner, s); }
    emit(&inner, Op::Nil, 0, 1);
    emit(&inner, Op::Return, 0, -1);
    let ups = room::<Taken>(m.a, f.ups.len);
    for mut to in ups, u in f.ups { to = if u.local != null { Taken { local: true, n: u.local.slot } } else { Taken { local: false, n: u.up } }; }
    m.inner.push(finish(&inner, f.name, f.params.len as i32, ups));
    m.line = f.pos.line;
    emit(m, Op::Closure, m.inner.len as i32 - 1, 1);
}

fn finish(m: *Maker, name: [u8], params: i32, ups: [Taken]) -> *Proto {
    keep_one(m.a, Proto {
        name: name, file: m.file, params: params, ups: ups, inner: keep(m.a, m.inner[..]),
        code: keep(m.a, m.code[..]), lines: keep(m.a, m.lines[..]), consts: keep(m.a, m.consts[..]), room: m.most,
    })
}
fn release_maker(m: *Maker) {
    free(m.code.ptr);
    free(m.lines.ptr);
    free(m.consts.ptr);
    free(m.inner.ptr);
    free(m.loops.ptr);
}

fn make_block(m: *Maker, all: [Stmt]) {
    let height = m.height;
    for s in all { make_stmt(m, s); }
    drop_to(m, height);
    m.height = height;
}
// takes what is above `height`, for what follows; the code that comes after a jump may still have it
fn drop_to(m: *Maker, height: i32) {
    let now = m.height;
    if now > height { emit(m, Op::Pop, now - height, 0); }
}

// The body of a loop that starts at `start`; `end` is the jump out of it. Then the stack is as high as `height`.
fn make_loop(m: *Maker, height: i32, start: i64, end: i64, body: *Stmt) {
    m.loops.push(Loop { height: height, start: start, outs: Vec<i64>::new() });
    make_stmt(m, body[0]);
    drop_to(m, height);
    m.height = height;
    jump_back(m, start);
    land(m, end);
    let Some(l) = m.loops.pop() else { return; };
    for x in l.outs { land(m, x); }
    free(l.outs.ptr);
}

fn make_stmt(m: *Maker, s: Stmt) {
    m.line = s.pos.line;
    match s.kind {
        StmtKind::Expr(x) => { make_expr(m, x); emit(m, Op::Pop, 1, -1); }
        StmtKind::Let(to, value) => { make_expr(m, value); make_var(m, to); }
        StmtKind::Fn(to, f) => {
            // one that uses itself needs its cell before it is there
            if let ExprKind::Local(v) = to.kind && v.captured {
                emit(m, Op::Nil, 0, 1);
                emit(m, Op::NewCell, v.slot, 0);
                make_fn(m, f);
                emit(m, Op::SetCell, v.slot, -1);
            } else {
                make_fn(m, f);
                make_var(m, to);
            }
        }
        StmtKind::Block(all) => make_block(m, all),
        StmtKind::If(condition, then, other) => {
            make_expr(m, condition);
            let no = jump(m, Op::JumpIfNot, -1);
            make_stmt(m, then[0]);
            if other == null { land(m, no); return; }
            let end = jump(m, Op::Jump, 0);
            land(m, no);
            make_stmt(m, other[0]);
            land(m, end);
        }
        StmtKind::While(condition, body) => {
            let start = m.code.len;
            make_expr(m, condition);
            let end = jump(m, Op::JumpIfNot, -1);
            make_loop(m, m.height, start, end, body);
        }
        StmtKind::Range(v, from, to, body) => {
            make_expr(m, from);
            make_expr(m, to);
            m.line = s.pos.line;
            emit(m, Op::RangeStart, 0, 0);
            let height = m.height;
            let start = m.code.len;
            let end = jump(m, Op::RangeNext, 1);
            if v.captured { emit(m, Op::NewCell, v.slot, 0); }
            make_loop(m, height, start, end, body);
            emit(m, Op::Pop, 2, -2);
        }
        StmtKind::Each(k, v, x, body) => {
            make_expr(m, x);
            m.line = s.pos.line;
            emit(m, Op::Const, constant(m, Value::Num(0.0)), 1);
            let height = m.height;
            let start = m.code.len;
            let end = if k == null { jump(m, Op::EachNext, 1) } else { jump(m, Op::PairNext, 2) };
            if k != null && k.captured { emit(m, Op::NewCell, k.slot, 0); }
            if v.captured { emit(m, Op::NewCell, v.slot, 0); }
            make_loop(m, height, start, end, body);
            emit(m, Op::Pop, 2, -2);
        }
        StmtKind::Break => {
            let l = &m.loops[m.loops.len - 1];
            drop_to(m, l.height);
            l.outs.push(jump(m, Op::Jump, 0));
        }
        StmtKind::Continue => {
            let l = m.loops[m.loops.len - 1];
            drop_to(m, l.height);
            jump_back(m, l.start);
        }
        StmtKind::Return(x) => {
            if x == null { emit(m, Op::Nil, 0, 1); } else { make_expr(m, x); }
            emit(m, Op::Return, 0, -1);
        }
        StmtKind::Set(to, value) => {
            if let ExprKind::Index(x, i) = to.kind {
                make_expr(m, x);
                make_expr(m, i);
                make_expr(m, value);
                m.line = to.pos.line;
                emit(m, Op::SetIndex, 0, -3);
                return;
            }
            make_expr(m, value);
            m.line = to.pos.line;
            set(m, to);
        }
        StmtKind::Change(to, op, value) => {
            // (a and i of `a[i] += 1` are calculated once)
            let mut element = false;
            if let ExprKind::Index(x, i) = to.kind {
                make_expr(m, x);
                make_expr(m, i);
                m.line = to.pos.line;
                emit(m, Op::Copy2, 0, 2);
                emit(m, Op::Index, 0, -1);
                element = true;
            } else { make_expr(m, to); }
            make_expr(m, value);
            m.line = to.pos.line;
            emit(m, op_of(op), 0, -1);
            if element { emit(m, Op::SetIndex, 0, -3); } else { set(m, to); }
        }
    }
}

// The code of a whole program. Its result is the value of the last statement, if that is an expression.
fn compile(a: *Arena, name: [u8], program: [Stmt]) -> *Proto {
    let mut m = Maker { a: a, file: name, line: 1, .. };
    defer release_maker(&m);
    let mut result = false;
    for s in program, i in 1.. {
        if i == program.len && let StmtKind::Expr(x) = s.kind { make_expr(&m, x); result = true; } else { make_stmt(&m, s); }
    }
    if !result { emit(&m, Op::Nil, 0, 1); }
    emit(&m, Op::Return, 0, -1);
    finish(&m, "", 0, (null as *Taken)[0..0])
}
