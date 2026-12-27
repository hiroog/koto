// The functions that are always there in mame, the script language of mame.k. `None`: the script has to stop, see `stop`.
use "arena.k";
use "file.k";
use "sort.k";
use "mame_lexer.k";
use "mame_value.k";
use "mame_code.k";
use "mame_heap.k";
use "mame_dict.k";
use "mame_vm.k";
use "mame_windows.k" for windows;
use "mame_linux.k" for linux;

// ---- arguments

fn wrong(vm: *Vm, which: Builtin, what: [u8], v: Value) -> Option<()> { stop(vm, "`{}` needs a {}, but got a {}", name_of(which), what, kind_of(v)) }

fn number_at(vm: *Vm, which: Builtin, args: [Value], i: i64) -> Option<f64> {
    if let Value::Num(x) = args[i] { return Some(x); }
    wrong(vm, which, "number", args[i])?;
    None
}
fn text_at(vm: *Vm, which: Builtin, args: [Value], i: i64) -> Option<[u8]> {
    if let Value::Str(s) = args[i] { return Some(text_of(s)); }
    wrong(vm, which, "string", args[i])?;
    None
}
fn list_at(vm: *Vm, which: Builtin, args: [Value], i: i64) -> Option<*List> {
    if let Value::List(l) = args[i] { return Some(l); }
    wrong(vm, which, "list", args[i])?;
    None
}
fn dict_at(vm: *Vm, which: Builtin, args: [Value], i: i64) -> Option<*Dict> {
    if let Value::Dict(d) = args[i] { return Some(d); }
    wrong(vm, which, "dict", args[i])?;
    None
}

fn count(vm: *Vm, which: Builtin, args: [Value], least: i64, most: i64) -> Option<()> {
    if args.len >= least && args.len <= most { return Some(()); }
    if least == most { return stop(vm, "`{}` takes {} arguments, but got {}", name_of(which), least, args.len); }
    if most == ANY { return stop(vm, "`{}` needs at least {} arguments, but got {}", name_of(which), least, args.len); }
    stop(vm, "`{}` takes {} to {} arguments, but got {}", name_of(which), least, most, args.len)
}

// ---- text

// how many bytes the first character has; what is no UTF-8 is taken byte by byte
fn char_len(s: [u8]) -> i64 {
    let n = match s[0] { 0xC2..=0xDF => 2, 0xE0..=0xEF => 3, 0xF0..=0xF4 => 4, _ => return 1 };
    if n > s.len { return 1; }
    for c in s[1..n] { if c & 0xC0 != 0x80 { return 1; } }
    n
}
fn char_number(s: [u8]) -> i64 {
    let n = char_len(s);
    if n == 1 { return s[0] as i64; }
    let mut x = (s[0] as i64) & (0x7F >> n);
    for c in s[1..n] { x = x << 6 | (c & 63) as i64; }
    x
}

fn is_blank(c: u8) -> bool { c == ' ' || c >= 9 && c <= 13 }
fn trimmed(s: [u8]) -> [u8] {
    let mut a = 0;
    let mut b = s.len;
    while a < b && is_blank(s[a]) { a += 1; }
    while b > a && is_blank(s[b - 1]) { b -= 1; }
    s[a..b]
}

// where `what` is in `s`, from `from` on; -1: nowhere
fn find(s: [u8], what: [u8], from: i64) -> i64 {
    if what.len == 0 { return from; }
    for i in from..s.len - what.len + 1 { if s[i] == what[0] && s[i..i + what.len] == what { return i; } }
    -1
}

// The number that a text is, as it would be written in a program, with a sign and space around it if need be.
fn number_in(text: [u8]) -> Option<f64> {
    let mut s = trimmed(text);
    let minus = s.len > 0 && s[0] == '-';
    if s.len > 0 && (minus || s[0] == '+') { s = s[1..]; }
    if s.len == 0 || !is_digit(s[0]) { return None; }
    let mut a = Arena { .. };
    defer release(&a);
    let mut l = Lexer { a: &a, text: s, .. };
    let x = number(&l);
    if l.at < s.len { None } else { Some(if minus { -x } else { x }) }
}

fn split(vm: *Vm, args: [Value], s: [u8]) -> Option<Value> {
    let l = new_list(&vm.heap, args[0..0]);
    if args.len == 1 {
        // at white space, of which there can be more than one
        let mut i = 0;
        loop {
            while i < s.len && is_blank(s[i]) { i += 1; }
            if i == s.len { return Some(Value::List(l)); }
            let start = i;
            while i < s.len && !is_blank(s[i]) { i += 1; }
            add_item(&vm.heap, l, new_str(&vm.heap, s[start..i]));
        }
    }
    let by = text_at(vm, Builtin::Split, args, 1)?;
    if by.len == 0 { return stop(vm, "`split` cannot split at nothing (`chars` gives the characters)"); }
    let mut start = 0;
    loop {
        let i = find(s, by, start);
        if i < 0 { break; }
        add_item(&vm.heap, l, new_str(&vm.heap, s[start..i]));
        start = i + by.len;
    }
    add_item(&vm.heap, l, new_str(&vm.heap, s[start..]));
    Some(Value::List(l))
}

fn text_function(vm: *Vm, which: Builtin, args: [Value]) -> Option<Value> {
    let s = text_at(vm, which, args, 0)?;
    let mut out = Vec<u8>::new();
    defer free(out.ptr);
    match which {
        Builtin::Split => return split(vm, args, s),
        Builtin::Trim => return Some(new_str(&vm.heap, trimmed(s))),
        Builtin::Find => {
            let what = text_at(vm, which, args, 1)?;
            let from = if args.len > 2 { number_at(vm, which, args, 2)? as i64 } else { 0 };
            let i = find(s, what, min(max(from, 0), s.len));
            return Some(if i < 0 { Value::Nil } else { Value::Num(i as f64) });
        }
        Builtin::Replace => {
            let what = text_at(vm, which, args, 1)?;
            let by = text_at(vm, which, args, 2)?;
            if what.len == 0 { return stop(vm, "`replace` needs something to look for"); }
            let mut start = 0;
            loop {
                let i = find(s, what, start);
                if i < 0 { break; }
                out.append(s[start..i]);
                out.append(by);
                start = i + what.len;
            }
            out.append(s[start..]);
        }
        Builtin::Upper => { for c in s { out.push(if c >= 'a' && c <= 'z' { c - 32 } else { c }); } }
        Builtin::Lower => { for c in s { out.push(if c >= 'A' && c <= 'Z' { c + 32 } else { c }); } }
        Builtin::Chars => {
            let l = new_list(&vm.heap, args[0..0]);
            let mut i = 0;
            while i < s.len {
                let n = char_len(s[i..]);
                add_item(&vm.heap, l, new_str(&vm.heap, s[i..i + n]));
                i += n;
            }
            return Some(Value::List(l));
        }
        _ => {                                  // Code
            if s.len == 0 { return stop(vm, "`code` needs a character, but got an empty string"); }
            return Some(Value::Num(char_number(s) as f64));
        }
    }
    Some(new_str(&vm.heap, out[..]))
}

fn fixed(out: *Vec<u8>, x: f64, digits: i64) {
    match digits {
        0 => out.format("{:.0}", x),
        1 => out.format("{:.1}", x),
        2 => out.format("{:.2}", x),
        3 => out.format("{:.3}", x),
        4 => out.format("{:.4}", x),
        5 => out.format("{:.5}", x),
        6 => out.format("{:.6}", x),
        7 => out.format("{:.7}", x),
        8 => out.format("{:.8}", x),
        _ => out.format("{:.9}", x),
    }
}

// ---- lists and dicts

// For `sort`: a function that is given to it gets nothing but the two values.
static mut sorting: *Vm;
static mut before: Value;               // what the script says who comes first, or nil
static mut stopped: bool;

fn comes_first(a: Value, b: Value) -> bool {
    if stopped { return false; }
    if before != Value::Nil {
        let pair = [a, b];
        let Some(v) = call_value(sorting, before, pair[..]) else { stopped = true; return false; };
        return is_true(v);
    }
    match operate(sorting, Op::Lt, a, b) { Some(v) => is_true(v), None => { stopped = true; false } }
}

// a new list with the same values in order
fn sorted(vm: *Vm, l: *List, by: Value) -> Option<Value> {
    // It is on the stack while functions of the script run, and they cannot change it: so the values in it stay.
    let new = new_list(&vm.heap, l.items[..]);
    let top = vm.top;
    top[0] = Value::List(new);
    vm.top = &top[1];
    let old = before;               // (`by` can call `sort`, too)
    sorting = vm;
    before = by;
    stopped = false;
    let all = copied(l.items[..]);
    defer free(all.ptr);
    sort(all, comes_first);
    vm.top = top;
    let bad = stopped;
    before = old;
    stopped = false;
    if bad { return None; }
    for mut to in new.items, x in all { to = x; }
    Some(Value::List(new))
}
fn copied(s: [Value]) -> [Value] {
    let to = alloc::<Value>(s.len)[0..s.len];
    for mut x in to, y in s { x = y; }
    to
}

fn has(vm: *Vm, args: [Value]) -> Option<bool> {
    match args[0] {
        Value::List(l) => { for x in l.items { if equal(x, args[1]) { return Some(true); } } Some(false) }
        Value::Dict(d) => Some(dict_get(d, args[1]) != null),
        Value::Str(s) => Some(find(text_of(s), text_at(vm, Builtin::Has, args, 1)?, 0) >= 0),
        _ => { wrong(vm, Builtin::Has, "list, dict or string", args[0])?; None }
    }
}

fn all_of(vm: *Vm, d: *Dict, keys: bool) -> Value {
    let l = new_list(&vm.heap, args_none());
    for p in d.all { if p.key != Value::Unset { add_item(&vm.heap, l, if keys { p.key } else { p.value }); } }
    Value::List(l)
}
fn args_none() -> [Value] { (null as *Value)[0..0] }

// ---- all of them

// so many arguments each takes: the least, and the most
const ANY = 1 << 30;
struct Takes { least: i64, most: i64 }
fn takes(which: Builtin) -> Takes {
    let n = match which {
        Builtin::Clock | Builtin::Input | Builtin::Args => 0,
        Builtin::Remove | Builtin::Has | Builtin::WriteFile | Builtin::Pad | Builtin::Fixed => 2,
        Builtin::Insert | Builtin::Replace => 3,
        Builtin::Print => return Takes { least: 0, most: ANY },
        Builtin::Min | Builtin::Max => return Takes { least: 1, most: ANY },
        Builtin::Push => return Takes { least: 2, most: ANY },
        Builtin::Split | Builtin::Sort | Builtin::Join => return Takes { least: 1, most: 2 },
        Builtin::Find => return Takes { least: 2, most: 3 },
        _ => 1,
    };
    Takes { least: n, most: n }
}

fn call_builtin(vm: *Vm, which: Builtin, args: [Value]) -> Option<Value> {
    let n = takes(which);
    count(vm, which, args, n.least, n.most)?;
    let mut out = Vec<u8>::new();
    defer free(out.ptr);
    Some(match which {
        Builtin::Print => {
            for x in args, i in 0.. {
                if i > 0 { vm.out.push(' '); }
                show(&vm.out, x);
            }
            vm.out.push('\n');
            if vm.out.len >= 1 << 15 { flush(vm); }
            Value::Nil
        }
        Builtin::Str => {
            if let Value::Str(_) = args[0] { return Some(args[0]); }
            if let Value::Num(x) = args[0] && is_whole(x) {
                let mut digits = [0u8; 24];
                let n = format(digits[..], "{}", x as i64);
                return Some(new_str(&vm.heap, digits[..n]));
            }
            show(&out, args[0]);
            return Some(new_str(&vm.heap, out[..]));
        }
        Builtin::Num => match args[0] {
            Value::Num(_) => args[0],
            Value::Str(s) => match number_in(text_of(s)) { Some(x) => Value::Num(x), None => Value::Nil },
            _ => Value::Nil,
        },
        Builtin::Type => new_str(&vm.heap, kind_of(args[0])),
        Builtin::Len => Value::Num(match args[0] {
            Value::Str(s) => s.len,
            Value::List(l) => l.items.len,
            Value::Dict(d) => d.live,
            _ => { wrong(vm, which, "string, list or dict", args[0])?; 0 }
        } as f64),
        Builtin::Push => { let l = list_at(vm, which, args, 0)?; add_items(&vm.heap, l, args[1..]); args[0] }
        Builtin::Pop => { let l = list_at(vm, which, args, 0)?; match l.items.pop() { Some(x) => x, None => Value::Nil } }
        Builtin::Insert => {
            let l = list_at(vm, which, args, 0)?;
            let at = if args[1] == Value::Num(l.items.len as f64) { l.items.len } else { place(vm, "list", args[1], l.items.len)? };
            add_item(&vm.heap, l, Value::Nil);
            for rev i in at + 1..l.items.len { l.items[i] = l.items[i - 1]; }
            l.items[at] = args[2];
            args[0]
        }
        Builtin::Remove => match args[0] {
            Value::Dict(d) => dict_remove(d, args[1]),
            _ => {
                let l = match args[0] { Value::List(l) => l, _ => { wrong(vm, which, "list or dict", args[0])?; return None; } };
                let at = place(vm, "list", args[1], l.items.len)?;
                let old = l.items[at];
                for i in at + 1..l.items.len { l.items[i - 1] = l.items[i]; }
                l.items.pop();
                old
            }
        },
        Builtin::Has => Value::Bool(has(vm, args)?),
        Builtin::Keys | Builtin::Values => all_of(vm, dict_at(vm, which, args, 0)?, which == Builtin::Keys),
        Builtin::Sort => return sorted(vm, list_at(vm, which, args, 0)?, if args.len > 1 { args[1] } else { Value::Nil }),
        Builtin::Join => {
            let l = list_at(vm, which, args, 0)?;
            let between: [u8] = if args.len > 1 { text_at(vm, which, args, 1)? } else { "" };
            for x in l.items, i in 0.. {
                if i > 0 { out.append(between); }
                show(&out, x);
            }
            return Some(new_str(&vm.heap, out[..]));
        }
        Builtin::Find | Builtin::Split | Builtin::Replace | Builtin::Trim | Builtin::Upper | Builtin::Lower | Builtin::Chars | Builtin::Code => return text_function(vm, which, args),
        Builtin::Char => {
            let x = number_at(vm, which, args, 0)?;
            if x as i64 as f64 != x || !is_char(x as i64) { return stop(vm, "there is no character {}", x); }
            push_char(&out, x as i64);
            return Some(new_str(&vm.heap, out[..]));
        }
        Builtin::Pad => {
            // to a width, with spaces after it, or before it if the width is negative
            show(&out, args[0]);
            let width = number_at(vm, which, args, 1)? as i64;
            let mut have = 0;
            for c in out { if c & 0xC0 != 0x80 { have += 1; } }
            let more = min(abs(width), 1 << 20) - have;
            let len = out.len;
            for _ in 0..more { out.push(' '); }
            if width < 0 && more > 0 {
                for rev i in 0..len { out[i + more] = out[i]; }
                for i in 0..more { out[i] = ' '; }
            }
            return Some(new_str(&vm.heap, out[..]));
        }
        Builtin::Fixed => {
            let x = number_at(vm, which, args, 0)?;
            fixed(&out, x, max(number_at(vm, which, args, 1)? as i64, 0));
            return Some(new_str(&vm.heap, out[..]));
        }
        Builtin::Abs => Value::Num(abs(number_at(vm, which, args, 0)?)),
        Builtin::Floor => Value::Num(floor(number_at(vm, which, args, 0)?)),
        Builtin::Sqrt => Value::Num(sqrt(number_at(vm, which, args, 0)?)),
        Builtin::Min | Builtin::Max => {
            let mut best = number_at(vm, which, args, 0)?;
            for i in 1..args.len {
                let x = number_at(vm, which, args, i)?;
                best = if which == Builtin::Min { min(best, x) } else { max(best, x) };
            }
            Value::Num(best)
        }
        Builtin::Clock => Value::Num(clock()),
        Builtin::Input => { flush(vm); match next_line(vm) { Some(s) => new_str(&vm.heap, s), None => Value::Nil } }
        // (nil and false: it did not work)
        Builtin::ReadFile => match read_file(text_at(vm, which, args, 0)?) {
            Ok(text) => { let v = new_str(&vm.heap, text); free(text.ptr); v }
            Err(_) => Value::Nil,
        },
        Builtin::WriteFile => {
            let path = text_at(vm, which, args, 0)?;
            let text = text_at(vm, which, args, 1)?;
            Value::Bool(match write_file(path, text) { Ok(()) => true, Err(_) => false })
        }
        Builtin::Args => {
            let l = new_list(&vm.heap, args[0..0]);
            for s in vm.args { add_item(&vm.heap, l, new_str(&vm.heap, s)); }
            Value::List(l)
        }
        Builtin::Error => { show(&out, args[0]); return stop(vm, "{}", out[..]); }
    })
}

// The next line from the keyboard, without its end. It is good until the next one is read. None: there is no more.
fn next_line(vm: *Vm) -> Option<[u8]> {
    if vm.used > 0 {
        // what is done goes away
        let rest = vm.typed.len - vm.used;
        for i in 0..rest { vm.typed[i] = vm.typed[vm.used + i]; }
        vm.typed.len = rest;
        vm.used = 0;
    }
    let mut end = 0;
    loop {
        while end < vm.typed.len && vm.typed[end] != '\n' { end += 1; }
        if end < vm.typed.len || !read_more(&vm.typed) { break; }
    }
    if end == vm.typed.len && end == 0 { return None; }
    vm.used = min(end + 1, vm.typed.len);
    if end > 0 && vm.typed[end - 1] == '\r' { end -= 1; }
    Some(vm.typed[..end])
}
