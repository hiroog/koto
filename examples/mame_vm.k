// The machine that runs the code of mame, the script language of mame.k.
use "names.k" as names;
use "mame_value.k";
use "mame_code.k";
use "mame_parser.k";
use "mame_heap.k";
use "mame_dict.k";
use "mame_builtin.k";

extern fn fmod(a: f64, b: f64) -> f64;

const STACK = 1 << 18;              // so many values (and a few more for `call_value` and `sort`)
const FRAMES = 1 << 14;             // so many calls inside of each other
const NESTED = 100;                 // so many calls of `run_fn` inside of each other: a built-in function calls one that calls ..

// A call that waits for another one: what it runs, the next instruction, and where its first argument is
struct Frame { f: *Closure, at: *Code, base: *Value }

struct Vm {
    globals: Globals,
    stack: *Value,
    out: Vec<u8>,                   // what is printed; `flush` writes it
    why: Vec<u8>,                   // what went wrong, if anything did, and where
    frames: *Frame,
    depth: i64,                     // so many of them wait
    nested: i64,
    top: *Value,                    // while a built-in function runs: the first free place on the stack
    told: bool,                     // `why` says already where it was
    heap: Heap,
    args: [[u8]],                   // for the script
    typed: Vec<u8>,                 // what came from the keyboard; `used` bytes of it are done
    used: i64,
}

fn release_vm(vm: *Vm) {
    free(vm.stack);
    free(vm.frames);
    release_heap(&vm.heap);
    free(vm.typed.ptr);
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
    if let Value::Str(x) = a && let Value::Str(y) = b {
        let s = text_of(x);
        let t = text_of(y);
        match op {
            Op::Add => return Some(joined_str(&vm.heap, s, t)),
            Op::Lt => return Some(Value::Bool(s < t)),
            Op::Le => return Some(Value::Bool(s <= t)),
            Op::Gt => return Some(Value::Bool(s > t)),
            Op::Ge => return Some(Value::Bool(s >= t)),
            _ => {}
        }
    }
    if let Value::List(x) = a && let Value::List(y) = b && op == Op::Add {
        let l = new_list(&vm.heap, x.items[..]);
        add_items(&vm.heap, l, y.items[..]);
        return Some(Value::List(l));
    }
    stop(vm, "`{}` does not work with a {} and a {}", name_of_op(op), kind_of(a), kind_of(b))
}

// ---- functions and their variables

inline fn cell_at(place: *Value) -> *Cell { match place[0] { Value::Cell(c) => c, _ => null } }

fn closure_here(vm: *Vm, proto: *Proto, base: *Value, around: *Closure) -> Value {
    let f = new_closure(&vm.heap, proto);
    for mut to in f.ups, u in proto.ups { to = if u.local { cell_at(&base[u.n as i64]) } else { around.ups[u.n as i64] }; }
    Value::Fn(f)
}

// ---- a[i] and what is like it

// the place of an element; -1 is the last one
fn place(vm: *Vm, what: [u8], i: Value, len: i64) -> Option<i64> {
    let Value::Num(x) = i else { return stop(vm, "a place in a {} is a number, but this is a {}", what, kind_of(i)); };
    let n = x as i64;
    if n as f64 != x { return stop(vm, "a place in a {} is a whole number, but this is {}", what, x); }
    let at = if n < 0 { n + len } else { n };
    if at < 0 || at >= len { return stop(vm, "there is no place {} in a {} of length {}", n, what, len); }
    Some(at)
}

fn get_index(vm: *Vm, x: Value, i: Value) -> Option<Value> {
    match x {
        Value::List(l) => Some(l.items[place(vm, "list", i, l.items.len)?]),
        Value::Dict(d) => { let p = dict_get(d, i); Some(if p == null { Value::Nil } else { p.value }) }
        Value::Str(s) => { let k = place(vm, "string", i, s.len)?; Some(new_str(&vm.heap, text_of(s)[k..k + 1])) }
        _ => stop(vm, "a {} has nothing in it", kind_of(x)),
    }
}

// (A dict grows only here, so that its memory is counted.)
fn put(vm: *Vm, d: *Dict, key: Value, value: Value) {
    let old = dict_bytes(d);
    dict_set(d, key, value);
    vm.heap.used += dict_bytes(d) - old;
}

fn set_index(vm: *Vm, x: Value, i: Value, value: Value) -> Option<()> {
    match x {
        Value::List(l) => { let k = place(vm, "list", i, l.items.len)?; l.items[k] = value; Some(()) }
        Value::Dict(d) => {
            if !can_be_key(i) { return stop(vm, "a {} cannot be a key", kind_of(i)); }
            put(vm, d, i, value);
            Some(())
        }
        _ => stop(vm, "nothing can be put into a {}", kind_of(x)),
    }
}

// One end of a slice. What is outside of the list is its end.
fn cut(vm: *Vm, i: Value, len: i64, or: i64) -> Option<i64> {
    let Value::Num(x) = i else { if i == Value::Nil { return Some(or); } return stop(vm, "`..` needs numbers, but got a {}", kind_of(i)); };
    let n = floor(x) as i64;
    Some(min(max(if n < 0 { n + len } else { n }, 0), len))
}
fn get_slice(vm: *Vm, x: Value, from: Value, to: Value) -> Option<Value> {
    let len = match x { Value::List(l) => l.items.len, Value::Str(s) => s.len, _ => return stop(vm, "a {} has no parts", kind_of(x)) };
    let a = cut(vm, from, len, 0)?;
    let b = max(cut(vm, to, len, len)?, a);
    match x {
        Value::List(l) => Some(Value::List(new_list(&vm.heap, l.items[a..b]))),
        Value::Str(s) => Some(new_str(&vm.heap, text_of(s)[a..b])),
        _ => None,
    }
}

fn dict_of(vm: *Vm, all: [Value]) -> Option<Value> {
    let d = new_dict(&vm.heap);
    let mut i = 0;
    while i < all.len {
        if !can_be_key(all[i]) { return stop(vm, "a {} cannot be a key", kind_of(all[i])); }
        put(vm, d, all[i], all[i + 1]);
        i += 2;
    }
    Some(Value::Dict(d))
}

// The next round of `for`: the place in x[1] goes on, and key and value are put into to[0] and to[1].
fn next_of(vm: *Vm, x: *Value, to: *Value) -> Option<bool> {
    let Value::Num(place) = x[1] else { return Some(false); };
    let mut at = place as i64;
    match x[0] {
        Value::List(l) => {
            if at >= l.items.len { return Some(false); }
            to[0] = x[1];
            to[1] = l.items[at];
            at += 1;
        }
        Value::Dict(d) => {
            while at < d.all.len && d.all[at].key == Value::Unset { at += 1; }
            if at >= d.all.len { return Some(false); }
            to[0] = d.all[at].key;
            to[1] = d.all[at].value;
            at += 1;
        }
        Value::Str(s) => {
            if at >= s.len { return Some(false); }
            let n = char_len(text_of(s)[at..]);
            to[0] = x[1];
            to[1] = new_str(&vm.heap, text_of(s)[at..at + n]);
            at += n;
        }
        _ => return stop(vm, "`for` cannot go over a {}", kind_of(x[0])),
    }
    x[1] = Value::Num(at as f64);
    Some(true)
}

// ---- the garbage collector

// `top` is where the stack ends now. What is in use is on it, or can be reached from there, or from the global variables.
// (The constants of the program are not in the heap, and a function that runs lies on the stack below its arguments.)
fn collect(vm: *Vm, top: *Value) {
    let h = &vm.heap;
    let start = clock();
    let n = (top as i64 - vm.stack as i64) / size_of::<Value>();
    for v in vm.stack[0..n] { mark(h, v); }
    for v in vm.globals.values { mark(h, v); }
    finish_collection(h, start);
}

// ---- the machine

// Runs a program. None: it stopped, and `why` says why.
fn run(vm: *Vm, program: *Proto) -> Option<Value> {
    if vm.stack == null { vm.stack = alloc::<Value>(STACK + 16); vm.frames = alloc::<Frame>(FRAMES + 1); }
    vm.depth = 0;
    vm.nested = 0;
    vm.told = false;
    let f = new_closure(&vm.heap, program);
    vm.stack[0] = Value::Fn(f);
    run_fn(vm, f, &vm.stack[1])
}

// Calls a value, for a built-in function. The arguments are copied to the stack.
fn call_value(vm: *Vm, f: Value, args: [Value]) -> Option<Value> {
    let place = vm.top;
    place[0] = f;
    for x in args, i in 1.. { place[i] = x; }
    let above = &place[1];
    match f {
        Value::Fn(g) => {
            if vm.nested == NESTED { return stop(vm, "too many calls inside of each other"); }
            if !can_call(vm, g, args.len, above) { return None; }
            // (the caller of the built-in function has put its frame there)
            vm.depth += 1;
            vm.nested += 1;
            let v = run_fn(vm, g, above)?;
            vm.depth -= 1;
            vm.nested -= 1;
            vm.top = place;
            Some(v)
        }
        _ => stop(vm, "a {} cannot be called here", kind_of(f)),
    }
}

// Runs a function whose arguments are on the stack, until it returns.
fn run_fn(vm: *Vm, first: *Closure, args: *Value) -> Option<Value> {
    let bottom = vm.depth;
    // All of these are of the function that runs now.
    let mut f = first;
    let mut at = f.proto.code.ptr;                      // the next instruction
    let mut base = args;                                // its first argument; the function itself lies below it
    let mut consts = f.proto.consts.ptr;
    let mut top = &base[f.proto.params as i64];         // the first free place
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
            Op::NewCell => { base[n] = new_cell(&vm.heap, base[n]); continue; }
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
            Op::Eq => { top = &top[-1]; top[-1] = Value::Bool(equal(top[-1], top[0])); continue; }
            Op::Ne => { top = &top[-1]; top[-1] = Value::Bool(!equal(top[-1], top[0])); continue; }
            Op::Neg => {
                if let Value::Num(x) = top[-1] { top[-1] = Value::Num(-x); continue; }
                stop::<()>(vm, "`-` does not work with a {}", kind_of(top[-1]));
            }
            Op::Not => { top[-1] = Value::Bool(!is_true(top[-1])); continue; }
            Op::AndJump => { if is_true(top[-1]) { top = &top[-1]; } else { at = &at[n]; } continue; }
            Op::OrJump => { if is_true(top[-1]) { at = &at[n]; } else { top = &top[-1]; } continue; }
            Op::Jump => { at = &at[n]; continue; }
            Op::Again => { at = &at[n]; if vm.heap.used >= vm.heap.limit { collect(vm, top); } continue; }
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
            Op::EachNext => {
                match next_of(vm, &top[-2], top) {
                    Some(true) => { if let Value::Dict(_) = top[-2] {} else { top[0] = top[1]; } top = &top[1]; continue; }
                    Some(false) => { at = &at[n]; continue; }
                    None => {}
                }
            }
            Op::PairNext => {
                match next_of(vm, &top[-2], top) {
                    Some(true) => { top = &top[2]; continue; }
                    Some(false) => { at = &at[n]; continue; }
                    None => {}
                }
            }
            Op::List => { top = &top[-n]; top[0] = Value::List(new_list(&vm.heap, top[0..n])); top = &top[1]; continue; }
            Op::Dict => { top = &top[-n]; if let Some(v) = dict_of(vm, top[0..n]) { top[0] = v; top = &top[1]; continue; } }
            Op::Index => { top = &top[-1]; if let Some(v) = get_index(vm, top[-1], top[0]) { top[-1] = v; continue; } }
            Op::SetIndex => { top = &top[-3]; if set_index(vm, top[0], top[1], top[2]) != None { continue; } }
            Op::Slice => { top = &top[-2]; if let Some(v) = get_slice(vm, top[-1], top[0], top[1]) { top[-1] = v; continue; } }
            Op::Copy2 => { top[0] = top[-2]; top[1] = top[-1]; top = &top[2]; continue; }
            Op::Closure => { top[0] = closure_here(vm, f.proto.inner[n], base, f); top = &top[1]; continue; }
            Op::Call => {
                let args = &top[-n];
                if vm.heap.used >= vm.heap.limit { collect(vm, top); }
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
                    Value::Builtin(b) => {
                        // (for a function that it calls)
                        vm.frames[vm.depth] = Frame { f: f, at: at, base: base };
                        vm.top = top;
                        if let Some(v) = call_builtin(vm, b, args[0..n]) { args[-1] = v; top = args; continue; }
                    }
                    _ => { stop::<()>(vm, "a {} cannot be called", kind_of(args[-1])); }
                }
            }
            Op::Return => {
                let v = top[-1];
                if vm.depth == bottom { return Some(v); }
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
    if vm.told { return; }
    vm.told = true;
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
