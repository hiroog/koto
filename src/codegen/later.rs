// The type of a number that is written without one, from how the variable is used later:
//     let mut n = 0;  for x in s { n += x; }      // `n` is what the elements of `s` are
//
// The function is lowered as if such a number were an `i64` (or an `f64`). Where another type is
// needed, that is noted, and a zero of the needed type stands in for the value, so that the rest of
// the function can tell about its other numbers. Then the function is lowered again, with the
// types that were found. A function where nothing else is needed is lowered once, as it always was.
use super::*;

#[derive(Default)]
pub(super) struct Later {
    seen: Vec<Ty>,             // the type of each such number, in the order in which they come
    given: HashMap<u32, Need>, // what earlier rounds found, by the index in `seen`
    found: HashMap<u32, Need>, // what this round found
    clash: Option<(Pos, u32)>, // the last place that needs another type than the one given
}

struct Need {
    ty: Ty,     // of the variable
    number: Ty, // the number in it
    pos: Pos,   // where it is needed
}

impl Later {
    // Is there something to lower the function again for?
    pub(super) fn again(&mut self) -> bool {
        let more = !self.found.is_empty();
        self.given.extend(self.found.drain());
        self.seen.clear();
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

    fn reason(&self, k: u32, from: Pos, types: &Types, prog: &Program) -> String {
        let need = &self.given[&k];
        format!(" (the number has the type `{}` because of its use {})", types.show(&need.number), prog.place(need.pos, from))
    }
}

// The number that is in `want` where `have` has another one; None if they differ in more than that.
pub(super) fn other_number(have: &Ty, want: &Ty) -> Option<Ty> {
    match (have, want) {
        (h, w) if h != w && (h.is_int() && w.is_int() || h.is_float() && w.is_float()) => Some(w.clone()),
        (Ty::Ptr(h), Ty::Ptr(w)) | (Ty::Slice(h), Ty::Slice(w)) => other_number(h, w),
        (Ty::Array(h, n), Ty::Array(w, m)) if n == m => other_number(h, w),
        _ => None,
    }
}

// `t` with `number` for the number in it; None if it has none whose type is still open
fn with_number(t: &Ty, number: &Ty) -> Option<Ty> {
    match t {
        Ty::I64 | Ty::F64 => Some(number.clone()),
        Ty::Ptr(t) => Some(Ty::Ptr(Box::new(with_number(t, number)?))),
        Ty::Slice(t) => Some(Ty::Slice(Box::new(with_number(t, number)?))),
        Ty::Array(t, n) => Some(Ty::Array(Box::new(with_number(t, number)?), *n)),
        _ => None,
    }
}

// the value of a block that has no names of its own
fn only_tail(b: &Block) -> Option<&Expr> {
    b.tail.as_deref().filter(|_| b.stmts.is_empty())
}

impl FnCx<'_, '_> {
    // `e` is the first value of a new variable without a type. Which number decides its type, if
    // that is open, and the type that it is known to get.
    pub(super) fn open_number(&mut self, e: &Expr) -> (Option<u32>, Option<Ty>) {
        if !self.flexible(e) {
            return (self.number_of(e), None);
        }
        let k = self.later.seen.len() as u32;
        self.later.seen.push(Ty::Never); // until `opened`
        (Some(k), self.later.given.get(&k).map(|n| n.ty.clone()))
    }

    // the variable of `open_number` has the type `ty`
    pub(super) fn opened(&mut self, k: Option<u32>, ty: &Ty) -> Option<u32> {
        let k = k?;
        let seen = &mut self.later.seen[k as usize];
        if *seen == Ty::Never {
            *seen = ty.clone();
        }
        (self.later.given.contains_key(&k) || with_number(ty, &Ty::I64).is_some()).then_some(k)
    }

    // an error in the first value of a variable whose type is `known` from a later use
    pub(super) fn first_value_error(&self, mut e: CompileError, k: Option<u32>, known: &Option<Ty>) -> CompileError {
        if let (Some(k), Some(_)) = (k, known) {
            e.msg += &self.later.reason(k, e.pos, self.types, self.prog);
        }
        e
    }

    // Is the type of `e` that of an open number, and nothing else? (A number that has got its type
    // in an earlier round counts as well: see `need`.)
    pub(super) fn number_of(&self, e: &Expr) -> Option<u32> {
        let all = |xs: &[&Expr]| self.number_of_all(xs);
        match &e.kind {
            ExprKind::Var(n) => self.lookup(n)?.number,
            ExprKind::Unary(_, x) | ExprKind::AddrOf(x) | ExprKind::Index(x, _) | ExprKind::SliceOf(x, ..) | ExprKind::ArrayRepeat(x, _) => self.number_of(x),
            ExprKind::Field(x, f) if f == "ptr" => self.number_of(x), // (a struct is not a number)
            ExprKind::ArrayLit(xs) => all(&xs.iter().collect::<Vec<_>>()),
            ExprKind::Binary(op, l, r) => match op {
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or => None,
                _ => all(&[l, r]),
            },
            ExprKind::Block(b) => self.number_of(only_tail(b)?),
            ExprKind::If { then, els: Some(els), .. } => all(&[only_tail(then)?, els]),
            ExprKind::Call { name, args, .. } if self.is_builtin(name) => match (name.as_str(), args.as_slice()) {
                ("sqrt" | "abs" | "floor", [x]) => self.number_of(x),
                ("min" | "max", [x, y]) => all(&[x, y]),
                _ => None,
            },
            _ => None,
        }
    }

    // The same for several that have one type: none of them may have a type of its own.
    pub(super) fn number_of_all(&self, xs: &[&Expr]) -> Option<u32> {
        let mut first = None;
        for x in xs {
            let k = self.number_of(x);
            if k.is_none() && !self.flexible(x) {
                return None;
            }
            first = first.or(k);
        }
        first
    }

    // may the type of `e` still change with how its number is used?
    pub(super) fn is_open(&self, e: &Expr) -> bool {
        self.number_of(e).is_some_and(|k| !self.later.given.contains_key(&k))
    }

    // `e` has the type `have`, and `want` is needed at `at`: is that because of an open number in
    // `e`? Then it is noted. Not if the number got its type already: then this is an error.
    fn need(&mut self, e: &Expr, have: &Ty, want: &Ty, at: Pos) -> bool {
        let Some(number) = other_number(have, want) else { return false };
        let Some(k) = self.number_of(e) else { return false };
        if self.later.given.contains_key(&k) {
            self.later.clash = Some((at, k));
            return false;
        }
        if let Some(n) = self.later.found.get(&k) {
            return n.number == number;
        }
        let Some(ty) = with_number(&self.later.seen[k as usize], &number) else { return false };
        self.later.found.insert(k, Need { ty, number, pos: at });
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
