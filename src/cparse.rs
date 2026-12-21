// Reads the declarations in preprocessed C (the output of `cl /E`): types, functions, enum
// values and initialized constants. Bodies and everything else are skipped, and so is a
// declaration that it cannot read: the names in it are then simply not known.
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum T<'a> {
    Id(&'a str),
    Num(&'a str),
    Str(&'a str), // the text between the quotes
    Chr(&'a str),
    P(&'a str),
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CTy<'a> {
    Void,
    Int(u8, bool), // bytes, signed
    Char,
    Bool,
    Float(u8),
    Ptr(Box<CTy<'a>>),
    Arr(Box<CTy<'a>>, u64),
    Fn(Box<CFn<'a>>),
    Rec(usize),
    Named(&'a str), // a typedef
}

#[derive(Debug, Clone, PartialEq)]
pub struct CFn<'a> {
    pub ret: CTy<'a>,
    pub params: Vec<(Option<&'a str>, CTy<'a>)>,
    pub variadic: bool,
    pub returns: bool, // no `noreturn` before it
}

// a struct or a union
#[derive(Debug, Default)]
pub struct Rec<'a> {
    pub tag: Option<&'a str>,
    pub union: bool,
    pub fields: Option<Vec<Member<'a>>>, // None: only declared
    pack: u64,
    align: u64, // __declspec(align(n))
}

#[derive(Debug, Clone)]
pub struct Member<'a> {
    name: Option<&'a str>,
    ty: CTy<'a>,
    bits: Option<u64>,
}

// where a member is; bit fields are given as the integers that hold them (`name` None)
pub struct Placed<'a> {
    pub name: Option<&'a str>,
    pub ty: CTy<'a>,
    pub bits: bool,
    pub off: u64,
}

pub struct Layout<'a> {
    pub members: Vec<Placed<'a>>,
    pub size: u64,
    pub align: u64,
}

// a value with its C type: an integer of `bytes` bytes, or a floating-point number
#[derive(Debug, Clone, Copy)]
pub struct Val {
    pub int: i64, // extended to 64 bits by its own sign
    pub float: Option<f64>,
    bytes: u8,
    pub signed: bool,
}

impl Val {
    pub fn int(v: i64, bytes: u8, signed: bool) -> Val {
        let up = 64 - 8 * bytes as u32;
        let int = if signed { v << up >> up } else { ((v as u64) << up >> up) as i64 };
        Val { int, float: None, bytes, signed }
    }
    fn is_true(self) -> bool {
        self.float.map_or(self.int != 0, |f| f != 0.0)
    }
}

pub struct C<'a> {
    toks: Vec<T<'a>>,
    packs: Vec<(usize, u64)>, // from this token on, `#pragma pack` is n
    i: usize,
    noreturn: bool, // is it before the function that is being read?
    pub recs: Vec<Rec<'a>>,
    pub tags: HashMap<&'a str, usize>,
    pub typedefs: HashMap<&'a str, CTy<'a>>,
    pub typedef_names: HashMap<usize, &'a str>, // the first typedef of a struct or union
    pub funcs: HashMap<&'a str, CFn<'a>>,
    pub enums: HashMap<&'a str, i64>,
    pub inits: HashMap<&'a str, (CTy<'a>, usize)>, // variables with a value: where it starts
}

const PUNCT: [&str; 10] = ["...", "->", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||"];

fn lex(src: &str) -> (Vec<T<'_>>, Vec<(usize, u64)>) {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(src.len() / 5);
    let (mut packs, mut stack, mut pack) = (Vec::new(), Vec::new(), 8u64);
    let word = |mut j: usize| {
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$' || b[j] >= 0x80) {
            j += 1;
        }
        j
    };
    let mut set_pack = |text: &str, at: usize| {
        let Some(args) = text.trim_start().strip_prefix("pack").and_then(|t| t.trim_start().strip_prefix('(')) else { return };
        let args = args.split(')').next().unwrap();
        if args.trim().is_empty() {
            pack = 8;
        }
        for a in args.split(',').map(str::trim) {
            match a {
                "push" => stack.push(pack),
                "pop" => pack = stack.pop().unwrap_or(8),
                a => pack = a.parse().unwrap_or(pack),
            }
        }
        packs.push((at, pack));
    };
    let (mut i, mut line_start) = (0, true);
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line_start = true;
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'#' && line_start {
            let end = src[i..].find('\n').map_or(b.len(), |n| i + n);
            if let Some(p) = src[i + 1..end].trim_start().strip_prefix("pragma") {
                set_pack(p, out.len());
            }
            i = end;
        } else {
            line_start = false;
            let start = i;
            if c.is_ascii_digit() || c == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                loop {
                    i = word(i + 1);
                    let exponent = i < b.len() && matches!(b[i], b'+' | b'-') && matches!(b[i - 1], b'e' | b'E') && !src[start..].starts_with("0x");
                    if !(i < b.len() && b[i] == b'.' || exponent) {
                        break;
                    }
                }
                out.push(T::Num(&src[start..i]));
            } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c >= 0x80 {
                i = word(i);
                if &src[start..i] == "__pragma" {
                    let (mut depth, from) = (0, i);
                    while i < b.len() {
                        depth += (b[i] == b'(') as i32 - (b[i] == b')') as i32;
                        i += 1;
                        if depth == 0 && b[i - 1] == b')' {
                            break;
                        }
                    }
                    set_pack(src[from..i].trim_start().trim_start_matches('('), out.len());
                } else {
                    out.push(T::Id(&src[start..i]));
                }
            } else if c == b'"' || c == b'\'' {
                i += 1;
                while i < b.len() && b[i] != c {
                    i += 1 + (b[i] == b'\\') as usize;
                }
                i = (i + 1).min(b.len());
                let text = src.get(start + 1..i - 1).unwrap_or("");
                out.push(if c == b'"' { T::Str(text) } else { T::Chr(text) });
            } else {
                let p = PUNCT.iter().find(|p| src[i..].starts_with(**p)).copied().unwrap_or(&src[i..i + 1]);
                i += p.len();
                out.push(T::P(p));
            }
        }
    }
    (out, packs)
}

// words before, between and after the parts of a type that do not change it
fn is_noise(w: &str) -> bool {
    matches!(w, "const" | "volatile" | "extern" | "static" | "register" | "inline" | "__inline" | "__forceinline" | "__unaligned" | "__restrict"
        | "restrict" | "__stdcall" | "__cdecl" | "_cdecl" | "__fastcall" | "__vectorcall" | "__clrcall" | "_Noreturn" | "__ptr64" | "__ptr32"
        | "__sptr" | "__uptr" | "__w64")
}

fn is_base_word(w: &str) -> bool {
    matches!(w, "void" | "char" | "short" | "int" | "long" | "signed" | "unsigned" | "float" | "double" | "_Bool" | "__int8" | "__int16"
        | "__int32" | "__int64" | "struct" | "union" | "enum")
}

impl<'a> C<'a> {
    // up to the end or an `@`
    pub fn read(src: &'a str) -> C<'a> {
        let (toks, packs) = lex(src);
        let mut c = C {
            toks,
            packs,
            i: 0,
            noreturn: false,
            recs: Vec::new(),
            tags: HashMap::new(),
            typedefs: HashMap::new(),
            typedef_names: HashMap::new(),
            funcs: HashMap::new(),
            enums: HashMap::new(),
            inits: HashMap::new(),
        };
        while !matches!(c.peek(), T::End | T::P("@")) {
            let start = c.i;
            if c.declaration().is_none() {
                c.i = start;
                c.skip_declaration();
            }
        }
        c
    }

    fn at(&self, i: usize) -> T<'a> {
        self.toks.get(i).copied().unwrap_or(T::End)
    }
    pub fn peek(&self) -> T<'a> {
        self.at(self.i)
    }
    pub fn bump(&mut self) -> T<'a> {
        self.i += 1;
        self.at(self.i - 1)
    }
    pub fn eat(&mut self, p: &str) -> bool {
        let yes = matches!(self.peek(), T::P(q) if q == p);
        self.i += yes as usize;
        yes
    }
    fn need(&mut self, p: &str) -> Option<()> {
        self.eat(p).then_some(())
    }
    pub fn seek(&mut self, i: usize) {
        self.i = i;
    }
    pub fn place(&self) -> usize {
        self.i
    }

    // after an opening bracket: go behind the one that closes it
    fn skip_group(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            match self.bump() {
                T::P("(" | "[" | "{") => depth += 1,
                T::P(")" | "]" | "}") => depth -= 1,
                T::End => return,
                _ => {}
            }
        }
    }

    // up to the `;`, or behind a body
    fn skip_declaration(&mut self) {
        loop {
            match self.bump() {
                T::P(";") | T::End => return,
                T::P("(" | "[") => self.skip_group(),
                T::P("{") => {
                    self.skip_group();
                    // `struct X {..} name;` goes on, a function does not
                    match self.peek() {
                        T::P("@") => return,
                        T::Id(w) if self.typedefs.contains_key(w) || is_base_word(w) || is_noise(w) || matches!(w, "typedef" | "__declspec") => return,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn declaration(&mut self) -> Option<()> {
        if self.eat(";") {
            return Some(());
        }
        self.noreturn = false;
        let typedef = self.peek() == T::Id("typedef");
        self.i += typedef as usize;
        let base = self.specifiers()?;
        if self.eat(";") {
            return Some(());
        }
        loop {
            let (name, ty) = self.declarator(base.clone())?;
            let name = name?;
            if typedef {
                if let CTy::Rec(r) = ty {
                    self.typedef_names.entry(r).or_insert(name);
                }
                self.typedefs.insert(name, ty);
            } else if let CTy::Fn(mut f) = ty {
                f.returns = !self.noreturn;
                self.funcs.entry(name).or_insert(*f);
                if self.eat("{") {
                    self.skip_group();
                    return Some(());
                }
            } else if self.eat("=") {
                self.inits.insert(name, (ty, self.i));
                while !matches!(self.peek(), T::P("," | ";") | T::End) {
                    if matches!(self.bump(), T::P("(" | "[" | "{")) {
                        self.skip_group();
                    }
                }
            }
            if self.eat(";") {
                return Some(());
            }
            self.need(",")?;
        }
    }

    // skips words that do not matter; returns the n of an `align(n)` among them, or 0
    fn noise(&mut self) -> u64 {
        let mut align = 0;
        loop {
            match self.peek() {
                T::Id(w) if is_noise(w) => {
                    self.noreturn |= w == "_Noreturn";
                    self.i += 1;
                }
                T::Id("__declspec" | "_declspec") => {
                    self.i += 1;
                    if self.eat("(") {
                        self.noreturn |= self.peek() == T::Id("noreturn");
                        if self.peek() == T::Id("align") {
                            self.i += 1;
                            if self.eat("(") {
                                align = self.value().map_or(0, |v| v.int as u64);
                                self.eat(")");
                            }
                        }
                        self.skip_group();
                    }
                }
                _ => return align,
            }
        }
    }

    // the type that a declaration starts with
    fn specifiers(&mut self) -> Option<CTy<'a>> {
        let (mut ty, mut size, mut long, mut words, mut unsigned) = (None, None, 0, 0, None);
        loop {
            self.noise();
            let T::Id(w) = self.peek() else { break };
            match w {
                "struct" | "union" => {
                    ty = Some(self.record()?);
                    continue;
                }
                "enum" => {
                    ty = Some(self.enumeration()?);
                    continue;
                }
                "void" => ty = Some(CTy::Void),
                "_Bool" => ty = Some(CTy::Bool),
                "float" => ty = Some(CTy::Float(4)),
                "double" => ty = Some(CTy::Float(8)), // a `long double` is the same
                "char" | "__int8" => size = Some(1),
                "short" | "__int16" => size = Some(2),
                "__int32" => size = Some(4),
                "__int64" => size = Some(8),
                "long" => long += 1,
                "int" => {}
                "signed" => unsigned = Some(false),
                "unsigned" => unsigned = Some(true),
                _ if ty.is_none() && words == 0 && self.typedefs.contains_key(w) => {
                    ty = Some(CTy::Named(w));
                    self.i += 1;
                    continue;
                }
                _ => break,
            }
            if w == "char" && unsigned.is_none() {
                ty = Some(CTy::Char);
            }
            words += 1;
            self.i += 1;
        }
        if ty.is_some() || words == 0 {
            return ty;
        }
        Some(CTy::Int(size.unwrap_or(if long > 1 { 8 } else { 4 }), unsigned != Some(true))) // a `long` has 32 bits
    }

    fn record(&mut self) -> Option<CTy<'a>> {
        let union = self.bump() == T::Id("union");
        let align = self.noise();
        let tag = match self.peek() {
            T::Id(t) => {
                self.i += 1;
                Some(t)
            }
            _ => None,
        };
        let known = tag.and_then(|t| self.tags.get(t).copied());
        let r = known.unwrap_or_else(|| {
            self.recs.push(Rec { tag, union, align, ..Default::default() });
            self.recs.len() - 1
        });
        if let Some(t) = tag {
            self.tags.insert(t, r);
        }
        let k = self.packs.partition_point(|p| p.0 <= self.i);
        let pack = if k == 0 { 8 } else { self.packs[k - 1].1 };
        if self.eat("{") {
            let mut fields = Vec::new();
            while !self.eat("}") {
                if self.eat(";") {
                    continue;
                }
                let base = self.specifiers()?;
                if self.eat(";") {
                    if matches!(base, CTy::Rec(_)) {
                        fields.push(Member { name: None, ty: base, bits: None });
                    }
                    continue;
                }
                loop {
                    let (name, ty) = if self.peek() == T::P(":") { (None, base.clone()) } else { self.declarator(base.clone())? };
                    let bits = if self.eat(":") { Some(self.value()?.int as u64) } else { None };
                    fields.push(Member { name, ty, bits });
                    self.noise();
                    if !self.eat(",") {
                        break;
                    }
                }
                self.need(";")?;
            }
            let rec = &mut self.recs[r];
            (rec.fields, rec.pack, rec.align) = (Some(fields), pack, align.max(rec.align));
        }
        Some(CTy::Rec(r))
    }

    fn enumeration(&mut self) -> Option<CTy<'a>> {
        self.i += 1;
        self.noise();
        if let T::Id(_) = self.peek() {
            self.i += 1;
        }
        if self.eat("{") {
            let mut next = 0;
            while !self.eat("}") {
                let T::Id(name) = self.bump() else { return None };
                if self.eat("=") {
                    next = self.value()?.int as i32 as i64;
                }
                self.enums.insert(name, next);
                next += 1;
                if !self.eat(",") {
                    self.need("}")?;
                    break;
                }
            }
        }
        Some(CTy::Int(4, true))
    }

    // `*name[3]`, `(__stdcall *name)(int)`: the name, if there is one, and the whole type
    fn declarator(&mut self, mut ty: CTy<'a>) -> Option<(Option<&'a str>, CTy<'a>)> {
        self.noise();
        while self.eat("*") {
            ty = CTy::Ptr(Box::new(ty));
            self.noise();
        }
        let nested = self.peek() == T::P("(")
            && match self.at(self.i + 1) {
                T::P("*" | "(") => true,
                T::Id(w) => !(self.typedefs.contains_key(w) || is_base_word(w) || matches!(w, "const" | "volatile")),
                _ => false,
            };
        if nested {
            self.i += 1;
            let inner = self.i;
            self.skip_group();
            let ty = self.suffix(ty)?;
            let end = std::mem::replace(&mut self.i, inner);
            let d = self.declarator(ty)?;
            self.need(")")?;
            self.i = end;
            return Some(d);
        }
        let name = match self.peek() {
            T::Id(w) => {
                self.i += 1;
                Some(w)
            }
            _ => None,
        };
        Some((name, self.suffix(ty)?))
    }

    fn suffix(&mut self, ty: CTy<'a>) -> Option<CTy<'a>> {
        self.noise();
        if self.eat("[") {
            let n = if self.peek() == T::P("]") { 0 } else { self.value()?.int as u64 };
            self.need("]")?;
            return Some(CTy::Arr(Box::new(self.suffix(ty)?), n));
        }
        if !self.eat("(") {
            return Some(ty);
        }
        let mut f = CFn { ret: ty, params: Vec::new(), variadic: false, returns: true };
        if self.peek() == T::Id("void") && self.at(self.i + 1) == T::P(")") {
            self.i += 1;
        }
        while !self.eat(")") {
            if self.eat("...") {
                f.variadic = true;
            } else {
                let base = self.specifiers()?;
                let (name, ty) = self.declarator(base)?;
                let ty = match ty {
                    CTy::Arr(e, _) => CTy::Ptr(e),
                    f @ CTy::Fn(_) => CTy::Ptr(Box::new(f)),
                    t => t,
                };
                f.params.push((name, ty));
            }
            if !self.eat(",") {
                self.need(")")?;
                break;
            }
        }
        self.noise();
        Some(CTy::Fn(Box::new(f)))
    }

    // ---------------------------------------------------------------- types

    // without the typedefs around it
    pub fn plain<'t>(&'t self, mut t: &'t CTy<'a>) -> &'t CTy<'a> {
        while let CTy::Named(n) = t {
            t = &self.typedefs[n];
        }
        t
    }

    pub fn size_align(&self, t: &CTy<'a>) -> Option<(u64, u64)> {
        Some(match self.plain(t) {
            CTy::Int(n, _) | CTy::Float(n) => (*n as u64, *n as u64),
            CTy::Char | CTy::Bool => (1, 1),
            CTy::Ptr(_) => (8, 8),
            CTy::Arr(e, n) => {
                let (s, a) = self.size_align(e)?;
                (s * n, a)
            }
            CTy::Rec(r) => {
                let l = self.layout(*r)?;
                (l.size, l.align)
            }
            CTy::Void | CTy::Fn(_) | CTy::Named(_) => return None,
        })
    }

    // as the C compiler lays it out; None if it is only declared
    pub fn layout(&self, r: usize) -> Option<Layout<'a>> {
        let rec = &self.recs[r];
        let mut l = Layout { members: Vec::new(), size: 0, align: 1 };
        let mut unit: Option<(u64, u64)> = None; // bit fields: size of the integer, bits left
        for m in rec.fields.as_ref()? {
            let (size, align) = self.size_align(&m.ty)?;
            let align = align.min(rec.pack);
            if let Some(bits) = m.bits {
                match unit {
                    Some((s, left)) if s == size && left >= bits && bits > 0 && !rec.union => {
                        unit = Some((s, left - bits));
                        continue;
                    }
                    _ => unit = None,
                }
                if bits == 0 {
                    continue;
                }
                unit = Some((size, size * 8 - bits));
            } else {
                unit = None;
            }
            let off = if rec.union { 0 } else { l.size.next_multiple_of(align) };
            l.members.push(Placed { name: m.name.filter(|_| m.bits.is_none()), ty: m.ty.clone(), bits: m.bits.is_some(), off });
            l.size = l.size.max(off + size);
            l.align = l.align.max(align);
        }
        l.align = l.align.max(rec.align);
        l.size = l.size.next_multiple_of(l.align);
        Some(l)
    }

    // ---------------------------------------------------------------- constant expressions

    pub fn value(&mut self) -> Option<Val> {
        let c = self.binary(0)?;
        if !self.eat("?") {
            return Some(c);
        }
        let a = self.value()?;
        self.need(":")?;
        let b = self.value()?;
        Some(if c.is_true() { a } else { b })
    }

    fn binary(&mut self, min: u8) -> Option<Val> {
        let mut l = self.unary()?;
        loop {
            let T::P(op) = self.peek() else { return Some(l) };
            let level = match op {
                "||" => 1,
                "&&" => 2,
                "|" => 3,
                "^" => 4,
                "&" => 5,
                "==" | "!=" => 6,
                "<" | ">" | "<=" | ">=" => 7,
                "<<" | ">>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" => 10,
                _ => return Some(l),
            };
            if level <= min {
                return Some(l);
            }
            self.i += 1;
            let r = self.binary(level)?;
            l = apply(op, l, r)?;
        }
    }

    fn starts_type(&self, i: usize) -> bool {
        matches!(self.at(i), T::Id(w) if is_base_word(w) || is_noise(w) || self.typedefs.contains_key(w))
    }

    // `(type)`
    fn type_name(&mut self) -> Option<CTy<'a>> {
        self.need("(")?;
        let base = self.specifiers()?;
        let (name, ty) = self.declarator(base)?;
        self.need(")")?;
        name.is_none().then_some(ty)
    }

    fn unary(&mut self) -> Option<Val> {
        if self.peek() == T::P("(") && self.starts_type(self.i + 1) {
            let ty = self.type_name()?;
            let v = self.unary()?;
            return Some(match self.plain(&ty) {
                CTy::Int(n, signed) => Val::int(v.float.map_or(v.int, |f| f as i64), *n, *signed),
                CTy::Char => Val::int(v.int, 1, true),
                CTy::Bool => Val::int(v.is_true() as i64, 1, false),
                CTy::Ptr(_) => Val { bytes: 8, ..v },
                CTy::Float(_) => Val { float: Some(v.float.unwrap_or(v.int as f64)), ..v },
                _ => return None,
            });
        }
        match self.bump() {
            T::P("(") => {
                let v = self.value()?;
                self.need(")")?;
                Some(v)
            }
            T::P("-") => {
                let v = promote(self.unary()?);
                Some(match v.float {
                    Some(f) => Val { float: Some(-f), ..v },
                    None => Val::int(v.int.wrapping_neg(), v.bytes, v.signed),
                })
            }
            T::P("+") => self.unary().map(promote),
            T::P("~") => {
                let v = promote(self.unary()?);
                Some(Val::int(!v.int, v.bytes, v.signed))
            }
            T::P("!") => Some(Val::int(!self.unary()?.is_true() as i64, 4, true)),
            T::Id(w @ ("sizeof" | "__alignof" | "_Alignof")) => {
                let ty = self.type_name()?;
                let (s, a) = self.size_align(&ty)?;
                Some(Val::int(if w == "sizeof" { s } else { a } as i64, 8, false))
            }
            T::Id(n) => self.enums.get(n).map(|&v| Val::int(v, 4, true)),
            T::Num(n) => number(n),
            T::Chr(c) => match c.as_bytes() {
                [c] => Some(Val::int(*c as i64, 4, true)),
                [b'\\', b'0'] => Some(Val::int(0, 4, true)),
                _ => None,
            },
            _ => None,
        }
    }
}

fn apply(op: &str, l: Val, r: Val) -> Option<Val> {
    let truth = |b: bool| Some(Val::int(b as i64, 4, true));
    match op {
        "&&" => return truth(l.is_true() && r.is_true()),
        "||" => return truth(l.is_true() || r.is_true()),
        _ => {}
    }
    if l.float.is_some() || r.float.is_some() {
        let f = |v: Val| v.float.unwrap_or(v.int as f64);
        let x = match op {
            "+" => f(l) + f(r),
            "-" => f(l) - f(r),
            "*" => f(l) * f(r),
            "/" => f(l) / f(r),
            _ => return None,
        };
        return Some(Val { float: Some(x), ..l });
    }
    let (l, r) = (promote(l), promote(r));
    if matches!(op, "<<" | ">>") {
        let n = u32::try_from(r.int).ok().filter(|&n| n < 64)?;
        let x = if op == "<<" { l.int << n } else if l.signed { l.int >> n } else { (l.int as u64 >> n) as i64 };
        return Some(Val::int(x, l.bytes, l.signed));
    }
    // the usual arithmetic conversions
    let bytes = l.bytes.max(r.bytes);
    let signed = [l, r].iter().all(|v| v.signed || v.bytes < bytes);
    let (a, b) = (Val::int(l.int, bytes, signed).int, Val::int(r.int, bytes, signed).int);
    let order = if signed { a.cmp(&b) } else { (a as u64).cmp(&(b as u64)) };
    let x = match op {
        "==" => return truth(order.is_eq()),
        "!=" => return truth(order.is_ne()),
        "<" => return truth(order.is_lt()),
        ">" => return truth(order.is_gt()),
        "<=" => return truth(order.is_le()),
        ">=" => return truth(order.is_ge()),
        "|" => a | b,
        "^" => a ^ b,
        "&" => a & b,
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        _ if b == 0 => return None,
        "/" if signed => a.wrapping_div(b),
        "/" => (a as u64 / b as u64) as i64,
        "%" if signed => a.wrapping_rem(b),
        _ => (a as u64 % b as u64) as i64,
    };
    Some(Val::int(x, bytes, signed))
}

fn promote(v: Val) -> Val {
    if v.float.is_none() && v.bytes < 4 { Val::int(v.int, 4, true) } else { v }
}

fn number(text: &str) -> Option<Val> {
    let t = text.to_ascii_lowercase();
    let hex = t.strip_prefix("0x");
    if hex.is_none() && t.contains(['.', 'e']) {
        let f = t.trim_end_matches(['f', 'l']).parse().ok()?;
        return Some(Val { int: 0, float: Some(f), bytes: 8, signed: true });
    }
    let (digits, radix) = match hex {
        Some(h) => (h, 16),
        None if t.starts_with('0') => (&t[..], 8),
        None => (&t[..], 10),
    };
    let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
    let (v, suffix) = (u64::from_str_radix(&digits[..end], radix).ok()?, &digits[end..]);
    let unsigned = suffix.contains('u');
    let wide = v > u32::MAX as u64 || (v > i32::MAX as u64 && radix == 10 && !unsigned);
    let bytes = if suffix.contains("ll") || suffix.contains("i64") || wide { 8 } else { 4 };
    let fits = v <= if bytes == 8 { i64::MAX as u64 } else { i32::MAX as u64 };
    Some(Val::int(v as i64, bytes, !unsigned && fits))
}
