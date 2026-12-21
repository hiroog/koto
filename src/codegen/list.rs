// Vec<T>, an array that grows, and the comparison of text.
//
// A `Vec<T>` is three values: the address of the first element, their number, and the number
// for which there is memory. It is copied like a struct: two copies share the elements.
use super::*;

// where the compared text is short, it is compared without a call
const INLINE_TEXT: usize = 32;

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
        let want = match name {
            "push" => 1,
            "pop" => 0,
            _ => return err(pos, format!("a `Vec` has `.push(x)` and `.pop()`, no `.{name}()`")),
        };
        if args.len() != want {
            return err(pos, format!("`{name}` takes {want} argument(s), {} given", args.len()));
        }
        if !Self::is_place(base) {
            return err(base.pos, format!("`{name}` needs a variable, a field or an element"));
        }
        let Some(place) = self.place(base)? else { return Ok(V::never()) };
        let place = if let Ty::Ptr(_) = place.ty() { self.follow(place, pos) } else { place };
        let Ty::List(elem) = place.ty().clone() else { unreachable!("see is_list") };
        self.assignable(&place, base.pos, pos)?;
        let (size, _) = self.types.size_align(&elem);
        let [ptr, len, cap] = [0, 1, 2].map(|k| Self::list_part(&place, k));

        if name == "pop" {
            let n = self.read(&len).vals[0];
            let last = self.b.ins().iadd_imm_s(n, -1);
            self.check_index(last, n, false, pos);
            self.write(&len, &V::one(Ty::I64, last));
            let p = self.read(&ptr).vals[0];
            let byte = self.b.ins().imul_imm_s(last, size as i64);
            let addr = self.b.ins().iadd(p, byte);
            return Ok(self.read(&Place::Mem { ty: *elem, addr, off: 0, ro: None }));
        }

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
        self.write(&Place::Mem { ty: *elem, addr, off: 0, ro: None }, &x);
        let n = self.b.ins().iadd_imm_s(n, 1);
        self.write(&len, &V::one(Ty::I64, n));
        Ok(V::unit())
    }

    // one of the three values
    fn list_part(list: &Place, k: usize) -> Place {
        match list {
            Place::Vars { vars, mutable, name, .. } => Place::Vars { ty: Ty::I64, vars: vec![vars[k]], mutable: *mutable, name: name.clone() },
            Place::Mem { addr, off, ro, .. } => Place::Mem { ty: Ty::I64, addr: *addr, off: off + 8 * k as u32, ro: ro.clone() },
            Place::Val(v) => Place::Val(V::one(Ty::I64, v.vals[k])),
            Place::Lane { .. } => unreachable!("lanes are scalars"),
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
    fn compares_as_bytes(t: &Ty) -> bool {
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

    // Are the bytes at `p` those of `text`? Up to 32 bytes: compared 8, 4, 2 or 1 at a time.
    // The last piece may overlap the one before it.
    fn has_bytes(&mut self, p: Value, text: &[u8]) -> Value {
        if text.len() > INLINE_TEXT {
            let id = string_data(self.module, text);
            let gv = self.module.declare_data_in_func(id, self.b.func);
            let q = self.b.ins().symbol_value(types::I64, gv);
            let n = self.b.ins().iconst(types::I64, text.len() as i64);
            return self.call_host(self.host.same, &[p, q, n]).unwrap();
        }
        let size = [8, 4, 2, 1].into_iter().find(|&s| s <= text.len()).expect("not empty");
        let mut pieces: Vec<(usize, usize)> = (0..text.len() / size).map(|k| (k * size, size)).collect();
        match text.len() % size {
            0 => {}
            1 => pieces.push((text.len() - 1, 1)),
            _ => pieces.push((text.len() - size, size)),
        }
        let mut differ: Option<Value> = None;
        for &(at, size) in &pieces {
            let mut bits = [0; 8];
            bits[..size].copy_from_slice(&text[at..at + size]);
            let t = ir::Type::int(size as u16 * 8).unwrap();
            let x = self.b.ins().load(t, mem(), p, at as i32);
            let want = self.b.ins().iconst(t, i64::from_le_bytes(bits));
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
