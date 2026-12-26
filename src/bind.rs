// `koto bind prog.k`: write the declarations of what prog.k uses from C headers, as koto
// source, into the file that `use "decls.k" from "windows.h", ..;` names. This is the only
// time that the headers are read: a build reads the file written here.
//
// The C compiler (cl.exe, next to link.exe) expands the headers and the macros; cparse.rs
// reads the result; bind_names.rs finds the names: the types, functions and constants that
// the program uses and does not declare. Structs that are only pointed to are written as
// `struct X;`, and methods of COM interfaces that the program does not name as empty slots.
use crate::ast::{Program, Target};
use crate::bind_libs::Libs;
use crate::bind_names::Names;
use crate::cparse::{CFn, CTy, Val, C, T};
use crate::lexer::{err, CompileError, Pos};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

pub fn run(path: &str, prog: &mut Program) -> Result<(), CompileError> {
    let start = std::time::Instant::now();
    crate::load_uses(prog, Target::Windows, true)?;
    let mut from = prog.uses.iter().filter(|u| u.is_for(Target::Windows) && !u.headers.is_empty());
    let Some(u) = from.next() else {
        return err(Pos { line: 1, col: 1, file: 0 }, "nothing to bind: write `use \"decls.k\" from \"windows.h\";` with the C headers");
    };
    if let Some(second) = from.next() {
        return err(second.pos, "only one `use .. from` in a program: name all headers in the first");
    }
    let names = Names::of(prog);
    let (text, include) = preprocess(path, &u.headers, &names.wanted).or_else(|e| err(u.pos, e))?;
    let mut c = C::read(&text);

    // the values of macros, after the headers: `@ number = expansion ;`
    let mut macros = HashMap::new();
    while c.eat("@") {
        let T::Num(k) = c.bump() else { break };
        c.eat("=");
        macros.insert(k.parse::<usize>().unwrap(), c.place());
        while !matches!(c.peek(), T::P("@") | T::End) {
            c.bump();
        }
    }

    let mut w = Writer { c, names: &names, out: Default::default(), opaque: Default::default(), rec_names: Default::default(), libs: Libs::new() };
    let mut problems = Vec::new();
    for (k, (name, pos)) in names.wanted.iter().enumerate() {
        let done = w.name(name, macros.get(&k).copied());
        if let (Err(e), false) = (done, names.maybe.contains(name)) {
            problems.push((*pos, format!("`{name}` {e}")));
        }
    }
    let sdk = include.split(['\\', '/', ';']).find(|p| p.starts_with("10.0.")).map_or(String::new(), |v| format!(" (Windows SDK {v})"));
    let program = Path::new(path).file_name().unwrap().to_string_lossy();
    let mut out = format!("// Written by `koto bind {program}` from {}{sdk}.\n// Do not edit: change {program} and run it again.\n", u.headers.join(", "));
    let n = w.write(&mut out);
    let file = crate::beside(path, &u.path);
    if let Err(e) = std::fs::write(&file, &out) {
        return err(u.pos, format!("cannot write {}: {e}", file.display()));
    }
    eprintln!("[koto bind] {}: {n} declarations, {} lines | {:.0} ms", file.display(), out.lines().count(), start.elapsed().as_secs_f64() * 1000.0);
    for (pos, m) in &problems {
        eprintln!("{}:{}:{}: not declared: {m}", prog.files[pos.file as usize].path, pos.line, pos.col);
    }
    if !problems.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

// Headers and macros expanded by the C compiler, and the INCLUDE path it used.
fn preprocess(path: &str, headers: &[String], wanted: &[(String, Pos)]) -> Result<(String, String), String> {
    let (cl, env) = crate::link::c_compiler()?;
    let mut src = String::from("#define INITGUID\n"); // DEFINE_GUID gives the value
    for h in headers {
        writeln!(src, "#include \"{h}\"").unwrap();
    }
    for (k, (name, _)) in wanted.iter().enumerate() {
        writeln!(src, "@ {k} = {name} ;").unwrap();
    }
    let file = std::env::temp_dir().join(format!("koto-bind-{}.c", std::process::id()));
    std::fs::write(&file, src).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let here = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut cmd = std::process::Command::new(&cl);
    cmd.args(["/nologo", "/E", "/TC", "/utf-8", "/I"]).arg(here).arg(&file).envs(env.iter().cloned()).env("VSLANG", "1033");
    let o = cmd.output();
    let _ = std::fs::remove_file(&file);
    let o = o.map_err(|e| format!("cannot run {}: {e}", cl.display()))?;
    if !o.status.success() {
        let text = String::from_utf8_lossy(&o.stderr).into_owned();
        return Err(format!("the C compiler reports\n{}", text.lines().filter(|l| l.contains("error")).collect::<Vec<_>>().join("\n")));
    }
    let include = env.into_iter().find(|(k, _)| k == "INCLUDE").map_or(String::new(), |e| e.1);
    Ok((String::from_utf8_lossy(&o.stdout).into_owned(), include))
}

// ---------------------------------------------------------------- koto declarations

#[derive(Default)]
struct Sections {
    types: BTreeMap<String, String>,
    structs: Vec<(String, String)>, // a struct comes after those it holds
    consts: BTreeMap<String, String>,
    statics: BTreeMap<String, String>,
    fns: BTreeMap<(String, String), String>, // by library
}

struct Writer<'a> {
    c: C<'a>,
    names: &'a Names,
    out: Sections,
    opaque: BTreeSet<String>,
    rec_names: HashMap<usize, String>, // structs that are written, or being written
    libs: Libs,
}

type W<T> = Result<T, String>;

// a name in C that is a word of koto
fn safe(name: &str) -> String {
    match name {
        "enum" | "match" | "fn" | "inline" | "extern" | "const" | "static" | "let" | "mut" | "struct" | "if" | "else" | "while" | "loop" | "for" | "in" | "break"
        | "continue" | "return" | "defer" | "as" | "true" | "false" | "null" => format!("{name}_"),
        _ => name.to_string(),
    }
}

impl<'a> Writer<'a> {
    // declare one name of the program; `expansion`: where the macro of that name is expanded
    fn name(&mut self, name: &str, expansion: Option<usize>) -> W<()> {
        if let Some(at) = expansion {
            self.c.seek(at);
            let first = self.c.bump();
            let single = self.c.peek() == T::P(";");
            match first {
                T::Id(n) if n == name && single => {} // not a macro
                T::Str(s) if single && !s.contains('\\') => {
                    self.out.statics.insert(name.into(), format!("static {name}: *u8 = \"{s}\";"));
                    return Ok(());
                }
                _ => {
                    self.c.seek(at);
                    if let Some(v) = self.c.value().filter(|_| self.c.peek() == T::P(";")) {
                        let decimal = single && matches!(first, T::Num(n) if !n.starts_with("0x") && !n.starts_with("0X"));
                        self.constant(name, v, decimal);
                        return Ok(());
                    }
                    return match first {
                        T::Id(n) if single => Err(format!("is a macro for `{n}`: write that")),
                        _ => Err("is a macro that is not a number".into()),
                    };
                }
            }
        }
        if let Some((&key, _)) = self.c.typedefs.get_key_value(name) {
            return self.typedef(key);
        }
        if let Some(f) = self.c.funcs.get(name).cloned() {
            return self.function(name, &f);
        }
        if let Some(&v) = self.c.enums.get(name) {
            self.constant(name, Val::int(v, 4, true), false);
            return Ok(());
        }
        if let Some((ty, at)) = self.c.inits.get(name).cloned() {
            return self.initialized(name, &ty, at);
        }
        if let Some(&r) = self.c.tags.get(name).filter(|r| !self.c.recs[**r].union) {
            return self.record(r, "").map(|_| ());
        }
        Err("is not in these headers (a macro with arguments has to be written as a function)".into())
    }

    fn constant(&mut self, name: &str, v: Val, decimal: bool) {
        let n = v.int;
        let text = if let Some(f) = v.float {
            format!("{f:?};")
        } else if n < 0 && v.signed {
            let hex = if n >= i32::MIN as i64 { format!("0x{:08X}", n as i32) } else { format!("0x{n:X}") };
            if n > -256 { format!("{n};") } else { format!("{n}; // {hex}") }
        } else if (0..256).contains(&n) || (decimal && (0..=i32::MAX as i64).contains(&n)) {
            format!("{n};")
        } else {
            format!("0x{n:X};") // hex is a bit pattern: it can be an i32 as well as a u32
        };
        self.out.consts.insert(name.into(), format!("const {name} = {text}"));
    }

    // a variable with a value: a GUID, or a number
    fn initialized(&mut self, name: &str, ty: &CTy<'a>, at: usize) -> W<()> {
        self.c.seek(at);
        if self.c.peek() != T::P("{") {
            let v = self.c.value().ok_or("has a value that is not a number")?;
            self.constant(name, v, false);
            return Ok(());
        }
        if self.c.typedefs.get("GUID").map(|t| self.c.plain(t)) != Some(self.c.plain(ty)) {
            return Err("is a variable, not a number or a GUID".into());
        }
        let mut v = Vec::new();
        while v.len() < 11 {
            if let T::P("{" | "," | "}") = self.c.peek() {
                self.c.bump();
            } else {
                v.push(self.c.value().ok_or("is a GUID with a value that is not a number")?.int);
            }
        }
        self.typedef("GUID")?;
        let bytes: Vec<String> = v[3..].iter().map(|b| format!("0x{b:02x}")).collect();
        let fields = format!("Data1: 0x{:08x}, Data2: 0x{:04x}, Data3: 0x{:04x}, Data4: [{}]", v[0], v[1], v[2], bytes.join(", "));
        self.out.statics.insert(name.into(), format!("static {name}: GUID = GUID {{ {fields} }};"));
        Ok(())
    }

    fn typedef(&mut self, name: &'a str) -> W<()> {
        if self.names.declared.contains(name) || self.out.types.contains_key(name) {
            return Ok(());
        }
        let to = self.c.typedefs[name].clone();
        let plain = self.c.plain(&to).clone();
        let to = match plain {
            CTy::Rec(r) if !self.c.recs[r].union => self.record(r, "")?,
            // not `type A = B;` with another name of the same handle
            _ => self.ty(&plain, true)?,
        };
        if to != name {
            self.out.types.insert(name.into(), format!("type {name} = {to};"));
        }
        Ok(())
    }

    // Handles (HWND, HDC, ..) keep their names: they are pointers to a `struct NAME__` that
    // exists only to tell them apart.
    fn is_handle(&self, name: &str) -> bool {
        let CTy::Ptr(t) = self.c.plain(&self.c.typedefs[name]) else { return false };
        matches!(**t, CTy::Rec(r) if self.c.recs[r].tag.is_some_and(|t| t.ends_with("__")))
    }

    // `follow`: write the fields of a struct that this points to
    fn ty(&mut self, t: &CTy<'a>, follow: bool) -> W<String> {
        Ok(match t {
            CTy::Named(n) if self.is_handle(n) => {
                self.typedef(n)?;
                n.to_string()
            }
            CTy::Named(n) => {
                let t = self.c.typedefs[n].clone();
                self.ty(&t, follow)?
            }
            CTy::Void => return Err("uses `void` as a value".into()),
            CTy::Char => "u8".into(), // like the strings of koto
            CTy::Bool => "bool".into(),
            CTy::Int(n, signed) => format!("{}{}", if *signed { 'i' } else { 'u' }, *n as u32 * 8),
            CTy::Float(n) => format!("f{}", *n as u32 * 8),
            CTy::Arr(e, n) => format!("[{}; {n}]", self.ty(e, follow)?),
            CTy::Fn(f) => self.fn_type(f, follow)?,
            CTy::Ptr(to) if matches!(**to, CTy::Named(n) if self.is_handle(n)) => format!("*{}", self.ty(to, false)?),
            CTy::Ptr(to) => match self.c.plain(to).clone() {
                CTy::Void => "*void".into(),
                CTy::Fn(f) => self.fn_type(&f, follow)?,
                CTy::Rec(r) if self.c.recs[r].union => "*void".into(),
                CTy::Rec(r) => {
                    let marker = self.c.recs[r].tag.is_some_and(|t| t.ends_with("__"));
                    if follow && !marker {
                        format!("*{}", self.record(r, "")?)
                    } else {
                        let n = self.rec_name(r, "")?;
                        if !self.names.declared.contains(&n) {
                            self.opaque.insert(n.clone());
                        }
                        format!("*{n}")
                    }
                }
                to => format!("*{}", self.ty(&to, follow)?),
            },
            // koto has no unions: integers that take the same place
            CTy::Rec(r) if self.c.recs[*r].union => {
                let (size, align) = self.c.size_align(t).ok_or("uses a union that is only declared")?;
                if align > 8 {
                    return Err("needs an alignment of 16 or more".into());
                }
                format!("[u{}; {}]", align * 8, size / align)
            }
            CTy::Rec(r) => self.record(*r, "")?,
        })
    }

    fn fn_type(&mut self, f: &CFn<'a>, follow: bool) -> W<String> {
        if f.variadic {
            return Ok("*void".into());
        }
        let ps = f.params.iter().map(|p| self.ty(&p.1, false)).collect::<W<Vec<_>>>()?;
        Ok(format!("fn({}){}", ps.join(", "), self.ret(&f.ret, follow)?))
    }

    fn ret(&mut self, t: &CTy<'a>, follow: bool) -> W<String> {
        Ok(if *self.c.plain(t) == CTy::Void { String::new() } else { format!(" -> {}", self.ty(t, follow)?) })
    }

    // the name of the type as programs write it: `RECT`, not `tagRECT`
    fn rec_name(&self, r: usize, otherwise: &str) -> W<String> {
        let tag = self.c.recs[r].tag;
        let own = tag.filter(|t| matches!(self.c.typedefs.get(t), Some(CTy::Rec(x)) if *x == r));
        match own.or(self.c.typedef_names.get(&r).copied()).or(tag) {
            Some(n) => Ok(n.to_string()),
            None if otherwise.is_empty() => Err("uses a struct without a name".into()),
            None => Ok(otherwise.to_string()),
        }
    }

    // write a struct with its fields, and give its name (`otherwise` if it has none in C)
    fn record(&mut self, r: usize, otherwise: &str) -> W<String> {
        if let Some(n) = self.rec_names.get(&r) {
            return Ok(n.clone());
        }
        let name = self.rec_name(r, otherwise)?;
        if self.names.declared.contains(&name) {
            return Ok(name);
        }
        if self.c.recs[r].fields.is_none() {
            self.opaque.insert(name.clone());
            return Ok(name);
        }
        self.rec_names.insert(r, name.clone());
        match self.fields(r, &name) {
            Ok(text) => {
                self.out.structs.push((name.clone(), text));
                Ok(name)
            }
            Err(e) => {
                self.rec_names.remove(&r);
                Err(e)
            }
        }
    }

    fn fields(&mut self, r: usize, name: &str) -> W<String> {
        let l = self.c.layout(r).ok_or(format!("needs `{name}`, which has fields of unknown size"))?;
        let is_fn = |t: &CTy<'a>| matches!(self.c.plain(t), CTy::Ptr(t) if matches!(self.c.plain(t), CTy::Fn(_)));
        let mut fields: Vec<String> = Vec::new();
        if name.ends_with("Vtbl") && l.members.iter().all(|m| is_fn(&m.ty)) {
            // the methods that the program names; the slots between them are kept free
            let mut free = 0;
            for (k, m) in l.members.iter().enumerate() {
                let n = m.name.unwrap_or("");
                if self.names.fields.contains(n) {
                    fields.extend(slots(k, free));
                    free = 0;
                    fields.push(format!("    {n}: {}, // {k}", self.ty(&m.ty, true)?));
                } else {
                    free += 1;
                }
            }
            fields.extend(slots(l.members.len(), free));
        } else {
            let (mut off, mut align) = (0u64, 1u64);
            for m in &l.members {
                let field = m.name.map_or_else(|| format!("_{}{}", if m.bits { "bits" } else { "u" }, m.off), safe);
                let (size, a) = self.c.size_align(&m.ty).unwrap();
                if m.off % a != 0 {
                    return Err(format!("needs `{name}`, which is packed: koto has no such structs"));
                }
                if off.next_multiple_of(a) != m.off {
                    fields.push(format!("    _pad{off}: [u8; {}],", m.off - off));
                }
                (off, align) = (m.off + size, align.max(a));
                if size == 0 {
                    continue; // `T last[];`
                }
                let (ty, note) = match *self.c.plain(&m.ty) {
                    CTy::Rec(x) if self.c.recs[x].union => (self.ty(&m.ty, false)?, " // a union"),
                    CTy::Rec(x) => (self.record(x, &format!("{name}_{field}"))?, ""),
                    // the fields behind a pointer are only of use if the program follows it
                    _ => (self.ty(&m.ty, self.names.fields.contains(&field))?, if m.bits { " // bit fields" } else { "" }),
                };
                fields.push(format!("    {field}: {ty},{note}"));
            }
            if align != l.align {
                return Err(format!("needs `{name}`, which has an alignment that koto cannot give it"));
            }
            if off.next_multiple_of(align) != l.size {
                fields.push(format!("    _pad{off}: [u8; {}],", l.size - off));
            }
        }
        // on one line if it fits
        let short: Vec<&str> = fields.iter().map(|f| f.trim_start()).collect();
        let short = format!("struct {name} {{ {} }}", short.join(" ").trim_end_matches(','));
        Ok(if short.contains("//") || short.len() > 130 { format!("struct {name} {{\n{}\n}}", fields.join("\n")) } else { short })
    }

    fn function(&mut self, name: &str, f: &CFn<'a>) -> W<()> {
        if f.variadic {
            return Err("takes any number of arguments: declare it with those that you pass (`extern \"lib\" fn ..;`)".into());
        }
        let mut params = Vec::new();
        for (k, (p, t)) in f.params.iter().enumerate() {
            params.push(format!("{}: {}", p.map_or(format!("_{k}"), safe), self.ty(t, false)?));
        }
        let ret = if f.returns { self.ret(&f.ret, true)? } else { " -> !".into() };
        let lib = self.libs.find(name).ok_or("is a function that no import library has (it may be written in the header itself)")?;
        let from = if lib.is_empty() { String::new() } else { format!("\"{lib}\" ") };
        self.out.fns.insert((lib, name.into()), format!("extern {from}fn {name}({}){ret};", params.join(", ")));
        Ok(())
    }

    // everything in order; returns how many declarations there are
    fn write(&mut self, out: &mut String) -> usize {
        let s = &self.out;
        let written: HashSet<&String> = s.structs.iter().map(|x| &x.0).collect();
        let opaque: Vec<String> = self.opaque.iter().filter(|n| !written.contains(n)).map(|n| format!("struct {n};")).collect();
        let parts: [Vec<&String>; 6] = [
            s.types.values().collect(),
            opaque.iter().collect(),
            s.structs.iter().map(|x| &x.1).collect(),
            s.consts.values().collect(),
            s.statics.values().collect(),
            s.fns.values().collect(),
        ];
        for p in parts.iter().filter(|p| !p.is_empty()) {
            out.push('\n');
            p.iter().for_each(|x| writeln!(out, "{x}").unwrap());
        }
        parts.iter().map(|p| p.len()).sum()
    }
}

// `free` methods before number k that the program does not name
fn slots(k: usize, free: usize) -> Option<String> {
    match free {
        0 => None,
        1 => Some(format!("    _{}: i64,", k - 1)),
        n => Some(format!("    _{}: [i64; {n}],", k - n)),
    }
}
