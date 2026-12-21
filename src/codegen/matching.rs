// Values of enums, and `match`.
//
// An enum is a tag, followed by the values of one of its variants. In memory each variant is
// laid out as a struct that starts with the tag, and all begin at the same address (a C
// union). In registers it is the tag and a few `slots`, which the variants share: a slot has
// the machine type of the values in it, or it is an integer that holds their bits.
// An enum in which no variant has values is just its tag, one integer.
use super::*;
use std::fmt::Write;

// what is known of an enum before anything is laid out
pub(super) struct EnumTag {
    pub name: String,
    pub ty: Ty, // of the tag
    pub variants: Vec<(String, i64)>,
    pub plain: bool, // no variant has values
}

#[derive(Default)]
pub(super) struct EnumInfo {
    pub variants: Vec<StructInfo>, // field offsets from the start of the enum
    pub slots: Vec<(u32, ir::Type)>,
    pub size: u32,
    pub align: u32,
}

impl EnumTag {
    // The tags count up from 0, or from the last one written. Without a type the tag is a
    // byte if all fit in one, otherwise an i32.
    pub fn of(d: &EnumDef, types: &Types) -> R<EnumTag> {
        let want = d.tag.as_ref().map(|t| types.resolve(t)).transpose()?;
        if let (Some(t), Some(TypeAst::Named(_, pos))) = (&want, &d.tag) {
            if !t.is_int() {
                return err(*pos, format!("the tag of an enum is an integer, found `{}`", types.show(t)));
            }
        }
        if d.variants.is_empty() {
            return err(d.pos, format!("enum `{}` has no variants", d.name));
        }
        let mut variants: Vec<(String, i64)> = Vec::new();
        let mut next = 0i64;
        for v in &d.variants {
            if let Some(e) = &v.value {
                let number = match &e.kind {
                    ExprKind::Unary(UnOp::Neg, x) => matches!(x.kind, ExprKind::Int(..)),
                    k => matches!(k, ExprKind::Int(..)),
                };
                if !number {
                    return err(e.pos, "the number of a variant is an integer literal");
                }
                next = match types.constant(e, want.as_ref().unwrap_or(&Ty::I64))? {
                    Const::Int(x) => x,
                    _ => unreachable!("an integer literal"),
                };
            }
            if variants.iter().any(|x| x.0 == v.name) {
                return err(v.pos, format!("variant `{}` defined twice", v.name));
            }
            if let Some(x) = variants.iter().find(|x| x.1 == next) {
                return err(v.pos, format!("`{}` and `{}` have the same number, {next}", x.0, v.name));
            }
            variants.push((v.name.clone(), next));
            if want.as_ref().is_some_and(|t| wrap(next, t) != next) {
                return err(v.pos, format!("the number of `{}` does not fit in `{}`", v.name, types.show(want.as_ref().unwrap())));
            }
            next = next.wrapping_add(1);
        }
        let all = |lo: i64, hi: i64| variants.iter().all(|v| (lo..=hi).contains(&v.1));
        let ty = match want {
            Some(t) => t,
            None if all(0, 255) => Ty::U8,
            None if all(i32::MIN as i64, i32::MAX as i64) => Ty::I32,
            None => return err(d.pos, format!("the numbers of `{0}` do not fit in an i32: write the type, `enum {0}: i64`", d.name)),
        };
        let plain = d.variants.iter().all(|v| v.fields.is_empty());
        Ok(EnumTag { name: d.name.clone(), ty, variants, plain })
    }
}

// The registers that hold the values of any variant. `leaves`: those of each variant.
// Machine values are aligned to their size, so two that overlap lie one inside the other:
// the larger one is a slot.
fn slots(leaves: &[Vec<(u32, ir::Type)>]) -> Vec<(u32, ir::Type)> {
    let mut all: Vec<(u32, ir::Type)> = leaves.concat();
    all.sort_by_key(|&(off, t)| (off, std::cmp::Reverse(t.bytes())));
    let mut out: Vec<(u32, ir::Type, bool)> = Vec::new(); // the last: do all in it have this type and place?
    for (off, t) in all {
        match out.last_mut() {
            Some((o, slot, same)) if off < *o + slot.bytes() => *same &= off == *o && t == *slot,
            _ => out.push((off, t, true)),
        }
    }
    out.into_iter()
        .flat_map(|(off, t, same)| match (same, t.bytes()) {
            (true, _) => vec![(off, t)],
            (false, 16) => vec![(off, types::I64), (off + 8, types::I64)],
            (false, n) => vec![(off, ir::Type::int(n as u16 * 8).unwrap())],
        })
        .collect()
}

impl Types {
    pub(super) fn enum_ty(&self, i: usize) -> Ty {
        let t = &self.tags[i];
        Ty::Enum(i, if t.plain { Self::scalar_ir(&t.ty) } else { None })
    }

    pub(super) fn lay_out_enum(&self, i: usize, variants: Vec<StructInfo>) -> EnumInfo {
        let (tag, _) = self.size_align(&self.tags[i].ty);
        let leaves: Vec<_> = variants.iter().map(|v| self.variant_leaves(v)).collect();
        let align = variants.iter().map(|v| v.align).max().unwrap().max(tag);
        let size = variants.iter().map(|v| v.size).max().unwrap().next_multiple_of(align);
        EnumInfo { slots: slots(&leaves), variants, size, align }
    }

    pub(super) fn variant_leaves(&self, v: &StructInfo) -> Vec<(u32, ir::Type)> {
        let mut out = Vec::new();
        v.fields.iter().for_each(|f| self.leaves(&f.ty, f.offset, &mut out));
        out
    }

    // `Enum::Variant`: the numbers of both
    pub(super) fn variant(&self, name: &str, variant: &str, pos: Pos) -> R<(usize, usize)> {
        let i = match self.aliases.get(name) {
            Some(TypeAst::Named(n, _)) => return self.variant(n, variant, pos),
            _ => self.enum_names.get(name).copied(),
        };
        let Some(i) = i else { return err(pos, format!("unknown enum `{name}`")) };
        match self.tags[i].variants.iter().position(|v| v.0 == variant) {
            Some(k) => Ok((i, k)),
            None => err(pos, format!("enum `{name}` has no variant `{variant}`")),
        }
    }

    // a variant has to be written in the form in which it was declared
    pub(super) fn check_form(&self, v: &StructInfo, form: Form, pos: Pos) -> R<()> {
        let declared = match v.fields.first() {
            None => Form::Unit,
            Some(f) if f.name.starts_with(|c: char| c.is_ascii_digit()) => Form::Tuple,
            Some(_) => Form::Named,
        };
        let how = match declared {
            _ if declared == form => return Ok(()),
            Form::Unit => "",
            Form::Tuple => "(..)",
            Form::Named => " { .. }",
        };
        err(pos, format!("write `{}{how}`: the variant {}", v.name, if declared == Form::Unit { "has no values" } else { "has values" }))
    }

    // The field numbers of the values given for a variant.
    pub(super) fn variant_fields(&self, v: &StructInfo, form: Form, given: &[(String, Expr)], rest: bool, pos: Pos) -> R<Vec<usize>> {
        self.check_form(v, form, pos)?;
        if form == Form::Tuple && given.len() != v.fields.len() {
            return err(pos, format!("`{}` has {} value(s), {} given", v.name, v.fields.len(), given.len()));
        }
        v.match_fields(given, rest, pos)
    }
}

// one value or range of values, and where to go for it
#[derive(Clone, Copy)]
struct Case {
    lo: i128,
    hi: i128,
    to: ir::Block,
}

impl FnCx<'_, '_> {
    // ---- the values of a variant, in and out of the slots

    // bits as an integer of the same size
    fn to_int(&mut self, x: Value) -> Value {
        let t = self.b.func.dfg.value_type(x);
        if t.is_int() { x } else { self.b.ins().bitcast(ir::Type::int(t.bits() as u16).unwrap(), MemFlagsData::new(), x) }
    }

    fn vector_cast(&mut self, t: ir::Type, x: Value) -> Value {
        self.b.ins().bitcast(t, MemFlagsData::new().with_endianness(ir::Endianness::Little), x)
    }

    // the value of the tag and the slots for a variant with these leaves
    fn pack(&mut self, i: usize, k: usize, leaves: &[(u32, ir::Type)], vals: &[Value]) -> V {
        let types = self.types;
        let tag = self.const_value(&types.tags[i].ty, Const::Int(types.tags[i].variants[k].1));
        let mut out = vec![tag];
        for &(at, slot) in if types.tags[i].plain { &[][..] } else { &types.enums[i].slots[..] } {
            let mut acc: Option<Value> = None;
            for (&(off, t), &x) in leaves.iter().zip(vals) {
                if off >= at + slot.bytes() || off + t.bytes() <= at {
                    continue;
                }
                if t == slot {
                    acc = Some(x);
                    break;
                }
                let part = if t.bytes() == 16 {
                    let x = self.vector_cast(types::I64X2, x);
                    self.b.ins().extractlane(x, ((at - off) / 8) as u8)
                } else {
                    let mut x = self.to_int(x);
                    if t.bytes() < slot.bytes() {
                        x = self.b.ins().uextend(slot, x);
                    }
                    if off > at {
                        x = self.b.ins().ishl_imm_u(x, (off - at) as i64 * 8);
                    }
                    x
                };
                acc = Some(match acc {
                    Some(a) => self.b.ins().bor(a, part),
                    None => part,
                });
            }
            out.push(match acc {
                Some(x) => x,
                None => self.zero(slot), // this variant does not use it
            });
        }
        V { ty: types.enum_ty(i), vals: out }
    }

    // one value of a variant out of the slots
    fn unpack(&mut self, i: usize, slots: &[Value], off: u32, t: ir::Type) -> Value {
        let types = self.types;
        let all = &types.enums[i].slots;
        let k = all.iter().rposition(|s| s.0 <= off).unwrap();
        let ((at, slot), x) = (all[k], slots[k]);
        if slot == t {
            return x;
        }
        if t.bytes() == 16 {
            let v = self.b.ins().scalar_to_vector(types::I64X2, x);
            let v = self.b.ins().insertlane(v, slots[k + 1], 1);
            return self.vector_cast(t, v);
        }
        let mut x = x;
        if off > at {
            x = self.b.ins().ushr_imm_u(x, (off - at) as i64 * 8);
        }
        if t.bytes() < slot.bytes() {
            x = self.b.ins().ireduce(ir::Type::int(t.bits() as u16).unwrap(), x);
        }
        if t.is_int() { x } else { self.b.ins().bitcast(t, MemFlagsData::new(), x) }
    }

    // `Enum::Variant(..)`
    pub(super) fn variant_value(&mut self, x: &VariantLit, pos: Pos) -> R<V> {
        let types = self.types;
        let (i, k) = types.variant(&x.ty, &x.name, pos)?;
        let info = &types.enums[i].variants[k];
        let mut got: Vec<Option<V>> = vec![None; info.fields.len()];
        for (f, (_, e)) in types.variant_fields(info, x.form, &x.fields, x.rest, pos)?.into_iter().zip(&x.fields) {
            let want = &info.fields[f].ty;
            let v = val!(self, e, Some(want));
            self.expect_ty(e.pos, want, &v.ty, &if x.form == Form::Tuple { format!("value of `{}`", info.name) } else { format!("field `{}`", info.fields[f].name) })?;
            got[f] = Some(v);
        }
        let mut vals = Vec::new();
        for (f, g) in info.fields.iter().zip(got) {
            match g {
                Some(v) => vals.extend(v.vals),
                None => self.zeros(&f.ty, &mut vals), // `..`
            }
        }
        Ok(self.pack(i, k, &types.variant_leaves(info), &vals))
    }

    // ---- match

    // The arms are written once each, and each is entered from one place: the values are
    // compared first (see `dispatch`), then the names of the arm get their values.
    pub(super) fn match_expr(&mut self, on: &Expr, arms: &[Arm], exp: Option<&Ty>, pos: Pos) -> R<V> {
        let place = if Self::is_place(on) {
            self.place(on)?
        } else {
            let v = self.expr(on, None)?;
            Some(Place::Val(v))
        };
        if self.term {
            return Ok(V::never());
        }
        let place = place.unwrap();
        let place = match place.ty() {
            Ty::Ptr(t) if matches!(**t, Ty::Enum(..)) => self.follow(place, pos),
            _ => place,
        };
        let ty = place.ty().clone();
        let (x, tag) = match &ty {
            Ty::Enum(i, _) => (self.read_tag(&place), self.types.tags[*i].ty.clone()),
            t if t.is_int() || *t == Ty::Bool => (self.read(&place).vals[0], t.clone()),
            t => return err(on.pos, format!("`match` works on enums, integers and `bool`, found `{}`", self.show(t))),
        };

        let blocks: Vec<ir::Block> = arms.iter().map(|_| self.b.create_block()).collect();
        let (mut cases, mut any): (Vec<Case>, Option<ir::Block>) = (Vec::new(), None);
        for (arm, &to) in arms.iter().zip(&blocks) {
            for (p, at) in &arm.pats {
                if any.is_some() {
                    return err(*at, "never reached: the `_` above takes every value");
                }
                let Some((lo, hi)) = self.pattern(p, &ty, *at)? else {
                    any = Some(to);
                    continue;
                };
                if cases.iter().any(|c| c.lo <= hi && lo <= c.hi) {
                    return err(*at, "a value here is already taken by a pattern above");
                }
                cases.push(Case { lo, hi, to });
            }
        }
        if any.is_none() {
            self.all_handled(&ty, &cases, pos)?;
        }
        // Without `_` all values are handled, so what is not any of the others is the last.
        // With --debug the tag of an enum is checked: memory may hold anything.
        let invalid = (any.is_none() && self.host.checks.is_some() && ty != Ty::Bool).then(|| self.b.create_block());
        let default = invalid.or(any).unwrap_or(*blocks.last().unwrap());
        cases.retain(|c| c.to != default);
        self.dispatch(x, &tag, cases, default);
        if let (Some(block), Some(c)) = (invalid, &self.host.checks) {
            let failed = c.match_failed;
            self.b.set_cold_block(block);
            self.b.switch_to_block(block);
            let x = self.widen(&tag, x);
            self.call_host(failed, &[x]);
            self.b.ins().trap(ir::TrapCode::unwrap_user(1)); // it does not return
        }

        let exp = exp.cloned().or_else(|| self.type_of_arms(arms, &ty));
        let mut result: Option<Ty> = None;
        let merge = self.b.create_block();
        for (arm, &block) in arms.iter().zip(&blocks) {
            self.enter(block);
            self.at_line(arm.pats[0].1);
            let names = self.arm_names(arm, &place)?;
            self.scopes.push(names);
            let v = self.expr(&arm.body, result.as_ref().or(exp.as_ref()))?;
            self.scopes.pop();
            if self.term {
                continue;
            }
            match &result {
                Some(t) if *t != v.ty => {
                    return err(arm.body.pos, format!("the arms of this `match` differ: `{}` vs `{}`", self.show(t), self.show(&v.ty)));
                }
                Some(_) => {}
                None => {
                    for (_, t) in self.types.leaf_list(&v.ty) {
                        self.b.append_block_param(merge, t);
                    }
                    result = Some(v.ty.clone());
                }
            }
            let args: Vec<BlockArg> = v.vals.iter().map(|&v| BlockArg::Value(v)).collect();
            self.b.ins().jump(merge, &args);
        }
        let Some(ty) = result else {
            self.term = true;
            return Ok(V::never());
        };
        self.enter(merge);
        Ok(V { ty, vals: self.b.block_params(merge).to_vec() })
    }

    fn read_tag(&mut self, p: &Place) -> Value {
        match p {
            Place::Mem { ty: Ty::Enum(i, _), addr, off, .. } => {
                let t = Types::scalar_ir(&self.types.tags[*i].ty).unwrap();
                self.b.ins().load(t, mem(), *addr, *off as i32)
            }
            Place::Vars { vars, .. } => self.b.use_var(vars[0]),
            p => self.read(p).vals[0],
        }
    }

    // the values that a pattern takes (None: all), as numbers in the order of the type
    fn pattern(&self, p: &Pattern, ty: &Ty, pos: Pos) -> R<Option<(i128, i128)>> {
        let types = self.types;
        let number = |x: i64| if *ty == Ty::U64 { x as u64 as i128 } else { x as i128 };
        let constant = |e: &Expr| -> R<i128> {
            if let ExprKind::Var(n) = &e.kind {
                if !types.consts.contains_key(n) {
                    return err(e.pos, format!("`{n}` is not a constant (`_` takes every other value)"));
                }
            }
            self.no_hidden_const(e)?;
            let (t, v) = types.const_expr(e, Some(ty))?;
            if t != *ty {
                return err(e.pos, format!("pattern: expected `{}`, found `{}`", self.show(ty), self.show(&t)));
            }
            Ok(match v {
                Const::Int(x) => number(x),
                Const::Bool(b) => b as i128,
                Const::Float(_) => unreachable!("not matched on"),
            })
        };
        Ok(Some(match p {
            Pattern::Any => return Ok(None),
            Pattern::Value(e) => {
                let x = constant(e)?;
                (x, x)
            }
            Pattern::Range(a, b, last) => {
                if !ty.is_int() {
                    return err(pos, format!("a range is a pattern for integers, not for `{}`", self.show(ty)));
                }
                let (lo, hi) = (constant(a)?, constant(b)? - !*last as i128);
                if lo > hi {
                    return err(pos, "this range is empty");
                }
                (lo, hi)
            }
            Pattern::Variant(v) => {
                let (i, k) = types.variant(&v.ty, &v.name, pos)?;
                if *ty != types.enum_ty(i) {
                    return err(pos, format!("pattern: expected `{}`, found `{}`", self.show(ty), types.tags[i].name));
                }
                self.check_names(v, &types.enums[i].variants[k], pos)?;
                let x = types.tags[i].variants[k].1;
                let x = if types.tags[i].ty == Ty::U64 { x as u64 as i128 } else { x as i128 };
                (x, x)
            }
        }))
    }

    fn check_names(&self, p: &VariantPat, info: &StructInfo, pos: Pos) -> R<()> {
        self.types.check_form(info, p.form, pos)?;
        let n = info.fields.len();
        if p.form == Form::Tuple && (p.names.len() > n || p.names.len() < n && !p.rest) {
            return err(pos, format!("`{}` has {n} value(s), {} named (`..` leaves out the last ones)", info.name, p.names.len()));
        }
        for (k, b) in p.names.iter().enumerate() {
            if !info.fields.iter().any(|f| f.name == b.field) {
                return err(b.pos, format!("`{}` has no field `{}`", info.name, b.field));
            }
            if p.names[..k].iter().any(|o| o.field == b.field || o.name == b.name && b.name.is_some()) {
                return err(b.pos, format!("`{}` is there twice in this pattern", b.name.as_ref().unwrap_or(&b.field)));
            }
        }
        match info.fields.iter().find(|f| !p.rest && !p.names.iter().any(|b| b.field == f.name)) {
            Some(f) => err(pos, format!("field `{}` of `{}` is not in the pattern (`..` leaves out the others)", f.name, info.name)),
            None => Ok(()),
        }
    }

    fn all_handled(&self, ty: &Ty, cases: &[Case], pos: Pos) -> R<()> {
        let all: Vec<(String, i128)> = match ty {
            Ty::Enum(i, _) => {
                let t = &self.types.tags[*i];
                t.variants.iter().map(|v| (format!("{}::{}", t.name, v.0), if t.ty == Ty::U64 { v.1 as u64 as i128 } else { v.1 as i128 })).collect()
            }
            Ty::Bool => vec![("false".into(), 0), ("true".into(), 1)],
            _ => return err(pos, format!("a `match` on `{}` needs an arm `_ => ..` for all other values", self.show(ty))),
        };
        let mut missing = String::new();
        for (name, _) in all.iter().filter(|x| !cases.iter().any(|c| (c.lo..=c.hi).contains(&x.1))) {
            write!(missing, "{}`{name}`", if missing.is_empty() { "" } else { ", " }).unwrap();
        }
        if missing.is_empty() { Ok(()) } else { err(pos, format!("this `match` does not handle {missing} (`_ => ..` takes all others)")) }
    }

    // Go to the block of the case that x is in. Four or more targets whose values lie close
    // together: a table of jumps. Otherwise: comparisons, in the order in which they are written.
    fn dispatch(&mut self, x: Value, ty: &Ty, cases: Vec<Case>, default: ir::Block) {
        // neighbours that go to the same block are one range
        let mut order: Vec<usize> = (0..cases.len()).collect();
        order.sort_by_key(|&k| cases[k].lo);
        let mut runs: Vec<(usize, Case)> = Vec::new();
        for k in order {
            let c = cases[k];
            match runs.last_mut() {
                Some((first, r)) if r.to == c.to && r.hi + 1 == c.lo => {
                    r.hi = c.hi;
                    *first = k.min(*first);
                }
                _ => runs.push((k, c)),
            }
        }
        let bits = Types::scalar_ir(ty).unwrap();
        if let (Some(&(_, Case { lo, .. })), Some(&(_, Case { hi, .. }))) = (runs.first(), runs.last()) {
            let n = hi - lo + 1;
            if runs.len() >= 4 && n <= 16 * runs.len() as i128 {
                let mut i = if lo == 0 { x } else { self.b.ins().iadd_imm_s(x, (lo as i64).wrapping_neg()) };
                if bits == types::I64 {
                    let table = self.b.create_block();
                    let c = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, i, n as i64);
                    self.b.ins().brif(c, table, &[], default, &[]);
                    self.b.switch_to_block(table);
                    i = self.b.ins().ireduce(types::I32, i);
                } else if bits != types::I32 {
                    i = self.b.ins().uextend(types::I32, i);
                }
                let mut to = vec![default; n as usize];
                for (_, r) in &runs {
                    to[(r.lo - lo) as usize..=(r.hi - lo) as usize].fill(r.to);
                }
                let mut call = |b| self.b.func.dfg.block_call(b, &[]);
                let (other, to) = (call(default), to.into_iter().map(&mut call).collect::<Vec<_>>());
                let table = self.b.create_jump_table(ir::JumpTableData::new(other, &to));
                self.b.ins().br_table(i, table);
                return;
            }
        }
        runs.sort_by_key(|r| r.0);
        let last = runs.len();
        for (k, (_, r)) in runs.into_iter().enumerate() {
            let c = if r.lo == r.hi {
                self.b.ins().icmp_imm_s(IntCC::Equal, x, r.lo as i64)
            } else {
                // lo <= x <= hi in one comparison
                let i = if r.lo == 0 { x } else { self.b.ins().iadd_imm_s(x, (r.lo as i64).wrapping_neg()) };
                self.b.ins().icmp_imm_s(IntCC::UnsignedLessThanOrEqual, i, (r.hi - r.lo) as i64)
            };
            let next = if k + 1 == last { default } else { self.b.create_block() };
            self.b.ins().brif(c, r.to, &[], next, &[]);
            if next == default {
                return;
            }
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(default, &[]);
    }

    // The names in the pattern of an arm. A plain name gets the value that is there when the
    // arm starts; `mut name` is the place itself, so that assigning to it changes the enum.
    fn arm_names(&mut self, arm: &Arm, place: &Place) -> R<HashMap<String, Local>> {
        let mut names = HashMap::new();
        let [(Pattern::Variant(v), pos)] = &arm.pats[..] else {
            for (p, pos) in &arm.pats {
                if matches!(p, Pattern::Variant(v) if v.names.iter().any(|b| b.name.is_some())) {
                    return err(*pos, "an arm with several patterns cannot name their values (write `_`, or an arm for each)");
                }
            }
            return Ok(names);
        };
        let types = self.types;
        let (i, k) = types.variant(&v.ty, &v.name, *pos)?;
        let info = &types.enums[i].variants[k];
        for b in &v.names {
            let Some(name) = &b.name else { continue };
            let f = info.fields.iter().find(|f| f.name == b.field).unwrap();
            let local = match place {
                Place::Mem { ro: Some(n), .. } if b.mutable => {
                    return err(b.pos, format!("`{name}` cannot be `mut`: declare `{n}` with `{}`", self.how_mutable(n)));
                }
                Place::Mem { addr, off, .. } if b.mutable => {
                    let addr = self.b.ins().iadd_imm_s(*addr, (off + f.offset) as i64);
                    Local { ty: f.ty.clone(), vars: Vec::new(), mutable: true, mem: Some(addr), element: true }
                }
                _ if b.mutable => return err(b.pos, format!("`{name}` cannot be `mut`: the value of this `match` is not in a variable")),
                Place::Mem { addr, off, .. } => {
                    let v = self.read(&Place::Mem { ty: f.ty.clone(), addr: *addr, off: off + f.offset, ro: None });
                    self.bind(name, &f.ty, &v.vals, false)
                }
                p => {
                    let slots = self.read(p).vals.split_off(1);
                    let mut leaves = Vec::new();
                    types.leaves(&f.ty, f.offset, &mut leaves);
                    let vals: Vec<Value> = leaves.into_iter().map(|(off, t)| self.unpack(i, &slots, off, t)).collect();
                    self.bind(name, &f.ty, &vals, false)
                }
            };
            names.insert(name.clone(), local);
        }
        Ok(names)
    }

    // The type of the first arm that has one of its own, when nothing is expected.
    fn type_of_arms(&mut self, arms: &[Arm], on: &Ty) -> Option<Ty> {
        if arms.first().is_none_or(|a| !self.flexible(&a.body)) {
            return None; // the first arm gives it
        }
        let types = self.types;
        for arm in arms.iter().filter(|a| !matches!(&a.body.kind, ExprKind::Block(b) if !b.stmts.is_empty())) {
            let mut names = HashMap::new();
            if let ([(Pattern::Variant(v), pos)], Ty::Enum(i, _)) = (&arm.pats[..], on) {
                let (_, k) = types.variant(&v.ty, &v.name, *pos).ok()?;
                for b in &v.names {
                    if let (Some(n), Some(f)) = (&b.name, types.enums[*i].variants[k].fields.iter().find(|f| f.name == b.field)) {
                        names.insert(n.clone(), Local { ty: f.ty.clone(), vars: Vec::new(), mutable: false, mem: None, element: false });
                    }
                }
            }
            self.scopes.push(names);
            let t = if self.flexible(&arm.body) { None } else { self.type_of(&arm.body) };
            self.scopes.pop();
            if t.is_some() {
                return t;
            }
        }
        None
    }
}

impl StaticImage<'_> {
    pub(super) fn variant(&mut self, x: &VariantLit, ty: &Ty, off: u32, pos: Pos) -> R<()> {
        let types = self.types;
        let (i, k) = types.variant(&x.ty, &x.name, pos)?;
        if *ty != types.enum_ty(i) {
            return self.mismatch(pos, ty, &types.enum_ty(i));
        }
        let (tag, _) = types.size_align(&types.tags[i].ty);
        self.put(off, &types.tags[i].variants[k].1.to_le_bytes()[..tag as usize]);
        let info = &types.enums[i].variants[k];
        for (f, (_, e)) in types.variant_fields(info, x.form, &x.fields, x.rest, pos)?.into_iter().zip(&x.fields) {
            self.value(e, &info.fields[f].ty, off + info.fields[f].offset)?;
        }
        Ok(())
    }
}
