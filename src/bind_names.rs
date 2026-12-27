// For `koto bind`: the names that a program uses and does not declare.
use crate::ast::*;
use crate::lexer::Pos;
use std::collections::HashSet;

pub const BUILTIN: &[&str] = &[
    "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "bool", "void", "Option", "Result", "Format", "f32x4", "f32x8", "i32x4", "i32x8", "m32x4", "m32x8",
    "print", "format", "sqrt", "abs", "floor", "min", "max", "clock", "flush_denormals", "args", "alloc", "free", "size_of", "splat", "select", "any", "all", "first", "bits", "hsum", "shuffle",
];

fn last_part(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

#[derive(Default)]
pub struct Names {
    pub declared: HashSet<String>,
    pub wanted: Vec<(String, Pos)>, // in the order of the program
    pub fields: HashSet<String>,    // all field names in the program: `x.name`, `S { name: .. }`
    seen: HashSet<String>,
    params: Vec<String>, // the types that are parameters of what is being looked at
    // of the function being looked at
    locals: HashSet<String>,
    vars: Vec<(String, Pos)>,
    pub maybe: HashSet<String>, // names of new variables that could be constants of a header
}

impl Names {
    // the first name in this function that nothing declares
    pub fn unknown_in(p: &Program, f: &FnDef) -> Option<(String, Pos)> {
        let mut n = Names::declared_by(p);
        n.function(f);
        n.wanted.into_iter().find(|w| !n.maybe.contains(&w.0))
    }

    #[cfg_attr(not(windows), allow(dead_code))] // for `koto bind`
    pub fn of(p: &Program) -> Names {
        let mut n = Names::declared_by(p);
        p.types.iter().for_each(|d| n.ty(&d.ty));
        for d in &p.structs {
            n.params = d.params.clone();
            d.fields.iter().for_each(|f| n.ty(&f.1));
        }
        for d in &p.enums {
            n.params = d.params.clone();
            d.variants.iter().flat_map(|v| &v.fields).for_each(|f| n.ty(&f.1));
        }
        n.params.clear();
        for d in &p.consts {
            d.ty.iter().for_each(|t| n.ty(t));
            n.expr(&d.value);
        }
        for d in &p.statics {
            n.ty(&d.ty);
            d.init.iter().for_each(|e| n.expr(e));
        }
        for d in &p.externs {
            d.params.iter().map(|p| &p.ty).chain(&d.ret).for_each(|t| n.ty(t));
        }
        n.end_of_function();
        p.fns.iter().for_each(|d| n.function(d));
        n
    }

    fn declared_by(p: &Program) -> Names {
        let mut n = Names::default();
        n.declared.extend(p.types.iter().map(|d| d.name.clone()));
        n.declared.extend(p.structs.iter().map(|d| d.name.clone()));
        n.declared.extend(p.enums.iter().map(|d| d.name.clone()));
        n.declared.extend(p.consts.iter().map(|d| d.name.clone()));
        n.declared.extend(p.statics.iter().map(|d| d.name.clone()));
        n.declared.extend(p.externs.iter().map(|d| d.name.clone()));
        n.declared.extend(p.fns.iter().map(|d| d.name.clone()));
        n
    }

    fn function(&mut self, d: &FnDef) {
        self.params = d.types.clone();
        for p in &d.params {
            self.ty(&p.ty);
            self.locals.insert(p.name.clone());
        }
        d.ret.iter().for_each(|t| self.ty(t));
        self.block(&d.body);
        self.end_of_function();
    }

    fn want(&mut self, name: &str, pos: Pos) {
        // `file::name`: in the file that is to be written, with a name of its own (see names.rs)
        let bare = last_part(name);
        if !self.declared.contains(name) && !BUILTIN.contains(&name) && self.seen.insert(bare.to_string()) {
            self.wanted.push((bare.to_string(), pos));
        }
    }

    fn end_of_function(&mut self) {
        for (n, pos) in std::mem::take(&mut self.vars) {
            if !self.locals.contains(&n) {
                self.want(&n, pos);
            }
        }
        self.locals.clear();
    }

    fn ty(&mut self, t: &TypeAst) {
        match t {
            TypeAst::Never | TypeAst::Unit => {}
            TypeAst::Named(n, _) if self.params.contains(n) => {}
            TypeAst::Named(n, pos) => self.want(n, *pos),
            TypeAst::Of(x) => {
                let (n, args, pos) = &**x;
                self.want(n, *pos);
                args.iter().for_each(|t| self.ty(t));
            }
            TypeAst::Ptr(t) | TypeAst::Slice(t) | TypeAst::List(t) => self.ty(t),
            TypeAst::Array(t, n) => {
                self.ty(t);
                self.expr(n);
            }
            TypeAst::Fn(ps, r) => ps.iter().chain(r.as_deref()).for_each(|t| self.ty(t)),
        }
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            match s {
                Stmt::Let { name, ty, init, .. } => {
                    self.locals.insert(name.clone());
                    ty.iter().for_each(|t| self.ty(t));
                    self.expr(init);
                }
                Stmt::LetElse(l) => {
                    l.ty.iter().for_each(|t| self.ty(t));
                    self.expr(&l.init);
                    self.pattern(&l.pat, l.pos);
                    self.block(&l.els);
                }
                Stmt::Assign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                Stmt::Expr(e) | Stmt::Ended(e) | Stmt::Return(Some(e), _) => self.expr(e),
                Stmt::While { cond, body } => {
                    self.expr(cond);
                    self.block(body);
                }
                Stmt::Loop { body } => self.block(body),
                Stmt::Defer(body, _) => self.block(body),
                Stmt::For { var, start, end, body, .. } => {
                    self.locals.insert(var.clone());
                    self.expr(start);
                    self.expr(end);
                    self.block(body);
                }
                Stmt::ForEach { items, body, .. } => {
                    for x in items {
                        self.locals.insert(x.name.clone());
                        self.expr(&x.over);
                    }
                    self.block(body);
                }
                Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
            }
        }
        b.tail.iter().for_each(|e| self.expr(e));
    }

    fn pattern(&mut self, p: &Pattern, pos: Pos) {
        match p {
            Pattern::Any | Pattern::Else => {}
            // A new name, but if a header has a constant of that name, that is to be an error: it is
            // looked up if it is written like one.
            Pattern::Name(n, false) if n.contains("::") || !n.contains(|c: char| c.is_ascii_lowercase()) => {
                self.maybe.insert(n.clone());
                self.vars.push((n.clone(), pos));
            }
            Pattern::Name(n, _) => {
                self.locals.insert(n.clone());
            }
            Pattern::Value(x) => self.expr(x),
            Pattern::Range(x, y, _) => {
                self.expr(x);
                self.expr(y);
            }
            Pattern::Variant(v) => v.fields.iter().for_each(|f| self.pattern(&f.1, f.2)),
            Pattern::Or(ps) => ps.iter().for_each(|x| self.pattern(&x.0, x.1)),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) => {}
            ExprKind::Var(n) => self.vars.push((n.clone(), e.pos)),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::ArrayRepeat(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Unary(_, x) | ExprKind::Try(x) | ExprKind::AddrOf(x) => self.expr(x),
            ExprKind::Call { name, type_args, args } => {
                self.vars.push((crate::names::local_and_global(name).1.to_string(), e.pos)); // or a local function pointer
                type_args.iter().for_each(|t| self.ty(t));
                args.iter().for_each(|x| self.expr(x));
            }
            ExprKind::CallPtr(f, args) => {
                self.expr(f);
                args.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Field(x, f) => {
                self.fields.insert(f.clone());
                self.expr(x);
            }
            ExprKind::SliceOf(x, a, b) => {
                self.expr(x);
                a.iter().chain(b).for_each(|x| self.expr(x));
            }
            ExprKind::StructLit { name, fields, .. } => {
                self.want(name, e.pos);
                for (f, x) in fields {
                    self.fields.insert(f.clone());
                    self.expr(x);
                }
            }
            ExprKind::Cast(x, t) => {
                self.expr(x);
                self.ty(t);
            }
            ExprKind::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Variant(v) => {
                v.list.iter().for_each(|t| self.ty(t));
                v.fields.iter().for_each(|f| self.expr(&f.1));
            }
            ExprKind::Match(on, arms) => {
                self.expr(on);
                for a in arms {
                    self.pattern(&a.pat, a.pos);
                    self.expr(&a.body);
                }
            }
            ExprKind::Chain(x, els) => {
                self.expr(x);
                els.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Otherwise => {}
            ExprKind::Block(b) => self.block(b),
            ExprKind::ArrayLit(xs) => xs.iter().for_each(|x| self.expr(x)),
        }
    }
}
