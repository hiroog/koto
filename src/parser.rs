// Recursive-descent parser: tokens -> AST.
use crate::ast::*;
use crate::bind_names::BUILTIN;
use crate::lexer::{err, CompileError, Pos, Tok};
use std::rc::Rc;

pub struct Parser {
    toks: Vec<(Tok, Pos)>,
    i: usize,
    halved: Vec<(usize, Tok)>, // what `close_angle` split, to go back to it
    deferred: Option<u32>, // inside a `defer`: how many loops of its own are around this place
}

type R<T> = Result<T, CompileError>;

// One condition of an `if` or a `while`, and where it starts.
enum Cond {
    Is(Expr, Pos),
    Let { on: Expr, pat: Pattern, at: Pos, pos: Pos }, // `let pat = on`; at: that of the pattern
}

const AND: u8 = 2; // how tightly `&&` binds
const LET_IN_CONDITION: &str = "a `let` in a condition is only for `if` and `while`, alone or next to others with `&&` between them (no `||`, and no `( )` around it)";

// With `use "arena.k" as arena;` in the file, `arena::release` is one name from here on, and can
// be wherever `release` can. Everywhere else `a::b` is a variant of the enum `a`.
fn join_names(toks: Vec<(Tok, Pos)>) -> Vec<(Tok, Pos)> {
    let files: Vec<String> = toks.windows(4).filter_map(|w| match (&w[0].0, &w[1].0, &w[2].0, &w[3].0) {
        (Tok::Ident(w), Tok::Str(_), Tok::As, Tok::Ident(name)) if w == "use" => Some(name.clone()),
        _ => None,
    }).collect();
    if files.is_empty() {
        return toks;
    }
    let mut out: Vec<(Tok, Pos)> = Vec::with_capacity(toks.len());
    for (t, pos) in toks {
        if let (Tok::Ident(n), [.., (Tok::Ident(file), _), (Tok::ColonColon, _)]) = (&t, &out[..]) {
            if files.contains(file) {
                let name = format!("{file}::{n}");
                out.pop();
                out.last_mut().unwrap().0 = Tok::Ident(name);
                continue;
            }
        }
        out.push((t, pos));
    }
    out
}

impl Parser {
    pub fn new(toks: Vec<(Tok, Pos)>) -> Self {
        Parser { toks: join_names(toks), i: 0, halved: Vec::new(), deferred: None }
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].0
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].1
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.i].0.clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == t {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: Tok) -> R<()> {
        if self.peek() == &t {
            self.bump();
            Ok(())
        } else {
            err(self.pos(), format!("expected {:?}, found {:?}", t, self.peek()))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Ident(s) if s.contains("::") => err(self.pos(), format!("expected a name without a file, found `{s}`")),
            Tok::Ident(s) => {
                self.bump();
                Ok(s)
            }
            t => err(self.pos(), format!("expected identifier, found {:?}", t)),
        }
    }

    // the name of something that is defined here
    fn new_name(&mut self) -> R<String> {
        let pos = self.pos();
        let name = self.ident()?;
        if let Some(of) = owner(&name) {
            return err(pos, format!("`{name}` is a variant of `{of}` and cannot be a name"));
        }
        Ok(name)
    }

    pub fn program(&mut self) -> R<Program> {
        let mut p = Program::default();
        loop {
            match self.peek() {
                Tok::Eof => break,
                Tok::Struct => p.structs.push(self.struct_def()?),
                Tok::Enum => p.enums.push(self.enum_def()?),
                Tok::Fn | Tok::Inline => p.fns.push(self.fn_def()?),
                Tok::Extern => match self.extern_def()? {
                    Ok(f) => p.fns.push(f),
                    Err(e) => p.externs.push(e),
                },
                Tok::Const => p.consts.push(self.const_def()?),
                Tok::Static => p.statics.push(self.static_def()?),
                Tok::Ident(w) if w == "type" => p.types.push(self.type_def()?),
                Tok::Ident(w) if w == "use" => {
                    let u = self.use_def()?;
                    // (one for each target can have the same name)
                    let both = |x: &UseDef| x.target.is_none() || u.target.is_none() || x.target == u.target;
                    if let Some(name) = u.alias.as_ref().filter(|_| p.uses.iter().any(|x| x.alias == u.alias && both(x))) {
                        return err(u.pos, format!("two files are called `{name}` here"));
                    }
                    p.uses.push(u);
                }
                t => return err(self.pos(), format!("expected `fn`, `struct`, `enum`, `extern`, `const`, `static`, `type` or `use`, found {:?}", t)),
            }
        }
        Ok(p)
    }

    fn ty(&mut self) -> R<TypeAst> {
        if self.eat(&Tok::Star) {
            return Ok(TypeAst::Ptr(Box::new(self.ty()?)));
        }
        if self.eat(&Tok::LBracket) {
            // [T; N], or the slice [T]
            let elem = self.ty()?;
            if self.eat(&Tok::RBracket) {
                return Ok(TypeAst::Slice(Box::new(elem)));
            }
            self.expect(Tok::Semi)?;
            let n = Box::new(self.expr(false)?);
            self.expect(Tok::RBracket)?;
            return Ok(TypeAst::Array(Box::new(elem), n));
        }
        if self.eat(&Tok::Fn) {
            // fn(T1, T2) -> R
            self.expect(Tok::LParen)?;
            let mut ps = Vec::new();
            while self.peek() != &Tok::RParen {
                ps.push(self.ty()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::RParen)?;
            return Ok(TypeAst::Fn(ps, self.ret()?.map(Box::new)));
        }
        let pos = self.pos();
        let name = match self.peek().clone() {
            Tok::Ident(s) => {
                self.bump(); // also `file::name`
                s
            }
            _ => self.ident()?,
        };
        if name == "Vec" && self.eat(&Tok::Lt) {
            let elem = self.ty()?;
            self.close_angle()?;
            return Ok(TypeAst::List(Box::new(elem)));
        }
        if self.eat(&Tok::Lt) {
            let mut args = vec![self.type_arg()?];
            while self.eat(&Tok::Comma) {
                args.push(self.type_arg()?);
            }
            self.close_angle()?;
            return Ok(TypeAst::Of(Box::new((name, args, pos))));
        }
        Ok(TypeAst::Named(name, pos))
    }

    // a type for a parameter: also `()`
    fn type_arg(&mut self) -> R<TypeAst> {
        if self.peek() == &Tok::LParen && self.peek_at(1) == &Tok::RParen {
            self.bump();
            self.bump();
            return Ok(TypeAst::Unit);
        }
        self.ty()
    }

    // what a function returns: `-> T`, `-> !` or nothing
    fn ret(&mut self) -> R<Option<TypeAst>> {
        if !self.eat(&Tok::Arrow) {
            return Ok(None);
        }
        Ok(Some(if self.eat(&Tok::Bang) { TypeAst::Never } else { self.ty()? }))
    }

    // the `>` after a type; the first half of `>>` and `>=` is one too
    fn close_angle(&mut self) -> R<()> {
        let rest = match self.peek() {
            Tok::Shr => Tok::Gt,
            Tok::Ge => Tok::Eq,
            _ => return self.expect(Tok::Gt),
        };
        let whole = std::mem::replace(&mut self.toks[self.i].0, rest);
        self.halved.push((self.i, whole));
        Ok(())
    }

    // The type after `as`. In `x as T < y` the `<` compares: it only starts a list of types
    // if there is one, and no operand after it.
    fn cast_ty(&mut self) -> R<TypeAst> {
        let start = self.i;
        let stars = (0..).take_while(|&k| self.peek_at(k) == &Tok::Star).count();
        let name = match (self.peek_at(stars), self.peek_at(stars + 1)) {
            (Tok::Ident(name), Tok::Lt) if name != "Vec" => name.clone(),
            _ => return self.ty(),
        };
        self.halved.clear();
        let t = self.ty();
        if t.is_ok() && !matches!(self.peek(), Tok::Ident(_) | Tok::Int(..) | Tok::Float(..) | Tok::LParen) {
            return t;
        }
        // go back to the `<`
        while let Some((i, whole)) = self.halved.pop() {
            self.toks[i].0 = whole;
        }
        self.i = start + stars + 1;
        let t = TypeAst::Named(name, self.toks[start + stars].1);
        Ok((0..stars).fold(t, |t, _| TypeAst::Ptr(Box::new(t))))
    }

    fn type_def(&mut self) -> R<TypeDef> {
        let pos = self.pos();
        self.bump();
        let name = self.new_name()?;
        self.expect(Tok::Eq)?;
        let ty = self.ty()?;
        self.expect(Tok::Semi)?;
        Ok(TypeDef { name, ty, pos })
    }

    // `use "file.k";`, `use "file.k" as name;`, both also with `from "a.h", "b.h"`, and then with `for linux`
    fn use_def(&mut self) -> R<UseDef> {
        let pos = self.pos();
        self.bump();
        let path = self.file_name()?;
        let mut alias = None;
        if self.eat(&Tok::As) {
            let at = self.pos();
            let name = self.new_name()?;
            if name == "Vec" || BUILTIN.contains(&name.as_str()) {
                return err(at, format!("`{name}` is there in every program and cannot be the name of a file"));
            }
            alias = Some(name);
        }
        let mut headers = Vec::new();
        if matches!(self.peek(), Tok::Ident(w) if w == "from") {
            self.bump();
            headers.push(self.file_name()?);
            while self.eat(&Tok::Comma) {
                headers.push(self.file_name()?);
            }
        }
        let mut target = None;
        if self.eat(&Tok::For) {
            let at = self.pos();
            target = Some(Target::named(&self.ident()?).or_else(|e| err(at, e))?);
        }
        self.expect(Tok::Semi)?;
        Ok(UseDef { path, alias, headers, target, pos })
    }

    fn file_name(&mut self) -> R<String> {
        let pos = self.pos();
        match self.bump() {
            Tok::Str(s) => String::from_utf8(s).map_err(|_| CompileError { pos, msg: "a file name must be UTF-8".into() }),
            t => err(pos, format!("expected a file name in quotes, found {t:?}")),
        }
    }

    fn struct_def(&mut self) -> R<StructDef> {
        let pos = self.pos();
        self.expect(Tok::Struct)?;
        let name = self.new_name()?;
        let params = self.type_params()?;
        if params.is_empty() && self.eat(&Tok::Semi) {
            return Ok(StructDef { name, params, fields: Vec::new(), opaque: true, pos });
        }
        let fields = self.field_defs()?;
        Ok(StructDef { name, params, fields, opaque: false, pos })
    }

    fn no_types(&self, what: &str) -> R<()> {
        if self.peek() == &Tok::Lt {
            return err(self.pos(), format!("{what} cannot have types as parameters"));
        }
        Ok(())
    }

    // `<T, U>` after the name of what is defined, if it is there
    fn type_params(&mut self) -> R<Vec<String>> {
        let mut params: Vec<String> = Vec::new();
        if self.eat(&Tok::Lt) {
            loop {
                let at = self.pos();
                let p = self.new_name()?;
                if params.contains(&p) {
                    return err(at, format!("`{p}` is there twice"));
                }
                params.push(p);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::Gt)?;
        }
        Ok(params)
    }

    // `{ a: T, b: T }`
    fn field_defs(&mut self) -> R<Vec<(String, TypeAst)>> {
        self.expect(Tok::LBrace)?;
        let mut fields = Vec::new();
        while self.peek() != &Tok::RBrace {
            let f = self.ident()?;
            self.expect(Tok::Colon)?;
            fields.push((f, self.ty()?));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(fields)
    }

    fn enum_def(&mut self) -> R<EnumDef> {
        let pos = self.pos();
        self.bump();
        let name = self.new_name()?;
        let params = self.type_params()?;
        let tag = if self.eat(&Tok::Colon) { Some(self.ty()?) } else { None };
        self.expect(Tok::LBrace)?;
        let mut variants = Vec::new();
        while self.peek() != &Tok::RBrace {
            let pos = self.pos();
            let name = self.ident()?;
            let mut fields = Vec::new();
            if self.peek() == &Tok::LBrace {
                fields = self.field_defs()?;
            } else if self.eat(&Tok::LParen) {
                while self.peek() != &Tok::RParen {
                    fields.push((fields.len().to_string(), self.ty()?));
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen)?;
            }
            let value = if self.eat(&Tok::Eq) { Some(self.expr(false)?) } else { None };
            variants.push(VariantDef { name, fields, value, pos });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(EnumDef { name, params, tag, variants, pos })
    }

    fn const_def(&mut self) -> R<ConstDef> {
        let pos = self.pos();
        self.expect(Tok::Const)?;
        let name = self.new_name()?;
        let ty = if self.eat(&Tok::Colon) { Some(self.ty()?) } else { None };
        self.expect(Tok::Eq)?;
        let value = self.expr(false)?;
        self.expect(Tok::Semi)?;
        Ok(ConstDef { name, ty, value, pos })
    }

    // `static [mut] name: T;` (zeros) or `static [mut] name: T = constant;`
    fn static_def(&mut self) -> R<StaticDef> {
        let pos = self.pos();
        self.expect(Tok::Static)?;
        let mutable = self.eat(&Tok::Mut);
        let name = self.new_name()?;
        self.expect(Tok::Colon)?;
        let ty = self.ty()?;
        let init = if self.eat(&Tok::Eq) { Some(self.expr(false)?) } else { None };
        self.expect(Tok::Semi)?;
        Ok(StaticDef { name, mutable, ty, init, pos })
    }

    // `extern ["lib"] fn f(..) -> T;` declares a C function;
    // `extern fn f(..) -> T { .. }` defines a koto function with the C calling convention
    fn extern_def(&mut self) -> R<Result<FnDef, ExternDef>> {
        let pos = self.pos();
        self.expect(Tok::Extern)?;
        let lib = match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                Some(String::from_utf8(s).map_err(|_| CompileError { pos, msg: "library name must be UTF-8".into() })?)
            }
            _ => None,
        };
        self.expect(Tok::Fn)?;
        let name = self.new_name()?;
        self.no_types("an `extern fn`")?;
        let params = self.params()?;
        let ret = self.ret()?;
        if self.peek() == &Tok::LBrace {
            if lib.is_some() {
                return err(pos, "a function with a body cannot name a library (write `extern fn name(..) { .. }`)");
            }
            let body = self.block()?;
            return Ok(Ok(FnDef { inline: false, c_abi: true, name, types: Vec::new(), params, ret, body, pos }));
        }
        self.expect(Tok::Semi)?;
        Ok(Err(ExternDef { lib, name, params, ret, pos }))
    }

    fn params(&mut self) -> R<Vec<Param>> {
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        while self.peek() != &Tok::RParen {
            let mutable = self.eat(&Tok::Mut);
            let name = self.new_name()?;
            self.expect(Tok::Colon)?;
            params.push(Param { name, mutable, ty: self.ty()? });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        Ok(params)
    }

    fn fn_def(&mut self) -> R<FnDef> {
        let pos = self.pos();
        let inline = self.eat(&Tok::Inline);
        self.expect(Tok::Fn)?;
        let name = self.new_name()?;
        let types = self.type_params()?;
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        while self.peek() != &Tok::RParen {
            let mutable = self.eat(&Tok::Mut);
            let name = self.new_name()?;
            self.expect(Tok::Colon)?;
            params.push(Param { name, mutable, ty: self.ty()? });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        let ret = self.ret()?;
        let body = self.block()?;
        Ok(FnDef { inline, c_abi: false, name, types, params, ret, body, pos })
    }

    // after `for`: one range `i in a..b`, or names for the elements of slices and arrays that
    // are gone over side by side, with `i in a..` for a number that goes along. `rev` before all of it: the
    // last one comes first. (It is a name anywhere else, and also in `for rev in ..`.)
    fn for_loop(&mut self, pos: Pos) -> R<Stmt> {
        let is_rev = |p: &Self| matches!(p.peek(), Tok::Ident(n) if n == "rev") && matches!(p.peek_at(1), Tok::Ident(_) | Tok::Mut);
        let rev = is_rev(self);
        if rev {
            self.bump();
        }
        let mut items: Vec<ForItem> = Vec::new();
        loop {
            let at = self.pos();
            if !items.is_empty() && is_rev(self) {
                return err(at, "`rev` turns all of the loop around: write it once, after `for`");
            }
            let mutable = self.eat(&Tok::Mut);
            let name = self.new_name()?;
            self.expect(Tok::In)?;
            let over = self.expr(true)?;
            let number = self.eat(&Tok::DotDot);
            if number && mutable {
                return err(at, format!("`{name}` counts the elements and cannot be `mut`"));
            }
            if number && !matches!(self.peek(), Tok::Comma | Tok::LBrace) {
                let end = self.expr(true)?;
                if !items.is_empty() || self.peek() == &Tok::Comma {
                    return err(at, format!("next to other names, a range has no end: `{name} in a..` (the elements decide how many there are)"));
                }
                return Ok(Stmt::For { rev, var: name, start: over, end, body: self.loop_body()?, pos });
            }
            if items.iter().any(|x| x.name == name) {
                return err(at, format!("`{name}` is there twice in this `for`"));
            }
            // written as a slice of all of it, so that a local array is kept in memory
            let over = if number { over } else { Expr { pos: over.pos, kind: ExprKind::SliceOf(Box::new(over), None, None) } };
            items.push(ForItem { name, mutable, over, number, pos: at });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        if items.iter().all(|x| x.number) {
            return err(pos, "this `for` has no end: write `a..b`, or go over a slice or an array as well");
        }
        Ok(Stmt::ForEach { rev, items, body: self.loop_body()?, pos })
    }

    // after `match`
    fn match_arms(&mut self) -> R<ExprKind> {
        let on = Box::new(self.expr(true)?);
        self.expect(Tok::LBrace)?;
        let mut arms = Vec::new();
        while self.peek() != &Tok::RBrace {
            self.eat(&Tok::Pipe);
            let at = self.pos();
            let pat = self.pattern(false)?;
            if self.peek() == &Tok::If {
                return err(self.pos(), "a pattern has no condition: write an `if` in the arm");
            }
            self.expect(Tok::FatArrow)?;
            let pos = self.pos();
            // `{ .. }` ends the arm; anything else needs a `,` before the next one
            if self.peek() == &Tok::LBrace {
                let body = Expr { kind: ExprKind::Block(self.block()?), pos };
                arms.push(Arm { pat, pos: at, body });
                self.eat(&Tok::Comma);
                continue;
            }
            let stmt = |s| Expr { kind: ExprKind::Block(Block { stmts: vec![s], tail: None }), pos };
            let body = match self.peek() {
                Tok::Break => {
                    self.may_leave("break")?;
                    self.bump();
                    stmt(Stmt::Break(pos))
                }
                Tok::Continue => {
                    self.may_leave("continue")?;
                    self.bump();
                    stmt(Stmt::Continue(pos))
                }
                Tok::Return => {
                    self.may_leave("return")?;
                    self.bump();
                    let v = if matches!(self.peek(), Tok::Comma | Tok::RBrace) { None } else { Some(self.expr(false)?) };
                    stmt(Stmt::Return(v, pos))
                }
                _ => {
                    let e = self.expr(false)?;
                    match self.assign_op() {
                        Some(op) => stmt(Stmt::Assign { target: e, op, value: self.expr(false)?, pos }),
                        None => e,
                    }
                }
            };
            arms.push(Arm { pat, pos: at, body });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(ExprKind::Match(on, arms))
    }

    // `inside`: for a value of a variant, where a word is a name for the value
    fn pattern(&mut self, inside: bool) -> R<Pattern> {
        let pos = self.pos();
        let first = self.one_pattern(inside)?;
        if self.peek() != &Tok::Pipe {
            return Ok(first);
        }
        let mut all = vec![(first, pos)];
        while self.eat(&Tok::Pipe) {
            let pos = self.pos();
            all.push((self.one_pattern(inside)?, pos));
        }
        Ok(Pattern::Or(all))
    }

    fn one_pattern(&mut self, inside: bool) -> R<Pattern> {
        if inside && self.eat(&Tok::Mut) {
            return Ok(Pattern::Name(self.new_name()?, true));
        }
        let word = match self.peek() {
            Tok::Ident(w) => w.clone(),
            _ => String::new(),
        };
        if word == "_" {
            self.bump();
            return Ok(Pattern::Any);
        }
        let of = owner(&word).filter(|_| self.peek_at(1) != &Tok::ColonColon);
        let short = of.is_some();
        if word.is_empty() || !short && self.peek_at(1) != &Tok::ColonColon {
            if inside && matches!(self.peek_at(1), Tok::Comma | Tok::Pipe | Tok::RParen | Tok::RBrace) && !word.is_empty() {
                self.bump();
                return Ok(Pattern::Name(word, false));
            }
            let from = self.unary(true)?;
            let last = self.peek() == &Tok::DotDotEq;
            if last || self.peek() == &Tok::DotDot {
                self.bump();
                return Ok(Pattern::Range(from, self.unary(true)?, last));
            }
            return Ok(Pattern::Value(from));
        }
        if !short {
            self.bump();
            self.bump();
        }
        let ty = of.map_or(word, str::to_string);
        let mut v = VariantPat { ty, name: self.ident()?, form: Form::Unit, fields: Vec::new(), rest: false };
        let end = match self.peek() {
            Tok::LParen => Tok::RParen,
            Tok::LBrace => Tok::RBrace,
            _ => return Ok(Pattern::Variant(v)),
        };
        v.form = if end == Tok::RParen { Form::Tuple } else { Form::Named };
        self.bump();
        while self.peek() != &end {
            if self.eat(&Tok::DotDot) {
                v.rest = true;
                break;
            }
            let pos = self.pos();
            let (field, p) = if v.form == Form::Tuple {
                (v.fields.len().to_string(), self.pattern(true)?)
            } else if self.eat(&Tok::Mut) {
                // `mut x`, `x`, or `x: pattern`
                let x = self.ident()?;
                (x.clone(), Pattern::Name(x, true))
            } else {
                let x = self.ident()?;
                let p = if self.eat(&Tok::Colon) { self.pattern(true)? } else { Pattern::Name(x.clone(), false) };
                (x, p)
            };
            v.fields.push((field, p, pos));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(end)?;
        Ok(Pattern::Variant(v))
    }

    // does the pattern of a variant start here? (Otherwise `let` is followed by a new name.)
    fn at_variant(&self) -> bool {
        matches!(self.peek(), Tok::Ident(w) if owner(w).is_some() || self.peek_at(1) == &Tok::ColonColon)
    }

    // after `let`: `pattern [: T] = init else { .. };`
    fn let_else(&mut self, pos: Pos) -> R<Stmt> {
        let pat_pos = self.pos();
        let pat = self.pattern(false)?;
        let ty = if self.eat(&Tok::Colon) { Some(self.ty()?) } else { None };
        self.expect(Tok::Eq)?;
        let init = self.expr(false)?;
        let brace = self.toks[self.i - 1].0 == Tok::RBrace;
        let els_pos = self.pos();
        if !self.eat(&Tok::Else) {
            return err(els_pos, "a `let` with a pattern needs an `else` for all other values: `let Some(x) = .. else { return; };`");
        }
        if brace {
            return err(els_pos, "write what is before this `else` in parentheses: it looks like the `else` of an `if`");
        }
        let els = self.block()?;
        self.expect(Tok::Semi)?;
        Ok(Stmt::LetElse(Box::new(LetElse { pat, pat_pos, ty, init, els, els_pos, pos })))
    }

    // After `if` or `while`: one condition, or some joined by `&&`. Those without a `let` between them
    // are one expression, so there is more than one only if there is a `let`.
    fn conditions(&mut self) -> R<Vec<Cond>> {
        let mut all: Vec<Cond> = Vec::new();
        let mut and = self.pos(); // the `&&` before this one
        loop {
            let pos = self.pos();
            if self.eat(&Tok::Let) {
                let at = self.pos();
                let pat = self.pattern(false)?;
                self.expect(Tok::Eq)?;
                let on = self.binary(AND, true)?;
                all.push(Cond::Let { on, pat, at, pos });
            } else {
                let e = self.binary(AND, true)?;
                match all.last_mut() {
                    Some(Cond::Is(before, _)) => {
                        let l = std::mem::replace(before, Expr { kind: ExprKind::Null, pos });
                        *before = Expr { kind: ExprKind::Binary(BinOp::And, Box::new(l), Box::new(e)), pos: and };
                    }
                    _ => all.push(Cond::Is(e, pos)),
                }
            }
            and = self.pos();
            if !self.eat(&Tok::AndAnd) {
                break;
            }
        }
        if self.peek() == &Tok::OrOr {
            let [Cond::Is(..)] = all.as_slice() else { return err(self.pos(), LET_IN_CONDITION) };
            let Some(Cond::Is(e, pos)) = all.pop() else { unreachable!("seen above") };
            all.push(Cond::Is(self.operators(e, 0, true)?, pos));
        }
        Ok(all)
    }

    // More than one condition, and what follows if all of them are met.
    // `a && let P = x && b { then }` is `if a { match x { P => if b { then } else otherwise, _ => otherwise } } else otherwise`
    fn chain(all: Vec<Cond>, then: Block, start: Pos) -> Box<Expr> {
        let mut then = Expr { kind: ExprKind::Block(then), pos: start };
        for c in all.into_iter().rev() {
            let otherwise = |pos| Expr { kind: ExprKind::Otherwise, pos };
            then = match c {
                Cond::Let { on, pat, at, pos } => {
                    let arms = vec![Arm { pat, pos: at, body: then }, Arm { pat: Pattern::Else, pos, body: otherwise(pos) }];
                    Expr { kind: ExprKind::Match(Box::new(on), arms), pos }
                }
                Cond::Is(cond, pos) => {
                    let then = match then.kind {
                        ExprKind::Block(b) => b,
                        _ => Block { stmts: Vec::new(), tail: Some(Box::new(then)) },
                    };
                    Expr { kind: ExprKind::If { cond: Box::new(cond), then, els: Some(Box::new(otherwise(pos))) }, pos }
                }
            };
        }
        Box::new(then)
    }

    // after `if`
    fn if_expr(&mut self, ns: bool) -> R<ExprKind> {
        let mut all = self.conditions()?;
        if all.len() > 1 {
            let start = self.pos();
            let inner = Self::chain(all, self.block()?, start);
            return Ok(ExprKind::Chain(inner, self.else_part(ns)?.map(Box::new)));
        }
        match all.remove(0) {
            Cond::Is(cond, _) => {
                let then = self.block()?;
                let els = self.else_part(ns)?.map(Box::new);
                Ok(ExprKind::If { cond: Box::new(cond), then, els })
            }
            Cond::Let { on, pat, at, .. } => self.if_let(on, pat, at, ns),
        }
    }

    // after `while`
    fn while_loop(&mut self, pos: Pos) -> R<Stmt> {
        let mut all = self.conditions()?;
        if all.len() > 1 {
            // `loop { if .. && .. { a } else { break } }`
            let start = self.pos();
            let inner = Self::chain(all, self.loop_body()?, start);
            let done = Expr { kind: ExprKind::Block(Block { stmts: vec![Stmt::Break(pos)], tail: None }), pos };
            let round = Expr { kind: ExprKind::Chain(inner, Some(Box::new(done))), pos };
            return Ok(Stmt::Loop { body: Block { stmts: vec![Stmt::Expr(round)], tail: None } });
        }
        match all.remove(0) {
            Cond::Is(cond, _) => Ok(Stmt::While { cond, body: self.loop_body()? }),
            Cond::Let { on, pat, at, .. } => self.while_let(on, pat, at, pos),
        }
    }

    // `if let pattern = value { a } else { b }` is `match value { pattern => a, _ => b }`
    fn if_let(&mut self, on: Expr, pat: Pattern, at: Pos, ns: bool) -> R<ExprKind> {
        let pos = self.pos();
        let then = Expr { kind: ExprKind::Block(self.block()?), pos };
        let pos = self.pos();
        let els = self.else_part(ns)?.unwrap_or(Expr { kind: ExprKind::Block(Block { stmts: Vec::new(), tail: None }), pos });
        let els = Arm { pat: Pattern::Else, pos: els.pos, body: els };
        Ok(ExprKind::Match(Box::new(on), vec![Arm { pat, pos: at, body: then }, els]))
    }

    // `while let pattern = value { a }` is `loop { match value { pattern => a, _ => break } }`
    fn while_let(&mut self, on: Expr, pat: Pattern, at: Pos, pos: Pos) -> R<Stmt> {
        let start = self.pos();
        let body = Expr { kind: ExprKind::Block(self.loop_body()?), pos: start };
        let done = Expr { kind: ExprKind::Block(Block { stmts: vec![Stmt::Break(pos)], tail: None }), pos };
        let arms = vec![Arm { pat, pos: at, body }, Arm { pat: Pattern::Else, pos, body: done }];
        let round = Expr { kind: ExprKind::Match(Box::new(on), arms), pos };
        Ok(Stmt::Loop { body: Block { stmts: vec![Stmt::Expr(round)], tail: None } })
    }

    // the `else` of an `if`, if there is one
    fn else_part(&mut self, ns: bool) -> R<Option<Expr>> {
        if !self.eat(&Tok::Else) {
            return Ok(None);
        }
        let pos = self.pos();
        if self.peek() == &Tok::If {
            return Ok(Some(self.primary(ns)?));
        }
        Ok(Some(Expr { kind: ExprKind::Block(self.block()?), pos }))
    }

    // `=`, `+=`, ..
    fn assign_op(&mut self) -> Option<Option<BinOp>> {
        let op = match self.peek() {
            Tok::Eq => None,
            Tok::PlusEq => Some(BinOp::Add),
            Tok::MinusEq => Some(BinOp::Sub),
            Tok::StarEq => Some(BinOp::Mul),
            Tok::SlashEq => Some(BinOp::Div),
            _ => return None,
        };
        self.bump();
        Some(op)
    }

    fn block(&mut self) -> R<Block> {
        self.expect(Tok::LBrace)?;
        let mut stmts = Vec::new();
        let mut tail = None;
        loop {
            let pos = self.pos();
            match self.peek() {
                Tok::RBrace => break,
                Tok::Let => {
                    self.bump();
                    let mutable = self.eat(&Tok::Mut);
                    if !mutable && self.at_variant() {
                        stmts.push(self.let_else(pos)?);
                        continue;
                    }
                    let name = self.new_name()?;
                    let ty = if self.eat(&Tok::Colon) { Some(self.ty()?) } else { None };
                    self.expect(Tok::Eq)?;
                    let init = self.expr(false)?;
                    self.expect(Tok::Semi)?;
                    stmts.push(Stmt::Let { name, mutable, ty, init, pos });
                }
                Tok::While => {
                    self.bump();
                    stmts.push(self.while_loop(pos)?);
                }
                Tok::Loop => {
                    self.bump();
                    stmts.push(Stmt::Loop { body: self.loop_body()? });
                }
                Tok::For => {
                    self.bump();
                    stmts.push(self.for_loop(pos)?);
                }
                Tok::Break => {
                    self.may_leave("break")?;
                    self.bump();
                    self.expect(Tok::Semi)?;
                    stmts.push(Stmt::Break(pos));
                }
                Tok::Continue => {
                    self.may_leave("continue")?;
                    self.bump();
                    self.expect(Tok::Semi)?;
                    stmts.push(Stmt::Continue(pos));
                }
                Tok::Return => {
                    self.may_leave("return")?;
                    self.bump();
                    let v = if self.peek() == &Tok::Semi { None } else { Some(self.expr(false)?) };
                    self.expect(Tok::Semi)?;
                    stmts.push(Stmt::Return(v, pos));
                }
                Tok::Defer => {
                    self.bump();
                    stmts.push(self.defer(pos)?);
                }
                _ => {
                    let e = if matches!(self.peek(), Tok::If | Tok::Match | Tok::LBrace) {
                        // like Rust: the statement ends after the `}`, and `-x` or `&x` is the next one
                        let e = self.primary(false)?;
                        match self.peek() {
                            Tok::Dot | Tok::Question => {
                                let e = self.postfix(e)?;
                                self.operators(e, 0, false)?
                            }
                            Tok::Minus | Tok::Amp | Tok::LBracket => {
                                stmts.push(Stmt::Ended(e));
                                continue;
                            }
                            t if t == &Tok::As || Self::binop_info(t).is_some() => {
                                return err(self.pos(), "a statement that starts with `if`, `match` or `{` ends after its `}`: write `( )` around it to go on with its value");
                            }
                            _ => e,
                        }
                    } else {
                        self.expr(false)?
                    };
                    if let Some(op) = self.assign_op() {
                        let value = self.expr(false)?;
                        self.expect(Tok::Semi)?;
                        stmts.push(Stmt::Assign { target: e, op, value, pos });
                    } else if self.eat(&Tok::Semi) {
                        stmts.push(Stmt::Expr(e));
                    } else if self.peek() == &Tok::RBrace {
                        tail = Some(Box::new(e));
                        break;
                    } else if matches!(e.kind, ExprKind::If { .. } | ExprKind::Chain(..) | ExprKind::Match(..) | ExprKind::Block(_)) {
                        stmts.push(Stmt::Expr(e));
                    } else {
                        return err(self.pos(), format!("expected `;`, found {:?}", self.peek()));
                    }
                }
            }
        }
        if let (None, Some(Stmt::Defer(_, pos))) = (&tail, stmts.last()) {
            return err(*pos, "nothing follows this `defer` in its block, so it would run right here: a `defer` waits for the end of the `{ }` that it is in");
        }
        self.expect(Tok::RBrace)?;
        Ok(Block { stmts, tail })
    }

    fn loop_body(&mut self) -> R<Block> {
        let outer = self.deferred;
        self.deferred = outer.map(|n| n + 1);
        let body = self.block();
        self.deferred = outer;
        body
    }

    // A `defer` runs while its block is being left, so it cannot go somewhere else.
    fn may_leave(&self, word: &str) -> R<()> {
        match self.deferred {
            Some(loops) if loops == 0 || matches!(word, "return" | "?") => err(self.pos(), format!("`{word}` cannot leave a `defer`: it runs when its block is already being left")),
            _ => Ok(()),
        }
    }

    // after `defer`: one expression or assignment, or a block
    fn defer(&mut self, pos: Pos) -> R<Stmt> {
        let outer = self.deferred.replace(0);
        match self.peek() {
            Tok::Return => self.may_leave("return")?,
            Tok::Break => self.may_leave("break")?,
            Tok::Continue => self.may_leave("continue")?,
            _ => {}
        }
        let body = if self.peek() == &Tok::LBrace {
            let b = self.block()?;
            self.eat(&Tok::Semi);
            b
        } else {
            let at = self.pos();
            let e = self.expr(false)?;
            let s = match self.assign_op() {
                Some(op) => Stmt::Assign { target: e, op, value: self.expr(false)?, pos: at },
                None => Stmt::Expr(e),
            };
            if !self.eat(&Tok::Semi) && !matches!(&s, Stmt::Expr(e) if matches!(e.kind, ExprKind::If { .. } | ExprKind::Chain(..) | ExprKind::Match(..))) {
                self.expect(Tok::Semi)?;
            }
            Block { stmts: vec![s], tail: None }
        };
        self.deferred = outer;
        Ok(Stmt::Defer(Rc::new(body), pos))
    }

    // `no_struct`: disallow `Name { .. }` literals (conditions of if/while/for), like Rust.
    pub fn expr(&mut self, no_struct: bool) -> R<Expr> {
        self.binary(0, no_struct)
    }

    fn binop_info(t: &Tok) -> Option<(BinOp, u8)> {
        Some(match t {
            Tok::OrOr => (BinOp::Or, 1),
            Tok::AndAnd => (BinOp::And, AND),
            Tok::EqEq => (BinOp::Eq, 3),
            Tok::Ne => (BinOp::Ne, 3),
            Tok::Lt => (BinOp::Lt, 3),
            Tok::Le => (BinOp::Le, 3),
            Tok::Gt => (BinOp::Gt, 3),
            Tok::Ge => (BinOp::Ge, 3),
            Tok::Pipe => (BinOp::BitOr, 4),
            Tok::Caret => (BinOp::BitXor, 5),
            Tok::Amp => (BinOp::BitAnd, 6),
            Tok::Shl => (BinOp::Shl, 7),
            Tok::Shr => (BinOp::Shr, 7),
            Tok::Plus => (BinOp::Add, 8),
            Tok::Minus => (BinOp::Sub, 8),
            Tok::Star => (BinOp::Mul, 9),
            Tok::Slash => (BinOp::Div, 9),
            Tok::Percent => (BinOp::Rem, 9),
            _ => return None,
        })
    }

    // precedence climbing; all binary operators are left-associative
    fn binary(&mut self, min_prec: u8, ns: bool) -> R<Expr> {
        let e = self.unary(ns)?;
        self.operators(e, min_prec, ns)
    }

    // `e`, and the `as` and binary operators after it
    fn operators(&mut self, e: Expr, min_prec: u8, ns: bool) -> R<Expr> {
        let mut lhs = self.cast(e)?;
        while let Some((op, prec)) = Self::binop_info(self.peek()) {
            if prec <= min_prec {
                break;
            }
            let pos = self.pos();
            self.bump();
            let rhs = self.binary(prec, ns)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), pos };
        }
        Ok(lhs)
    }

    fn cast(&mut self, mut e: Expr) -> R<Expr> {
        while self.peek() == &Tok::As {
            let pos = self.pos();
            self.bump();
            let t = self.cast_ty()?;
            e = Expr { kind: ExprKind::Cast(Box::new(e), t), pos };
        }
        Ok(e)
    }

    fn unary(&mut self, ns: bool) -> R<Expr> {
        let pos = self.pos();
        if self.eat(&Tok::Amp) {
            let e = self.unary(ns)?;
            return Ok(Expr { kind: ExprKind::AddrOf(Box::new(e)), pos });
        }
        let op = match self.peek() {
            Tok::Minus => UnOp::Neg,
            Tok::Bang => UnOp::Not,
            _ => {
                let e = self.primary(ns)?;
                return self.postfix(e);
            }
        };
        self.bump();
        let e = self.unary(ns)?;
        Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), pos })
    }

    fn postfix(&mut self, mut e: Expr) -> R<Expr> {
        loop {
            let pos = self.pos();
            match self.peek() {
                Tok::Dot => {
                    self.bump();
                    let f = self.ident()?;
                    e = Expr { kind: ExprKind::Field(Box::new(e), f), pos };
                }
                Tok::LBracket => {
                    self.bump();
                    let from = if self.peek() == &Tok::DotDot { None } else { Some(Box::new(self.expr(false)?)) };
                    let kind = if self.eat(&Tok::DotDot) {
                        let to = if self.peek() == &Tok::RBracket { None } else { Some(Box::new(self.expr(false)?)) };
                        ExprKind::SliceOf(Box::new(e), from, to)
                    } else {
                        ExprKind::Index(Box::new(e), from.unwrap())
                    };
                    self.expect(Tok::RBracket)?;
                    e = Expr { kind, pos };
                }
                Tok::Question => {
                    self.may_leave("?")?;
                    self.bump();
                    e = Expr { kind: ExprKind::Try(Box::new(e)), pos };
                }
                // `obj.v.Method(..)`, `table[i](..)`, `get()(..)`; not after `if {}` / `{}`,
                // where `(` starts the next statement
                Tok::LParen if !matches!(e.kind, ExprKind::If { .. } | ExprKind::Chain(..) | ExprKind::Match(..) | ExprKind::Block(_)) => {
                    self.bump();
                    let args = self.call_args()?;
                    let kind = match e.kind {
                        ExprKind::Var(name) => ExprKind::Call { name, type_args: Vec::new(), args }, // `(f)(..)`
                        _ => ExprKind::CallPtr(Box::new(e), args),
                    };
                    e = Expr { kind, pos };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    // call arguments, after the `(`
    fn call_args(&mut self) -> R<Vec<Expr>> {
        let mut args = Vec::new();
        while self.peek() != &Tok::RParen {
            args.push(self.expr(false)?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        Ok(args)
    }

    // does `{ field: value }` start here?
    fn at_fields(&self) -> bool {
        self.peek() == &Tok::LBrace
            && (matches!(self.peek_at(1), Tok::RBrace | Tok::DotDot) || matches!((self.peek_at(1), self.peek_at(2)), (Tok::Ident(_), Tok::Colon)))
    }

    // `{ a: x, b: y, .. }`; true: there is a `..`
    fn fields(&mut self) -> R<(Vec<(String, Expr)>, bool)> {
        self.expect(Tok::LBrace)?;
        let mut fields = Vec::new();
        let mut rest = false;
        while self.peek() != &Tok::RBrace {
            // `..` last: every field not written is zero
            if self.eat(&Tok::DotDot) {
                rest = true;
                break;
            }
            let f = self.ident()?;
            self.expect(Tok::Colon)?;
            fields.push((f, self.expr(false)?));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok((fields, rest))
    }

    // after `ty::name`
    fn variant(&mut self, ty: String, list: Option<TypeAst>, name: String, ns: bool) -> R<ExprKind> {
        let (form, fields, rest) = if self.eat(&Tok::LParen) {
            let args = self.call_args()?;
            (Form::Tuple, args.into_iter().enumerate().map(|(k, a)| (k.to_string(), a)).collect(), false)
        } else if !ns && self.at_fields() {
            let (fields, rest) = self.fields()?;
            (Form::Named, fields, rest)
        } else {
            (Form::Unit, Vec::new(), false)
        };
        Ok(ExprKind::Variant(Box::new(VariantLit { ty, list, name, form, fields, rest })))
    }

    fn primary(&mut self, ns: bool) -> R<Expr> {
        let pos = self.pos();
        let kind = match self.bump() {
            Tok::Int(v, s, hex) => ExprKind::Int(v, s, hex),
            Tok::Float(v, s) => ExprKind::Float(v, s),
            Tok::Str(s) => ExprKind::Str(s),
            Tok::True => ExprKind::Bool(true),
            Tok::False => ExprKind::Bool(false),
            Tok::Null => ExprKind::Null,
            // `()`: no value, as an empty block
            Tok::LParen if self.eat(&Tok::RParen) => ExprKind::Block(Block { stmts: Vec::new(), tail: None }),
            Tok::LParen => {
                let e = self.expr(false)?;
                self.expect(Tok::RParen)?;
                return Ok(e);
            }
            Tok::LBrace => {
                self.i -= 1;
                ExprKind::Block(self.block()?)
            }
            Tok::LBracket => {
                // [a, b, c] or [x; N]
                let first = self.expr(false)?;
                if self.eat(&Tok::Semi) {
                    let n = Box::new(self.expr(false)?);
                    self.expect(Tok::RBracket)?;
                    ExprKind::ArrayRepeat(Box::new(first), n)
                } else {
                    let mut elems = vec![first];
                    while self.eat(&Tok::Comma) {
                        if self.peek() == &Tok::RBracket {
                            break;
                        }
                        elems.push(self.expr(false)?);
                    }
                    self.expect(Tok::RBracket)?;
                    ExprKind::ArrayLit(elems)
                }
            }
            Tok::If => self.if_expr(ns)?,
            Tok::Match => self.match_arms()?,
            Tok::Ident(name) if self.peek() == &Tok::ColonColon && matches!(self.peek_at(1), Tok::Ident(_)) => {
                self.bump();
                let variant = self.ident()?;
                self.variant(name, None, variant, ns)?
            }
            // `Vec<T>::new()`: here, too, `Vec<` starts a type
            Tok::Ident(name) if name == "Vec" && self.eat(&Tok::Lt) => {
                let elem = self.ty()?;
                self.close_angle()?;
                self.expect(Tok::ColonColon)?;
                let name = self.ident()?;
                self.variant("Vec<T>".into(), Some(TypeAst::List(Box::new(elem))), name, true)?
            }
            Tok::Ident(name) if owner(&name).is_some() => {
                let of = owner(&name).unwrap();
                if self.peek() == &Tok::ColonColon {
                    return err(pos, format!("`{name}` takes no type here: give the variable one, `let x: {of}<..> = ..`"));
                }
                self.variant(of.into(), None, name, true)?
            }
            Tok::Ident(name) => {
                // call: name(...) or name::<T, U>(...)
                let mut type_args = Vec::new();
                if self.peek() == &Tok::ColonColon && self.peek_at(1) == &Tok::Lt {
                    self.bump();
                    self.bump();
                    type_args.push(self.type_arg()?);
                    while self.eat(&Tok::Comma) {
                        type_args.push(self.type_arg()?);
                    }
                    self.close_angle()?;
                    if self.peek() != &Tok::LParen {
                        return err(self.pos(), "expected `(` after type argument");
                    }
                }
                if self.eat(&Tok::LParen) {
                    let args = self.call_args()?;
                    ExprKind::Call { name, type_args, args }
                } else if !ns && self.at_fields() {
                    let (fields, rest) = self.fields()?;
                    ExprKind::StructLit { name, fields, rest }
                } else {
                    ExprKind::Var(name)
                }
            }
            Tok::Let => return err(pos, LET_IN_CONDITION),
            t => return err(pos, format!("expected expression, found {:?}", t)),
        };
        Ok(Expr { kind, pos })
    }
}
