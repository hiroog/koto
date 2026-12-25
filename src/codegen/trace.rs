// What the type checker found, as text: for tests/check.rs, which compares it with what self/check.k finds.
// This is only in a test that has the compiler in it; the compiler itself does not have it.
use super::*;

thread_local! {
    pub static TRACE: RefCell<String> = RefCell::default();
    pub static GO_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; // tests/gen.rs needs the machine code
}

// the error of a program without errors: a test does not need the machine code
pub const DONE: &str = "checked";

pub fn line(s: &str) {
    TRACE.with(|t| {
        let mut t = t.borrow_mut();
        t.push_str(s);
        t.push('\n');
    });
}

fn fields(types: &Types, s: &StructInfo) -> String {
    let all: Vec<String> = s.fields.iter().map(|f| format!(" {}: {} {} {}", f.name, types.show(&f.ty), f.offset, f.leaf_start)).collect();
    format!("{} {} {} {}{}", s.name, s.size, s.align, s.nleaves, all.concat())
}

// the structs and enums from these numbers on, with their layout
pub fn layouts(types: &Types, structs: usize, enums: usize) {
    for t in &types.structs.borrow()[structs..] {
        match t.info.get() {
            Some(s) => line(&format!("struct {} {}{}", t.name, s.opaque as u8, fields(types, s))),
            None => line(&format!("struct {} -", t.name)),
        }
    }
    for t in &types.enums.borrow()[enums..] {
        let Some(e) = t.info.get() else {
            line(&format!("enum {} -", t.name));
            continue;
        };
        let slots: Vec<String> = e.slots.iter().map(|(at, t)| format!(" {at}:{}", t.to_string().to_uppercase())).collect();
        line(&format!("enum {} {} {} {} {}{}", t.name, types.show(&t.ty), t.plain as u8, e.size, e.align, slots.concat()));
        for (v, n) in e.variants.iter().zip(&t.variants) {
            line(&format!("  {} {} {}", n.0, n.1, fields(types, v)));
        }
    }
}

pub(super) fn declared(prog: &Program, types: &Types, fns: &HashMap<String, FnInfo>, statics: &HashMap<String, StaticInfo>) {
    for c in &prog.consts {
        let (t, v) = &types.consts[&c.name];
        let v = match v {
            Const::Int(x) => format!("{x}"),
            Const::Float(x) => format!("{:016x}", x.to_bits()),
            Const::Bool(x) => format!("{}", *x as u8),
        };
        line(&format!("const {} {} {v} {}", c.name, types.show(t), types.untyped.contains_key(&c.name) as u8));
    }
    for name in prog.fns.iter().map(|f| &f.name).chain(prog.externs.iter().map(|f| &f.name)) {
        let f = &fns[name];
        let ty = Ty::FnPtr(f.params.clone(), Box::new(f.ret.clone()));
        line(&format!("fn {name} {} {}{}{}{}", types.show(&ty), f.open as u8, f.cabi.is_some() as u8, f.by_name as u8, f.has_return as u8));
    }
    for s in &prog.statics {
        line(&format!("static {} {} {}", s.name, types.show(&statics[&s.name].ty), statics[&s.name].mutable as u8));
    }
}

// Before each time that a function is lowered. Then comes the type of each expression in it (see `FnCx::expr`).
pub(super) fn body(types: &Types, f: &FnInfo, check_only: bool) {
    let ty = Ty::FnPtr(f.params.clone(), Box::new(f.ret.clone()));
    line(&format!("body {} {} {}", f.name, types.show(&ty), check_only as u8));
}

// the functions that were made of others, for types or for functions given to them
pub(super) fn made(all: &[&FnInfo]) {
    for f in all {
        line(&format!("made {} {}{}", f.name, f.by_name as u8, f.used));
    }
}
