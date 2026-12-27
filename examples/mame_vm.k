// The machine that runs the code of mame, the script language of mame.k.
use "arena.k";
use "names.k" as names;
use "mame_value.k";
use "mame_code.k";
use "mame_parser.k";
use "mame_ast.k";

extern fn fmod(a: f64, b: f64) -> f64;

const STACK = 1 << 18;              // so many values
const FRAMES = 1 << 14;             // so many calls inside of each other

// A call that waits for another one: what it runs, the next instruction, and where its first argument is
struct Frame { f: *Closure, at: *Code, base: *Value }

struct Vm {
    globals: Globals,
    stack: *Value,
    out: Vec<u8>,                   // what is printed; `flush` writes it
    why: Vec<u8>,                   // what went wrong, if anything did, and where
    frames: *Frame,
    depth: i64,                     // so many of them wait
    objects: Arena,                 // what the values point to
}

fn release_vm(vm: *Vm) {
    free(vm.stack);
    free(vm.frames);
    release(&vm.objects);
    free(vm.out.ptr);
    free(vm.why.ptr);
    names::release(&vm.globals.names);
    free(vm.globals.values.ptr);
}

fn flush(vm: *Vm) {
    // (`print` ends the line itself)
    if vm.out.len > 0 { print(vm.out[..vm.out.len - 1]); }
    vm.out.len = 0;
}

// The program cannot go on. `?` hands this on to `run`.
fn stop<T>(vm: *Vm, why: Format) -> Option<T> {
    vm.why.len = 0;
    vm.why.format("{}", why);
    None
}

// ---- operators, for what `run` does not do itself

fn name_of_op(op: Op) -> [u8] {
    match op {
        Op::Add => "+", Op::Sub => "-", Op::Mul => "*", Op::Div => "/", Op::Rem => "%",
        Op::Lt => "<", Op::Le => "<=", Op::Gt => ">", Op::Ge => ">=",
        _ => "?",
    }
}

// `%` has the sign of the right side: -1 % 7 is 6
fn remainder(a: f64, b: f64) -> f64 {
    let r = fmod(a, b);
    if r != 0.0 && (r < 0.0) != (b < 0.0) { r + b } else { r }
}

fn operate(vm: *Vm, op: Op, a: Value, b: Value) -> Option<Value> {
    if let Value::Num(x) = a && let Value::Num(y) = b {
        if y == 0.0 && (op == Op::Div || op == Op::Rem) { return stop(vm, "division by 0"); }
        return Some(match op {
            Op::Add => Value::Num(x + y),
            Op::Sub => Value::Num(x - y),
            Op::Mul => Value::Num(x * y),
            Op::Div => Value::Num(x / y),
            Op::Rem => Value::Num(remainder(x, y)),
            Op::Lt => Value::Bool(x < y),
            Op::Le => Value::Bool(x <= y),
            Op::Gt => Value::Bool(x > y),
            _ => Value::Bool(x >= y),
        });
    }
    stop(vm, "`{}` does not work with a {} and a {}", name_of_op(op), kind_of(a), kind_of(b))
}

// ---- functions that are always there

fn number_at(vm: *Vm, which: Builtin, args: [Value], i: i64) -> Option<f64> {
    if let Value::Num(x) = args[i] { return Some(x); }
    stop(vm, "`{}` needs a number, but got a {}", name_of(which), kind_of(args[i]))
}

fn count(vm: *Vm, which: Builtin, args: [Value], least: i64, most: i64) -> Option<()> {
    if args.len >= least && args.len <= most { return Some(()); }
    if least == most { return stop(vm, "`{}` takes {} arguments, but got {}", name_of(which), least, args.len); }
    stop(vm, "`{}` takes {} to {} arguments, but got {}", name_of(which), least, most, args.len)
}

fn call_builtin(vm: *Vm, which: Builtin, args: [Value]) -> Option<Value> {
    match which {
        Builtin::Print => {
            for x in args, i in 0.. {
                if i > 0 { vm.out.push(' '); }
                show(&vm.out, x);
            }
            vm.out.push('\n');
            if vm.out.len >= 1 << 15 { flush(vm); }
            return Some(Value::Nil);
        }
        Builtin::Clock => { count(vm, which, args, 0, 0)?; return Some(Value::Num(clock())); }
        _ => {}
    }
    if which == Builtin::Min || which == Builtin::Max {
        if args.len == 0 { return stop(vm, "`{}` needs at least one argument", name_of(which)); }
        let mut best = number_at(vm, which, args, 0)?;
        for i in 1..args.len {
            let x = number_at(vm, which, args, i)?;
            best = if which == Builtin::Min { min(best, x) } else { max(best, x) };
        }
        return Some(Value::Num(best));
    }
    count(vm, which, args, 1, 1)?;
    let x = number_at(vm, which, args, 0)?;
    Some(Value::Num(match which { Builtin::Abs => abs(x), Builtin::Floor => floor(x), _ => sqrt(x) }))
}

// ---- the machine

fn new_cell(vm: *Vm, v: Value) -> Value { Value::Cell(keep_one(&vm.objects, Cell { value: v })) }
inline fn cell_at(place: *Value) -> *Cell { match place[0] { Value::Cell(c) => c, _ => null } }

fn new_closure(vm: *Vm, proto: *Proto, base: *Value, around: *Closure) -> *Closure {
    let f = keep_one(&vm.objects, Closure { proto: proto, ups: room::<*Cell>(&vm.objects, proto.ups.len) });
    for mut to in f.ups, u in proto.ups { to = if u.local { cell_at(&base[u.n as i64]) } else { around.ups[u.n as i64] }; }
    f
}

// Runs a program. None: it stopped, and `why` says why.
fn run(vm: *Vm, program: *Proto) -> Option<Value> {
    if vm.stack == null { vm.stack = alloc::<Value>(STACK); vm.frames = alloc::<Frame>(FRAMES); }
    vm.depth = 0;
    // All of these are of the function that runs now.
    let mut f = new_closure(vm, program, null, null);
    let mut at = f.proto.code.ptr;                      // the next instruction
    let mut base = &vm.stack[1];                        // its first argument; the function itself lies below it
    let mut consts = f.proto.consts.ptr;
    let mut top = base;                                 // the first free place
    base[-1] = Value::Fn(f);
    loop {
        let c = at[0];
        let n = c.n as i64;
        at = &at[1];
        // What works goes on with `continue`. What comes out below has stopped the program.
        match c.op {
            Op::Const => { top[0] = consts[n]; top = &top[1]; continue; }
            Op::Nil => { top[0] = Value::Nil; top = &top[1]; continue; }
            Op::True => { top[0] = Value::Bool(true); top = &top[1]; continue; }
            Op::False => { top[0] = Value::Bool(false); top = &top[1]; continue; }
            Op::Pop => { top = &top[-n]; continue; }
            Op::GetLocal => { top[0] = base[n]; top = &top[1]; continue; }
            Op::SetLocal => { top = &top[-1]; base[n] = top[0]; continue; }
            Op::GetGlobal => {
                let v = vm.globals.values.ptr[n];
                if v != Value::Unset { top[0] = v; top = &top[1]; continue; }
                no_value(vm, c.n);
            }
            Op::SetGlobal => {
                top = &top[-1];
                let to = &vm.globals.values.ptr[n];
                if to[0] != Value::Unset { to[0] = top[0]; continue; }
                no_value(vm, c.n);
            }
            Op::LetGlobal => { top = &top[-1]; vm.globals.values.ptr[n] = top[0]; continue; }
            Op::NewCell => { base[n] = new_cell(vm, base[n]); continue; }
            Op::GetCell => { top[0] = cell_at(&base[n]).value; top = &top[1]; continue; }
            Op::SetCell => { top = &top[-1]; let to = cell_at(&base[n]); to.value = top[0]; continue; }
            Op::GetUp => { top[0] = f.ups[n].value; top = &top[1]; continue; }
            Op::SetUp => { top = &top[-1]; f.ups[n].value = top[0]; continue; }
            Op::Add => {
                top = &top[-1];
                if let Value::Num(x) = top[-1] && let Value::Num(y) = top[0] { top[-1] = Value::Num(x + y); continue; }
                if let Some(v) = operate(vm, c.op, top[-1], top[0]) { top[-1] = v; continue; }
            }
            Op::Sub => {
                top = &top[-1];
                if let Value::Num(x) = top[-1] && let Value::Num(y) = top[0] { top[-1] = Value::Num(x - y); continue; }
                if let Some(v) = operate(vm, c.op, top[-1], top[0]) { top[-1] = v; continue; }
            }
            Op::Mul => {
                top = &top[-1];
                if let Value::Num(x) = top[-1] && let Value::Num(y) = top[0] { top[-1] = Value::Num(x * y); continue; }
                if let Some(v) = operate(vm, c.op, top[-1], top[0]) { top[-1] = v; continue; }
            }
            Op::Lt => {
                top = &top[-1];
                if let Value::Num(x) = top[-1] && let Value::Num(y) = top[0] { top[-1] = Value::Bool(x < y); continue; }
                if let Some(v) = operate(vm, c.op, top[-1], top[0]) { top[-1] = v; continue; }
            }
            Op::Div | Op::Rem | Op::Le | Op::Gt | Op::Ge => {
                top = &top[-1];
                if let Some(v) = operate(vm, c.op, top[-1], top[0]) { top[-1] = v; continue; }
            }
            Op::Eq => { top = &top[-1]; top[-1] = Value::Bool(top[-1] == top[0]); continue; }
            Op::Ne => { top = &top[-1]; top[-1] = Value::Bool(top[-1] != top[0]); continue; }
            Op::Neg => {
                if let Value::Num(x) = top[-1] { top[-1] = Value::Num(-x); continue; }
                stop::<()>(vm, "`-` does not work with a {}", kind_of(top[-1]));
            }
            Op::Not => { top[-1] = Value::Bool(!is_true(top[-1])); continue; }
            Op::AndJump => { if is_true(top[-1]) { top = &top[-1]; } else { at = &at[n]; } continue; }
            Op::OrJump => { if is_true(top[-1]) { at = &at[n]; } else { top = &top[-1]; } continue; }
            Op::Jump => { at = &at[n]; continue; }
            Op::JumpIfNot => { top = &top[-1]; if !is_true(top[0]) { at = &at[n]; } continue; }
            Op::RangeStart => {
                if let Value::Num(_) = top[-2] && let Value::Num(_) = top[-1] { continue; }
                stop::<()>(vm, "`..` needs two numbers, but got a {} and a {}", kind_of(top[-2]), kind_of(top[-1]));
            }
            Op::RangeNext => {
                if let Value::Num(x) = top[-2] && let Value::Num(end) = top[-1] && x < end {
                    top[-2] = Value::Num(x + 1.0);
                    top[0] = Value::Num(x);
                    top = &top[1];
                } else { at = &at[n]; }
                continue;
            }
            Op::Closure => { top[0] = Value::Fn(new_closure(vm, f.proto.inner[n], base, f)); top = &top[1]; continue; }
            Op::Call => {
                let args = &top[-n];
                match args[-1] {
                    Value::Fn(g) => {
                        if can_call(vm, g, n, args) {
                            vm.frames[vm.depth] = Frame { f: f, at: at, base: base };
                            vm.depth += 1;
                            f = g;
                            at = g.proto.code.ptr;
                            consts = g.proto.consts.ptr;
                            base = args;
                            continue;
                        }
                    }
                    Value::Builtin(b) => if let Some(v) = call_builtin(vm, b, args[0..n]) { args[-1] = v; top = args; continue; },
                    _ => { stop::<()>(vm, "a {} cannot be called", kind_of(args[-1])); }
                }
            }
            Op::Return => {
                let v = top[-1];
                if vm.depth == 0 { return Some(v); }
                vm.depth -= 1;
                base[-1] = v;
                top = base;
                let back = &vm.frames[vm.depth];
                f = back.f;
                at = back.at;
                base = back.base;
                consts = f.proto.consts.ptr;
                continue;
            }
        }
        tell_where(vm, Frame { f: f, at: at, base: base });
        return None;
    }
}

inline fn can_call(vm: *Vm, f: *Closure, n: i64, args: *Value) -> bool {
    let p = f.proto;
    if n == p.params as i64 && vm.depth < FRAMES && &args[p.room as i64] as i64 <= &vm.stack[STACK] as i64 { true } else { why_not_called(vm, p, n) }
}
fn why_not_called(vm: *Vm, p: *Proto, n: i64) -> bool {
    if n == p.params as i64 { return stop::<()>(vm, "too many calls inside of each other") != None; }
    if p.name.len == 0 { return stop::<()>(vm, "a function without a name takes {} arguments, but got {}", p.params, n) != None; }
    stop::<()>(vm, "`{}` takes {} arguments, but got {}", p.name, p.params, n) != None
}

// Puts the place before the reason, and the calls that led there after it.
fn tell_where(vm: *Vm, now: Frame) {
    let why = vm.why;                               // (this one goes on in `vm`)
    vm.why = Vec<u8>::new();
    let deepest = vm.depth;
    for rev i in 0..deepest + 1 {
        let x = if i == deepest { now } else { vm.frames[i] };
        let p = x.f.proto;
        let line = p.lines[(x.at as i64 - p.code.ptr as i64) / size_of::<Code>() - 1];
        if i == deepest { vm.why.format("{}:{}: {}", p.file, line, why[..]); }
        if deepest == 0 { break; }
        if deepest > 12 && i > 2 && i < deepest - 8 {
            if i == 3 { vm.why.format("\n  .. {} more", deepest - 11); }
            continue;
        }
        if i == 0 { vm.why.format("\n  at {}:{}", p.file, line); }
        else if p.name.len == 0 { vm.why.format("\n  in a function at {}:{}", p.file, line); }
        else { vm.why.format("\n  in {} at {}:{}", p.name, p.file, line); }
    }
    free(why.ptr);
}

fn no_value(vm: *Vm, n: i32) {
    let mut name: [u8] = "?";
    for e in vm.globals.names.all { if e.value.at == n { name = e.key; } }
    stop::<()>(vm, "`{}` has no value yet", name);
}
