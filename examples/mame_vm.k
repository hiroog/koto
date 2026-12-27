// The machine that runs the code of mame, the script language of mame.k.
use "names.k" as names;
use "mame_value.k";
use "mame_compile.k";
use "mame_parser.k";
use "mame_ast.k";

extern fn fmod(a: f64, b: f64) -> f64;

const STACK = 1 << 18;              // so many values

struct Vm {
    globals: Globals,
    stack: *Value,
    out: Vec<u8>,                   // what is printed; `flush` writes it
    why: Vec<u8>,                   // what went wrong, if anything did
    line: i32,                      // and where
}

fn release_vm(vm: *Vm) {
    free(vm.stack);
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

// Runs a program. None: it stopped, see `why` and `line`.
fn run(vm: *Vm, program: *Proto) -> Option<Value> {
    if vm.stack == null { vm.stack = alloc::<Value>(STACK); }
    let mut top = vm.stack;                             // the first free place
    let mut at = program.code.ptr;                      // the next instruction
    let consts = program.consts.ptr;
    loop {
        let c = at[0];
        at = &at[1];
        // what is `None` after this has stopped the program
        let good = match c.op {
            Op::Const => { top[0] = consts[c.n as i64]; top = &top[1]; true }
            Op::Nil => { top[0] = Value::Nil; top = &top[1]; true }
            Op::True => { top[0] = Value::Bool(true); top = &top[1]; true }
            Op::False => { top[0] = Value::Bool(false); top = &top[1]; true }
            Op::Pop => { top = &top[-(c.n as i64)]; true }
            Op::GetGlobal => {
                let v = vm.globals.values[c.n as i64];
                top[0] = v;
                top = &top[1];
                v != Value::Unset || no_value(vm, c.n)
            }
            Op::SetGlobal | Op::LetGlobal => {
                top = &top[-1];
                let to = &vm.globals.values[c.n as i64];
                let good = c.op == Op::LetGlobal || to[0] != Value::Unset || no_value(vm, c.n);
                to[0] = top[0];
                good
            }
            Op::Eq => { top = &top[-1]; top[-1] = Value::Bool(top[-1] == top[0]); true }
            Op::Ne => { top = &top[-1]; top[-1] = Value::Bool(top[-1] != top[0]); true }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                top = &top[-1];
                match operate(vm, c.op, top[-1], top[0]) { Some(v) => { top[-1] = v; true } None => false }
            }
            Op::Neg => {
                if let Value::Num(x) = top[-1] { top[-1] = Value::Num(-x); true }
                else { stop::<()>(vm, "`-` does not work with a {}", kind_of(top[-1])) != None }
            }
            Op::Not => { top[-1] = Value::Bool(!is_true(top[-1])); true }
            Op::AndJump => { if is_true(top[-1]) { top = &top[-1]; } else { at = &at[c.n as i64]; } true }
            Op::OrJump => { if is_true(top[-1]) { at = &at[c.n as i64]; } else { top = &top[-1]; } true }
            Op::Call => {
                let n = c.n as i64;
                top = &top[-n];
                match call(vm, top[-1], top[0..n]) { Some(v) => { top[-1] = v; true } None => false }
            }
            Op::Return => return Some(top[-1]),
        };
        if !good {
            vm.line = program.lines[(at as i64 - program.code.ptr as i64) / size_of::<Code>() - 1];
            return None;
        }
    }
}

fn call(vm: *Vm, f: Value, args: [Value]) -> Option<Value> {
    match f {
        Value::Builtin(b) => call_builtin(vm, b, args),
        _ => stop(vm, "a {} cannot be called", kind_of(f)),
    }
}

fn no_value(vm: *Vm, n: i32) -> bool {
    let mut name: [u8] = "?";
    for e in vm.globals.names.all { if e.value.at == n { name = e.key; } }
    stop::<()>(vm, "`{}` has no value yet", name) != None
}
