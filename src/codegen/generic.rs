// Structs and enums with types as parameters: `Option<T>` and `Result<T, E>`, which every
// program has, and those that a program defines (`struct Pair<A, B> { a: A, b: B }`,
// `enum List<T> { End, Item(T, *List<T>) }`).
//
// For every list of types that is used there is one struct or enum, laid out like any other:
// nothing about the parameters is left in the machine code. It is made when it is first named,
// or when the values in it tell the types. Functions with types as parameters work the same.
use super::*;

pub(super) struct Generic {
    def: Def,
    ours: bool, // the `Option` or `Result` that every program has
}

enum Def {
    Enum(EnumDef, EnumTag), // the tag: what is the same for all types
    Struct(StructDef),
}

// what a struct or an enum is made of: which one with parameters, and the types for them
pub(super) type Of = Option<(usize, Vec<Ty>)>;

// the parameters and the types that they stand for (None: not known yet)
pub(super) type Args = [(String, Option<Ty>)];

pub(super) fn args(params: &[String], of: &Of) -> Vec<(String, Option<Ty>)> {
    let types = of.iter().flat_map(|of| &of.1);
    params.iter().cloned().zip(types.cloned().map(Some)).collect()
}

// the parameters, when nothing is known of them
fn unknown(params: &[String]) -> Vec<(String, Option<Ty>)> {
    params.iter().map(|p| (p.clone(), None)).collect()
}

// Types inside types deeper than this are taken for ones without end:
// `enum E<T> { End, Next(*E<*T>, T) }`
const DEEPEST: u32 = 16;

impl Generic {
    fn name(&self) -> &str {
        match &self.def {
            Def::Enum(d, _) => &d.name,
            Def::Struct(d) => &d.name,
        }
    }

    pub(super) fn params(&self) -> &[String] {
        match &self.def {
            Def::Enum(d, _) => &d.params,
            Def::Struct(d) => &d.params,
        }
    }

    // of all variants
    fn fields(&self) -> impl Iterator<Item = &(String, TypeAst)> {
        let (variants, fields) = match &self.def {
            Def::Enum(d, _) => (&d.variants[..], &[][..]),
            Def::Struct(d) => (&[][..], &d.fields[..]),
        };
        variants.iter().flat_map(|v| &v.fields).chain(fields)
    }

    // the fields of variant k, or of the struct
    pub(super) fn fields_of(&self, k: usize) -> &[(String, TypeAst)] {
        match &self.def {
            Def::Enum(d, _) => &d.variants[k].fields,
            Def::Struct(d) => &d.fields,
        }
    }

    pub fn is_struct(&self) -> bool {
        matches!(self.def, Def::Struct(_))
    }

    // of an enum
    pub fn tag(&self) -> Option<&EnumTag> {
        match &self.def {
            Def::Enum(_, tag) => Some(tag),
            Def::Struct(_) => None,
        }
    }

    // as it is written: `Result<T, E>`
    pub fn written(&self) -> String {
        format!("{}<{}>", self.name(), self.params().join(", "))
    }
}

// `enum Option<T> { None, Some(T) }`, `enum Result<T, E> { Ok(T), Err(E) }`
fn ours() -> [EnumDef; 2] {
    let pos = Pos { line: 1, col: 1, file: 0 };
    let variant = |name: &str, of: Option<&str>| {
        let fields = of.map(|t| ("0".into(), TypeAst::Named(t.into(), pos))).into_iter().collect();
        VariantDef { name: name.into(), fields, value: None, pos }
    };
    let def = |name: &str, params: &[&str], variants| {
        let params = params.iter().map(|p| p.to_string()).collect();
        EnumDef { name: name.into(), params, tag: None, variants, pos }
    };
    [
        def("Option", &["T"], vec![variant("None", None), variant("Some", Some("T"))]),
        def("Result", &["T", "E"], vec![variant("Ok", Some("T")), variant("Err", Some("E"))]),
    ]
}

// does `t` have the parameter `p` behind a pointer, or as an element?
fn has_inside(t: &TypeAst, p: &str) -> bool {
    let is = |t: &TypeAst| matches!(t, TypeAst::Named(n, _) if n == p) || has_inside(t, p);
    match t {
        TypeAst::Ptr(t) | TypeAst::Array(t, _) | TypeAst::Slice(t) | TypeAst::List(t) => is(t),
        TypeAst::Fn(ps, r) => ps.iter().chain(r.as_deref()).any(is),
        TypeAst::Of(x) => x.1.iter().any(|t| has_inside(t, p)),
        TypeAst::Named(..) | TypeAst::Never | TypeAst::Unit => false,
    }
}

impl Types {
    pub(super) fn add_generics(&mut self, enums: &[&EnumDef], structs: &[&StructDef]) -> R<()> {
        for &d in enums {
            let tag = EnumTag::of(d, self)?;
            self.generics.push(Generic { def: Def::Enum(d.clone(), tag), ours: false });
        }
        self.generics.extend(structs.iter().map(|&d| Generic { def: Def::Struct(d.clone()), ours: false }));
        // a program may have a type of its own with this name
        for def in ours() {
            let n = &def.name;
            if !(self.by_name.contains_key(n) || self.enum_names.contains_key(n) || self.generic_names.contains_key(n) || self.aliases.contains_key(n)) {
                self.generic_names.insert(n.clone(), self.generics.len());
                let tag = EnumTag::of(&def, self)?;
                self.generics.push(Generic { def: Def::Enum(def, tag), ours: true });
            }
        }
        // what is wrong with one is reported even if it is never used
        for g in &self.generics {
            let mut used = HashSet::new();
            for (_, t) in g.fields() {
                self.check_names(t, g.params(), &mut used)?;
            }
            if let Some(p) = g.params().iter().find(|p| !used.contains(*p)) {
                let (what, pos) = match &g.def {
                    Def::Enum(d, _) => ("variant", d.pos),
                    Def::Struct(d) => ("field", d.pos),
                };
                return err(pos, format!("no {what} of `{}` uses `{p}`", g.written()));
            }
        }
        Ok(())
    }

    pub(super) fn check_names(&self, t: &TypeAst, params: &[String], used: &mut HashSet<String>) -> R<()> {
        match t {
            TypeAst::Named(n, _) if params.contains(n) => {
                used.insert(n.clone());
                Ok(())
            }
            TypeAst::Ptr(t) if matches!(&**t, TypeAst::Named(n, _) if n == "void") => Ok(()),
            TypeAst::Named(..) => self.resolve_any(t, &[]).map(|_| ()),
            TypeAst::Never | TypeAst::Unit => Ok(()),
            TypeAst::Ptr(t) | TypeAst::Array(t, _) | TypeAst::Slice(t) | TypeAst::List(t) => self.check_names(t, params, used),
            TypeAst::Fn(ps, r) => ps.iter().chain(r.as_deref()).try_for_each(|t| self.check_names(t, params, used)),
            TypeAst::Of(x) => {
                let (n, args, pos) = &**x;
                match self.generic_names.get(n) {
                    Some(&g) => self.check_count(g, args.len(), *pos)?,
                    None => return err(*pos, format!("`{n}` is not a type with types as parameters")),
                }
                args.iter().try_for_each(|t| self.check_names(t, params, used))
            }
        }
    }

    fn check_count(&self, g: usize, given: usize, pos: Pos) -> R<()> {
        let g = &self.generics[g];
        if given != g.params().len() {
            return err(pos, format!("`{}` takes {} type(s), {given} given", g.written(), g.params().len()));
        }
        Ok(())
    }

    // is it an `Option` or `Result` that every program has? Which, and the types in it
    pub(super) fn ours(&self, t: &Ty) -> Option<(&str, &'static [Ty])> {
        let Ty::Enum(i, None) = t else { return None };
        let (g, args) = self.tag(*i).of.as_ref()?;
        let g = &self.generics[*g];
        g.ours.then_some((g.name(), args))
    }

    // `Option<T>`, which `v.pop()` gives
    pub(super) fn option_of(&self, t: Ty, pos: Pos) -> R<Ty> {
        match self.generic_names.get("Option") {
            Some(&g) if self.generics[g].ours => self.instance(g, vec![t], pos),
            _ => err(pos, "`pop` gives the `Option<T>` that every program has, but this one defines an `Option` of its own: rename that"),
        }
    }

    pub(super) fn add_enum(&self, t: EnumTag) -> usize {
        let mut all = self.enums.borrow_mut();
        all.push(Box::leak(Box::new(t)));
        all.len() - 1
    }

    pub(super) fn enum_def<'d>(&'d self, i: usize, defs: &Defs<'d>) -> &'d EnumDef {
        match &self.tag(i).of {
            Some((g, _)) => match &self.generics[*g].def {
                Def::Enum(d, _) => d,
                Def::Struct(_) => unreachable!("an enum"),
            },
            None => defs.enums[i],
        }
    }

    pub(super) fn struct_def<'d>(&'d self, i: usize, defs: &Defs<'d>) -> &'d StructDef {
        match &self.struct_tag(i).of {
            Some((g, _)) => match &self.generics[*g].def {
                Def::Struct(d) => d,
                Def::Enum(..) => unreachable!("a struct"),
            },
            None => defs.structs[i],
        }
    }

    // the struct or enum with these types for its parameters
    pub(super) fn instance(&self, g: usize, args: Vec<Ty>, pos: Pos) -> R<Ty> {
        self.check_count(g, args.len(), pos)?;
        let of = Some((g, args));
        let g = &self.generics[g];
        let found = match g.def {
            Def::Enum(..) => self.enums.borrow().iter().position(|t| t.of == of).map(|i| self.enum_ty(i)),
            Def::Struct(_) => self.structs.borrow().iter().position(|t| t.of == of).map(Ty::Struct),
        };
        let ty = match found {
            Some(t) => t,
            None => {
                let args = &of.as_ref().unwrap().1;
                if args.iter().any(|t| self.depth(t) > DEEPEST) {
                    return err(pos, format!("`{}` leads to types inside types without end", g.written()));
                }
                // `()` has no address, so it can only be a value itself
                for (p, _) in g.params().iter().zip(args).filter(|x| *x.1 == Ty::Unit) {
                    if g.fields().any(|f| has_inside(&f.1, p)) {
                        return err(pos, format!("`{p}` in `{}` cannot be `()`", g.written()));
                    }
                }
                let name = self.name_with(g.name(), args);
                let t = match &g.def {
                    Def::Enum(_, tag) => self.enum_ty(self.add_enum(EnumTag { name, ty: tag.ty.clone(), variants: tag.variants.clone(), plain: false, of, info: OnceCell::new() })),
                    Def::Struct(_) => Ty::Struct(self.add_struct(StructTag { name, opaque: false, of, info: OnceCell::new() })),
                };
                self.pending.borrow_mut().push(t.clone());
                t
            }
        };
        // One that is found inside another waits until that is done: it may hold it.
        if self.laid_out && self.active.borrow().is_empty() {
            self.lay_out_pending(&Defs { structs: &[], enums: &[] })?;
        }
        Ok(ty)
    }

    // `Pair<i32, f64>`
    fn name_with(&self, name: &str, args: &[Ty]) -> String {
        let args: Vec<String> = args.iter().map(|t| self.show(t)).collect();
        format!("{name}<{}>", args.join(", "))
    }

    pub(super) fn lay_out_pending(&self, defs: &Defs) -> R<()> {
        loop {
            let next = self.pending.borrow_mut().pop();
            let Some(t) = next else { return Ok(()) };
            if let Err(e) = self.lay_out(&t, defs) {
                self.pending.borrow_mut().push(t); // reported to whoever needs it next, too
                return Err(e);
            }
        }
    }

    fn depth(&self, t: &Ty) -> u32 {
        let deepest = |ts: &[Ty]| ts.iter().map(|t| self.depth(t)).max().unwrap_or(0);
        1 + match t {
            Ty::Ptr(t) | Ty::Array(t, _) | Ty::Slice(t) | Ty::List(t) => self.depth(t),
            Ty::FnPtr(ps, r) => deepest(ps).max(self.depth(r)),
            Ty::Enum(i, _) => self.tag(*i).of.as_ref().map_or(0, |of| deepest(&of.1)),
            Ty::Struct(i) => self.struct_tag(*i).of.as_ref().map_or(0, |of| deepest(&of.1)),
            _ => 0,
        }
    }

    // `t` is the type of a value in a definition and `got` the one that was given for it:
    // what do the parameters in `t` stand for?
    fn learn(&self, t: &TypeAst, got: &Ty, args: &mut Args) {
        match (t, got) {
            (TypeAst::Named(..), Ty::Void | Ty::Never) => {} // no types for a value
            (TypeAst::Named(n, _), _) => {
                if let Some(a) = args.iter_mut().find(|a| a.0 == *n) {
                    a.1.get_or_insert_with(|| got.clone());
                }
            }
            (TypeAst::Ptr(t), Ty::Ptr(g)) | (TypeAst::Slice(t), Ty::Slice(g)) | (TypeAst::List(t), Ty::List(g)) | (TypeAst::Array(t, _), Ty::Array(g, _)) => {
                self.learn(t, g, args)
            }
            (TypeAst::Fn(ps, r), Ty::FnPtr(gs, g)) => {
                ps.iter().zip(gs).for_each(|(t, g)| self.learn(t, g, args));
                r.iter().for_each(|t| self.learn(t, g, args));
            }
            (TypeAst::Of(x), Ty::Enum(..) | Ty::Struct(_)) => {
                let (n, ts, _) = &**x;
                let of = match got {
                    Ty::Enum(i, _) => &self.tag(*i).of,
                    Ty::Struct(i) => &self.struct_tag(*i).of,
                    _ => unreachable!("see above"),
                };
                if let Some((g, gs)) = of {
                    if self.generics[*g].name() == n {
                        ts.iter().zip(gs).for_each(|(t, g)| self.learn(t, g, args));
                    }
                }
            }
            _ => {}
        }
    }

    // The type of `Struct { .. }` or `Enum::Variant(..)` (number k) where nothing else tells the
    // parameters: from the types of its values, if `type_of` knows them.
    pub(super) fn infer(&self, g: usize, k: usize, given: &[(String, Expr)], type_of: impl Fn(&Expr) -> Option<Ty>, pos: Pos) -> Option<Ty> {
        let def = &self.generics[g];
        let mut args = unknown(def.params());
        for (name, e) in given {
            let (_, t) = def.fields_of(k).iter().find(|f| f.0 == *name)?;
            self.learn_from(t, e, &type_of, &mut args);
        }
        self.instance(g, args.into_iter().map(|a| a.1).collect::<Option<_>>()?, pos).ok()
    }

    // `e` is the value for a field of the type `t`
    fn learn_from(&self, t: &TypeAst, e: &Expr, type_of: impl Fn(&Expr) -> Option<Ty>, args: &mut Args) {
        if self.resolve_in(t, args).is_err() {
            // by itself a string literal is a `*u8`, but for a `[T]` it can only be a `[u8]`
            let text = matches!(t, TypeAst::Slice(_)) && gives_text(e);
            if let Some(got) = if text { Some(Ty::Slice(Box::new(Ty::U8))) } else { type_of(e) } {
                self.learn(t, &got, args);
            }
        }
    }
}

// Is `e` a string literal, or one of its results?
fn gives_text(e: &Expr) -> bool {
    let tail = |b: &Block| b.tail.as_deref().is_some_and(gives_text);
    match &e.kind {
        ExprKind::Str(_) => true,
        ExprKind::Block(b) => tail(b),
        ExprKind::If { then, els, .. } => tail(then) || els.as_deref().is_some_and(gives_text),
        ExprKind::Match(_, arms) => arms.iter().any(|a| gives_text(&a.body)),
        _ => false,
    }
}

// a type as it is written, for messages
fn written(t: &TypeAst) -> String {
    let list = |ts: &[TypeAst]| ts.iter().map(written).collect::<Vec<_>>().join(", ");
    match t {
        TypeAst::Named(n, _) => n.clone(),
        TypeAst::Of(x) => format!("{}<{}>", x.0, list(&x.1)),
        TypeAst::Ptr(t) => format!("*{}", written(t)),
        TypeAst::Fn(ps, None) => format!("fn({})", list(ps)),
        TypeAst::Fn(ps, Some(r)) => format!("fn({}) -> {}", list(ps), written(r)),
        TypeAst::Array(t, _) => format!("[{}; _]", written(t)),
        TypeAst::List(t) => format!("Vec<{}>", written(t)),
        TypeAst::Slice(t) => format!("[{}]", written(t)),
        TypeAst::Never => "!".into(),
        TypeAst::Unit => "()".into(),
    }
}

impl<'a> FnCx<'a, '_> {
    // ---- functions

    // What the types stand for in a call of `f`, as far as that can be told without emitting
    // code: they are written, or known from the arguments, or from the type that is wanted.
    fn types_of_call(&self, f: &FnDef, type_args: &[TypeAst], args: &[Expr], exp: Option<&Ty>, pos: Pos) -> R<Vec<(String, Option<Ty>)>> {
        let mut known = unknown(&f.types);
        if !type_args.is_empty() {
            if type_args.len() != known.len() {
                return err(pos, format!("`{}<{}>` takes {} type(s), {} given", f.name, f.types.join(", "), known.len(), type_args.len()));
            }
            for (k, t) in known.iter_mut().zip(type_args) {
                k.1 = Some(self.resolve(t)?);
            }
            return Ok(known);
        }
        // a variable whose number has no type yet comes last: it takes the type that the others tell
        let (open, firm): (Vec<_>, Vec<_>) = f.params.iter().zip(args).filter(|x| !self.flexible(x.1)).partition(|x| self.is_open(x.1));
        for (p, a) in firm {
            self.types.learn_from(&p.ty, a, |e| self.type_of(e), &mut known);
        }
        let mut by_result = known.clone();
        if let (Some(ret), Some(want)) = (&f.ret, exp) {
            self.types.learn(ret, want, &mut by_result);
        }
        for (p, a) in open {
            self.types.learn_from(&p.ty, a, |e| self.type_of(e), &mut known);
        }
        for (k, r) in known.iter_mut().zip(by_result) {
            if let (Some(want), true) = (&r.1, k.1.as_ref().zip(r.1.as_ref()).is_none_or(|(have, want)| self.types.numbers_differ(have, want))) {
                k.1 = Some(want.clone());
            }
        }
        Ok(known)
    }

    // What nothing else tells is what a number without a type is by itself: `or(None, 1)`.
    fn learn_literals<'e>(&self, list: impl Iterator<Item = (&'e TypeAst, &'e Expr)>, args: &mut Args) {
        fn own(e: &Expr) -> Option<Ty> {
            match &e.kind {
                ExprKind::Int(_, None, digits) => Some(own_type(*digits)),
                ExprKind::Float(_, None) => Some(Ty::F64),
                ExprKind::Unary(_, x) | ExprKind::Binary(_, x, _) => own(x),
                _ => None,
            }
        }
        for (t, e) in list.filter(|x| self.flexible(x.1)) {
            self.types.learn_from(t, e, own, args);
        }
    }

    // for `type_of`
    pub(super) fn type_of_call(&self, f: &FnInfo, type_args: &[TypeAst], args: &[Expr]) -> Option<Ty> {
        let f = &self.prog.fns[f.idx];
        let known = self.types_of_call(f, type_args, args, None, f.pos).ok()?;
        f.ret.as_ref().map_or(Some(Ty::Unit), |t| self.types.resolve_in(t, &known).ok())
    }

    // The function that a call of `f`, which has types as parameters, means, and the values of
    // the arguments, in written order. None: the code there does not go on.
    pub(super) fn instance_of_fn(&mut self, f: &FnInfo, type_args: &[TypeAst], args: &[Expr], exp: Option<&Ty>, pos: Pos) -> R<Option<(&'static FnInfo, Vec<Arg>)>> {
        let types = self.types;
        let def = &self.prog.fns[f.idx];
        let name = &def.name;
        let text = types.takes_format(def);
        Self::check_count(name, def.params.len(), text, args, pos)?;
        let mut known = self.types_of_call(def, type_args, args, exp, pos)?;
        self.learn_literals(def.params.iter().map(|p| &p.ty).zip(args), &mut known);
        let what = format!("argument of `{name}`");
        let mut values = Vec::new();
        for (k, (p, a)) in def.params.iter().zip(args).enumerate() {
            if text && k + 1 == def.params.len() {
                let Some(v) = self.format_arg(name, &args[k..], pos)? else { return Ok(None) };
                values.push(Arg { v, func: None });
                break;
            }
            let want = types.resolve_in(&p.ty, &known).ok();
            let arg = match self.function_arg(a, Some(&p.ty), &known, want.as_ref())? {
                Some(g) => g,
                None => Arg { v: self.arg(a, want.as_ref())?, func: None },
            };
            let v = &arg.v;
            if self.term {
                return Ok(None);
            }
            let want = match want {
                Some(t) => t,
                None => {
                    types.learn(&p.ty, &v.ty, &mut known);
                    match types.resolve_in(&p.ty, &known) {
                        Ok(t) => t,
                        Err(e) if known.iter().all(|k| k.1.is_some()) => return Err(e),
                        Err(_) => return err(a.pos, format!("{what}: expected `{}`, found `{}`", written(&p.ty), self.show(&v.ty))),
                    }
                }
            };
            self.expect_ty(a.pos, &want, &v.ty, &what)?;
            values.push(arg);
        }
        if let Some((p, _)) = known.iter().find(|k| k.1.is_none()) {
            let holes = vec![".."; def.types.len()].join(", ");
            return err(pos, format!("the type `{p}` in `{name}<{}>` is not known here: write it, `{name}::<{holes}>(..)`", def.types.join(", ")));
        }
        // An ordinary function is made for the functions given to it. An `inline fn` is expanded
        // for them (see `expand_inline`), so for it they make no difference here.
        let given = if f.inline || values.iter().all(|a| a.func.is_none()) { Vec::new() } else { values.iter().map(|a| a.func).collect() };
        Ok(Some((self.make_fn(f, def, known, given, pos)?, values)))
    }

    // The same for `f` that has no types as parameters: `f` itself, unless functions are given to
    // it. `f` may also be a function that was given, for which the call says what it is given.
    pub(super) fn made_for(&mut self, f: &'static FnInfo, args: &[Arg], pos: Pos) -> R<&'static FnInfo> {
        if args.iter().all(|a| a.func.is_none()) {
            return Ok(f);
        }
        let given = args.iter().map(|a| a.func).collect();
        if f.is_unknown() {
            let any = FnInfo { given, params: f.params.clone(), ret: f.ret.clone(), ..FnInfo::no_code(&f.name, usize::MAX) };
            return Ok(Box::leak(Box::new(any)));
        }
        self.make_fn(f, &self.prog.fns[f.idx], f.type_args.clone(), given, pos)
    }

    // `f`, which these arguments are for, has code: no address is there for a function that has
    // to be given by its name
    pub(super) fn all_given(&self, f: &FnInfo, args: &[Expr]) -> R<()> {
        if !f.by_name {
            return Ok(());
        }
        let k = f.missing(self.types, self.module).expect("see `by_name`");
        err(args[k].pos, format!("argument of `{}`: no `extern fn` can be a `{}`, so there is no pointer to one: give the name of a function", self.prog.fns[f.idx].name, self.show(&f.params[k])))
    }

    // `e` is the name of a koto function: that, and which one it is
    pub(super) fn koto_fn<'e>(&self, e: &'e Expr) -> Option<(&'e str, &'static FnInfo)> {
        let ExprKind::Var(name) = &e.kind else { return None };
        let func = match self.lookup(name) {
            Some(l) => l.func,
            None => self.fns.get(name).filter(|f| f.cabi.is_none()),
        };
        Some((name, func?))
    }

    // An argument that is the name of a koto function: which one it is. `t` is the type of the
    // parameter as it is written, and `want` what that is; one of them is known.
    pub(super) fn function_arg(&mut self, a: &Expr, t: Option<&TypeAst>, known: &Args, want: Option<&Ty>) -> R<Option<Arg>> {
        if !matches!((t, want), (Some(TypeAst::Fn(..)), _) | (_, Some(Ty::FnPtr(..)))) {
            return Ok(None);
        }
        let Some((name, mut func)) = self.koto_fn(a) else { return Ok(None) };
        if func.open {
            // `less<T>`: the types come from what it has to take and to give
            let (types, def) = (self.types, &self.prog.fns[func.idx]);
            let (ps, r): (Vec<Option<Ty>>, Option<Ty>) = match (t, want) {
                (_, Some(Ty::FnPtr(ps, r))) => (ps.iter().cloned().map(Some).collect(), Some((**r).clone())),
                (Some(TypeAst::Fn(ps, r)), _) => (ps.iter().map(|p| types.resolve_in(p, known).ok()).collect(), r.as_ref().and_then(|r| types.resolve_in(r, known).ok())),
                _ => unreachable!("see above"),
            };
            let mut args = unknown(&def.types);
            for (p, got) in def.params.iter().map(|p| &p.ty).zip(&ps).chain(def.ret.iter().zip([&r])) {
                if let Some(got) = got {
                    types.learn(p, got, &mut args);
                }
            }
            if let Some((p, _)) = args.iter().find(|x| x.1.is_none()) {
                return err(a.pos, format!("the type `{p}` in `{name}<{}>` is not known here", def.types.join(", ")));
            }
            func = self.make_fn(func, def, args, Vec::new(), a.pos)?;
        }
        let ty = Ty::FnPtr(func.params.clone(), Box::new(func.ret.clone()));
        Ok(Some(Arg { v: V { ty, vals: Vec::new() }, func: Some(func) }))
    }

    // `def` with these types, and with these functions for its parameters (see `FnInfo::given`);
    // made by the first call that needs it
    fn make_fn(&mut self, f: &FnInfo, def: &FnDef, type_args: Vec<(String, Option<Ty>)>, given: Vec<Option<&'static FnInfo>>, pos: Pos) -> R<&'static FnInfo> {
        let types = self.types;
        let same = |m: &FnInfo| m.given.len() == given.len() && (0..given.len()).all(|k| m.given[k].map(std::ptr::from_ref) == given[k].map(std::ptr::from_ref));
        if let Some(m) = self.made.borrow().iter().find(|m| m.idx == f.idx && m.type_args == type_args && same(m)) {
            return Ok(m);
        }
        let list: Vec<Ty> = type_args.iter().flat_map(|a| a.1.clone()).collect();
        if list.iter().any(|t| types.depth(t) > DEEPEST) {
            return err(pos, format!("`{}<{}>` leads to types inside types without end", def.name, def.types.join(", ")));
        }
        let mut info = FnInfo {
            name: String::new(),
            idx: f.idx,
            open: false,
            type_args,
            given,
            by_name: false,
            used: String::new(),
            inline: f.inline,
            has_return: block_has_return(&def.body),
            id: FnInfo::no_id(),
            params: Vec::new(),
            ret: Ty::Unit,
            cabi: None,
            own_sig: None,
        };
        info.name = self.name_of_made(&info, def, &list);
        let at = used_at(&info, self.prog, pos);
        let known = |t: &TypeAst| types.resolve_in(t, &info.type_args).map_err(|e| CompileError { msg: e.msg + &at, ..e });
        let params = types.params(def, &info.type_args).map_err(|e| CompileError { msg: e.msg + &at, ..e })?;
        let ret = def.ret.as_ref().map_or(Ok(Ty::Unit), known)?;
        (info.params, info.ret) = (params, ret);
        if (0..info.given.len()).any(|k| info.given(k).is_some_and(FnInfo::is_unknown)) {
            // in an `inline fn` that is only checked: so is this call, and nothing is made for it
            return Ok(Box::leak(Box::new(info)));
        }
        if !f.inline {
            info.by_name = info.missing(types, self.module).is_some();
            if !info.by_name {
                let sig = info.koto_sig(types, self.module);
                info.id = declare_fn(self.module, &info.name, &sig);
            }
            // the way to the first use, up to a few steps
            let outer = self.inline_stack.iter().rev().map(|&(f, pos)| used_at(f, self.prog, pos)).collect::<String>() + self.used;
            info.used = (at + &outer).split_inclusive('\n').take(5).collect::<String>().trim_end().to_string();
        }
        let info = &*Box::leak(Box::new(info));
        self.made.borrow_mut().push(info);
        Ok(info)
    }

    // `sort<Word, more_often>`: the types, then the functions given. Where others of its
    // parameters take the address of a function, `_` says that none is given there.
    fn name_of_made(&self, info: &FnInfo, def: &FnDef, types: &[Ty]) -> String {
        let mut list: Vec<String> = types.iter().map(|t| self.show(t)).collect();
        for (k, p) in def.params.iter().enumerate().take(info.given.len()) {
            match info.given(k) {
                Some(g) => list.push(g.name.clone()),
                None if matches!(self.types.resolve_in(&p.ty, &info.type_args), Ok(Ty::FnPtr(..))) => list.push("_".into()),
                None => {}
            }
        }
        format!("{}<{}>", def.name, list.join(", "))
    }

    // ---- structs and enums

    pub(super) fn infer_variant(&mut self, g: usize, k: usize, x: &VariantLit, pos: Pos) -> R<Option<(Ty, Vec<V>)>> {
        let types = self.types;
        let Def::Enum(d, _) = &types.generics[g].def else { unreachable!("an enum") };
        let v = &d.variants[k];
        let name = d.variant_name(v);
        if x.fields.len() != v.fields.len() && !x.rest {
            return err(pos, format!("`{name}` has {} value(s), {} given", v.fields.len(), x.fields.len()));
        }
        self.infer_value(g, k, &name, &x.fields, pos)
    }

    pub(super) fn infer_struct(&mut self, g: usize, given: &[(String, Expr)], rest: bool, pos: Pos) -> R<Option<(Ty, Vec<V>)>> {
        let types = self.types;
        let def = &types.generics[g];
        if let Some((f, _)) = def.fields().find(|f| !rest && !given.iter().any(|x| x.0 == f.0)) {
            return err(pos, format!("missing field `{f}` in `{}` (end the literal with `..` to make the other fields zero)", def.written()));
        }
        self.infer_value(g, 0, &def.written(), given, pos)
    }

    // The same as `infer` while the code is emitted: also the values, in written order. A
    // literal without a type takes the one that the other values tell. None: the code there
    // does not go on.
    fn infer_value(&mut self, g: usize, k: usize, name: &str, given: &[(String, Expr)], pos: Pos) -> R<Option<(Ty, Vec<V>)>> {
        let types = self.types;
        let def = &types.generics[g];
        let mut list = Vec::new();
        for (field, e) in given {
            match def.fields_of(k).iter().find(|f| f.0 == *field) {
                Some((_, t)) => list.push((t, e)),
                None => return err(e.pos, format!("`{name}` has no field `{field}`")),
            }
        }
        let mut args = unknown(def.params());
        if list.len() > 1 || list.iter().any(|x| gives_text(x.1)) {
            let (open, firm): (Vec<_>, Vec<_>) = list.iter().filter(|x| !self.flexible(x.1)).partition(|x| self.is_open(x.1));
            for &(t, e) in firm.into_iter().chain(open) {
                types.learn_from(t, e, |e| self.type_of(e), &mut args);
            }
            self.learn_literals(list.iter().copied(), &mut args);
        }
        let mut values = Vec::new();
        for (t, e) in list {
            let want = types.resolve_in(t, &args).ok();
            let got = self.expr(e, want.as_ref())?;
            if self.term {
                return Ok(None);
            }
            if want.is_none() {
                types.learn(t, &got.ty, &mut args);
            }
            values.push(got);
        }
        if let Some((p, _)) = args.iter().find(|a| a.1.is_none()) {
            let g = def.written();
            return err(pos, format!("the type `{p}` in `{g}` is not known here: write it, as in `let x: {g} = ..`"));
        }
        let ty = types.instance(g, args.into_iter().map(|a| a.1.unwrap()).collect(), pos)?;
        Ok(Some((ty, values)))
    }
}
