// Values of enums, and `match`.
//
// An enum is a tag, followed by the values of one of its variants. In memory each variant is
// laid out as a struct that starts with the tag, and all begin at the same address (a C
// union). In registers it is the tag and a few `slots`, which the variants share: a slot has
// the machine type of the values in it, or it is an integer that holds their bits.
// An enum in which no variant has values is just its tag, one integer.
use super::*;

// what is known of an enum before anything is laid out
pub(super) struct EnumTag {
    pub name: String,
    pub ty: Ty, // of the tag
    pub variants: Vec<(String, i64)>,
    pub plain: bool, // no variant has values
    pub of: generic::Of,
    pub info: OnceCell<EnumInfo>,     // set when it is laid out
}

// What `Enum::Variant` means: the numbers of both, or (Open) of an enum with parameters
// whose types are not known from this. Also what `Struct { .. }` means (the second is 0).
pub(super) enum Which {
    Known(usize, usize),
    Open(usize, usize),
}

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
        Ok(EnumTag { name: d.name.clone(), ty, variants, plain, of: None, info: OnceCell::new() })
    }
}

impl StructInfo {
    // how a variant is written: its form, and what follows the name
    fn form(&self) -> (Form, &'static str) {
        match self.fields.first() {
            None => (Form::Unit, ""),
            Some(f) if f.name.starts_with(|c: char| c.is_ascii_digit()) => (Form::Tuple, "(..)"),
            Some(_) => (Form::Named, " { .. }"),
        }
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
        let t = self.tag(i);
        Ty::Enum(i, if t.plain { Self::scalar_ir(&t.ty) } else { None })
    }

    pub(super) fn lay_out_enum(&self, tag: &EnumTag, variants: Vec<StructInfo>) -> EnumInfo {
        let (tag, _) = self.size_align(&tag.ty);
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

    // `Enum::Variant`. `exp`, the type that is wanted here, tells the types for the
    // parameters, if it is this enum.
    pub(super) fn variant(&self, name: &str, variant: &str, exp: Option<&Ty>, pos: Pos) -> R<Which> {
        let i = match self.aliases.get(name) {
            Some(TypeAst::Named(n, _)) => return self.variant(n, variant, exp, pos),
            Some(t @ TypeAst::Of(..)) => match self.resolve(t)? {
                Ty::Enum(i, _) => Some(i),
                _ => return err(pos, format!("unknown enum `{name}`")),
            },
            _ => self.enum_names.get(name).copied(),
        };
        let number = |t: &EnumTag| match t.variants.iter().position(|v| v.0 == variant) {
            Some(k) => Ok(k),
            None => err(pos, format!("enum `{name}` has no variant `{variant}`")),
        };
        if let Some(i) = i {
            return Ok(Which::Known(i, number(self.tag(i))?));
        }
        let open = self.generic_names.get(name).and_then(|&g| Some((g, self.generics[g].tag()?)));
        let Some((g, tag)) = open else { return err(pos, format!("unknown enum `{name}`")) };
        let k = number(tag)?;
        Ok(match exp {
            Some(Ty::Enum(i, _)) if self.tag(*i).of.as_ref().is_some_and(|of| of.0 == g) => Which::Known(*i, k),
            _ => Which::Open(g, k),
        })
    }

    // a variant has to be written in the form in which it was declared
    pub(super) fn check_form(&self, v: &StructInfo, form: Form, pos: Pos) -> R<()> {
        let (declared, how) = v.form();
        if declared == form {
            return Ok(());
        }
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

// Where a value is inside the matched one: (variant, value of it), from the outside in.
type Path = Vec<(usize, usize)>;

// A pattern with its types looked up. A name takes every value, like `_` (see `Named`).
enum Pat {
    Any,
    Range(i128, i128),                 // integers and `bool`: first and last
    Variant(usize, Vec<(usize, Pat)>), // its number, and the values of it that matter
    Text(Vec<u8>),                     // of a `[u8]`
    Or(Vec<(Pat, Pos)>),
}

impl Pat {
    // the patterns joined by `|`
    fn alternatives<'p>(&'p self, at: Option<Pos>, out: &mut Vec<(&'p Pat, Option<Pos>)>) {
        match self {
            Pat::Or(ps) => ps.iter().for_each(|p| p.0.alternatives(Some(p.1), out)),
            p => out.push((p, at)),
        }
    }
}

// a name in a pattern
struct Named {
    name: String,
    mutable: bool,
    ty: Ty,
    path: Path,
    pos: Pos,
    of: Option<(u32, u32)>, // line and column of the pattern that it is in, if that is one of several joined by `|`
    spot: Vec<(u32, Ty)>,   // then: the path as offsets and types. Where they are the same, so is the value
}

// What is left to test for an arm, left to right. `used`: the patterns that lead to it.
#[derive(Clone)]
struct Row<'p> {
    tests: Vec<(Path, &'p Pat)>,
    arm: usize,
    used: Vec<Pos>,
}

// the enums found on the way, with the pointers to them followed
type Known = Vec<(Path, Place)>;

// what the comparisons so far say, for the message about a missing arm
type Facts = Vec<(Path, Fact)>;

#[derive(Clone)]
enum Fact {
    Variant(usize, usize),
    Value(String),
}

// A block that goes on with these rows.
struct Node<'p> {
    block: ir::Block,
    rows: Vec<Row<'p>>,
    known: Known, // on every way to it
    facts: Facts,
}

// a `match` while its comparisons are emitted
struct Tree<'p> {
    nodes: Vec<Node<'p>>,
    emitted: usize, // the first nodes: their code is there
    pos: Pos,
    blocks: Vec<ir::Block>, // of the arms
    names: &'p [Vec<Named>],
    entries: Vec<Vec<Entry>>,  // of the arms
    used: HashSet<(u32, u32)>, // line and column of the patterns that some value reaches
    missing: Vec<String>,
}

impl<'p> Tree<'p> {
    // a way into the arm of `row`
    fn arrive(&mut self, row: &Row, known: &Known, new_block: impl FnOnce() -> ir::Block) -> ir::Block {
        self.used.extend(row.used.iter().map(|p| (p.line, p.col)));
        let all = &self.names[row.arm];
        let mut names: Vec<usize> = (0..all.len()).filter(|&n| all[n].of.is_none_or(|of| row.used.iter().any(|p| (p.line, p.col) == of))).collect();
        if names.len() < all.len() {
            // in one order, however each of the patterns has them
            names.sort_by_key(|&n| all.iter().position(|x| x.name == all[n].name));
        }
        let entries = &mut self.entries[row.arm];
        let same = |e: &Entry| e.names.iter().zip(&names).all(|(&a, &b)| a == b || all[a].spot == all[b].spot);
        if let Some(e) = entries.iter_mut().find(|e| same(e)) {
            // the same address on both ways was found before they parted
            e.known.retain(|x| known.contains(x));
            return e.block;
        }
        let block = if entries.is_empty() { self.blocks[row.arm] } else { new_block() };
        entries.push(Entry { block, names, known: known.clone() });
        block
    }

    // a node with the same rows that can be used when this is known as well
    fn shared(&mut self, rows: &[Row], known: &Known) -> Option<ir::Block> {
        let test = |a: &(Path, &Pat), b: &(Path, &Pat)| a.0 == b.0 && std::ptr::eq(a.1, b.1);
        let row = |a: &Row, b: &Row| a.arm == b.arm && a.used == b.used && a.tests.len() == b.tests.len() && a.tests.iter().zip(&b.tests).all(|(a, b)| test(a, b));
        for (k, n) in self.nodes.iter_mut().enumerate() {
            if n.rows.len() == rows.len() && n.rows.iter().zip(rows).all(|(a, b)| row(a, b)) {
                if k >= self.emitted {
                    n.known.retain(|x| known.contains(x));
                }
                if n.known.iter().all(|x| known.contains(x)) {
                    return Some(n.block);
                }
            }
        }
        None
    }
}

// Where an arm starts. It has several of these if patterns joined by `|` find the values of its
// names in different places.
struct Entry {
    block: ir::Block,
    names: Vec<usize>, // those that have a value here
    known: Known,      // on every way to it
}

// Where the comparisons of `compare` lead, for each pattern, and the names in it.
struct Ways {
    names: Vec<Vec<Named>>,
    entries: Vec<Vec<Entry>>,
}

// one value or range of values, and where to go for it
#[derive(Clone, Copy)]
struct Case {
    lo: i128,
    hi: i128,
    to: ir::Block,
}

impl<'a> FnCx<'a, '_> {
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
    pub(super) fn pack(&mut self, i: usize, k: usize, leaves: &[(u32, ir::Type)], vals: &[Value]) -> V {
        let types = self.types;
        let tag = self.const_value(&types.tag(i).ty, Const::Int(types.tag(i).variants[k].1));
        let mut out = vec![tag];
        for &(at, slot) in if types.tag(i).plain { &[][..] } else { &types.info(i).slots[..] } {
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
        let all = &types.info(i).slots;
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
    pub(super) fn variant_value(&mut self, x: &VariantLit, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let types = self.types;
        let mut early = None; // the values, if they had to tell the types of the enum
        let (i, k) = match types.variant(&x.ty, &x.name, exp, pos)? {
            Which::Known(i, k) => (i, k),
            Which::Open(g, k) => {
                let Some((Ty::Enum(i, _), values)) = self.infer_variant(g, k, x, pos)? else { return Ok(V::never()) };
                early = Some(values.into_iter());
                (i, k)
            }
        };
        let info = &types.info(i).variants[k];
        let mut got: Vec<Option<V>> = vec![None; info.fields.len()];
        for (f, (_, e)) in types.variant_fields(info, x.form, &x.fields, x.rest, pos)?.into_iter().zip(&x.fields) {
            let want = &info.fields[f].ty;
            let v = match &mut early {
                Some(values) => values.next().unwrap(),
                None => val!(self, e, Some(want)),
            };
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

    // The address of the name of the variant with this tag, for `{}`: `Semi`, and `Int(..)` or
    // `Rect { .. }` where it has values. The names are data of the function that shows them (see
    // koto_variant_name for how they are laid out).
    pub(super) fn variant_name(&mut self, i: usize, tag: Value) -> Value {
        let types = self.types;
        let t = types.tag(i);
        let mut data = (t.variants.len() as i64).to_le_bytes().to_vec();
        let mut names = Vec::new();
        for (k, (name, number)) in t.variants.iter().enumerate() {
            data.extend(number.to_le_bytes());
            data.extend(((1 + 2 * t.variants.len()) * 8 + names.len()).to_le_bytes());
            names.extend(name.bytes());
            names.extend(if t.plain { "" } else { types.info(i).variants[k].form().1 }.bytes());
            names.push(0);
        }
        data.extend(names);
        let all = match self.texts.iter().find(|x| x.1 == data) {
            Some(x) => self.module.declare_data_in_func(x.0, self.b.func),
            None => self.text_data(&data),
        };
        let all = self.b.ins().symbol_value(types::I64, all);
        let tag = self.widen(&t.ty, tag);
        self.call_runtime("koto_variant_name", &[all, tag], &[types::I64]).unwrap()
    }

    // ---- `==`

    // why values of this type, which are in a variant, cannot be compared
    fn not_compared(&self, t: &Ty) -> Option<String> {
        let text = |t: &Ty| matches!(t, Ty::Ptr(e) if **e == Ty::U8);
        match t {
            Ty::Enum(i, None) => self.variants_not_compared(*i, None),
            t if text(t) || matches!(t, Ty::Slice(e) if text(e)) => Some("this would compare addresses, not text".into()),
            Ty::Slice(e) if Self::compares_as_bytes(e) => None,
            t if t.is_float() || *t == Ty::Unit || Self::compares_as_bytes(t) => None,
            _ => Some("`==` cannot compare all values".into()),
        }
    }

    // the same for variant `k` of an enum, or for all, with the one that is to blame
    fn variants_not_compared(&self, i: usize, k: Option<usize>) -> Option<String> {
        let all = self.types.info(i).variants.iter().zip(0..).filter(|v| k.is_none_or(|k| k == v.1));
        all.flat_map(|(v, _)| v.fields.iter().map(move |f| (v, f))).find_map(|(v, f)| {
            let why = self.not_compared(&f.ty)?;
            Some(if why.contains(':') { why } else { format!("{why}: `{}` has a `{}`", v.name, self.show(&f.ty)) })
        })
    }

    // `a == b` for enums with values: the same variant, and the values in it are the same.
    // `k`: that of `b`, if it is written there; then no other one is looked at.
    pub(super) fn same_enums(&mut self, a: &V, b: &V, k: Option<usize>, pos: Pos) -> R<Value> {
        let Ty::Enum(i, _) = a.ty else { unreachable!("enums") };
        if let Some(why) = self.variants_not_compared(i, k) {
            return err(pos, format!("{why} (use `match`)"));
        }
        let types = self.types;
        let (tag, variants) = (types.tag(i), &types.info(i).variants);
        let same = self.b.ins().icmp(IntCC::Equal, a.vals[0], b.vals[0]);
        let with_values: Vec<usize> = (0..variants.len()).filter(|&v| k.is_none_or(|k| k == v) && variants[v].fields.iter().any(|f| f.ty != Ty::Unit)).collect();
        if with_values.is_empty() {
            return Ok(same);
        }
        let done = self.b.create_block();
        self.b.append_block_param(done, types::I8);
        let blocks: Vec<ir::Block> = with_values.iter().map(|_| self.b.create_block()).collect();
        if k.is_some() {
            self.b.ins().brif(same, blocks[0], &[], done, &[BlockArg::Value(same)]);
        } else {
            let (which, others) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(same, which, &[], done, &[BlockArg::Value(same)]);
            self.b.switch_to_block(which);
            let cases = with_values.iter().zip(&blocks).map(|(&v, &to)| Case { lo: self.tag_number(i, v), hi: self.tag_number(i, v), to }).collect();
            self.dispatch(a.vals[0], &tag.ty, cases, others);
            self.b.switch_to_block(others);
            let yes = self.b.ins().iconst(types::I8, 1);
            self.b.ins().jump(done, &[BlockArg::Value(yes)]);
        }
        let (a, b) = (Place::Val(a.clone()), Place::Val(b.clone()));
        for (v, block) in with_values.into_iter().zip(blocks) {
            self.b.switch_to_block(block);
            // first those that take one comparison, all of them; then each of the others only if
            // all before it are the same
            let long = |t: &Ty| matches!(t, Ty::Slice(_) | Ty::Enum(_, None));
            let fields = &variants[v].fields;
            let mut order: Vec<usize> = (0..fields.len()).filter(|&f| fields[f].ty != Ty::Unit).collect();
            order.sort_by_key(|&f| long(&fields[f].ty));
            let mut so_far: Option<Value> = None;
            for f in order {
                let t = &fields[f].ty;
                if let (Some(x), true) = (so_far, long(t)) {
                    let next = self.b.create_block();
                    self.b.ins().brif(x, next, &[], done, &[BlockArg::Value(x)]);
                    self.b.switch_to_block(next);
                    so_far = None;
                }
                let (x, y) = (self.value_in(&a, (v, f)), self.value_in(&b, (v, f)));
                let (x, y) = (self.read(&x), self.read(&y));
                let same = match t {
                    Ty::Slice(_) => self.same_slices(&x, &y, pos)?,
                    Ty::Enum(_, None) => self.same_enums(&x, &y, None, pos)?,
                    t if t.is_float() => self.b.ins().fcmp(FloatCC::Equal, x.vals[0], y.vals[0]),
                    _ => self.b.ins().icmp(IntCC::Equal, x.vals[0], y.vals[0]),
                };
                so_far = Some(match so_far {
                    Some(z) => self.b.ins().band(z, same),
                    None => same,
                });
            }
            self.b.ins().jump(done, &[BlockArg::Value(so_far.unwrap())]);
        }
        self.b.switch_to_block(done);
        Ok(self.b.block_params(done)[0])
    }

    // ---- match

    // The arms are written once each, and each is entered from one place: the values are
    // compared first (see `decide`), then the names of the arm get their values.
    pub(super) fn match_expr(&mut self, on: &Expr, arms: &[Arm], exp: Option<&Ty>, pos: Pos) -> R<V> {
        let Some(place) = self.matched(on, pos)? else { return Ok(V::never()) };
        let open = self.open_value(on, &place);
        let pats: Vec<(&Pattern, Pos)> = arms.iter().map(|a| (&a.pat, a.pos)).collect();
        let Ways { names, entries } = self.compare(place, &pats, None, pos)?;

        let exp = exp.cloned().or_else(|| self.type_of_arms(arms, &names));
        let mut result: Option<Ty> = None;
        let merge = self.b.create_block();
        for (k, (arm, entries)) in arms.iter().zip(entries).enumerate() {
            let mut names = self.enter_arm(&names[k], entries, arm.pos, false)?;
            self.open_locals(&arm.pat, &open, &mut names);
            self.scopes.push(names);
            let v = self.expr(&arm.body, result.as_ref().or(exp.as_ref()))?;
            self.scopes.pop();
            if self.term {
                continue;
            }
            let v = match &result {
                Some(t) if *t != v.ty => arms[..k].iter().fold(v, |v, first| self.like(&first.body, t, v, arm.body.pos)),
                _ => v,
            };
            match &result {
                Some(t) if *t != v.ty => {
                    if let Pattern::Else = arm.pat {
                        let none = matches!(&arm.body.kind, ExprKind::Block(b) if b.stmts.is_empty() && b.tail.is_none());
                        return err(pos, match none {
                            true => format!("`if` without `else` must have type `()`, found `{}`", self.show(t)),
                            false => format!("`if` branches differ: `{}` vs `{}`", self.show(t), self.show(&v.ty)),
                        });
                    }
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

    // the value of `on`, not copied if it has a place; None if the code there does not go on
    fn looked_at(&mut self, on: &Expr) -> R<Option<Place>> {
        let place = if Self::is_place(on) {
            self.place(on)?
        } else if let Some(v) = self.pop_of(on) {
            let outer = self.at_line(on.pos);
            let p = self.popped(v, on.pos)?;
            self.b.set_srcloc(outer);
            p.map(|p| Place::Popped(Box::new(p)))
        } else {
            Some(Place::Val(self.expr(on, None)?))
        };
        Ok(place.filter(|_| !self.term))
    }

    // the value that patterns are compared with; None if the code there does not go on
    fn matched(&mut self, on: &Expr, pos: Pos) -> R<Option<Place>> {
        let Some(place) = self.looked_at(on)? else { return Ok(None) };
        let place = match place.ty() {
            Ty::Ptr(t) if matches!(**t, Ty::Enum(..)) => self.follow(place, pos),
            _ => place,
        };
        let ty = place.ty();
        if !(matches!(ty, Ty::Enum(..) | Ty::Bool) || ty.is_int() || Self::is_bytes(ty)) {
            return err(on.pos, format!("`match` works on enums, integers, `bool` and text (`[u8]`), found `{}`", self.show(ty)));
        }
        Ok(Some(place))
    }

    // Emit the comparisons that lead to the block of the first pattern that takes the value.
    // `other`: the place of an `else`, one more way, for what no pattern takes.
    fn compare(&mut self, place: Place, arms: &[(&Pattern, Pos)], other: Option<Pos>, pos: Pos) -> R<Ways> {
        let place = match place {
            // nothing is compared, but the element is taken
            Place::Popped(p) if matches!(arms[0].0, Pattern::Any) => Place::Val(self.take_popped(&p)),
            p => p,
        };
        let ty = place.ty().clone();
        let (mut pats, mut names, mut marks) = (Vec::new(), Vec::new(), Vec::new());
        for &(pat, at) in arms {
            let mut found = Vec::new();
            if !matches!(pat, Pattern::Or(_) | Pattern::Else) {
                marks.push(at);
            }
            pats.push((self.pattern(pat, &ty, at, &mut Vec::new(), &mut found, &mut marks)?, at));
            found.iter_mut().filter(|n| n.of.is_some()).for_each(|n| n.spot = self.spot(&ty, &n.path));
            names.push(found);
        }
        if let Some(at) = other {
            pats.push((Pat::Any, at));
            names.push(Vec::new());
        }
        let blocks: Vec<ir::Block> = pats.iter().map(|_| self.b.create_block()).collect();
        let entries = pats.iter().map(|_| Vec::new()).collect();
        let mut tree = Tree { nodes: Vec::new(), emitted: 0, pos, blocks, names: &names, entries, used: HashSet::new(), missing: Vec::new() };
        let rows = pats
            .iter()
            .enumerate()
            .map(|(arm, (p, at))| Row {
                tests: if matches!(p, Pat::Any) { Vec::new() } else { vec![(Vec::new(), p)] },
                arm,
                used: if matches!(p, Pat::Or(_)) { Vec::new() } else { vec![*at] },
            })
            .collect();
        self.decide(&mut tree, rows, vec![(Vec::new(), place)], Vec::new())?;
        while let Some(n) = tree.nodes.get(tree.emitted) {
            let (block, rows, known, facts) = (n.block, n.rows.clone(), n.known.clone(), n.facts.clone());
            tree.emitted += 1;
            self.b.switch_to_block(block);
            self.at_line(pos);
            self.decide(&mut tree, rows, known, facts)?;
        }
        if let Some(at) = marks.iter().find(|p| !tree.used.contains(&(p.line, p.col))) {
            return err(*at, "never reached: the patterns above take all of its values");
        }
        if !tree.missing.is_empty() {
            let more = tree.missing.len() > 12;
            tree.missing.truncate(12);
            let list: Vec<String> = tree.missing.iter().map(|m| format!("`{m}`")).collect();
            return err(pos, format!("this `match` does not handle {}{} (`_ => ..` takes all others)", list.join(", "), if more { ", .." } else { "" }));
        }
        let entries = tree.entries;
        Ok(Ways { names, entries })
    }

    // `let pattern = init else { .. };`: compared like a `match` with one arm and `_`. What
    // follows the `let` is the arm. The names are new variables, as those of any `let`.
    pub(super) fn let_else(&mut self, l: &LetElse) -> R<()> {
        let place = match &l.ty {
            None => self.matched(&l.init, l.pos)?,
            Some(t) => {
                let want = self.resolve(t)?;
                let v = self.expr(&l.init, Some(&want))?;
                self.expect_ty(l.init.pos, &want, &v.ty, "initializer")?;
                (!self.term).then_some(Place::Val(v))
            }
        };
        let Some(place) = place else { return Ok(()) };
        let open = if l.ty.is_none() { self.open_value(&l.init, &place) } else { (Ty::Unit, Open::Firm) };
        let Ways { names, mut entries } = self.compare(place, &[(&l.pat, l.pat_pos)], Some(l.els_pos), l.pos)?;
        self.enter(entries[1][0].block);
        self.block(&l.els, None)?;
        if !self.term {
            return err(l.els_pos, "this `else` must leave: end it with `return`, `break` or `continue`");
        }
        let mut names = self.enter_arm(&names[0], entries.swap_remove(0), l.pos, true)?;
        self.open_locals(&l.pat, &open, &mut names);
        self.scopes.last_mut().unwrap().extend(names);
        Ok(())
    }

    // `x?`: the value of `Some` or `Ok`; `None` and `Err` are returned, in the type of this
    // function. The code is that of `let Some(v) = x else { return None; };`.
    pub(super) fn try_expr(&mut self, on: &Expr, pos: Pos) -> R<V> {
        let types = self.types;
        let Some(place) = self.looked_at(on)? else { return Ok(V::never()) };
        let Some((name, args)) = types.ours(place.ty()) else {
            return err(pos, format!("`?` works on `Option<T>` and `Result<T, E>`, found `{}`", self.show(place.ty())));
        };
        let result = name == "Result";
        let (good, bad) = if result { (0, 1) } else { (1, 0) };
        let to = self.ret.clone();
        let (Ty::Enum(r, _), Some((_, wanted))) = (&to, types.ours(&to).filter(|of| of.0 == name)) else {
            let what = if to == Ty::Unit { "nothing".into() } else { format!("`{}`", self.show(&to)) };
            return err(pos, format!("`?` on `{name}` needs a function that returns `{name}`, this one returns {what}"));
        };
        if result && wanted[1] != args[1] {
            return err(pos, format!("`?` returns the error as it is: it is `{}`, and the function returns `{}`", self.show(&args[1]), self.show(&wanted[1])));
        }
        let (go, out) = (self.b.create_block(), self.b.create_block());
        if let Place::Popped(p) = &place {
            self.branch_popped(p, go, out);
        } else {
            let tag = self.read_tag(&place);
            let c = self.b.ins().icmp_imm_s(IntCC::Equal, tag, good as i64);
            self.b.ins().brif(c, go, &[], out, &[]);
        }
        self.enter(out);
        let Ty::Enum(i, _) = *place.ty() else { unreachable!("an enum") };
        let v = if result && types.info(i).slots == types.info(*r).slots {
            // the registers of an `Err` are the same in both types
            V { ty: to.clone(), vals: self.read(&place).vals }
        } else {
            let e = if result { let e = self.value_in(&place, (bad, 0)); self.read(&e).vals } else { Vec::new() };
            self.pack(*r, bad, &types.variant_leaves(&types.info(*r).variants[bad]), &e)
        };
        self.leave(&v);
        self.enter(go);
        let v = self.value_in(&place, (good, 0));
        Ok(self.read(&v))
    }

    fn is_bytes(t: &Ty) -> bool {
        matches!(t, Ty::Slice(e) if **e == Ty::U8)
    }

    fn read_tag(&mut self, p: &Place) -> Value {
        match p {
            Place::Mem { ty: Ty::Enum(i, _), addr, off, .. } => {
                let t = Types::scalar_ir(&self.types.tag(*i).ty).unwrap();
                self.b.ins().load(t, mem(), *addr, *off as i32)
            }
            Place::Vars { vars, .. } => self.b.use_var(vars[0]),
            p => self.read(p).vals[0],
        }
    }

    // the number of a variant, in the order of the type of the tag
    fn tag_number(&self, i: usize, k: usize) -> i128 {
        let t = self.types.tag(i);
        if t.ty == Ty::U64 { t.variants[k].1 as u64 as i128 } else { t.variants[k].1 as i128 }
    }

    // Look up the types in a pattern for the value at `path`, and collect the names in it.
    fn pattern(&self, p: &Pattern, ty: &Ty, pos: Pos, path: &mut Path, names: &mut Vec<Named>, marks: &mut Vec<Pos>) -> R<Pat> {
        let types = self.types;
        let constant = |e: &Expr| -> R<i128> {
            if let ExprKind::Var(n) = &e.kind {
                if !types.consts.contains_key(n) {
                    return err(e.pos, format!("`{n}` is not a constant (`_` takes every other value)"));
                }
            }
            if !(ty.is_int() || matches!(ty, Ty::Bool | Ty::Enum(_, Some(_)))) {
                return err(e.pos, format!("a pattern cannot compare a `{}`: give it a name, and look at it in the arm", self.show(ty)));
            }
            self.no_hidden_const(e)?;
            let (t, v) = types.const_expr(e, Some(ty), self.type_args)?;
            if t != *ty {
                return err(e.pos, format!("pattern: expected `{}`, found `{}`", self.show(ty), self.show(&t)));
            }
            Ok(match v {
                Const::Int(x) if *ty == Ty::U64 => x as u64 as i128,
                Const::Int(x) => x as i128,
                Const::Bool(b) => b as i128,
                Const::Float(_) => unreachable!("not compared"),
            })
        };
        Ok(match p {
            Pattern::Any | Pattern::Else => Pat::Any,
            // `()`
            Pattern::Value(Expr { kind: ExprKind::Block(b), .. }) if *ty == Ty::Unit && b.stmts.is_empty() && b.tail.is_none() => Pat::Any,
            Pattern::Name(n, _) if types.consts.contains_key(n) => return crate::names::constant_in_pattern(n, pos),
            Pattern::Name(n, mutable) => {
                if names.iter().any(|x| x.name == *n) {
                    return err(pos, format!("`{n}` is there twice in this pattern"));
                }
                names.push(Named { name: n.clone(), mutable: *mutable, ty: ty.clone(), path: path.clone(), pos, of: None, spot: Vec::new() });
                Pat::Any
            }
            Pattern::Value(Expr { kind: ExprKind::Str(s), .. }) if Self::is_bytes(ty) => Pat::Text(s.clone()),
            Pattern::Value(e) => {
                let x = constant(e)?;
                match ty {
                    Ty::Enum(i, _) => {
                        let k = types.tag(*i).variants.iter().position(|v| v.1 as i128 == x);
                        Pat::Variant(k.expect("a constant is one of the variants"), Vec::new())
                    }
                    _ => Pat::Range(x, x),
                }
            }
            Pattern::Range(a, b, last) => {
                if !ty.is_int() {
                    return err(pos, format!("a range is a pattern for integers, not for `{}`", self.show(ty)));
                }
                let (lo, hi) = (constant(a)?, constant(b)? - !*last as i128);
                if lo > hi {
                    return err(pos, "this range is empty");
                }
                Pat::Range(lo, hi)
            }
            Pattern::Variant(v) => {
                let to = match ty {
                    Ty::Ptr(t) => &**t,
                    t => t,
                };
                let (i, k) = match types.variant(&v.ty, &v.name, Some(to), pos)? {
                    Which::Known(i, k) if *to == types.enum_ty(i) => (i, k),
                    Which::Known(i, _) => return err(pos, format!("pattern: expected `{}`, found `{}`", self.show(ty), types.tag(i).name)),
                    Which::Open(g, _) => return err(pos, format!("pattern: expected `{}`, found `{}`", self.show(ty), types.generics[g].written())),
                };
                let info = &types.info(i).variants[k];
                self.check_fields(v, info, pos)?;
                let mut fields = Vec::new();
                for (name, p, at) in &v.fields {
                    let f = info.fields.iter().position(|f| f.name == *name).unwrap();
                    path.push((k, f));
                    let p = self.pattern(p, &info.fields[f].ty, *at, path, names, marks)?;
                    path.pop();
                    if !matches!(p, Pat::Any) {
                        fields.push((f, p));
                    }
                }
                Pat::Variant(k, fields)
            }
            Pattern::Or(ps) => {
                let mut all = Vec::new();
                let mut first: Vec<Named> = Vec::new(); // the names in the first of them
                let mut others = Vec::new();
                for (k, (p, at)) in ps.iter().enumerate() {
                    marks.push(*at);
                    let mut own = Vec::new();
                    all.push((self.pattern(p, ty, *at, path, &mut own, marks)?, *at));
                    if let Some(n) = own.iter().find(|n| names.iter().any(|x| x.name == n.name)) {
                        return err(n.pos, format!("`{}` is there twice in this pattern", n.name));
                    }
                    own.iter_mut().for_each(|n| n.of = n.of.or(Some((at.line, at.col))));
                    if k == 0 {
                        first = own;
                        continue;
                    }
                    self.same_names(&first, ps[0].1, &own, *at)?;
                    others.extend(own);
                }
                names.extend(first);
                names.extend(others);
                Pat::Or(all)
            }
        })
    }

    // Patterns joined by `|` lead to one arm: each has to give all of its names, with one type.
    fn same_names(&self, first: &[Named], first_at: Pos, own: &[Named], at: Pos) -> R<()> {
        let missing = |from: &[Named], to: &[Named]| from.iter().find(|n| !to.iter().any(|x| x.name == n.name)).map(|n| n.name.clone());
        if let Some((n, at)) = missing(first, own).map(|n| (n, at)).or(missing(own, first).map(|n| (n, first_at))) {
            return err(at, format!("patterns joined by `|` name the same values: `{n}` is missing in this one"));
        }
        for n in own {
            let x = first.iter().find(|x| x.name == n.name).unwrap();
            if x.ty != n.ty {
                return err(n.pos, format!("a name has one type in patterns joined by `|`: `{}` is `{}`, and here `{}`", n.name, self.show(&x.ty), self.show(&n.ty)));
            }
            if x.mutable != n.mutable {
                return err(n.pos, format!("`{}` is `mut` in only some of the patterns joined by `|`", n.name));
            }
        }
        Ok(())
    }

    // see `Named`
    fn spot(&self, ty: &Ty, path: &Path) -> Vec<(u32, Ty)> {
        let types = self.types;
        let mut out: Vec<(u32, Ty)> = Vec::new();
        for &(k, f) in path {
            let i = match out.last().map_or(ty, |x| &x.1) {
                Ty::Enum(i, _) => *i,
                Ty::Ptr(t) if let Ty::Enum(i, _) = **t => i,
                _ => unreachable!("values are in enums"),
            };
            let f = &types.info(i).variants[k].fields[f];
            out.push((f.offset, f.ty.clone()));
        }
        out
    }

    fn check_fields(&self, p: &VariantPat, info: &StructInfo, pos: Pos) -> R<()> {
        self.types.check_form(info, p.form, pos)?;
        let n = info.fields.len();
        if p.form == Form::Tuple && (p.fields.len() > n || p.fields.len() < n && !p.rest) {
            return err(pos, format!("`{}` has {n} value(s), {} named (`..` leaves out the last ones)", info.name, p.fields.len()));
        }
        for (k, (name, _, at)) in p.fields.iter().enumerate() {
            if !info.fields.iter().any(|f| f.name == *name) {
                return err(*at, format!("`{}` has no field `{name}`", info.name));
            }
            if p.fields[..k].iter().any(|o| o.0 == *name) {
                return err(*at, format!("`{name}` is there twice in this pattern"));
            }
        }
        match info.fields.iter().find(|f| !p.rest && !p.fields.iter().any(|b| b.0 == f.name)) {
            Some(f) => err(pos, format!("field `{}` of `{}` is not in the pattern (`..` leaves out the others)", f.name, info.name)),
            None => Ok(()),
        }
    }

    // Emit the comparisons that find the first row whose tests all hold. What the first row
    // looks at first is compared once, for all rows; then each outcome goes on with the rows
    // that are left. So a value is read only if the ones before it did not settle the arm,
    // and no value is compared twice on the same way. Ways that are left with the same rows
    // meet again.
    fn decide<'p>(&mut self, tree: &mut Tree<'p>, rows: Vec<Row<'p>>, mut known: Known, facts: Facts) -> R<()> {
        let Some((path, _)) = rows[0].tests.first().cloned() else {
            let to = tree.arrive(&rows[0], &known, || self.b.create_block());
            self.b.ins().jump(to, &[]);
            return Ok(());
        };
        let place = self.look(&mut known, &path, Some(tree.pos));
        let ty = place.ty().clone();
        let looks: Vec<Vec<(&'p Pat, Option<Pos>)>> = rows
            .iter()
            .map(|r| {
                let mut out = Vec::new();
                r.tests.iter().filter(|t| t.0 == path).for_each(|t| t.1.alternatives(None, &mut out));
                out
            })
            .collect();
        // the rows that are left when the value is one that `takes`
        let left = |takes: &dyn Fn(&Pat) -> bool| -> Vec<Row<'p>> {
            let mut out = Vec::new();
            for (row, alternatives) in rows.iter().zip(&looks) {
                if alternatives.is_empty() {
                    out.push(row.clone());
                }
                for &(p, at) in alternatives.iter().filter(|a| matches!(a.0, Pat::Any) || takes(a.0)) {
                    let mut tests = Vec::new();
                    for t in &row.tests {
                        match p {
                            _ if t.0 != path => tests.push(t.clone()),
                            Pat::Variant(k, fields) => tests.extend(fields.iter().map(|(f, p)| {
                                let mut at = path.clone();
                                at.push((*k, *f));
                                (at, p)
                            })),
                            _ => {}
                        }
                    }
                    let mut used = row.used.clone();
                    used.extend(at);
                    out.push(Row { tests, arm: row.arm, used });
                    if !matches!(p, Pat::Variant(_, fields) if !fields.is_empty()) {
                        break; // it takes the value whatever is in it
                    }
                }
            }
            out
        };
        // `x | y`: nothing to compare, and the second is never reached
        if let Some((Pat::Any, _)) = looks[0].first() {
            let rest = left(&|_| false);
            return self.decide(tree, rest, known, facts);
        }
        let with = |fact: Fact| {
            let mut all = facts.clone();
            all.push((path.clone(), fact));
            all
        };

        // the outcomes, in the order in which they are written, and one of the values of no outcome
        let mut ways: Vec<(Vec<(i128, i128)>, Vec<Row<'p>>, Facts)> = Vec::new();
        let mut others: Vec<Facts> = Vec::new();
        let mut texts: Vec<&[u8]> = Vec::new();
        if let Ty::Enum(i, _) = ty {
            let mut seen = Vec::new();
            for (p, _) in looks.iter().flatten() {
                if let Pat::Variant(k, _) = p {
                    if !seen.contains(k) {
                        seen.push(*k);
                        let x = self.tag_number(i, *k);
                        ways.push((vec![(x, x)], left(&|p| matches!(p, Pat::Variant(n, _) if n == k)), with(Fact::Variant(i, *k))));
                    }
                }
            }
            others.extend((0..self.types.tag(i).variants.len()).filter(|k| !seen.contains(k)).map(|k| with(Fact::Variant(i, k))));
        } else if Self::is_bytes(&ty) {
            for (p, _) in looks.iter().flatten() {
                if let Pat::Text(s) = p {
                    if !texts.contains(&&s[..]) {
                        texts.push(s);
                        let fact = Fact::Value(format!("\"{}\"", String::from_utf8_lossy(s)));
                        ways.push((Vec::new(), left(&|p| matches!(p, Pat::Text(t) if t == s)), with(fact)));
                    }
                }
            }
            others.push(with(Fact::Value("_".into())));
        } else {
            // cut the numbers where a pattern starts or ends
            let ranges: Vec<(i128, i128)> = looks.iter().flatten().filter_map(|(p, _)| if let Pat::Range(lo, hi) = p { Some((*lo, *hi)) } else { None }).collect();
            let mut cuts: Vec<i128> = ranges.iter().flat_map(|r| [r.0, r.1 + 1]).collect();
            cuts.sort();
            cuts.dedup();
            let takes = |r: &(i128, i128), x: i128| r.0 <= x && x <= r.1;
            let mut parts: Vec<(usize, i128, i128)> =
                cuts.windows(2).filter_map(|w| Some((ranges.iter().position(|r| takes(r, w[0]))?, w[0], w[1] - 1))).collect();
            parts.sort();
            let mut same: Vec<Vec<usize>> = Vec::new(); // the rows that take each way
            for (_, lo, hi) in parts {
                let takes = |p: &Pat| matches!(p, Pat::Range(a, b) if takes(&(*a, *b), lo));
                let key: Vec<usize> = (0..rows.len()).filter(|&r| looks[r].iter().any(|a| takes(a.0))).collect();
                let rest = left(&takes);
                match same.iter().position(|k| *k == key) {
                    Some(w) => {
                        ways[w].0.push((lo, hi));
                        ways[w].1.iter_mut().zip(rest).for_each(|(a, b)| a.used.extend(b.used));
                    }
                    None => {
                        same.push(key);
                        ways.push((vec![(lo, hi)], rest, with(Fact::Value(self.number(&ty, lo)))));
                    }
                }
            }
            let free = |x: &i128| !ranges.iter().any(|r| takes(r, *x));
            if ty == Ty::Bool {
                others.extend([0, 1].iter().filter(|x| free(x)).map(|&x| with(Fact::Value(self.number(&ty, x)))));
            } else {
                // an example (all numbers are never listed: an integer always needs a `_`)
                let (bits, signed) = ty.int_bits().unwrap();
                let (lo, hi) = if signed { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) };
                let x = [0].into_iter().chain(cuts.iter().flat_map(|&c| [c, c - 1])).find(|x| (lo..=hi).contains(x) && free(x));
                others.push(with(Fact::Value(x.map_or("_".into(), |x| self.number(&ty, x)))));
            }
        }

        let mut cases = Vec::new();
        let mut blocks = Vec::new(); // of the texts
        for (ranges, rows, facts) in ways {
            let to = self.way(tree, rows, &known, facts);
            blocks.push(to);
            cases.extend(ranges.into_iter().map(|(lo, hi)| Case { lo, hi, to }));
        }
        let rest = left(&|_| false);
        let any = match (rest.first(), others.is_empty()) {
            // a last `_` also takes what is no variant
            (Some(r), done) if !done || r.tests.is_empty() => {
                // `A | B`: all that is left for these rows
                let here = |f: &Facts| self.missing(&path, f);
                let fact = Fact::Value(others.iter().map(here).collect::<Vec<_>>().join(" | "));
                Some(self.way(tree, rest, &known, with(fact)))
            }
            (_, true) => None,
            (_, false) if path.is_empty() && !matches!(ty, Ty::Enum(..) | Ty::Bool) => {
                return err(tree.pos, format!("a `match` on `{}` needs an arm `_ => ..` for all other values", self.show(&ty)));
            }
            (_, false) => {
                others.iter().for_each(|f| tree.missing.push(self.missing(&Vec::new(), f)));
                None
            }
        };
        if let Place::Popped(p) = &place {
            let to = |tag| cases.iter().find(|c| c.lo == tag).map(|c| c.to).or(any).unwrap_or(tree.blocks[0]); // (or there is an error)
            self.branch_popped(p, to(1), to(0));
            return Ok(());
        }
        if Self::is_bytes(&ty) {
            let s = self.read(&place);
            let cases: Vec<_> = texts.into_iter().zip(blocks).collect();
            self.dispatch_text(&s, &cases, any.unwrap_or(tree.blocks[0])); // (or there is an error)
            return Ok(());
        }
        // Without `_` all values are handled, so what is not any of the others is the last.
        // With --debug the tag of an enum is checked: memory may hold anything.
        let invalid = (any.is_none() && self.host.checks.is_some() && ty != Ty::Bool).then(|| self.b.create_block());
        let default = invalid.or(any).unwrap_or(cases.last().unwrap().to);
        cases.retain(|c| c.to != default);
        let (x, tag) = match &ty {
            Ty::Enum(i, _) => (self.read_tag(&place), self.types.tag(*i).ty.clone()),
            t => (self.read(&place).vals[0], t.clone()),
        };
        self.dispatch(x, &tag, cases, default);
        if let (Some(block), Some(c)) = (invalid, &self.host.checks) {
            let failed = c.match_failed;
            self.b.set_cold_block(block);
            self.b.switch_to_block(block);
            let x = self.widen(&tag, x);
            self.call_host(failed, &[x]);
            self.b.ins().trap(ir::TrapCode::unwrap_user(1)); // it does not return
        }
        Ok(())
    }

    // Where to go with these rows: into the arm of the first if it has no tests left,
    // otherwise to a block that goes on with them.
    fn way<'p>(&mut self, tree: &mut Tree<'p>, rows: Vec<Row<'p>>, known: &Known, facts: Facts) -> ir::Block {
        if rows[0].tests.is_empty() {
            return tree.arrive(&rows[0], known, || self.b.create_block());
        }
        if let Some(block) = tree.shared(&rows, known) {
            return block;
        }
        let block = self.b.create_block();
        tree.nodes.push(Node { block, rows, known: known.clone(), facts });
        block
    }

    // The value at `path`; of a pointer to an enum: the enum. `check`: with --debug, check
    // the pointers on the way (not needed again once they were followed).
    fn look(&mut self, known: &mut Known, path: &[(usize, usize)], check: Option<Pos>) -> Place {
        if let Some(k) = known.iter().find(|k| k.0 == path) {
            return k.1.clone();
        }
        let (&at, up) = path.split_last().expect("the whole value is known");
        let from = self.look(known, up, check);
        let place = self.value_in(&from, at);
        let place = match (place.ty().clone(), check) {
            (Ty::Ptr(t), Some(pos)) if matches!(*t, Ty::Enum(..)) => self.follow(place, pos),
            (Ty::Ptr(t), None) if matches!(*t, Ty::Enum(..)) => Place::Mem { ty: *t, addr: self.read(&place).vals[0], off: 0, ro: None },
            _ => place,
        };
        if matches!(place.ty(), Ty::Enum(..)) {
            known.push((path.to_vec(), place.clone()));
        }
        place
    }

    // one value of a variant (`at`: its number, and the one of the value)
    fn value_in(&mut self, from: &Place, at: (usize, usize)) -> Place {
        let types = self.types;
        let &Ty::Enum(i, _) = from.ty() else { unreachable!("values are in enums") };
        let f = &types.info(i).variants[at.0].fields[at.1];
        match from {
            Place::Popped(p) => Place::Val(self.popped_value(p)),
            Place::Mem { addr, off, ro, .. } => Place::Mem { ty: f.ty.clone(), addr: *addr, off: off + f.offset, ro: ro.clone() },
            p => {
                let slots = self.read(p).vals.split_off(1);
                let mut leaves = Vec::new();
                types.leaves(&f.ty, f.offset, &mut leaves);
                let vals = leaves.into_iter().map(|(off, t)| self.unpack(i, &slots, off, t)).collect();
                Place::Val(V { ty: f.ty.clone(), vals })
            }
        }
    }

    fn number(&self, ty: &Ty, x: i128) -> String {
        if *ty == Ty::Bool { (x != 0).to_string() } else { x.to_string() }
    }

    // a pattern for what no arm handles
    fn missing(&self, path: &Path, facts: &Facts) -> String {
        let (i, k) = match facts.iter().find(|f| f.0 == *path) {
            None => return "_".into(),
            Some((_, Fact::Value(x))) => return x.clone(),
            Some((_, Fact::Variant(i, k))) => (*i, *k),
        };
        let info = &self.types.info(i).variants[k];
        let mut parts = Vec::new();
        let mut looked = false;
        for (f, field) in info.fields.iter().enumerate() {
            let mut at = path.clone();
            at.push((k, f));
            let known = facts.iter().any(|x| x.0 == at);
            looked |= known;
            let value = self.missing(&at, facts);
            if field.name.starts_with(|c: char| c.is_ascii_digit()) {
                parts.push(value);
            } else if known {
                parts.push(format!("{}: {value}", field.name));
            }
        }
        match info.fields.first() {
            Some(f) if looked && f.name == "0" => format!("{}({})", info.name, parts.join(", ")),
            Some(_) if looked => format!("{} {{ {}{} }}", info.name, parts.join(", "), if parts.len() < info.fields.len() { ", .." } else { "" }),
            _ => info.name.clone(),
        }
    }

    pub(super) fn dispatch_numbers(&mut self, x: Value, cases: Vec<(i128, ir::Block)>, default: ir::Block) {
        self.dispatch(x, &Ty::I64, cases.into_iter().map(|(n, to)| Case { lo: n, hi: n, to }).collect(), default);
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

    // Start an arm, with its names. A plain name gets the value that is there when the arm starts;
    // `mut name` is the place itself, so that assigning to it changes the enum. With `copies`
    // (`let .. else`) all are variables of their own, and `mut` is an error.
    fn enter_arm(&mut self, names: &[Named], mut entries: Vec<Entry>, pos: Pos, copies: bool) -> R<HashMap<String, Local>> {
        let mut out = HashMap::new();
        if entries.len() == 1 {
            let mut e = entries.remove(0);
            self.enter(e.block);
            self.at_line(pos);
            for n in e.names.iter().map(|&n| &names[n]) {
                let (is_address, vals) = self.name_value(n, &mut e.known, copies, false)?;
                out.insert(n.name.clone(), self.name_local(n, is_address, &vals));
            }
            return Ok(out);
        }
        // each entry hands the values to the arm (of a `mut` name: the address)
        let arm = self.b.create_block();
        let first: Vec<&Named> = entries[0].names.iter().map(|&n| &names[n]).collect();
        for n in &first {
            let leaves = if n.mutable { vec![(0, types::I64)] } else { self.types.leaf_list(&n.ty) };
            leaves.into_iter().for_each(|(_, t)| _ = self.b.append_block_param(arm, t));
        }
        for mut e in entries {
            self.enter(e.block);
            self.at_line(pos);
            let mut args = Vec::new();
            for &n in &e.names {
                let (_, vals) = self.name_value(&names[n], &mut e.known, copies, true)?;
                args.extend(vals.into_iter().map(BlockArg::Value));
            }
            self.b.ins().jump(arm, &args);
        }
        self.enter(arm);
        let vals = self.b.block_params(arm).to_vec();
        let mut at = 0;
        for n in first {
            let len = if n.mutable { 1 } else { self.types.leaf_list(&n.ty).len() };
            out.insert(n.name.clone(), self.name_local(n, n.mutable, &vals[at..at + len]));
            at += len;
        }
        Ok(out)
    }

    // The value for a name, or (true) the address of its place, if it is `mut` and the value is in
    // memory. `in_memory`: if it is not, it is put there.
    fn name_value(&mut self, n: &Named, known: &mut Known, copies: bool, in_memory: bool) -> R<(bool, Vec<Value>)> {
        let (&at, up) = n.path.split_last().expect("names are inside a variant");
        let from = self.look(known, up, None);
        Ok(match self.value_in(&from, at) {
            _ if copies && n.mutable => {
                let x = &n.name;
                return err(n.pos, format!("no `mut` in the pattern of a `let .. else`: `{x}` is a copy, so write `let mut {x} = {x};` after it"));
            }
            Place::Mem { ro: Some(v), .. } if n.mutable => {
                return err(n.pos, format!("`{}` cannot be `mut`: declare `{v}` with `{}`", n.name, self.how_mutable(&v)));
            }
            Place::Mem { addr, off, .. } if n.mutable => (true, vec![self.b.ins().iadd_imm_s(addr, off as i64)]),
            // (`mut` in a value that is in no variable: a variable of its own as well)
            p => {
                let v = self.read(&p);
                if n.mutable && in_memory { (true, vec![self.put_in_slot(v)]) } else { (false, v.vals) }
            }
        })
    }

    fn name_local(&mut self, n: &Named, is_address: bool, vals: &[Value]) -> Local {
        if is_address {
            return Local { ty: n.ty.clone(), vars: Vec::new(), mutable: true, mem: Some(vals[0]), element: true, func: None, open: Open::Firm };
        }
        self.bind(&n.name, &n.ty, vals, n.mutable)
    }

    // The type of the first arm that has one of its own, when nothing is expected.
    fn type_of_arms(&mut self, arms: &[Arm], names: &[Vec<Named>]) -> Option<Ty> {
        if arms.first().is_none_or(|a| !self.flexible(&a.body)) {
            return None; // the first arm gives it
        }
        for (arm, names) in arms.iter().zip(names).filter(|(a, _)| !matches!(&a.body.kind, ExprKind::Block(b) if !b.stmts.is_empty())) {
            let local = |n: &Named| (n.name.clone(), Local { ty: n.ty.clone(), vars: Vec::new(), mutable: false, mem: None, element: false, func: None, open: Open::Firm });
            self.scopes.push(names.iter().map(local).collect());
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
        let (i, k) = match types.variant(&x.ty, &x.name, Some(ty), pos)? {
            Which::Known(i, k) if *ty == types.enum_ty(i) => (i, k),
            Which::Known(i, _) => return self.mismatch(pos, ty, &types.enum_ty(i)),
            Which::Open(g, _) => return err(pos, format!("static initializer: expected `{}`, found `{}`", types.show(ty), types.generics[g].written())),
        };
        let (tag, _) = types.size_align(&types.tag(i).ty);
        self.put(off, &types.tag(i).variants[k].1.to_le_bytes()[..tag as usize]);
        let info = &types.info(i).variants[k];
        for (f, (_, e)) in types.variant_fields(info, x.form, &x.fields, x.rest, pos)?.into_iter().zip(&x.fields) {
            self.value(e, &info.fields[f].ty, off + info.fields[f].offset)?;
        }
        Ok(())
    }
}
