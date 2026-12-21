// Enums with types as parameters: `Option<T>` and `Result<T, E>`, which every program has, and
// those that a program defines (`enum List<T> { End, Item(T, *List<T>) }`).
//
// For every list of types that is used there is one enum, laid out like any other: nothing
// about the parameters is left in the machine code. It is made when it is first named, or when
// the values of a variant tell the types.
use super::*;

pub(super) struct Generic {
    pub def: EnumDef,
    pub tag: EnumTag, // what is the same for all types
    pub ours: bool,   // the `Option` or `Result` that every program has
}

// the parameters and the types that they stand for (None: not known yet)
pub(super) type Args = [(String, Option<Ty>)];

// Types inside types deeper than this are taken for ones without end:
// `enum E<T> { End, Next(*E<*T>, T) }`
const DEEPEST: u32 = 16;

impl Generic {
    // as it is written: `Result<T, E>`
    pub fn written(&self) -> String {
        format!("{}<{}>", self.def.name, self.def.params.join(", "))
    }
}

impl EnumTag {
    // what the parameters stand for; `d`: its definition
    pub fn args(&self, d: &EnumDef) -> Vec<(String, Option<Ty>)> {
        let types = self.of.iter().flat_map(|of| &of.1);
        d.params.iter().cloned().zip(types.cloned().map(Some)).collect()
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
    pub(super) fn add_generics(&mut self, defs: Vec<&EnumDef>) -> R<()> {
        for d in defs {
            let tag = EnumTag::of(d, self)?;
            self.generics.push(Generic { def: d.clone(), tag, ours: false });
        }
        // a program may have a type of its own with this name
        for def in ours() {
            let n = &def.name;
            if !(self.by_name.contains_key(n) || self.enum_names.contains_key(n) || self.generic_names.contains_key(n) || self.aliases.contains_key(n)) {
                self.generic_names.insert(n.clone(), self.generics.len());
                self.generics.push(Generic { tag: EnumTag::of(&def, self)?, def, ours: true });
            }
        }
        // what is wrong with one is reported even if it is never used
        for g in &self.generics {
            let mut used = HashSet::new();
            for (_, t) in g.def.variants.iter().flat_map(|v| &v.fields) {
                self.check_names(t, &g.def.params, &mut used)?;
            }
            if let Some(p) = g.def.params.iter().find(|p| !used.contains(*p)) {
                return err(g.def.pos, format!("no variant of `{}` uses `{p}`", g.written()));
            }
        }
        Ok(())
    }

    fn check_names(&self, t: &TypeAst, params: &[String], used: &mut HashSet<String>) -> R<()> {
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
                    None => return err(*pos, format!("`{n}` is not an enum with types as parameters")),
                }
                args.iter().try_for_each(|t| self.check_names(t, params, used))
            }
        }
    }

    fn check_count(&self, g: usize, given: usize, pos: Pos) -> R<()> {
        let g = &self.generics[g];
        if given != g.def.params.len() {
            return err(pos, format!("`{}` takes {} type(s), {given} given", g.written(), g.def.params.len()));
        }
        Ok(())
    }

    // is it an `Option` or `Result` that every program has? Which, and the types in it
    pub(super) fn ours(&self, t: &Ty) -> Option<(&str, &'static [Ty])> {
        let Ty::Enum(i, None) = t else { return None };
        let (g, args) = self.tag(*i).of.as_ref()?;
        let g = &self.generics[*g];
        g.ours.then_some((&g.def.name, args))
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
            Some((g, _)) => &self.generics[*g].def,
            None => defs.enums[i],
        }
    }

    // the enum with these types for its parameters
    pub(super) fn instance(&self, g: usize, args: Vec<Ty>, pos: Pos) -> R<Ty> {
        self.check_count(g, args.len(), pos)?;
        let of = Some((g, args));
        let found = self.enums.borrow().iter().position(|t| t.of == of);
        let i = match found {
            Some(i) => i,
            None => {
                let args = &of.as_ref().unwrap().1;
                let g = &self.generics[g];
                if args.iter().any(|t| self.depth(t) > DEEPEST) {
                    return err(pos, format!("`{}` leads to types inside types without end", g.written()));
                }
                // `()` has no address, so it can only be a value itself
                for (p, _) in g.def.params.iter().zip(args).filter(|x| *x.1 == Ty::Unit) {
                    if g.def.variants.iter().flat_map(|v| &v.fields).any(|f| has_inside(&f.1, p)) {
                        return err(pos, format!("`{p}` in `{}` cannot be `()`", g.written()));
                    }
                }
                let names: Vec<String> = args.iter().map(|t| self.show(t)).collect();
                let name = format!("{}<{}>", g.def.name, names.join(", "));
                let i = self.add_enum(EnumTag { name, ty: g.tag.ty.clone(), variants: g.tag.variants.clone(), plain: false, of, info: OnceCell::new() });
                self.pending.borrow_mut().push(i);
                i
            }
        };
        // One that is found inside another waits until that is done: it may hold it.
        if self.laid_out && self.active.borrow().is_empty() {
            self.lay_out_pending(&Defs { structs: &[], enums: &[] })?;
        }
        Ok(self.enum_ty(i))
    }

    pub(super) fn lay_out_pending(&self, defs: &Defs) -> R<()> {
        loop {
            let next = self.pending.borrow_mut().pop();
            let Some(i) = next else { return Ok(()) };
            if let Err(e) = self.lay_out(&self.enum_ty(i), defs) {
                self.pending.borrow_mut().push(i); // reported to whoever needs it next, too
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
            _ => 0,
        }
    }

    // `t` is the type of a value in a definition and `got` the one that was given for it:
    // what do the parameters in `t` stand for?
    fn learn(&self, t: &TypeAst, got: &Ty, args: &mut Args) {
        match (t, got) {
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
            (TypeAst::Of(x), Ty::Enum(i, _)) => {
                let (n, ts, _) = &**x;
                if let Some((g, gs)) = &self.tag(*i).of {
                    if self.generics[*g].def.name == *n {
                        ts.iter().zip(gs).for_each(|(t, g)| self.learn(t, g, args));
                    }
                }
            }
            _ => {}
        }
    }

    // The type of `Enum::Variant(..)` where nothing else tells the parameters: from the types
    // of its values, if `type_of` knows them.
    pub(super) fn infer(&self, g: usize, k: usize, x: &VariantLit, type_of: impl Fn(&Expr) -> Option<Ty>, pos: Pos) -> Option<Ty> {
        let def = &self.generics[g].def;
        let mut args: Vec<_> = def.params.iter().map(|p| (p.clone(), None)).collect();
        for (name, e) in &x.fields {
            let (_, t) = def.variants[k].fields.iter().find(|f| f.0 == *name)?;
            if self.resolve_in(t, &args).is_err() {
                self.learn(t, &type_of(e)?, &mut args);
            }
        }
        self.instance(g, args.into_iter().map(|a| a.1).collect::<Option<_>>()?, pos).ok()
    }
}

impl FnCx<'_, '_> {
    // The same while the code is emitted: also the values, in written order. None: the code
    // there does not go on.
    pub(super) fn infer_value(&mut self, g: usize, k: usize, x: &VariantLit, pos: Pos) -> R<Option<(usize, Vec<V>)>> {
        let types = self.types;
        let def = &types.generics[g].def;
        let v = &def.variants[k];
        let name = def.variant_name(v);
        if x.fields.len() != v.fields.len() && !x.rest {
            return err(pos, format!("`{name}` has {} value(s), {} given", v.fields.len(), x.fields.len()));
        }
        let mut args: Vec<_> = def.params.iter().map(|p| (p.clone(), None)).collect();
        let mut values = Vec::new();
        for (field, e) in &x.fields {
            let Some((_, t)) = v.fields.iter().find(|f| f.0 == *field) else {
                return err(e.pos, format!("`{name}` has no field `{field}`"));
            };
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
            let g = types.generics[g].written();
            return err(pos, format!("the type `{p}` in `{g}` is not known here: write it, as in `let x: {g} = ..`"));
        }
        let Ty::Enum(i, _) = types.instance(g, args.into_iter().map(|a| a.1.unwrap()).collect(), pos)? else { unreachable!("an enum") };
        Ok(Some((i, values)))
    }
}
