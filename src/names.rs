// Which definition each name means. Every file has names of its own: a name is looked up among
// the locals, then in its own file, then in the files that this one uses; `file::name` only in
// the file that has this name after `as`. Code generation has one table for the whole program,
// so where several files define a name, all but one of them become `file::name` there (from the
// name of the file), and so does what refers to them. A C function that several files declare
// with the same types is one definition; with other types, each declaration is one of its own.
use crate::ast::*;
use crate::bind_names::BUILTIN;
use crate::lexer::{err, CompileError, Pos};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

type R<T> = Result<T, CompileError>;

// what a file has from one `use`
#[derive(Debug)]
pub struct Link {
    pub file: u32, // Pos::file, or NOT_READ
    pub alias: Option<String>,
}

// the file that `koto bind` is about to write
pub const NOT_READ: u32 = u32::MAX;

struct Def {
    file: u32,
    renamed: Option<String>, // its name in the whole program, if it is not the one that is written
    constant: bool,
}

impl Def {
    fn name<'n>(&'n self, written: &'n str) -> &'n str {
        self.renamed.as_deref().unwrap_or(written)
    }
}

// FNV-1a: names are short, and nobody chooses them to collide
struct Hash(u64);

impl Default for Hash {
    fn default() -> Hash {
        Hash(0xcbf29ce484222325)
    }
}

impl Hasher for Hash {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type Table = HashMap<String, Vec<Def>, BuildHasherDefault<Hash>>;

// The two names in `ExprKind::Call`, if they differ: that of a local variable, which is called
// if it is a function pointer, and that of the function that is called if it is not.
pub fn local_and_global(name: &str) -> (&str, &str) {
    name.split_once('?').unwrap_or((name, name))
}

// `Some(LIMIT)`: it would look like a comparison, but be a new variable
pub fn constant_in_pattern<T>(name: &str, pos: Pos) -> R<T> {
    err(pos, format!("`{name}` is a constant, but a name in here is a new variable: write another name, and compare it in the arm (`if x == {name} {{ .. }}`)"))
}

pub fn resolve(p: &mut Program) -> R<()> {
    if p.files.len() == 1 && p.links.iter().flatten().next().is_none() {
        return Ok(());
    }
    let files = std::mem::take(&mut p.files);
    let done = resolve_in(p, &files);
    p.files = files;
    done
}

fn resolve_in(p: &mut Program, files: &[SourceFile]) -> R<()> {
    let mut values: Vec<(&str, Pos, bool)> = Vec::new();
    values.extend(p.consts.iter().map(|d| (d.name.as_str(), d.pos, true)));
    values.extend(p.statics.iter().map(|d| (d.name.as_str(), d.pos, false)));
    values.extend(p.externs.iter().map(|d| (d.name.as_str(), d.pos, false)));
    values.extend(p.fns.iter().map(|d| (d.name.as_str(), d.pos, false)));
    let mut types: Vec<(&str, Pos, bool)> = Vec::new();
    types.extend(p.types.iter().map(|d| (d.name.as_str(), d.pos, false)));
    types.extend(p.structs.iter().map(|d| (d.name.as_str(), d.pos, false)));
    types.extend(p.enums.iter().map(|d| (d.name.as_str(), d.pos, false)));
    // one's own `Option` replaces the one that every program has, in all files
    types.retain(|t| !BUILTIN.contains(&t.0));
    for (file, link) in p.links.iter().enumerate().flat_map(|(f, l)| l.iter().map(move |l| (f as u32, l))) {
        if let Some(d) = values.iter().chain(&types).find(|d| d.1.file == file && link.alias.as_deref() == Some(d.0)) {
            return err(d.1, format!("`{}` is also the name of a file here (`use .. as {}`)", d.0, d.0));
        }
    }

    // the name of a file, as it is put before the names in it
    let stem = |f: &SourceFile| std::path::Path::new(&f.path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut labels: Vec<String> = files.iter().map(stem).collect();
    for k in 0..files.len() {
        if files.iter().enumerate().any(|(j, f)| j != k && stem(f) == labels[k]) {
            labels[k] = files[k].path.trim_end_matches(".k").to_string();
        }
    }
    let table = |defs: &[(&str, Pos, bool)]| {
        let mut t = Table::with_capacity_and_hasher(defs.len(), Default::default());
        for &(name, pos, constant) in defs {
            let list: &mut Vec<Def> = t.entry(name.to_string()).or_default();
            if !list.iter().any(|d| d.file == pos.file) {
                list.push(Def { file: pos.file, renamed: None, constant });
            }
        }
        t
    };
    let rename = |t: &mut Table, same: &Same| {
        for (name, list) in t {
            let same = same.get(name);
            let first = |d: &Def| same.and_then(|l| l.iter().find(|s| s.0 == d.file)).map_or(d.file, |s| s.1);
            // In a file that does not see it, a name like `min` is the function that every
            // program has.
            let builtin = BUILTIN.contains(&name.as_str());
            if name == "main" || !builtin && (list.len() == 1 || list.iter().all(|d| first(d) == list[0].file)) {
                continue;
            }
            // the name as it is: for that of the program, and what is the same as that
            let program = list.iter().find(|d| d.file == 0).map(first);
            for d in list {
                let file = first(d);
                if builtin || program != Some(file) {
                    d.renamed = Some(format!("{}::{name}", labels[file as usize]));
                }
            }
        }
    };
    let (mut values, mut types) = (table(&values), table(&types));
    rename(&mut types, &Same::new());

    let links = std::mem::take(&mut p.links);
    // the types of C functions first: they say which declarations are the same
    let several: Vec<bool> = p.externs.iter().map(|e| values.get(&e.name).is_some_and(|l| l.len() > 1)).collect();
    let mut same = Same::new();
    if several.contains(&true) {
        // (what is looked up here is types, and constants in the length of an array)
        rename(&mut values, &same);
        let mut w = Walk::new(files, &links, &values, &types);
        let mut aliases = p.types.clone();
        for d in &mut aliases {
            w.ty(&mut d.ty)?;
            define(&types, &mut d.name, d.pos);
        }
        let mut externs: Vec<ExternDef> = p.externs.iter().zip(&several).filter(|x| *x.1).map(|x| x.0.clone()).collect();
        for d in &mut externs {
            d.params.iter_mut().map(|p| &mut p.ty).chain(&mut d.ret).try_for_each(|t| w.ty(t))?;
        }
        same = same_externs(&externs, &aliases);
        values.values_mut().flatten().for_each(|d| d.renamed = None);
    }
    rename(&mut values, &same);
    let mut w = Walk::new(files, &links, &values, &types);
    for d in &mut p.types {
        w.ty(&mut d.ty)?;
        define(&types, &mut d.name, d.pos);
    }
    for d in &mut p.structs {
        w.params.clone_from(&d.params);
        d.fields.iter_mut().try_for_each(|f| w.ty(&mut f.1))?;
        define(&types, &mut d.name, d.pos);
    }
    for d in &mut p.enums {
        w.params.clone_from(&d.params);
        d.tag.iter_mut().try_for_each(|t| w.ty(t))?;
        for v in &mut d.variants {
            v.fields.iter_mut().try_for_each(|f| w.ty(&mut f.1))?;
            v.value.iter_mut().try_for_each(|e| w.expr(e))?;
        }
        define(&types, &mut d.name, d.pos);
    }
    w.params.clear();
    for d in &mut p.consts {
        d.ty.iter_mut().try_for_each(|t| w.ty(t))?;
        w.expr(&mut d.value)?;
        define(&values, &mut d.name, d.pos);
    }
    for d in &mut p.statics {
        w.ty(&mut d.ty)?;
        d.init.iter_mut().try_for_each(|e| w.expr(e))?;
        define(&values, &mut d.name, d.pos);
    }
    for d in &mut p.externs {
        d.params.iter_mut().map(|p| &mut p.ty).chain(&mut d.ret).try_for_each(|t| w.ty(t))?;
        define(&values, &mut d.name, d.pos);
    }
    for d in &mut p.fns {
        w.params.clone_from(&d.types);
        for x in &mut d.params {
            w.ty(&mut x.ty)?;
            w.local(&mut x.name, d.pos)?;
        }
        d.ret.iter_mut().try_for_each(|t| w.ty(t))?;
        w.block(&mut d.body)?;
        w.locals.clear();
        define(&values, &mut d.name, d.pos);
    }
    p.links = links;
    Ok(())
}

// For the name of a C function: each file that declares it with the same types as an earlier
// file, and that file.
type Same = HashMap<String, Vec<(u32, u32)>>;

fn same_externs(externs: &[ExternDef], aliases: &[TypeDef]) -> Same {
    let mut same = Same::new();
    let mut seen: HashMap<&str, Vec<&ExternDef>> = HashMap::new(); // one for each list of types
    for e in externs {
        let list = seen.entry(&e.name).or_default();
        let file = e.pos.file;
        if list.iter().any(|x| x.pos.file == file) || same.get(&e.name).is_some_and(|l| l.iter().any(|s| s.0 == file)) {
            continue; // a second one in the same file has to be the same (code generation tells)
        }
        let mut c = Compare { aliases, going_on: Vec::new() };
        match list.iter().find(|x| c.externs(x, e)) {
            Some(x) => same.entry(e.name.clone()).or_default().push((file, x.pos.file)),
            None => list.push(e),
        }
    }
    same
}

// Whether two types are the same, by the names that they have in the whole program. Where that
// cannot be told here, they are: then they get one name, and code generation, which knows the
// types, does not accept two declarations with that name if they differ.
struct Compare<'a> {
    aliases: &'a [TypeDef],
    going_on: Vec<(Side<'a>, Side<'a>)>, // an alias that leads to itself ends here
}

// one of two types that are compared: by its name, or which one it is in the tree if it has none
#[derive(PartialEq)]
enum Side<'a> {
    Name(&'a str),
    Other(*const TypeAst),
}

fn side(t: &TypeAst) -> Side<'_> {
    if let TypeAst::Named(n, _) = t { Side::Name(n) } else { Side::Other(t) }
}

impl<'a> Compare<'a> {
    fn externs(&mut self, a: &'a ExternDef, b: &'a ExternDef) -> bool {
        a.params.len() == b.params.len() && a.params.iter().zip(&b.params).all(|(x, y)| self.types(&x.ty, &y.ty)) && self.rets(a.ret.as_ref(), b.ret.as_ref())
    }

    fn rets(&mut self, a: Option<&'a TypeAst>, b: Option<&'a TypeAst>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => self.types(a, b),
            (Some(TypeAst::Unit), None) | (None, Some(TypeAst::Unit)) | (None, None) => true,
            _ => false,
        }
    }

    fn alias(&self, t: &TypeAst) -> Option<&'a TypeAst> {
        let TypeAst::Named(n, _) = t else { return None };
        self.aliases.iter().find(|d| d.name == *n).map(|d| &d.ty)
    }

    fn types(&mut self, a: &'a TypeAst, b: &'a TypeAst) -> bool {
        let now = (side(a), side(b));
        if let (Side::Name(_), _) | (_, Side::Name(_)) = now {
            if now.0 == now.1 || self.going_on.contains(&now) {
                return true;
            }
            self.going_on.push(now);
        }
        match (self.alias(a), self.alias(b)) {
            (None, None) => {}
            (x, y) => return self.types(x.unwrap_or(a), y.unwrap_or(b)),
        }
        match (a, b) {
            (TypeAst::Never, TypeAst::Never) | (TypeAst::Unit, TypeAst::Unit) => true,
            (TypeAst::Of(x), TypeAst::Of(y)) => x.0 == y.0 && x.1.len() == y.1.len() && x.1.iter().zip(&y.1).all(|(x, y)| self.types(x, y)),
            (TypeAst::Ptr(x), TypeAst::Ptr(y)) | (TypeAst::Slice(x), TypeAst::Slice(y)) | (TypeAst::List(x), TypeAst::List(y)) => self.types(x, y),
            (TypeAst::Array(x, n), TypeAst::Array(y, m)) => match (&n.kind, &m.kind) {
                (ExprKind::Int(n, ..), ExprKind::Int(m, ..)) if n != m => false,
                _ => self.types(x, y),
            },
            (TypeAst::Fn(ps, r), TypeAst::Fn(qs, s)) => ps.len() == qs.len() && ps.iter().zip(qs).all(|(x, y)| self.types(x, y)) && self.rets(r.as_deref(), s.as_deref()),
            _ => false,
        }
    }
}

fn define(t: &Table, name: &mut String, pos: Pos) {
    if let Some(to) = t.get(name.as_str()).and_then(|l| l.iter().find(|d| d.file == pos.file)?.renamed.as_ref()) {
        name.clone_from(to);
    }
}

struct Walk<'a> {
    files: &'a [SourceFile],
    links: &'a [Vec<Link>],
    values: &'a Table,
    types: &'a Table,
    locals: Vec<(String, Option<String>)>, // and what it is called instead (see `local`)
    params: Vec<String>, // the types that are parameters of what is being looked at
}

impl<'a> Walk<'a> {
    fn new(files: &'a [SourceFile], links: &'a [Vec<Link>], values: &'a Table, types: &'a Table) -> Walk<'a> {
        Walk { files, links, values, types, locals: Vec::new(), params: Vec::new() }
    }

    // What `name` in the file of `pos` means: its name in the whole program, and whether it is a
    // constant. None: no file defines it.
    fn find<'n>(&'n self, table: &'n Table, name: &'n str, pos: Pos) -> R<Option<(&'n str, bool)>> {
        let links = &self.links[pos.file as usize];
        if let Some((file, n)) = name.split_once("::") {
            let Some(l) = links.iter().find(|l| l.alias.as_deref() == Some(file)) else { return Ok(None) };
            if l.file == NOT_READ {
                return Ok(Some((name, true))); // as it is (see `Names::want`); it may be a constant
            }
            return match table.get(n).and_then(|list| list.iter().find(|d| d.file == l.file)) {
                Some(d) => Ok(Some((d.name(n), d.constant))),
                None => {
                    let what = if std::ptr::eq(table, self.types) { "type" } else { "function, constant or static" };
                    err(pos, format!("there is no {what} `{n}` in {}", self.files[l.file as usize].path))
                }
            };
        }
        let Some(list) = table.get(name) else { return Ok(None) };
        if let Some(d) = list.iter().find(|d| d.file == pos.file) {
            return Ok(Some((d.name(name), d.constant)));
        }
        let mut seen = list.iter().filter(|d| links.iter().any(|l| l.file == d.file && l.alias.is_none()));
        if let Some(d) = seen.next() {
            // (a C function that several files declare is one function)
            if let Some(other) = seen.find(|o| o.renamed != d.renamed) {
                let path = |d: &Def| &self.files[d.file as usize].path;
                return err(pos, format!("`{name}` is in {} and in {}: write `use \"..\" as file;` for one of them, and `file::{name}`", path(d), path(other)));
            }
            return Ok(Some((d.name(name), d.constant)));
        }
        Ok(None)
    }

    // The same, where a name has to be there: one that is only in files which are not used here
    // is an error. `koto bind` and code generation tell of a name that is nowhere.
    fn global<'n>(&'n self, table: &'n Table, name: &'n str, pos: Pos) -> R<Option<&'n str>> {
        if let Some((to, _)) = self.find(table, name, pos)? {
            return Ok(Some(to));
        }
        match table.get(name) {
            Some(list) if !BUILTIN.contains(&name) => {
                let named = |d: &&Def| self.links[pos.file as usize].iter().find(|l| l.file == d.file).and_then(|l| l.alias.as_ref());
                if let Some(alias) = list.iter().find_map(|d| named(&d)) {
                    return err(pos, format!("unknown name `{name}`: write `{alias}::{name}`"));
                }
                err(pos, format!("`{name}` is in {}, which this file does not `use`", self.files[list[0].file as usize].path))
            }
            _ => Ok(None),
        }
    }

    fn rename(&self, table: &Table, name: &mut String, pos: Pos) -> R<()> {
        // for `koto bind`: it can be in the file that is to be written, although another file has
        // the same name (`::name` is not taken for that one; see `Names::want`)
        let unread = self.links[pos.file as usize].iter().any(|l| l.file == NOT_READ && l.alias.is_none());
        if unread && table.contains_key(name.as_str()) && !BUILTIN.contains(&name.as_str()) && self.find(table, name, pos)?.is_none() {
            name.insert_str(0, "::");
            return Ok(());
        }
        let to = self.global(table, name, pos)?.filter(|to| to != name).map(str::to_string);
        if let Some(to) = to {
            *name = to;
        }
        Ok(())
    }

    // A new local variable. Code generation would take it for a constant of the same name in a
    // file that is not used here: then the variable gets another name.
    fn local(&mut self, name: &mut String, pos: Pos) -> R<()> {
        let hidden = self.values.get(name.as_str()).is_some_and(|l| l.iter().any(|d| d.constant && d.renamed.is_none()));
        let mut to = None;
        if hidden && !matches!(self.find(self.values, name, pos), Ok(Some((n, _))) if n == name) {
            to = Some(format!("{name}'"));
        }
        self.locals.push((name.clone(), to.clone()));
        if let Some(to) = to {
            *name = to;
        }
        Ok(())
    }

    fn lookup(&self, name: &str) -> Option<&(String, Option<String>)> {
        self.locals.iter().rev().find(|l| l.0 == name)
    }

    fn ty(&mut self, t: &mut TypeAst) -> R<()> {
        match t {
            TypeAst::Never | TypeAst::Unit => Ok(()),
            TypeAst::Named(n, _) if self.params.contains(n) => Ok(()),
            TypeAst::Named(n, pos) => self.rename(self.types, n, *pos),
            TypeAst::Of(x) => {
                let (n, args, pos) = &mut **x;
                self.rename(self.types, n, *pos)?;
                args.iter_mut().try_for_each(|t| self.ty(t))
            }
            TypeAst::Ptr(t) | TypeAst::Slice(t) | TypeAst::List(t) => self.ty(t),
            TypeAst::Array(t, n) => {
                self.ty(t)?;
                self.expr(n)
            }
            TypeAst::Fn(ps, r) => ps.iter_mut().chain(r.as_deref_mut()).try_for_each(|t| self.ty(t)),
        }
    }

    fn block(&mut self, b: &mut Block) -> R<()> {
        let outer = self.locals.len();
        b.stmts.iter_mut().try_for_each(|s| self.stmt(s))?;
        b.tail.iter_mut().try_for_each(|e| self.expr(e))?;
        self.locals.truncate(outer);
        Ok(())
    }

    fn stmt(&mut self, s: &mut Stmt) -> R<()> {
        let outer = self.locals.len();
        match s {
            Stmt::Let { name, ty, init, pos, .. } => {
                ty.iter_mut().try_for_each(|t| self.ty(t))?;
                self.expr(init)?;
                self.local(name, *pos)
            }
            Stmt::LetElse(l) => {
                l.ty.iter_mut().try_for_each(|t| self.ty(t))?;
                self.expr(&mut l.init)?;
                self.block(&mut l.els)?;
                self.pattern(&mut l.pat, l.pat_pos)
            }
            Stmt::Assign { target, value, .. } => {
                self.expr(target)?;
                self.expr(value)
            }
            Stmt::Expr(e) | Stmt::Ended(e) | Stmt::Return(Some(e), _) => self.expr(e),
            Stmt::While { cond, body } => {
                self.expr(cond)?;
                self.block(body)
            }
            Stmt::Loop { body } => self.block(body),
            Stmt::Defer(body, _) => self.block(Rc::make_mut(body)),
            Stmt::For { var, start, end, body, pos, .. } => {
                self.expr(start)?;
                self.expr(end)?;
                self.local(var, *pos)?;
                self.block(body)?;
                self.locals.truncate(outer);
                Ok(())
            }
            Stmt::ForEach { items, body, .. } => {
                items.iter_mut().try_for_each(|x| self.expr(&mut x.over))?;
                items.iter_mut().try_for_each(|x| self.local(&mut x.name, x.pos))?;
                self.block(body)?;
                self.locals.truncate(outer);
                Ok(())
            }
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => Ok(()),
        }
    }

    fn pattern(&mut self, p: &mut Pattern, pos: Pos) -> R<()> {
        match p {
            Pattern::Any | Pattern::Else => Ok(()),
            // always a new variable
            Pattern::Name(n, _) => match self.find(self.values, n, pos)? {
                Some((_, true)) => constant_in_pattern(n, pos),
                Some(_) if n.contains("::") => err(pos, format!("`{n}` cannot be the name of a new variable")),
                _ => self.local(n, pos),
            },
            Pattern::Value(x) => self.expr(x),
            Pattern::Range(x, y, _) => {
                self.expr(x)?;
                self.expr(y)
            }
            Pattern::Variant(v) => {
                self.rename(self.types, &mut v.ty, pos)?;
                v.fields.iter_mut().try_for_each(|f| self.pattern(&mut f.1, f.2))
            }
            Pattern::Or(ps) => ps.iter_mut().try_for_each(|x| self.pattern(&mut x.0, x.1)),
        }
    }

    fn call(&self, name: &mut String, pos: Pos) -> R<()> {
        let Some((n, to)) = self.lookup(name) else { return self.rename(self.values, name, pos) };
        let local = to.as_ref().unwrap_or(n);
        // (`find`: if no function is seen from here, only the variable can be meant)
        let both = match self.find(self.values, name, pos)? {
            Some((global, _)) if global != local => format!("{local}?{global}"),
            _ if local == name => return Ok(()),
            _ => local.clone(),
        };
        *name = both;
        Ok(())
    }

    fn expr(&mut self, e: &mut Expr) -> R<()> {
        let pos = e.pos;
        match &mut e.kind {
            ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) => Ok(()),
            ExprKind::Var(n) => match self.lookup(n) {
                Some((_, None)) => Ok(()),
                Some((_, Some(to))) => {
                    *n = to.clone();
                    Ok(())
                }
                None => self.rename(self.values, n, pos),
            },
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::ArrayRepeat(a, b) => {
                self.expr(a)?;
                self.expr(b)
            }
            ExprKind::Unary(_, x) | ExprKind::Try(x) | ExprKind::AddrOf(x) | ExprKind::Field(x, _) => self.expr(x),
            ExprKind::Call { name, type_args, args } => {
                self.call(name, pos)?;
                type_args.iter_mut().try_for_each(|t| self.ty(t))?;
                args.iter_mut().try_for_each(|x| self.expr(x))
            }
            ExprKind::CallPtr(f, args) => {
                self.expr(f)?;
                args.iter_mut().try_for_each(|x| self.expr(x))
            }
            ExprKind::SliceOf(x, a, b) => {
                self.expr(x)?;
                a.iter_mut().chain(b).try_for_each(|x| self.expr(x))
            }
            ExprKind::StructLit { name, fields, .. } => {
                self.rename(self.types, name, pos)?;
                fields.iter_mut().try_for_each(|f| self.expr(&mut f.1))
            }
            ExprKind::Variant(v) => {
                self.rename(self.types, &mut v.ty, pos)?;
                v.list.iter_mut().try_for_each(|t| self.ty(t))?;
                v.fields.iter_mut().try_for_each(|f| self.expr(&mut f.1))
            }
            ExprKind::Cast(x, t) => {
                self.expr(x)?;
                self.ty(t)
            }
            ExprKind::If { cond, then, els } => {
                self.expr(cond)?;
                self.block(then)?;
                els.iter_mut().try_for_each(|x| self.expr(x))
            }
            ExprKind::Match(on, arms) => {
                self.expr(on)?;
                let outer = self.locals.len();
                for a in arms {
                    self.pattern(&mut a.pat, a.pos)?;
                    self.expr(&mut a.body)?;
                    self.locals.truncate(outer);
                }
                Ok(())
            }
            ExprKind::Chain(x, els) => {
                self.expr(x)?;
                els.iter_mut().try_for_each(|x| self.expr(x))
            }
            ExprKind::Otherwise => Ok(()),
            ExprKind::Block(b) => self.block(b),
            ExprKind::ArrayLit(xs) => xs.iter_mut().try_for_each(|x| self.expr(x)),
        }
    }
}
