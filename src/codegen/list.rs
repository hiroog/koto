// Vec<T>, an array that grows, and the comparison of text.
//
// A `Vec<T>` is three values: the address of the first element, their number, and the number
// for which there is memory. It is copied like a struct: two copies share the elements.
use super::*;

// where the compared text is short, it is compared without a call
const INLINE_TEXT: usize = 32;

// `v.pop()` before it is known whether there is an element: `Place::Popped`. What looks at the
// `Option` compares the length once; no tag is made only to be compared again.
#[derive(Clone, PartialEq)]
pub(super) struct Popped {
    pub ty: Ty, // Option<T>
    elem: Ty,
    len: Place,
    n: Value,    // the length
    last: Value, // n - 1
    addr: Value, // of the last element, if there is one
}

impl FnCx<'_, '_> {
    // ---- Vec<T>

    // `Vec::new()`, `Vec::with_capacity(n)`
    pub(super) fn new_list(&mut self, x: &VariantLit, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let given = |n: usize| x.form == Form::Tuple && x.fields.len() == n;
        if !(x.name == "new" && given(0) || x.name == "with_capacity" && given(1)) {
            return err(pos, "a `Vec` is made by `Vec::new()` or `Vec::with_capacity(n)`");
        }
        let Some(ty @ Ty::List(elem)) = exp else {
            return err(pos, "the type of the elements is not known here: write `let mut v: Vec<T> = Vec::new();`");
        };
        let zero = self.b.ins().iconst(types::I64, 0);
        let Some((_, n)) = x.fields.first() else { return Ok(V { ty: ty.clone(), vals: vec![zero; 3] }) };
        let v = val!(self, n, Some(&Ty::I64));
        if !v.ty.is_int() {
            return err(n.pos, format!("the capacity must be an integer, found `{}`", self.show(&v.ty)));
        }
        let n = self.widen(&v.ty, v.vals[0]);
        let (size, _) = self.types.size_align(elem);
        let bytes = self.b.ins().imul_imm_s(n, size as i64);
        let p = self.call_host(self.host.alloc, &[bytes]).unwrap();
        Ok(V { ty: ty.clone(), vals: vec![p, zero, n] })
    }

    // Is `base.name(..)` a method of a `Vec`? (Otherwise it calls a function pointer.)
    pub(super) fn is_list(&self, base: &Expr) -> bool {
        match self.type_of(base) {
            Some(Ty::Ptr(t)) => matches!(*t, Ty::List(_)),
            t => matches!(t, Some(Ty::List(_))),
        }
    }

    // `v.push(x)`, `v.pop()`, for a `Vec` or a pointer to one
    pub(super) fn list_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<V> {
        if name == "format" {
            return self.format_to_list(base, args, pos);
        }
        let want = match name {
            "push" | "append" => 1,
            "pop" => 0,
            _ => return err(pos, format!("a `Vec` has `.push(x)`, `.append(s)`, `.format(\"..\", ..)` and `.pop()`, no `.{name}()`")),
        };
        if args.len() != want {
            return err(pos, format!("`{name}` takes {want} argument(s), {} given", args.len()));
        }
        if name == "pop" {
            return Ok(match self.popped(base, pos)? {
                Some(p) => self.take_popped(&p),
                None => V::never(),
            });
        }
        let Some((place, elem)) = self.list_place(base, name, pos)? else { return Ok(V::never()) };
        if name == "append" {
            return self.append(&place, elem, &args[0], pos);
        }
        let (size, _) = self.types.size_align(&elem);
        let [ptr, len, cap] = [0, 1, 2].map(|k| Self::list_part(&place, k));

        // the value first: it may use or change the `Vec`
        let x = val!(self, &args[0], Some(&elem));
        self.expect_ty(args[0].pos, &elem, &x.ty, "argument of `push`")?;
        let n = self.read(&len).vals[0];
        let room = self.read(&cap).vals[0];
        let old = self.read(&ptr).vals[0];
        let (grow, store) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(store, types::I64);
        self.b.set_cold_block(grow);
        let fits = self.b.ins().icmp(IntCC::SignedLessThan, n, room);
        self.b.ins().brif(fits, store, &[BlockArg::Value(old)], grow, &[]);

        // no room: twice as much memory (at first a cache line, or 4 elements)
        self.b.switch_to_block(grow);
        let twice = self.b.ins().iadd(room, room);
        let least = self.b.ins().iconst(types::I64, (64 / size.max(1) as i64).max(4));
        let room = self.b.ins().smax(twice, least);
        let used = self.b.ins().imul_imm_s(n, size as i64);
        let bytes = self.b.ins().imul_imm_s(room, size as i64);
        let new = self.call_host(self.host.grow, &[old, used, bytes]).unwrap();
        self.write(&ptr, &V::one(Ty::I64, new));
        self.write(&cap, &V::one(Ty::I64, room));
        self.b.ins().jump(store, &[BlockArg::Value(new)]);

        self.b.switch_to_block(store);
        // in registers the variable has it; in memory it need not be read again
        let p = if let Place::Vars { .. } = ptr { self.read(&ptr).vals[0] } else { self.b.block_params(store)[0] };
        let byte = self.b.ins().imul_imm_s(n, size as i64);
        let addr = self.b.ins().iadd(p, byte);
        self.write(&Place::Mem { ty: elem, addr, off: 0, ro: None }, &x);
        let n = self.b.ins().iadd_imm_s(n, 1);
        self.write(&len, &V::one(Ty::I64, n));
        Ok(V::unit())
    }

    // `v.append(s)`: all elements of a slice. It may be one of `v` itself: where the memory is
    // moved, the old one is given back only after they are copied.
    fn append(&mut self, list: &Place, elem: Ty, s: &Expr, pos: Pos) -> R<V> {
        let (size, _) = self.types.size_align(&elem);
        let short = match &s.kind {
            ExprKind::Str(t) if elem == Ty::U8 && t.len() <= INLINE_TEXT => Some(t),
            _ => None,
        };
        let from = match short {
            Some(_) => None,
            None => {
                let want = Ty::Slice(Box::new(elem));
                let v = self.arg(s, Some(&want))?;
                if self.term {
                    return Ok(V::never());
                }
                self.expect_ty(s.pos, &want, &v.ty, "argument of `append`")?;
                Some((v.vals[0], v.vals[1]))
            }
        };
        let more = match (from, short) {
            (Some((_, n)), _) => n,
            (None, t) => self.b.ins().iconst(types::I64, t.map_or(0, |t| t.len()) as i64),
        };
        if let (Some((p, n)), true) = (from, self.host.checks.is_some()) {
            let zero = self.b.ins().iconst(types::I64, 0);
            self.check_range(p, zero, Some(n), None, size, pos);
        }
        let [ptr, len, cap] = [0, 1, 2].map(|k| Self::list_part(list, k));
        let n = self.read(&len).vals[0];
        let room = self.read(&cap).vals[0];
        let old = self.read(&ptr).vals[0];
        let all = self.b.ins().iadd(n, more);
        let [grow, copy, done] = [(); 3].map(|_| self.b.create_block());
        self.b.append_block_param(copy, types::I64);
        self.b.set_cold_block(grow);
        let fits = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, all, room);
        self.b.ins().brif(fits, copy, &[BlockArg::Value(old)], grow, &[]);

        // no room: twice as much memory as for `push`, or as much as it takes
        self.b.switch_to_block(grow);
        let twice = self.b.ins().iadd(room, room);
        let least = self.b.ins().iconst(types::I64, (64 / size.max(1) as i64).max(4));
        let room = self.b.ins().smax(twice, least);
        let room = self.b.ins().smax(room, all);
        let used = self.b.ins().imul_imm_s(n, size as i64);
        let bytes = self.b.ins().imul_imm_s(room, size as i64);
        let new = match from {
            None => self.call_host(self.host.grow, &[old, used, bytes]).unwrap(),
            Some((p, m)) => {
                let m = self.b.ins().imul_imm_s(m, size as i64);
                let name = if self.host.checks.is_some() { "koto_debug_join" } else { "koto_join" };
                self.call_runtime(name, &[old, used, bytes, p, m], &[types::I64]).unwrap()
            }
        };
        self.write(&ptr, &V::one(Ty::I64, new));
        self.write(&cap, &V::one(Ty::I64, room));
        match from {
            None => self.b.ins().jump(copy, &[BlockArg::Value(new)]),
            Some(_) => self.b.ins().jump(done, &[]),
        };

        self.b.switch_to_block(copy);
        let p = self.b.block_params(copy)[0];
        let byte = self.b.ins().imul_imm_s(n, size as i64);
        let to = self.b.ins().iadd(p, byte);
        match (from, short) {
            (Some((p, m)), _) => {
                let m = self.b.ins().imul_imm_s(m, size as i64);
                self.call_runtime("koto_copy", &[to, p, m], &[]);
            }
            (None, t) => {
                for (at, t, bits) in Self::pieces(t.map_or(&[], |t| &t[..])) {
                    let x = self.b.ins().iconst(t, bits);
                    self.b.ins().store(mem(), x, to, at);
                }
            }
        }
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        self.write(&len, &V::one(Ty::I64, all));
        Ok(V::unit())
    }

    // `v.format("{}: {}", a, b)`: text at the end of a `Vec<u8>`, by one call of the runtime
    fn format_to_list(&mut self, base: &Expr, args: &[Expr], pos: Pos) -> R<V> {
        let Some((list, elem)) = self.list_place(base, "format", pos)? else { return Ok(V::never()) };
        if elem != Ty::U8 {
            return err(pos, format!("`format` writes text into a `Vec<u8>`, found `{}`", self.show(list.ty())));
        }
        if !args.first().is_some_and(|a| self.starts_format(a)) {
            return err(pos, "write `v.format(\"..\", values..)`: the text is a string literal (`v.append(s)` adds a `[u8]`)");
        }
        let Some(Text { desc, vals, nested }) = self.formatted(args, pos)? else { return Ok(V::never()) };
        let name = match (self.host.checks.is_some(), nested) {
            (false, false) => "koto_append_format",
            (false, true) => "koto_append_format_nested",
            (true, false) => "koto_debug_append_format",
            (true, true) => "koto_debug_append_format_nested",
        };
        if let Place::Mem { addr, off, .. } = list {
            let at = self.b.ins().iadd_imm_s(addr, off as i64);
            self.call_runtime(name, &[at, desc, vals], &[]);
        } else {
            // it lives in registers: in memory only for the call
            let v = self.read(&list);
            let ss = self.spill(&v);
            let at = self.b.ins().stack_addr(types::I64, ss, 0);
            self.call_runtime(name, &[at, desc, vals], &[]);
            let v = self.unspill(&v.ty, ss);
            self.write(&list, &v);
        }
        Ok(V::unit())
    }

    // a function of the runtime that only the programs which use it refer to
    pub(super) fn call_runtime(&mut self, name: &str, args: &[Value], ret: &[ir::Type]) -> Option<Value> {
        let mut sig = self.module.make_signature();
        sig.params.extend(args.iter().map(|_| AbiParam::new(types::I64)));
        sig.returns.extend(ret.iter().map(|&t| AbiParam::new(t)));
        let id = self.module.declare_function(name, Linkage::Import, &sig).unwrap();
        self.call_host(id, args)
    }

    // the `Vec` that the method `name` changes, and the type of its elements; None if the code
    // there does not go on
    fn list_place(&mut self, base: &Expr, name: &str, pos: Pos) -> R<Option<(Place, Ty)>> {
        if !Self::is_place(base) {
            return err(base.pos, format!("`{name}` needs a variable, a field or an element"));
        }
        let Some(place) = self.place(base)? else { return Ok(None) };
        let place = if let Ty::Ptr(_) = place.ty() { self.follow(place, pos) } else { place };
        let Ty::List(elem) = place.ty().clone() else { unreachable!("see is_list") };
        self.assignable(&place, base.pos, pos)?;
        Ok(Some((place, *elem)))
    }

    // ---- `v.pop()`

    // the `v` of `v.pop()`
    pub(super) fn pop_of<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        let ExprKind::CallPtr(f, args) = &e.kind else { return None };
        match &f.kind {
            ExprKind::Field(v, m) if m == "pop" && args.is_empty() && self.is_list(v) => Some(v),
            _ => None,
        }
    }

    // What `v.pop()` gives. Nothing is taken yet: see `branch_popped`.
    pub(super) fn popped(&mut self, v: &Expr, pos: Pos) -> R<Option<Popped>> {
        let Some((place, elem)) = self.list_place(v, "pop", pos)? else { return Ok(None) };
        let ty = self.types.option_of(elem.clone(), pos)?;
        let (size, _) = self.types.size_align(&elem);
        let [ptr, len] = [0, 1].map(|k| Self::list_part(&place, k));
        let n = self.read(&len).vals[0];
        let p = self.read(&ptr).vals[0];
        let last = self.b.ins().iadd_imm_s(n, -1);
        let byte = self.b.ins().imul_imm_s(last, size as i64);
        let addr = self.b.ins().iadd(p, byte);
        Ok(Some(Popped { ty, elem, len, n, last, addr }))
    }

    // Go to `some` with one element less, or to `none` if there is none.
    pub(super) fn branch_popped(&mut self, p: &Popped, some: ir::Block, none: ir::Block) {
        let take = self.b.create_block();
        self.b.ins().brif(p.n, take, &[], none, &[]);
        self.b.switch_to_block(take);
        self.write(&p.len, &V::one(Ty::I64, p.last));
        self.b.ins().jump(some, &[]);
    }

    // the element (in the code that `some` leads to)
    pub(super) fn popped_value(&mut self, p: &Popped) -> V {
        self.read(&Place::Mem { ty: p.elem.clone(), addr: p.addr, off: 0, ro: None })
    }

    // the whole `Option<T>` as a value
    pub(super) fn take_popped(&mut self, p: &Popped) -> V {
        let Ty::Enum(i, _) = p.ty else { unreachable!("an Option") };
        let [some, none, done] = [(); 3].map(|_| self.b.create_block());
        for (_, t) in self.types.leaf_list(&p.ty) {
            self.b.append_block_param(done, t);
        }
        self.branch_popped(p, some, none);
        for (k, block) in [none, some].into_iter().enumerate() {
            self.b.switch_to_block(block);
            let v = if k == 1 { self.popped_value(p).vals } else { Vec::new() };
            let leaves = self.types.variant_leaves(&self.types.info(i).variants[k]);
            let v = self.pack(i, k, &leaves, &v);
            let args: Vec<BlockArg> = v.vals.into_iter().map(BlockArg::Value).collect();
            self.b.ins().jump(done, &args);
        }
        self.b.switch_to_block(done);
        V { ty: p.ty.clone(), vals: self.b.block_params(done).to_vec() }
    }

    // one of the three values
    fn list_part(list: &Place, k: usize) -> Place {
        match list {
            Place::Vars { vars, mutable, name, .. } => Place::Vars { ty: Ty::I64, vars: vec![vars[k]], mutable: *mutable, name: name.clone() },
            Place::Mem { addr, off, ro, .. } => Place::Mem { ty: Ty::I64, addr: *addr, off: off + 8 * k as u32, ro: ro.clone() },
            Place::Val(v) => Place::Val(V::one(Ty::I64, v.vals[k])),
            Place::Lane { .. } | Place::Popped(_) => unreachable!("no `Vec`"),
        }
    }

    // `v.ptr`, `v.len` (which can be assigned: `v.len = 0` empties it), `v.cap`
    pub(super) fn list_field(&mut self, list: Place, name: &str, pos: Pos) -> R<Place> {
        let Ty::List(elem) = list.ty().clone() else { unreachable!("a Vec") };
        let (k, ty) = match name {
            "ptr" => (0, Ty::Ptr(elem)),
            "len" => return Ok(Self::list_part(&list, 1)),
            "cap" => (2, Ty::I64),
            _ => return err(pos, format!("a `Vec` has `.ptr`, `.len` and `.cap`, no `{name}`")),
        };
        let v = self.read(&Self::list_part(&list, k));
        Ok(Place::Val(V { ty, vals: v.vals }))
    }

    // ---- text

    // do these elements have the same value exactly if they have the same bytes?
    pub(super) fn compares_as_bytes(t: &Ty) -> bool {
        t.is_int() || matches!(t, Ty::Bool | Ty::Ptr(_) | Ty::FnPtr(..) | Ty::Enum(_, Some(_)))
    }

    // `a == b` for slices: the same number of elements, and all equal
    pub(super) fn same_slices(&mut self, a: &V, b: &V, pos: Pos) -> R<Value> {
        let Ty::Slice(elem) = &a.ty else { unreachable!("slices") };
        if !Self::compares_as_bytes(elem) {
            return err(pos, format!("slices of `{}` cannot be compared with `==` (write a function)", self.show(elem)));
        }
        let (size, _) = self.types.size_align(elem);
        let (more, done) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(done, types::I8);
        let same = self.b.ins().icmp(IntCC::Equal, a.vals[1], b.vals[1]);
        self.b.ins().brif(same, more, &[], done, &[BlockArg::Value(same)]);
        self.b.switch_to_block(more);
        let bytes = self.b.ins().imul_imm_s(a.vals[1], size as i64);
        let same = self.call_host(self.host.same, &[a.vals[0], b.vals[0], bytes]).unwrap();
        self.b.ins().jump(done, &[BlockArg::Value(same)]);
        self.b.switch_to_block(done);
        Ok(self.b.block_params(done)[0])
    }

    // `a < b` for text: by the bytes, by one call of the runtime
    pub(super) fn text_order(&mut self, cc: IntCC, a: &V, b: &V) -> Value {
        let order = self.call_runtime("koto_order", &[a.vals[0], a.vals[1], b.vals[0], b.vals[1]], &[types::I64]).unwrap();
        self.b.ins().icmp_imm_s(cc, order, 0)
    }

    // `s == "text"`
    pub(super) fn is_text(&mut self, s: &V, text: &[u8]) -> Value {
        let same = self.b.ins().icmp_imm_s(IntCC::Equal, s.vals[1], text.len() as i64);
        if text.is_empty() {
            return same;
        }
        let (more, done) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(done, types::I8);
        self.b.ins().brif(same, more, &[], done, &[BlockArg::Value(same)]);
        self.b.switch_to_block(more);
        let same = self.has_bytes(s.vals[0], text);
        self.b.ins().jump(done, &[BlockArg::Value(same)]);
        self.b.switch_to_block(done);
        self.b.block_params(done)[0]
    }

    // A short text as numbers of 8, 4, 2 or 1 bytes: where each is, its type and its value.
    // The last one may overlap the one before it.
    fn pieces(text: &[u8]) -> Vec<(i32, ir::Type, i64)> {
        let Some(size) = [8, 4, 2, 1].into_iter().find(|&s| s <= text.len()) else { return Vec::new() };
        let mut pieces: Vec<(usize, usize)> = (0..text.len() / size).map(|k| (k * size, size)).collect();
        match text.len() % size {
            0 => {}
            1 => pieces.push((text.len() - 1, 1)),
            _ => pieces.push((text.len() - size, size)),
        }
        let number = |(at, size): (usize, usize)| {
            let mut bits = [0; 8];
            bits[..size].copy_from_slice(&text[at..at + size]);
            (at as i32, ir::Type::int(size as u16 * 8).unwrap(), i64::from_le_bytes(bits))
        };
        pieces.into_iter().map(number).collect()
    }

    // Are the bytes at `p` those of `text`? Up to 32 bytes: compared without a call.
    fn has_bytes(&mut self, p: Value, text: &[u8]) -> Value {
        if text.len() > INLINE_TEXT {
            let gv = self.text_data(text);
            let q = self.b.ins().symbol_value(types::I64, gv);
            let n = self.b.ins().iconst(types::I64, text.len() as i64);
            return self.call_host(self.host.same, &[p, q, n]).unwrap();
        }
        let pieces = Self::pieces(text);
        let mut differ: Option<Value> = None;
        for &(at, t, bits) in &pieces {
            let x = self.b.ins().load(t, mem(), p, at);
            let want = self.b.ins().iconst(t, bits);
            if pieces.len() == 1 {
                return self.b.ins().icmp(IntCC::Equal, x, want);
            }
            let mut d = self.b.ins().bxor(x, want);
            if t != types::I64 {
                d = self.b.ins().uextend(types::I64, d);
            }
            differ = Some(match differ {
                Some(old) => self.b.ins().bor(old, d),
                None => d,
            });
        }
        self.b.ins().icmp_imm_s(IntCC::Equal, differ.unwrap(), 0)
    }

    // Go to the block of the text that `s` is: first by its length, then by comparing it
    // with those of that length, in the order in which they are written.
    pub(super) fn dispatch_text(&mut self, s: &V, cases: &[(&[u8], ir::Block)], default: ir::Block) {
        let mut lengths: Vec<(usize, ir::Block)> = Vec::new();
        for (text, to) in cases {
            if !lengths.iter().any(|l| l.0 == text.len()) {
                lengths.push((text.len(), if text.is_empty() { *to } else { self.b.create_block() }));
            }
        }
        let by_length = lengths.iter().map(|&(n, to)| (n as i128, to)).collect();
        self.dispatch_numbers(s.vals[1], by_length, default);
        for (n, block) in lengths.into_iter().filter(|l| l.0 > 0) {
            self.b.switch_to_block(block);
            let mut left = cases.iter().filter(|c| c.0.len() == n).peekable();
            while let Some((text, to)) = left.next() {
                let same = self.has_bytes(s.vals[0], text);
                let next = if left.peek().is_some() { self.b.create_block() } else { default };
                self.b.ins().brif(same, *to, &[], next, &[]);
                if next != default {
                    self.b.switch_to_block(next);
                }
            }
        }
    }
}
