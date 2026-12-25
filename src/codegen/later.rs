// The type of a number that is written without one, from how the variable is used later:
//     let mut n = 0;  for x in s { n += x; }      // `n` is what the elements of `s` are
//
// The function is lowered as if such a number were an `i64` (or an `f64`). Where another type is
// needed, that is noted, and a zero of the needed type stands in for the value, so that the rest of
// the function can tell about its other numbers. Then the function is lowered again, with the
// types that were found. A function where nothing else is needed is lowered once, as it always was.
//
// The same holds for the numbers in the types of `Some(0)` or `Cell { x: 0, y: 0 }`: a variable may
// have several, each with a type of its own.
use super::*;

#[derive(Default)]
pub(super) struct Later {
    count: u32,                         // the variables without a type, so far in this round
    seen: Vec<(Ty, Open)>,              // for each of them: its type in the last round that got there
    given: HashMap<Number, (Ty, Pos)>,  // what earlier rounds found, and where it is needed
    found: HashMap<Number, (Ty, Pos)>,  // what this round found
    clash: Option<(Pos, Number)>,       // the last place that needs another type than the one given
}

// a number whose type is open: the variable, and which number in its type
type Number = (u32, u32);

// Which numbers in a type are open. It has the form of the type, where pointers, arrays and slices
// have that of what is in them.
#[derive(Clone, Default, PartialEq)]
pub(super) enum Open {
    #[default]
    Firm,            // none
    Free,            // only literals: it takes any type that is needed
    Number(Number),
    Args(Rc<[Open]>), // of a struct or an enum with types as parameters: for each of these
}

impl Open {
    // of two values that have the same type
    fn and(&self, other: &Open) -> Open {
        match (self, other) {
            (Open::Free, x) | (x, Open::Free) => x.clone(),
            (Open::Number(k), Open::Number(_)) => Open::Number(*k),
            (Open::Args(a), Open::Args(b)) if a.len() == b.len() => Open::Args(a.iter().zip(&**b).map(|(a, b)| a.and(b)).collect()),
            _ => Open::Firm,
        }
    }

    // where the type that is needed does not reach the literals
    fn part(self) -> Open {
        if let Open::Free = self { Open::Firm } else { self }
    }

    fn any(&self, f: &mut dyn FnMut(Number) -> bool) -> bool {
        match self {
            Open::Firm | Open::Free => false,
            Open::Number(k) => f(*k),
            Open::Args(all) => all.iter().any(|o| o.any(f)),
        }
    }

    // `t` is the type of a value in a definition with these parameters, and `self` that of the
    // one that was given for it: what is open in the parameters?
    fn learn(&self, t: &TypeAst, params: &[String], out: &mut [Open]) {
        match t {
            TypeAst::Named(n, _) => {
                if let Some(i) = params.iter().position(|p| p == n) {
                    out[i] = out[i].and(self);
                }
            }
            TypeAst::Ptr(t) | TypeAst::Slice(t) | TypeAst::List(t) | TypeAst::Array(t, _) => self.learn(t, params, out),
            TypeAst::Of(x) => x.1.iter().enumerate().for_each(|(i, t)| match self {
                Open::Args(all) if i < all.len() => all[i].learn(t, params, out),
                Open::Free => {}
                _ => Open::Firm.learn(t, params, out),
            }),
            TypeAst::Fn(ps, r) => ps.iter().chain(r.as_deref()).for_each(|t| Open::Firm.learn(t, params, out)),
            TypeAst::Never | TypeAst::Unit => {}
        }
    }
}

// what is open in a part of the type `t` of a definition, where `all` is that for its parameters
fn open_part(t: &TypeAst, params: &[String], all: &[Open]) -> Open {
    match t {
        TypeAst::Named(n, _) => params.iter().position(|p| p == n).map_or(Open::Firm, |i| all[i].clone()),
        TypeAst::Ptr(t) | TypeAst::Slice(t) | TypeAst::List(t) | TypeAst::Array(t, _) => open_part(t, params, all),
        TypeAst::Of(x) => Open::Args(x.1.iter().map(|t| open_part(t, params, all)).collect()),
        TypeAst::Fn(..) | TypeAst::Never | TypeAst::Unit => Open::Firm,
    }
}

// a name in a pattern
#[derive(Clone)]
pub(super) struct Name {
    name: String,
    ty: Ty,
    open: Open,
}

impl Later {
    // Is there something to lower the function again for?
    pub(super) fn again(&mut self) -> bool {
        let more = !self.found.is_empty();
        self.given.extend(self.found.drain());
        self.count = 0;
        self.clash = None;
        more
    }

    pub(super) fn is_done(&self) -> bool {
        self.found.is_empty()
    }

    // for an error in the last round: where a type in it comes from
    pub(super) fn explain(&self, e: &mut CompileError, types: &Types, prog: &Program) {
        if let Some((at, k)) = self.clash {
            if (at.file, at.line) == (e.pos.file, e.pos.line) {
                e.msg += &self.reason(k, e.pos, types, prog);
            }
        }
    }

    fn reason(&self, k: Number, from: Pos, types: &Types, prog: &Program) -> String {
        let (ty, pos) = &self.given[&k];
        format!(" (the number has the type `{}` because of its use {})", types.show(ty), prog.place(*pos, from))
    }
}

fn is_number(t: &Ty) -> bool {
    t.is_int() || t.is_float()
}

impl Types {
    // the types for the parameters of a struct or an enum that has some, and which one it is
    fn args_of(&self, t: &Ty) -> Option<&'static (usize, Vec<Ty>)> {
        match t {
            Ty::Struct(i) => self.struct_tag(*i).of.as_ref(),
            Ty::Enum(i, _) => self.tag(*i).of.as_ref(),
            _ => None,
        }
    }

    // Is `want` the type `have` with other numbers in it?
    pub(super) fn numbers_differ(&self, have: &Ty, want: &Ty) -> bool {
        fn alike(types: &Types, have: &Ty, want: &Ty) -> bool {
            match (have, want) {
                (h, w) if h == w || h.is_int() && w.is_int() || h.is_float() && w.is_float() => true,
                (Ty::Ptr(h), Ty::Ptr(w)) | (Ty::Slice(h), Ty::Slice(w)) | (Ty::List(h), Ty::List(w)) => alike(types, h, w),
                (Ty::Array(h, n), Ty::Array(w, m)) => n == m && alike(types, h, w),
                _ => match (types.args_of(have), types.args_of(want)) {
                    (Some((g, hs)), Some((f, ws))) => g == f && hs.iter().zip(ws).all(|(h, w)| alike(types, h, w)),
                    _ => false,
                },
            }
        }
        have != want && alike(self, have, want)
    }

    // The numbers in `have` that are other ones in `want`, of which `numbers_differ` holds.
    // false: one of them is not open.
    fn differences(&self, have: &Ty, want: &Ty, open: &Open, out: &mut Vec<(Number, Ty)>) -> bool {
        if have == want {
            return true;
        }
        match (have, want, open) {
            (Ty::Ptr(h), Ty::Ptr(w), _) | (Ty::Slice(h), Ty::Slice(w), _) | (Ty::List(h), Ty::List(w), _) | (Ty::Array(h, _), Ty::Array(w, _), _) => {
                self.differences(h, w, open, out)
            }
            (_, w, Open::Number(k)) if is_number(w) => {
                out.push((*k, w.clone()));
                true
            }
            (_, _, Open::Args(all)) => match (self.args_of(have), self.args_of(want)) {
                (Some((_, hs)), Some((_, ws))) => hs.iter().zip(ws).zip(&**all).all(|((h, w), o)| self.differences(h, w, o, out)),
                _ => false,
            },
            _ => false,
        }
    }

    // `t` with the types that its open numbers were given
    fn with_given(&self, t: &Ty, open: &Open, given: &HashMap<Number, (Ty, Pos)>) -> Ty {
        let inside = |t: &Ty| Box::new(self.with_given(t, open, given));
        match (t, open) {
            (_, Open::Firm | Open::Free) => t.clone(),
            (Ty::Ptr(t), _) => Ty::Ptr(inside(t)),
            (Ty::Slice(t), _) => Ty::Slice(inside(t)),
            (Ty::List(t), _) => Ty::List(inside(t)),
            (Ty::Array(t, n), _) => Ty::Array(inside(t), *n),
            (_, Open::Number(k)) => given.get(k).map_or(t, |g| &g.0).clone(),
            (_, Open::Args(all)) => {
                let Some((g, args)) = self.args_of(t) else { return t.clone() };
                let args = args.iter().zip(&**all).map(|(t, o)| self.with_given(t, o, given)).collect();
                self.instance(*g, args, Pos { line: 1, col: 1, file: 0 }).unwrap_or(t.clone())
            }
        }
    }
}

// the value of a block that has no names of its own
fn only_tail(b: &Block) -> Option<&Expr> {
    b.tail.as_deref().filter(|_| b.stmts.is_empty())
}

impl FnCx<'_, '_> {
    // A new variable without a type comes now: its number, for `opened`, and the type that it is
    // known to get.
    pub(super) fn open_number(&mut self) -> (u32, Option<Ty>) {
        let later = &mut *self.later;
        let k = later.count;
        later.count += 1;
        let known = later.seen.get(k as usize).filter(|_| !later.given.is_empty()).and_then(|(ty, open)| {
            // (what comes from other variables has its type without this)
            open.any(&mut |n| n.0 == k && later.given.contains_key(&n)).then(|| self.types.with_given(ty, open, &later.given))
        });
        (k, known)
    }

    // The variable has the type `ty`, which is that of all `values`: what is open in it?
    pub(super) fn opened(&mut self, k: u32, values: &[&Expr], ty: &Ty) -> Open {
        let mut open = self.open_in(values, &[]);
        self.name_numbers(k, &mut 0, ty, &mut open);
        let own = open.any(&mut |n| n.0 == k);
        let seen = &mut self.later.seen;
        if seen.len() <= k as usize {
            seen.resize(k as usize + 1, (Ty::Unit, Open::Firm));
        }
        seen[k as usize] = if own { (ty.clone(), open.clone()) } else { (Ty::Unit, Open::Firm) };
        open
    }

    // the numbers that come only from literals get names
    fn name_numbers(&self, k: u32, n: &mut u32, ty: &Ty, open: &mut Open) {
        match (ty, &mut *open) {
            (_, Open::Firm | Open::Number(_)) => {}
            (Ty::Ptr(t) | Ty::Slice(t) | Ty::List(t) | Ty::Array(t, _), _) => self.name_numbers(k, n, t, open),
            (t, Open::Free) if is_number(t) => {
                let number = (k, *n);
                *n += 1;
                // (a character is a `u8`)
                let is_open = matches!(t, Ty::I64 | Ty::F64) || self.later.given.contains_key(&number);
                *open = if is_open { Open::Number(number) } else { Open::Firm };
            }
            (t, _) => {
                let Some((_, args)) = self.types.args_of(t) else { return *open = Open::Firm };
                let mut all = match &*open {
                    Open::Args(all) => all.to_vec(),
                    _ => vec![Open::Free; args.len()],
                };
                args.iter().zip(&mut all).for_each(|(t, o)| self.name_numbers(k, n, t, o));
                *open = Open::Args(all.into());
            }
        }
    }

    // an error in the first value of variable `k`, whose type is `known` from a later use
    pub(super) fn first_value_error(&self, mut e: CompileError, k: u32, known: &Option<Ty>) -> CompileError {
        if known.is_some() {
            let mut own = Vec::new();
            self.later.seen[k as usize].1.any(&mut |n| {
                own.extend(self.later.given.get(&n).map(|g| (n, self.show(&g.0))));
                false
            });
            // the one that the error is about
            if let Some((n, _)) = own.iter().find(|n| e.msg.ends_with(&n.1)).or(own.first()) {
                e.msg += &self.later.reason(*n, e.pos, self.types, self.prog);
            }
        }
        e
    }

    // What is open in the type of `e`? (A number that has got its type in an earlier round counts
    // as well: see `need`.)
    fn open_with(&self, e: &Expr, names: &[Name]) -> Open {
        match &e.kind {
            ExprKind::Var(n) if names.iter().any(|x| x.name == *n) => names.iter().rfind(|x| x.name == *n).unwrap().open.clone(),
            ExprKind::Var(n) if !self.is_untyped(n) => self.lookup(n).map_or(Open::Firm, |l| l.open.clone()),
            ExprKind::AddrOf(x) | ExprKind::Index(x, _) | ExprKind::SliceOf(x, ..) => self.open_with(x, names).part(),
            ExprKind::Field(x, f) => match self.open_with(x, names).part() {
                Open::Firm => Open::Firm,
                open => self.open_field(x, f, open, names).unwrap_or_default(),
            },
            // the value of `Some` or `Ok`
            ExprKind::Try(x) => match self.open_with(x, names) {
                Open::Args(all) => all[0].clone().part(),
                _ => Open::Firm,
            },
            ExprKind::Match(on, arms) if !self.flexible(e) => {
                let (ty, open) = match self.open_with(on, names).part() {
                    Open::Firm => (Ty::Unit, Open::Firm),
                    open => (self.type_with(on, names).unwrap_or(Ty::Unit), open),
                };
                arms.iter().fold(Open::Free, |o, arm| {
                    if let Open::Firm = o {
                        return o;
                    }
                    let mut names = names.to_vec();
                    self.open_names(&arm.pat, &ty, &open, &mut names);
                    o.and(&self.open_with(&arm.body, &names))
                })
            }
            // leaves, so it has no value
            ExprKind::Block(b) if b.tail.is_none() && matches!(b.stmts.last(), Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_))) => Open::Free,
            ExprKind::Unary(_, x) | ExprKind::ArrayRepeat(x, _) => self.open_with(x, names),
            ExprKind::ArrayLit(xs) => self.open_in(&xs.iter().collect::<Vec<_>>(), names),
            ExprKind::Binary(op, l, r) => match op {
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or => Open::Firm,
                _ => self.open_in(&[l, r], names),
            },
            ExprKind::Block(b) if only_tail(b).is_some() => self.open_with(only_tail(b).unwrap(), names),
            ExprKind::If { then, els: Some(els), .. } if only_tail(then).is_some() => self.open_in(&[only_tail(then).unwrap(), els], names),
            ExprKind::Chain(x, Some(els)) => self.open_in(&[x, els], names),
            ExprKind::Call { name, args, .. } if self.is_builtin(name) => match (name.as_str(), args.as_slice()) {
                ("sqrt" | "abs" | "floor", [x]) => self.open_with(x, names),
                ("min" | "max", [x, y]) => self.open_in(&[x, y], names),
                _ if self.flexible(e) => Open::Free,
                _ => Open::Firm,
            },
            ExprKind::StructLit { name, fields, .. } => match self.types.struct_named(name, None) {
                Some(Which::Open(g, _)) => self.open_args(g, 0, fields, names),
                _ => Open::Firm,
            },
            ExprKind::Variant(x) => match self.types.variant(&x.ty, &x.name, None, e.pos) {
                Ok(Which::Open(g, k)) => self.open_args(g, k, &x.fields, names),
                _ => Open::Firm,
            },
            _ if self.flexible(e) => Open::Free,
            _ => Open::Firm,
        }
    }

    // of several that have one type
    fn open_in(&self, xs: &[&Expr], names: &[Name]) -> Open {
        xs.iter().fold(Open::Free, |o, x| if let Open::Firm = o { o } else { o.and(&self.open_with(x, names)) })
    }

    // of `Struct { .. }` or `Enum::Variant(..)`, number k of `g`
    fn open_args(&self, g: usize, k: usize, given: &[(String, Expr)], names: &[Name]) -> Open {
        let def = &self.types.generics[g];
        let mut out = vec![Open::Free; def.params().len()];
        for (name, e) in given {
            if let Some((_, t)) = def.fields_of(k).iter().find(|f| f.0 == *name) {
                self.open_with(e, names).learn(t, def.params(), &mut out);
            }
        }
        Open::Args(out.into())
    }

    // `x.f`, where `open` is what is open in `x`
    fn open_field(&self, x: &Expr, f: &str, open: Open, names: &[Name]) -> Option<Open> {
        let ty = match self.type_with(x, names)? {
            Ty::Ptr(t) => *t,
            t => t,
        };
        match (&ty, &open) {
            (Ty::Slice(_) | Ty::List(_), _) => (f == "ptr").then_some(open),
            (Ty::Struct(_), Open::Args(all)) => {
                let def = &self.types.generics[self.types.args_of(&ty)?.0];
                let (_, t) = def.fields_of(0).iter().find(|x| x.0 == *f)?;
                Some(open_part(t, def.params(), all))
            }
            _ => None,
        }
    }

    // `type_of`, with names that are not in the scopes yet
    fn type_with(&self, e: &Expr, names: &[Name]) -> Option<Ty> {
        match &e.kind {
            _ if names.is_empty() => self.type_of(e),
            ExprKind::Var(n) => match names.iter().rfind(|x| x.name == *n) {
                Some(x) => Some(x.ty.clone()),
                None => self.type_of(e),
            },
            _ => None,
        }
    }

    // The names in the pattern `p` for a value of the type `ty`, and what is open in their types.
    pub(super) fn open_names(&self, p: &Pattern, ty: &Ty, open: &Open, out: &mut Vec<Name>) {
        let ty = match ty {
            Ty::Ptr(t) if matches!(p, Pattern::Variant(_)) => &**t,
            t => t,
        };
        let known = match (p, open) {
            (Pattern::Variant(v), Open::Args(all)) => match self.types.variant(&v.ty, &v.name, Some(ty), Pos { line: 1, col: 1, file: 0 }) {
                Ok(Which::Known(i, k)) => self.types.args_of(ty).map(|of| (v, all, &self.types.generics[of.0], k, &self.types.info(i).variants[k])),
                _ => None,
            },
            _ => None,
        };
        match (p, known) {
            (Pattern::Name(n, _), _) => out.push(Name { name: n.clone(), ty: ty.clone(), open: open.clone() }),
            (_, Some((v, all, def, k, info))) => {
                for (name, p, _) in &v.fields {
                    let declared = def.fields_of(k).iter().find(|f| f.0 == *name);
                    if let (Some((_, t)), Some(f)) = (declared, info.fields.iter().find(|f| f.name == *name)) {
                        self.open_names(p, &f.ty, &open_part(t, def.params(), all), out);
                    }
                }
            }
            (Pattern::Or(ps), _) => {
                // a name has a value in each of them: it is open only if that is the same number
                let mut all: Vec<Name> = Vec::new();
                for (p, _) in ps {
                    let mut own = Vec::new();
                    self.open_names(p, ty, open, &mut own);
                    for n in own {
                        match all.iter_mut().find(|x| x.name == n.name) {
                            Some(x) if x.open != n.open => x.open = Open::Firm,
                            Some(_) => {}
                            None => all.push(n),
                        }
                    }
                }
                out.extend(all);
            }
            // (they hide other names)
            _ => p.names(&mut |n, _| out.push(Name { name: n.into(), ty: Ty::Unit, open: Open::Firm })),
        }
    }

    // the same for the variables that were made for `p`, which was compared with `on`
    pub(super) fn open_locals(&self, p: &Pattern, on: &(Ty, Open), locals: &mut HashMap<String, Local>) {
        if let Open::Firm = on.1 {
            return;
        }
        let mut names = Vec::new();
        self.open_names(p, &on.0, &on.1, &mut names);
        for n in names {
            if let Some(l) = locals.get_mut(&n.name) {
                l.open = n.open;
            }
        }
    }

    // what is open in the value `e` that patterns are compared with, which is at `place`
    pub(super) fn open_value(&self, e: &Expr, place: &Place) -> (Ty, Open) {
        match self.open(e).part() {
            Open::Firm => (Ty::Unit, Open::Firm),
            open => (place.ty().clone(), open),
        }
    }

    fn open(&self, e: &Expr) -> Open {
        self.open_with(e, &[])
    }

    // may the type of `e` still change with how its numbers are used?
    pub(super) fn is_open(&self, e: &Expr) -> bool {
        self.open(e).any(&mut |k| !self.later.given.contains_key(&k))
    }

    // `e` has the type `have`, and `want` is needed at `at`: is that because of open numbers in
    // `e`? Then it is noted. Not if a number got its type already: then this is an error.
    fn need(&mut self, e: &Expr, have: &Ty, want: &Ty, at: Pos) -> bool {
        let mut list = Vec::new();
        if !self.types.numbers_differ(have, want) || !self.types.differences(have, want, &self.open(e), &mut list) {
            return false;
        }
        for (i, (k, ty)) in list.iter().enumerate() {
            if self.later.given.contains_key(k) {
                self.later.clash = Some((at, *k));
                return false;
            }
            if self.later.found.get(k).is_some_and(|f| f.0 != *ty) || list[..i].iter().any(|x| x.0 == *k && x.1 != *ty) {
                return false;
            }
        }
        for (k, ty) in list {
            self.later.found.entry(k).or_insert((ty, at));
        }
        true
    }

    // a value for code that is only there to be checked, and then dropped
    fn stand_in(&mut self, ty: &Ty) -> V {
        let mut vals = Vec::new();
        self.zeros(ty, &mut vals);
        V { ty: ty.clone(), vals }
    }

    // `v` is the value of `e`, and `want` is needed
    pub(super) fn needed(&mut self, e: &Expr, v: V, want: &Ty) -> V {
        if self.need(e, &v.ty, want, e.pos) { self.stand_in(want) } else { v }
    }

    // `v` must have the type `want` that `first` has
    pub(super) fn like(&mut self, first: &Expr, want: &Ty, v: V, at: Pos) -> V {
        if v.ty != *want && self.need(first, want, &v.ty, at) { self.stand_in(want) } else { v }
    }

    // The value of `e`, which must have the type `want` that `first` has. If it has another one,
    // that may tell what `first` is.
    pub(super) fn expr_like(&mut self, e: &Expr, want: &Ty, first: &Expr) -> R<V> {
        let scopes = self.scopes.len();
        match self.expr(e, Some(want)) {
            Ok(v) if v.ty == *want || self.term => Ok(v),
            Ok(v) => Ok(self.like(first, want, v, e.pos)),
            Err(x) => {
                // `n = if c { 1 } else { x }`: `want` was already wrong inside of `e`
                self.scopes.truncate(scopes);
                if let Some(t) = self.type_of(e) {
                    self.need(first, want, &t, e.pos);
                }
                Err(x)
            }
        }
    }
}
