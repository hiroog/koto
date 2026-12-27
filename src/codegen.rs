// Type checking + lowering to Cranelift IR in a single pass over each function.
//
// Design rules (the "what you write is what runs" contract):
//  * Structs are plain values. A struct local is split into one SSA variable per
//    scalar leaf, so it lives in registers; nothing is heap-allocated behind your back.
//  * Memory is only touched through explicit pointers: `p[i]`, `p[i].field`.
//    Layout is C-like (fields in declared order, natural alignment), so AoS vs SoA
//    is a choice made in the source.
//  * No implicit numeric conversions. Use `as`.
//  * The only optimizations are Cranelift's (register allocation, instruction
//    selection, simple local cleanups). No inlining, no vectorization, no reordering.
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{self, types, AbiParam, BlockArg, InstBuilder, MemFlagsData, SourceLoc, UserFuncName, Value};
use cranelift_codegen::isa::{self, CallConv};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
#[cfg(windows)]
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

use crate::ast::*;
use crate::bind_names::Names;
use crate::debug::{self, Code};
use crate::format::{self, Piece, Spec};
use crate::lexer::{err, CompileError, Digits, Pos};
use crate::names::local_and_global;

type R<T> = Result<T, CompileError>;

// evaluate an operand; if it diverged, the whole expression diverges
macro_rules! val {
    ($s:ident, $e:expr, $exp:expr) => {{
        let v = $s.expr($e, $exp)?;
        if $s.term {
            return Ok(V::never());
        }
        v
    }};
}

mod generic;
mod later;
mod list;
mod matching;
#[cfg(test)]
pub mod trace;
use generic::Generic;
use later::Open;
use matching::{EnumInfo, EnumTag, Which};

#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    Unit,
    Never, // type of an expression that does not finish (return/break inside)
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Ptr(Box<Ty>),
    Void, // only as `*void`: the address of something of unknown type
    Struct(usize),
    // SIMD vector: 4 or 8 lanes of 32 bits. Lowered to one 128-bit Cranelift
    // vector per 4 lanes (Cranelift's x64 backend has no 256-bit types, so an
    // x8 vector is exactly two 128-bit registers and every op is two instructions).
    Vec(Lane, u8),
    // address of a function with the platform C calling convention: fn(params) -> ret
    FnPtr(Vec<Ty>, Box<Ty>),
    // [T; N]: N elements back to back. As a value it is N groups of leaves (registers);
    // in memory it has C layout
    Array(Box<Ty>, u32),
    // [T]: two leaves, the address of the first element (`.ptr`) and their number (`.len`, i64)
    Slice(Box<Ty>),
    // Vec<T>: three leaves, `.ptr`, `.len` and `.cap` (see list.rs)
    List(Box<Ty>),
    // Format: a format string and its values, only as the last parameter of a function. Two
    // leaves, the addresses that the runtime takes (see `formatted`).
    Format,
    // an enum (see matching.rs); one without values in any variant is a single integer of
    // this machine type
    Enum(usize, Option<ir::Type>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lane {
    F32,
    I32,
    Mask, // result of a vector comparison: each lane all-ones or all-zeros
}

impl Ty {
    fn is_int(&self) -> bool {
        self.int_bits().is_some()
    }
    fn is_unsigned(&self) -> bool {
        matches!(self, Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64)
    }
    // (bits, signed) of an integer type
    fn int_bits(&self) -> Option<(u32, bool)> {
        Some(match self {
            Ty::I8 => (8, true),
            Ty::I16 => (16, true),
            Ty::I32 => (32, true),
            Ty::I64 => (64, true),
            Ty::U8 => (8, false),
            Ty::U16 => (16, false),
            Ty::U32 => (32, false),
            Ty::U64 => (64, false),
            _ => return None,
        })
    }
    fn is_float(&self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }
    // scalar type of one lane (masks read as i32: -1 or 0)
    fn lane_ty(&self) -> Option<Ty> {
        match self {
            Ty::Vec(Lane::F32, _) => Some(Ty::F32),
            Ty::Vec(_, _) => Some(Ty::I32),
            _ => None,
        }
    }

    // the same for a vector of numbers, not for a mask
    fn number_lane(&self) -> Option<Ty> {
        self.lane_ty().filter(|_| !matches!(self, Ty::Vec(Lane::Mask, _)))
    }
}

fn chunk_ir(l: Lane) -> ir::Type {
    match l {
        Lane::F32 => types::F32X4,
        _ => types::I32X4,
    }
}

// what types are laid out from (needed until all structs are done)
struct Defs<'d> {
    structs: &'d [&'d StructDef], // those without parameters
    enums: &'d [&'d EnumDef], // those without parameters
}

struct FieldInfo {
    name: String,
    ty: Ty,
    offset: u32,
    leaf_start: usize,
}

// what is known of a struct before it is laid out
struct StructTag {
    name: String,
    opaque: bool, // `struct X;`
    of: generic::Of,
    info: OnceCell<StructInfo>, // set when it is laid out
}

struct StructInfo { // or a variant of an enum
    name: String,
    fields: Vec<FieldInfo>,
    opaque: bool,
    size: u32,
    align: u32,
    nleaves: usize,
}

impl StructInfo {
    // The field number of each `name: value` in a literal. Without a final `..`
    // (`rest`) every field must be given.
    fn match_fields(&self, given: &[(String, Expr)], rest: bool, pos: Pos) -> R<Vec<usize>> {
        let mut idx = Vec::with_capacity(given.len());
        for (fname, fe) in given {
            let Some(k) = self.fields.iter().position(|f| &f.name == fname) else {
                return err(fe.pos, format!("struct `{}` has no field `{fname}`", self.name));
            };
            if idx.contains(&k) {
                return err(fe.pos, format!("field `{fname}` given twice"));
            }
            idx.push(k);
        }
        if !rest {
            if let Some(k) = (0..self.fields.len()).find(|k| !idx.contains(k)) {
                return err(pos, format!("missing field `{}` in `{}` (end the literal with `..` to make the other fields zero)", self.fields[k].name, self.name));
            }
        }
        Ok(idx)
    }
}

pub struct Types {
    // Of structs and enums, those without parameters come first; one with types for its
    // parameters is added when the first use of it is found, also while functions are
    // compiled. They are kept until the compiler ends, so that references to them stay valid.
    structs: RefCell<Vec<&'static StructTag>>,
    by_name: HashMap<String, usize>,
    enums: RefCell<Vec<&'static EnumTag>>,
    enum_names: HashMap<String, usize>,
    generics: Vec<Generic>,
    generic_names: HashMap<String, usize>,
    pending: RefCell<Vec<Ty>>, // structs and enums that were added and are not laid out yet
    active: RefCell<Vec<Ty>>,     // what is being laid out right now
    laid_out: bool, // are the sizes known?
    aliases: HashMap<String, TypeAst>, // `type X = T;`
    consts: Consts,
    // `const X = 5;`: used like the expression itself, so its type comes from the context.
    // (It is in `consts` as well, with the type that it has without one.)
    untyped: HashMap<String, Expr>,
}

// Every `const`, evaluated.
type Consts = HashMap<String, (Ty, Const)>;

// The value of a constant expression. An integer is kept as the i64 that its type extends
// to (by its own sign), an f32 as the f64 of the same value.
#[derive(Clone, Copy, Debug)]
enum Const {
    Int(i64),
    Float(f64),
    Bool(bool),
}

// `x` cut to the width of the integer type `t`, then extended by its sign
fn wrap(x: i64, t: &Ty) -> i64 {
    let (bits, signed) = t.int_bits().unwrap();
    let up = 64 - bits;
    if signed { x << up >> up } else { ((x as u64) << up >> up) as i64 }
}

impl Types {
    fn build(structs: &[StructDef], enums: &[EnumDef], type_defs: &[TypeDef], consts: &[ConstDef]) -> R<Types> {
        let (open_structs, defs): (Vec<&StructDef>, Vec<&StructDef>) = structs.iter().partition(|d| !d.params.is_empty());
        let mut by_name = HashMap::new();
        for (i, d) in defs.iter().enumerate() {
            if by_name.insert(d.name.clone(), i).is_some() {
                return err(d.pos, format!("struct `{}` defined twice", d.name));
            }
        }
        let mut enum_names = HashMap::new();
        let (generics, plain): (Vec<&EnumDef>, Vec<&EnumDef>) = enums.iter().partition(|d| !d.params.is_empty());
        for (i, d) in plain.iter().enumerate() {
            if by_name.contains_key(&d.name) || enum_names.insert(d.name.clone(), i).is_some() {
                return err(d.pos, format!("type `{}` defined twice", d.name));
            }
        }
        let mut generic_names = HashMap::new();
        let open = generics.iter().map(|d| (&d.name, d.pos)).chain(open_structs.iter().map(|d| (&d.name, d.pos)));
        for (i, (name, pos)) in open.enumerate() {
            if by_name.contains_key(name) || enum_names.contains_key(name) || generic_names.insert(name.clone(), i).is_some() {
                return err(pos, format!("type `{name}` defined twice"));
            }
        }
        let mut aliases = HashMap::new();
        for d in type_defs {
            if by_name.contains_key(&d.name) || enum_names.contains_key(&d.name) || generic_names.contains_key(&d.name) || aliases.insert(d.name.clone(), d.ty.clone()).is_some() {
                return err(d.pos, format!("type `{}` defined twice", d.name));
            }
        }
        let mut t = Types {
            structs: RefCell::default(),
            by_name,
            enums: RefCell::default(),
            enum_names,
            generics: Vec::new(),
            generic_names,
            pending: RefCell::default(),
            active: RefCell::default(),
            laid_out: false,
            aliases,
            consts: HashMap::new(),
            untyped: HashMap::new(),
        };
        for d in &defs {
            t.add_struct(StructTag { name: d.name.clone(), opaque: d.opaque, of: None, info: OnceCell::new() });
        }
        for d in type_defs {
            if t.names_itself(&d.ty, &d.name, type_defs.len()) {
                return err(d.pos, format!("type `{}` is defined by itself", d.name));
            }
        }
        for d in &plain {
            t.add_enum(EnumTag::of(d, &t)?);
        }
        t.add_generics(&generics, &open_structs)?;
        // array lengths in structs need the constants, `size_of` in a constant needs the
        // structs: constants without `size_of` first, then the structs, then the others
        let mut by_const = HashMap::new();
        for c in consts {
            if by_const.insert(c.name.as_str(), c).is_some() {
                return err(c.pos, format!("`{}` defined twice", c.name));
            }
        }
        for c in consts {
            t.eval_const(c, &by_const, false, &mut Vec::new())?;
        }
        let defs = Defs { structs: &defs, enums: &plain };
        for i in 0..defs.structs.len() {
            t.lay_out(&Ty::Struct(i), &defs)?;
        }
        for i in 0..plain.len() {
            t.lay_out(&t.enum_ty(i), &defs)?;
        }
        t.lay_out_pending(&defs)?;
        t.laid_out = true;
        for c in consts {
            t.eval_const(c, &by_const, true, &mut Vec::new())?;
        }
        Ok(t)
    }

    // Evaluate one `const` after the constants it names. False: it needs `size_of`, and the
    // structs are not laid out yet.
    fn eval_const<'c>(&mut self, c: &'c ConstDef, all: &HashMap<&str, &'c ConstDef>, laid_out: bool, active: &mut Vec<&'c str>) -> R<bool> {
        if self.consts.contains_key(&c.name) {
            return Ok(true);
        }
        if active.contains(&c.name.as_str()) {
            return err(c.pos, format!("constant `{}` is defined by itself", c.name));
        }
        active.push(&c.name);
        let (mut names, mut ready) = (Vec::new(), true);
        walk_expr(&c.value, &mut |e| match &e.kind {
            ExprKind::Var(n) => names.push(n.clone()),
            ExprKind::Call { name, .. } if name == "size_of" => ready = laid_out,
            _ => {}
        });
        for n in names {
            if let Some(d) = all.get(n.as_str()) {
                ready &= self.eval_const(d, all, laid_out, active)?;
            }
        }
        active.pop();
        if ready {
            let Some(ty) = &c.ty else {
                let (ty, v) = self.const_expr(&c.value, None, &[])?;
                let known = |n: &str| self.untyped.contains_key(n);
                if !is_flexible(&c.value, &|_| false, &known, &|_| false) || !(ty.is_int() || ty.is_float()) {
                    return err(c.pos, format!("write the type: `const {}: {} = ..` (without one, only numbers without a type can be the value)", c.name, self.show(&ty)));
                }
                self.untyped.insert(c.name.clone(), c.value.clone());
                self.consts.insert(c.name.clone(), (ty, v));
                return Ok(true);
            };
            let ty = self.resolve(ty)?;
            if !(ty.is_int() || ty.is_float() || ty == Ty::Bool || matches!(ty, Ty::Enum(_, Some(_)))) {
                return err(c.pos, "a constant is a number, a `bool` or an enum without values (use a `static` for anything else)");
            }
            let v = self.constant(&c.value, &ty)?;
            self.consts.insert(c.name.clone(), (ty, v));
        }
        Ok(ready)
    }

    // the value of a constant expression that must have type `want`
    fn constant(&self, e: &Expr, want: &Ty) -> R<Const> {
        let (t, v) = self.const_expr(e, Some(want), &[])?;
        if t != *want {
            return err(e.pos, format!("constant: expected `{}`, found `{}`", self.show(want), self.show(&t)));
        }
        Ok(v)
    }

    // the N of `[T; N]`: any integer type
    fn array_len(&self, e: &Expr, args: &generic::Args) -> R<u32> {
        match self.const_expr(e, None, args)? {
            (t, Const::Int(n)) if (1..=1 << 24).contains(&n) && t.is_int() => Ok(n as u32),
            (t, Const::Int(n)) if t.is_int() => err(e.pos, format!("array length must be from 1 to 16777216, found {n}")),
            (t, _) => err(e.pos, format!("array length must be an integer, found `{}`", self.show(&t))),
        }
    }

    // Evaluate a constant expression, by the typing and the arithmetic of run-time code.
    // `args`: what the types that are parameters stand for where it is written.
    fn const_expr(&self, e: &Expr, exp: Option<&Ty>, args: &generic::Args) -> R<(Ty, Const)> {
        let suffix = |suf: &Option<String>| suf.as_ref().map(|s| self.resolve(&TypeAst::Named(s.clone(), e.pos))).transpose();
        let float = |t: Ty, x: f64| if t == Ty::F32 { (t, Const::Float(x as f32 as f64)) } else { (t, Const::Float(x)) };
        let int = |v: i64, suf: &Option<String>, digits: Digits| {
            let t = suffix(suf)?.or(exp.filter(|t| t.is_int()).cloned()).unwrap_or(own_type(digits));
            let (bits, signed) = t.int_bits().unwrap();
            match int_literal(v, bits, signed, digits) {
                Some(x) => Ok((t.clone(), Const::Int(wrap(x, &t)))),
                None => err(e.pos, format!("{v} does not fit in {}", self.show(&t))),
            }
        };
        match &e.kind {
            ExprKind::Int(v, suf, digits) => int(*v, suf, *digits),
            ExprKind::Float(v, suf) => Ok(float(suffix(suf)?.or(exp.filter(|t| t.is_float()).cloned()).unwrap_or(Ty::F64), *v)),
            ExprKind::Bool(b) => Ok((Ty::Bool, Const::Bool(*b))),
            ExprKind::Var(n) if self.untyped.contains_key(n) => {
                self.const_expr(&self.untyped[n], exp, &[]).map_err(|x| CompileError { pos: e.pos, msg: x.msg })
            }
            ExprKind::Var(n) => match self.consts.get(n) {
                Some(c) => Ok(c.clone()),
                None if !self.laid_out => {
                    err(e.pos, format!("`{n}` is not a constant, or needs `size_of` (which the length of an array in a struct cannot use)"))
                }
                None => err(e.pos, format!("`{n}` is not a constant")),
            },
            ExprKind::Call { name, type_args, args: given } if name == "size_of" && given.is_empty() && type_args.len() == 1 => {
                if !self.laid_out {
                    return err(e.pos, "the length of an array in a struct cannot use `size_of`");
                }
                let t = self.resolve_in(&type_args[0], args)?;
                let it = exp.filter(|t| t.is_int()).cloned().unwrap_or(Ty::I64);
                let size = wrap(self.size_align(&t).0 as i64, &it);
                Ok((it, Const::Int(size)))
            }
            ExprKind::Variant(x) => {
                match self.variant(&x.ty, &x.name, None, e.pos)? {
                    Which::Known(i, k) if self.tag(i).plain && x.form == Form::Unit => Ok((self.enum_ty(i), Const::Int(self.tag(i).variants[k].1))),
                    _ => err(e.pos, "a constant can only be an enum without values"),
                }
            }
            ExprKind::Unary(op, x) => {
                if let (UnOp::Neg, ExprKind::Int(v, suf, Digits::Decimal)) = (op, &x.kind) {
                    return int(v.wrapping_neg(), suf, Digits::Decimal);
                }
                let (t, v) = self.const_expr(x, exp, args)?;
                Ok(match (op, v) {
                    _ if matches!(t, Ty::Enum(..)) => return err(e.pos, format!("cannot apply {:?} to `{}`", op, self.show(&t))),
                    (UnOp::Neg, Const::Int(x)) => { let r = wrap(x.wrapping_neg(), &t); (t, Const::Int(r)) }
                    (UnOp::Not, Const::Int(x)) => { let r = wrap(!x, &t); (t, Const::Int(r)) }
                    (UnOp::Neg, Const::Float(x)) => (t, Const::Float(-x)),
                    (UnOp::Not, Const::Bool(x)) => (t, Const::Bool(!x)),
                    _ => return err(e.pos, format!("cannot apply {:?} to `{}`", op, self.show(&t))),
                })
            }
            ExprKind::Cast(x, to) => {
                let to = self.resolve_in(to, args)?;
                let (mut from, v) = self.const_expr(x, None, args)?;
                if let (Ty::Enum(i, _), true) = (&from, to.is_int()) {
                    from = self.tag(*i).ty.clone(); // its number
                }
                let r = match (v, &to) {
                    _ if from == to => v,
                    (Const::Int(x), t) if t.is_int() => Const::Int(wrap(x, t)),
                    (Const::Bool(b), t) if t.is_int() => Const::Int(b as i64),
                    (Const::Int(x), Ty::F32) => Const::Float(if from == Ty::U64 { x as u64 as f32 } else { x as f32 } as f64),
                    (Const::Int(x), Ty::F64) => Const::Float(if from == Ty::U64 { x as u64 as f64 } else { x as f64 }),
                    (Const::Float(x), t) if t.is_float() => return Ok(float(to, x)),
                    (Const::Float(x), t) if t.is_int() => Const::Int(match t { // the nearest value of the type
                        Ty::I8 => x as i8 as i64,
                        Ty::I16 => x as i16 as i64,
                        Ty::I32 => x as i32 as i64,
                        Ty::I64 => x as i64,
                        Ty::U8 => x as u8 as i64,
                        Ty::U16 => x as u16 as i64,
                        Ty::U32 => x as u32 as i64,
                        _ => x as u64 as i64,
                    }),
                    _ => return err(e.pos, format!("cannot cast `{}` to `{}`", self.show(&from), self.show(&to))),
                };
                Ok((to, r))
            }
            ExprKind::Binary(op, l, r) => {
                let compare = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
                let exp = if compare { None } else { exp };
                let (lt, lv, rt, rv);
                let size_of = |n: &str| n == "size_of";
                let untyped = |n: &str| self.untyped.contains_key(n);
                if is_flexible(l, &size_of, &untyped, &|_| false) && !is_flexible(r, &size_of, &untyped, &|_| false) {
                    (rt, rv) = self.const_expr(r, exp, args)?;
                    (lt, lv) = self.const_expr(l, Some(&rt), args)?;
                } else {
                    (lt, lv) = self.const_expr(l, exp, args)?;
                    (rt, rv) = self.const_expr(r, Some(&lt), args)?;
                }
                if lt != rt {
                    return err(e.pos, format!("operands of {:?} differ: `{}` vs `{}` (use `as` to convert)", op, self.show(&lt), self.show(&rt)));
                }
                self.const_binop(*op, lt, lv, rv, e.pos)
            }
            _ => err(e.pos, "a constant is needed here: literals, consts, operators, `as` and `size_of`"),
        }
    }

    fn const_binop(&self, op: BinOp, t: Ty, l: Const, r: Const, pos: Pos) -> R<(Ty, Const)> {
        use BinOp::*;
        let compare = |o: Option<std::cmp::Ordering>| match op {
            Eq => Some(o.is_some_and(|o| o.is_eq())),
            Ne => Some(!o.is_some_and(|o| o.is_eq())),
            Lt => Some(o.is_some_and(|o| o.is_lt())),
            Le => Some(o.is_some_and(|o| o.is_le())),
            Gt => Some(o.is_some_and(|o| o.is_gt())),
            Ge => Some(o.is_some_and(|o| o.is_ge())),
            _ => None,
        };
        let bad = || err(pos, format!("{:?} is not defined for `{}`", op, self.show(&t)));
        let v = match (l, r) {
            _ if matches!(t, Ty::Enum(..)) && !matches!(op, Eq | Ne) => return bad(),
            (Const::Int(a), Const::Int(b)) => {
                let unsigned = t.is_unsigned();
                let order = if unsigned { (a as u64).cmp(&(b as u64)) } else { a.cmp(&b) };
                if let Some(c) = compare(Some(order)) {
                    return Ok((Ty::Bool, Const::Bool(c)));
                }
                let x = match op {
                    Add => a.wrapping_add(b),
                    Sub => a.wrapping_sub(b),
                    Mul => a.wrapping_mul(b),
                    BitAnd => a & b,
                    BitOr => a | b,
                    BitXor => a ^ b,
                    Div | Rem if b == 0 => return err(pos, "division by zero in a constant"),
                    Div if unsigned => (a as u64 / b as u64) as i64,
                    Rem if unsigned => (a as u64 % b as u64) as i64,
                    // the one overflow, MIN / -1, is an error at run time too
                    Div if b == -1 && a != 0 && wrap(a.wrapping_neg(), &t) == a => return err(pos, "overflow in a constant division"),
                    Div => a.wrapping_div(b),
                    Rem => a.wrapping_rem(b),
                    Shl | Shr if !(0..t.int_bits().unwrap().0 as i64).contains(&b) => {
                        return err(pos, format!("cannot shift `{}` by {b}", self.show(&t)));
                    }
                    Shl => a << b,
                    Shr if unsigned => (a as u64 >> b) as i64,
                    Shr => a >> b,
                    _ => return bad(),
                };
                Const::Int(wrap(x, &t))
            }
            (Const::Float(a), Const::Float(b)) => {
                if let Some(c) = compare(a.partial_cmp(&b)) {
                    return Ok((Ty::Bool, Const::Bool(c)));
                }
                let x = match op {
                    Add => a + b,
                    Sub => a - b,
                    Mul => a * b,
                    Div => a / b,
                    _ => return bad(),
                };
                Const::Float(if t == Ty::F32 { x as f32 as f64 } else { x })
            }
            (Const::Bool(a), Const::Bool(b)) => Const::Bool(match op {
                And | BitAnd => a & b,
                Or | BitOr => a | b,
                Eq => a == b,
                Ne | BitXor => a != b,
                _ => return bad(),
            }),
            _ => unreachable!("both sides have type t"),
        };
        Ok((t, v))
    }

    // Compute the layout of a struct or an enum, after those that it holds by value (detects
    // infinite size).
    fn lay_out(&self, t: &Ty, defs: &Defs) -> R<()> {
        let done = match t {
            Ty::Struct(i) => self.struct_tag(*i).info.get().is_some(),
            Ty::Enum(i, _) => self.tag(*i).info.get().is_some(),
            _ => true,
        };
        if done {
            return Ok(());
        }
        if self.active.borrow().contains(t) {
            let (what, pos) = match t {
                Ty::Struct(i) => ("struct", self.struct_def(*i, defs).pos),
                Ty::Enum(i, _) => ("enum", self.enum_def(*i, defs).pos),
                _ => unreachable!("done"),
            };
            return err(pos, format!("{what} `{}` contains itself by value (use a pointer)", self.show(t)));
        }
        self.active.borrow_mut().push(t.clone());
        let r = self.lay_out_now(t, defs);
        self.active.borrow_mut().pop();
        r
    }

    fn lay_out_now(&self, t: &Ty, defs: &Defs) -> R<()> {
        match t {
            Ty::Struct(i) => {
                let (tag, d) = (self.struct_tag(*i), self.struct_def(*i, defs));
                let s = self.lay_out_fields(tag.name.clone(), &d.fields, d.pos, 0, defs, &generic::args(&d.params, &tag.of))?;
                let _ = tag.info.set(StructInfo { opaque: d.opaque, ..s });
            }
            Ty::Enum(i, _) => {
                let (tag, d) = (self.tag(*i), self.enum_def(*i, defs));
                let args = generic::args(&d.params, &tag.of);
                let (size, _) = self.size_align(&tag.ty);
                let mut variants = Vec::new();
                for v in &d.variants {
                    variants.push(self.lay_out_fields(d.variant_name(v), &v.fields, v.pos, size, defs, &args)?);
                }
                let _ = tag.info.set(self.lay_out_enum(tag, variants));
            }
            _ => unreachable!("a struct or an enum"),
        }
        Ok(())
    }

    // fields one after another, from offset `start` on (after the tag of an enum)
    fn lay_out_fields(&self, name: String, list: &[(String, TypeAst)], pos: Pos, start: u32, defs: &Defs, args: &generic::Args) -> R<StructInfo> {
        let mut fields = Vec::new();
        let (mut off, mut align, mut leaves) = (start, start.max(1), 0usize);
        for (fname, fty) in list {
            if fields.iter().any(|f: &FieldInfo| &f.name == fname) {
                return err(pos, format!("field `{fname}` defined twice"));
            }
            let ty = self.resolve_in(fty, args)?;
            // a struct or enum held by value (directly or as array elements) is laid out first
            let mut inner = &ty;
            while let Ty::Array(e, _) = inner {
                inner = e;
            }
            self.lay_out(inner, defs)?;
            let ((fs, fa), nl) = (self.size_align(&ty), self.nleaves(&ty));
            off = off.next_multiple_of(fa);
            fields.push(FieldInfo { name: fname.clone(), ty, offset: off, leaf_start: leaves });
            off += fs;
            align = align.max(fa);
            leaves += nl;
        }
        Ok(StructInfo { name, fields, opaque: false, size: off.next_multiple_of(align), align, nleaves: leaves })
    }

    // Does this access path from a value of type `t` stay inside the value (so the value
    // itself must be in memory), rather than go through a pointer?
    fn path_in_value(&self, t: &Ty, path: &[Step]) -> bool {
        let mut t = t.clone();
        for step in path {
            t = match (step, &t) {
                (Step::Field(f), Ty::List(_)) if f == "len" => Ty::I64,
                (Step::Field(f), Ty::Struct(i)) => match self.struct_info(*i).fields.iter().find(|x| &x.name == f) {
                    Some(x) => x.ty.clone(),
                    None => return false,
                },
                (Step::Payload, Ty::Enum(..)) => return true,
                (_, Ty::Vec(..)) => t.lane_ty().unwrap(),
                (Step::Index, Ty::Array(e, _)) => (**e).clone(),
                _ => return false, // through a pointer (or a type error, reported later)
            };
        }
        true
    }

    // does the type `t` lead back to the alias `name`?
    fn names_itself(&self, t: &TypeAst, name: &str, depth: usize) -> bool {
        match t {
            TypeAst::Named(n, _) => {
                n == name || depth > 0 && self.aliases.get(n).is_some_and(|t| self.names_itself(t, name, depth - 1))
            }
            TypeAst::Ptr(t) | TypeAst::Array(t, _) | TypeAst::Slice(t) | TypeAst::List(t) => self.names_itself(t, name, depth),
            TypeAst::Fn(ps, r) => ps.iter().chain(r.as_deref()).any(|t| self.names_itself(t, name, depth)),
            TypeAst::Of(x) => x.1.iter().any(|t| self.names_itself(t, name, depth)),
            TypeAst::Never | TypeAst::Unit => false,
        }
    }

    // The struct that the name `n` means in `n { .. }`, itself or by a `type`. `exp`, the type
    // that is wanted, tells the types for the parameters, if it is this struct.
    fn struct_named(&self, n: &str, exp: Option<&Ty>) -> Option<Which> {
        match self.aliases.get(n) {
            Some(TypeAst::Named(n, _)) => return self.struct_named(n, exp),
            Some(t @ TypeAst::Of(..)) => match self.resolve(t) {
                Ok(Ty::Struct(i)) => return Some(Which::Known(i, 0)),
                _ => return None,
            },
            _ => {}
        }
        if let Some(&i) = self.by_name.get(n) {
            return Some(Which::Known(i, 0));
        }
        let g = *self.generic_names.get(n).filter(|&&g| self.generics[g].is_struct())?;
        Some(match exp {
            Some(Ty::Struct(i)) if self.struct_tag(*i).of.as_ref().is_some_and(|of| of.0 == g) => Which::Known(*i, 0),
            _ => Which::Open(g, 0),
        })
    }

    fn add_struct(&self, t: StructTag) -> usize {
        let mut all = self.structs.borrow_mut();
        all.push(Box::leak(Box::new(t)));
        all.len() - 1
    }

    fn struct_tag(&self, i: usize) -> &'static StructTag {
        self.structs.borrow()[i]
    }

    fn struct_info(&self, i: usize) -> &'static StructInfo {
        self.struct_tag(i).info.get().expect("laid out")
    }

    fn tag(&self, i: usize) -> &'static EnumTag {
        self.enums.borrow()[i]
    }

    fn info(&self, i: usize) -> &'static EnumInfo {
        self.tag(i).info.get().expect("laid out")
    }

    // a type that values can have
    fn resolve(&self, t: &TypeAst) -> R<Ty> {
        self.resolve_in(t, &[])
    }

    // the same, where these types stand for the parameters
    fn resolve_in(&self, t: &TypeAst, args: &generic::Args) -> R<Ty> {
        let ty = self.resolve_any(t, args)?;
        match (&ty, t) {
            (Ty::Struct(i), TypeAst::Named(n, pos)) if self.struct_tag(*i).opaque => {
                err(*pos, format!("only the name of `{n}` is known (`struct {n};`): it can only be used as `*{n}`"))
            }
            _ => Ok(ty),
        }
    }

    // is it the `Format` that every program has?
    fn is_format(&self, t: &TypeAst) -> bool {
        let taken = |n: &str| self.by_name.contains_key(n) || self.enum_names.contains_key(n) || self.generic_names.contains_key(n) || self.aliases.contains_key(n);
        matches!(t, TypeAst::Named(n, _) if n == "Format" && !taken(n))
    }

    // the last parameter of a function can also be a `Format`
    fn takes_format(&self, f: &FnDef) -> bool {
        !f.c_abi && f.params.last().is_some_and(|p| self.is_format(&p.ty)) && !f.types.iter().any(|t| t == "Format")
    }

    fn params(&self, f: &FnDef, args: &generic::Args) -> R<Vec<Ty>> {
        let others = f.params.len() - self.takes_format(f) as usize;
        let list = f.params[..others].iter().map(|p| self.resolve_in(&p.ty, args));
        list.chain((others < f.params.len()).then_some(Ok(Ty::Format))).collect()
    }

    // a type that a pointer can point to
    fn resolve_any(&self, t: &TypeAst, args: &generic::Args) -> R<Ty> {
        Ok(match t {
            TypeAst::Ptr(inner) if matches!(&**inner, TypeAst::Named(n, _) if n == "void") => Ty::Ptr(Box::new(Ty::Void)),
            TypeAst::Ptr(inner) => Ty::Ptr(Box::new(self.resolve_any(inner, args)?)),
            TypeAst::Array(e, n) => Ty::Array(Box::new(self.resolve_in(e, args)?), self.array_len(n, args)?),
            TypeAst::Slice(e) => Ty::Slice(Box::new(self.resolve_in(e, args)?)),
            TypeAst::List(e) => Ty::List(Box::new(self.resolve_in(e, args)?)),
            TypeAst::Fn(ps, r) => {
                let ps = ps.iter().map(|p| self.resolve_in(p, args)).collect::<R<Vec<_>>>()?;
                let r = match r {
                    Some(r) => self.resolve_in(r, args)?,
                    None => Ty::Unit,
                };
                Ty::FnPtr(ps, Box::new(r))
            }
            TypeAst::Never => Ty::Never,
            TypeAst::Unit => Ty::Unit,
            TypeAst::Of(x) => {
                let (n, list, pos) = &**x;
                let list = list.iter().map(|t| self.resolve_in(t, args)).collect::<R<Vec<_>>>()?;
                match self.generic_names.get(n) {
                    Some(&g) => self.instance(g, list, *pos)?,
                    None => return err(*pos, format!("`{n}` is not a type with types as parameters")),
                }
            }
            TypeAst::Named(n, pos) if args.iter().any(|a| a.0 == *n) => match args.iter().find(|a| a.0 == *n) {
                Some((_, Some(t))) => t.clone(),
                _ => return err(*pos, format!("the type `{n}` is not known here")),
            },
            TypeAst::Named(n, pos) => match n.as_str() {
                "i8" => Ty::I8,
                "i16" => Ty::I16,
                "u8" => Ty::U8,
                "u16" => Ty::U16,
                "u32" => Ty::U32,
                "u64" => Ty::U64,
                "i32" => Ty::I32,
                "i64" => Ty::I64,
                "f32" => Ty::F32,
                "f64" => Ty::F64,
                "bool" => Ty::Bool,
                "void" => return err(*pos, "`void` is only used as `*void` (a function that returns nothing has no `->`)"),
                "f32x4" => Ty::Vec(Lane::F32, 4),
                "f32x8" => Ty::Vec(Lane::F32, 8),
                "i32x4" => Ty::Vec(Lane::I32, 4),
                "i32x8" => Ty::Vec(Lane::I32, 8),
                "m32x4" => Ty::Vec(Lane::Mask, 4),
                "m32x8" => Ty::Vec(Lane::Mask, 8),
                _ if self.enum_names.contains_key(n) => self.enum_ty(self.enum_names[n]),
                _ if self.generic_names.contains_key(n) => {
                    return err(*pos, format!("write the types: `{}`", self.generics[self.generic_names[n]].written()));
                }
                _ => match (self.by_name.get(n), self.aliases.get(n)) {
                    (Some(&i), _) => Ty::Struct(i),
                    (None, Some(t)) => return self.resolve_any(t, &[]),
                    _ if n == "Format" => return err(*pos, "a `Format` can only be the last parameter of an `fn` that is not `extern`: it is there until that returns"),
                    _ => return err(*pos, format!("unknown type `{n}`")),
                },
            },
        })
    }

    fn size_align(&self, t: &Ty) -> (u32, u32) {
        match t {
            Ty::Unit | Ty::Never | Ty::Void => (0, 1),
            Ty::Bool | Ty::U8 | Ty::I8 => (1, 1),
            Ty::I16 | Ty::U16 => (2, 2),
            Ty::I32 | Ty::U32 | Ty::F32 => (4, 4),
            Ty::I64 | Ty::U64 | Ty::F64 | Ty::Ptr(_) | Ty::FnPtr(..) => (8, 8),
            Ty::Slice(_) | Ty::Format => (16, 8),
            Ty::List(_) => (24, 8),
            Ty::Struct(i) => (self.struct_info(*i).size, self.struct_info(*i).align),
            Ty::Enum(i, _) => (self.info(*i).size, self.info(*i).align),
            Ty::Vec(_, n) => (*n as u32 * 4, *n as u32 * 4),
            Ty::Array(e, n) => {
                let (s, a) = self.size_align(e);
                (s * n, a)
            }
        }
    }

    fn scalar_ir(t: &Ty) -> Option<ir::Type> {
        Some(match t {
            Ty::Bool | Ty::U8 | Ty::I8 => types::I8,
            Ty::I16 | Ty::U16 => types::I16,
            Ty::I32 | Ty::U32 => types::I32,
            Ty::I64 | Ty::U64 | Ty::Ptr(_) | Ty::FnPtr(..) => types::I64,
            Ty::F32 => types::F32,
            Ty::F64 => types::F64,
            Ty::Enum(_, Some(tag)) => *tag,
            _ => return None,
        })
    }

    // scalar leaves of a type as (byte offset, machine type), in declaration order
    fn leaves(&self, t: &Ty, base: u32, out: &mut Vec<(u32, ir::Type)>) {
        if let Some(it) = Self::scalar_ir(t) {
            out.push((base, it));
        } else if let Ty::Struct(i) = t {
            for f in &self.struct_info(*i).fields {
                self.leaves(&f.ty, base + f.offset, out);
            }
        } else if let Ty::Vec(l, n) = t {
            for k in 0..(*n as u32 / 4) {
                out.push((base + 16 * k, chunk_ir(*l)));
            }
        } else if let Ty::Array(e, n) = t {
            let (es, _) = self.size_align(e);
            for k in 0..*n {
                self.leaves(e, base + k * es, out);
            }
        } else if let Ty::Slice(_) | Ty::Format = t {
            out.extend([(base, types::I64), (base + 8, types::I64)]);
        } else if let Ty::List(_) = t {
            out.extend([(base, types::I64), (base + 8, types::I64), (base + 16, types::I64)]);
        } else if let Ty::Enum(i, _) = t {
            out.push((base, Self::scalar_ir(&self.tag(*i).ty).unwrap()));
            out.extend(self.info(*i).slots.iter().map(|&(off, t)| (base + off, t)));
        }
    }

    fn leaf_list(&self, t: &Ty) -> Vec<(u32, ir::Type)> {
        let mut v = Vec::new();
        self.leaves(t, 0, &mut v);
        v
    }

    fn nleaves(&self, t: &Ty) -> usize {
        match t {
            Ty::Struct(i) => self.struct_info(*i).nleaves,
            Ty::Unit | Ty::Never | Ty::Void => 0,
            Ty::Vec(_, n) => *n as usize / 4,
            Ty::Slice(_) | Ty::Format => 2,
            Ty::List(_) => 3,
            Ty::Enum(i, None) => 1 + self.info(*i).slots.len(),
            Ty::Array(e, n) => self.nleaves(e) * *n as usize,
            _ => 1,
        }
    }

    pub fn show(&self, t: &Ty) -> String {
        match t {
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::Bool => "bool".into(),
            Ty::Void => "void".into(),
            Ty::I8 => "i8".into(),
            Ty::I16 => "i16".into(),
            Ty::U8 => "u8".into(),
            Ty::U16 => "u16".into(),
            Ty::U32 => "u32".into(),
            Ty::U64 => "u64".into(),
            Ty::I32 => "i32".into(),
            Ty::I64 => "i64".into(),
            Ty::F32 => "f32".into(),
            Ty::F64 => "f64".into(),
            Ty::Format => "Format".into(),
            Ty::Ptr(t) => format!("*{}", self.show(t)),
            Ty::Struct(i) => self.struct_tag(*i).name.clone(),
            Ty::Enum(i, _) => self.tag(*i).name.clone(),
            Ty::Vec(l, n) => format!("{}x{n}", match l { Lane::F32 => "f32", Lane::I32 => "i32", Lane::Mask => "m32" }),
            Ty::Array(e, n) => format!("[{}; {n}]", self.show(e)),
            Ty::Slice(e) => format!("[{}]", self.show(e)),
            Ty::List(e) => format!("Vec<{}>", self.show(e)),
            Ty::FnPtr(ps, r) => {
                let ps: Vec<String> = ps.iter().map(|p| self.show(p)).collect();
                match **r {
                    Ty::Unit => format!("fn({})", ps.join(", ")),
                    _ => format!("fn({}) -> {}", ps.join(", "), self.show(r)),
                }
            }
        }
    }

    // Signature of a koto function. They use the `tail` convention: many return registers,
    // so small structs (e.g. a Vec3) come back in registers, not memory.
    fn koto_sig(&self, module: &dyn Module, params: &[Ty], ret: &Ty) -> ir::Signature {
        let mut sig = module.make_signature();
        sig.call_conv = CallConv::Tail;
        if self.ret_in_memory(ret) {
            sig.params.push(AbiParam::new(module.target_config().pointer_type()));
        }
        for p in params {
            sig.params.extend(self.leaf_list(p).into_iter().map(|(_, t)| AbiParam::new(t)));
        }
        if !self.ret_in_memory(ret) {
            sig.returns.extend(self.leaf_list(ret).into_iter().map(|(_, t)| AbiParam::new(t)));
        }
        sig
    }

    // Does a koto function give this back in memory? The `tail` convention has 8 registers for
    // integers and 8 for floats and vectors. What does not fit is written to a place of the
    // caller, whose address is a hidden first argument, as in C.
    fn ret_in_memory(&self, ret: &Ty) -> bool {
        const REGS: usize = 8; // of each kind
        if self.nleaves(ret) <= REGS {
            return false;
        }
        let leaves = self.leaf_list(ret);
        let ints = leaves.iter().filter(|(_, t)| t.is_int()).count();
        ints > REGS || leaves.len() - ints > REGS
    }

    // a function of a type that no function with an address (an `extern fn`) can have
    fn only_by_name(&self, module: &dyn Module, t: &Ty) -> bool {
        matches!(t, Ty::FnPtr(ps, r) if self.c_sig(module, ps, r, true, Pos { line: 1, col: 1, file: 0 }, "").is_err())
    }

    // What a C function gets of a value, or gives back (see c_sig): registers, or so many bytes
    // in memory
    fn passed(&self, module: &dyn Module, t: &Ty) -> (Vec<ir::Type>, u32) {
        match t {
            Ty::Struct(_) if !for_windows(module) => match self.sysv_parts(t) {
                Some(parts) => (parts.into_iter().map(|p| p.1).collect(), 0),
                None => (Vec::new(), self.size_align(t).0),
            },
            Ty::Struct(_) => match self.size_align(t).0 {
                size @ (1 | 2 | 4 | 8) => (ir::Type::int(size as u16 * 8).into_iter().collect(), 0),
                size => (Vec::new(), size),
            },
            _ => (Self::scalar_ir(t).into_iter().collect(), 0),
        }
    }

    // The numbers in a value as C sees them, by offset. Not the same as `leaves`, where one
    // place that several variants of an enum share is an integer if their types differ.
    fn c_leaves(&self, t: &Ty, base: u32, out: &mut Vec<(u32, ir::Type)>) {
        match t {
            Ty::Struct(i) => self.struct_info(*i).fields.iter().for_each(|f| self.c_leaves(&f.ty, base + f.offset, out)),
            Ty::Array(e, n) => (0..*n).for_each(|k| self.c_leaves(e, base + k * self.size_align(e).0, out)),
            Ty::Enum(i, None) => {
                self.c_leaves(&self.tag(*i).ty, base, out);
                let fields = self.info(*i).variants.iter().flat_map(|v| &v.fields);
                fields.for_each(|f| self.c_leaves(&f.ty, base + f.offset, out));
            }
            _ => self.leaves(t, base, out),
        }
    }

    // System V: the registers that a struct travels in, each with the offset of what it holds.
    // None: in memory, as everything larger than 16 bytes. Each 8 bytes are one register: for
    // floats if there are only floats in them, else for integers. A vector is one register.
    fn sysv_parts(&self, t: &Ty) -> Option<Vec<(u32, ir::Type)>> {
        let (size, _) = self.size_align(t);
        if size > 16 {
            return None;
        }
        let mut leaves = Vec::new();
        self.c_leaves(t, 0, &mut leaves);
        if let Some(&v) = leaves.iter().find(|l| l.1.is_vector()) {
            return Some(vec![v]); // nothing else has room
        }
        let mut parts = Vec::new();
        for at in (0..size).step_by(8) {
            let mut here = leaves.iter().filter(|l| l.0 / 8 == at / 8).peekable();
            if here.peek().is_none() {
                continue; // there are only empty structs in it
            }
            let floats = here.all(|l| l.1.is_float());
            parts.push((at, match (floats, size - at) {
                (true, 4) => types::F32,
                (true, _) => types::F64,
                (false, 1) => types::I8,
                (false, 2) => types::I16,
                (false, 4) => types::I32,
                (false, _) => types::I64,
            }));
        }
        Some(parts)
    }

    // Signature of a function with the platform C calling convention, and how each koto
    // value maps onto it. Structs by value follow the Win64 rules: a struct of exactly
    // 1, 2, 4 or 8 bytes travels as one integer register (argument or return value);
    // any other struct argument is copied to the caller's stack and passed by address;
    // any other struct return value is written to a caller buffer whose address is a
    // hidden first argument. For Linux see sysv_sig.
    fn c_sig(&self, module: &dyn Module, params: &[Ty], ret: &Ty, structs: bool, pos: Pos, what: &str) -> R<(ir::Signature, CAbi)> {
        let mut sig = module.make_signature();
        let ptr = module.target_config().pointer_type();
        let in_reg = |size: u32| match size {
            1 => Some(types::I8),
            2 => Some(types::I16),
            4 => Some(types::I32),
            8 => Some(types::I64),
            _ => None,
        };
        let scalar = |t: &Ty| -> R<AbiParam> {
            let Some(it) = Self::scalar_ir(t) else {
                return err(pos, format!("{what}: `{}` cannot cross the C calling convention (numbers, pointers and structs only)", self.show(t)));
            };
            let t = if let Ty::Enum(i, _) = t { &self.tag(*i).ty } else { t };
            Ok(match t {
                Ty::Bool | Ty::U8 | Ty::U16 | Ty::U32 => AbiParam::new(it).uext(),
                Ty::I8 | Ty::I16 | Ty::I32 => AbiParam::new(it).sext(),
                _ => AbiParam::new(it),
            })
        };
        let check_struct = |t: &Ty| -> R<()> {
            if !structs {
                return err(pos, format!("{what}: struct `{}` by value is supported only when calling C (pass a pointer instead)", self.show(t)));
            }
            Ok(())
        };
        if !for_windows(module) {
            for t in params.iter().chain([ret]).filter(|t| matches!(t, Ty::Struct(_))) {
                check_struct(t)?;
            }
            return self.sysv_sig(sig, params, ret, &scalar, pos, what);
        }
        let mut abi = CAbi { params: Vec::new(), ret: RetAbi::Unit };
        match ret {
            Ty::Unit | Ty::Never => {}
            Ty::Struct(_) => {
                check_struct(ret)?;
                match in_reg(self.size_align(ret).0) {
                    Some(t) => {
                        sig.returns.push(AbiParam::new(t));
                        abi.ret = RetAbi::InReg;
                    }
                    None => {
                        sig.params.push(AbiParam::new(ptr));
                        abi.ret = RetAbi::Sret;
                    }
                }
            }
            t => {
                sig.returns.push(scalar(t)?);
                abi.ret = RetAbi::Scalar;
            }
        }
        for p in params {
            if let Ty::Struct(_) = p {
                check_struct(p)?;
                match in_reg(self.size_align(p).0) {
                    Some(t) => {
                        sig.params.push(AbiParam::new(t));
                        abi.params.push(ArgAbi::InReg(t));
                    }
                    None => {
                        sig.params.push(AbiParam::new(ptr));
                        abi.params.push(ArgAbi::ByRef);
                    }
                }
            } else {
                sig.params.push(scalar(p)?);
                abi.params.push(ArgAbi::Scalar);
            }
        }
        Ok((sig, abi))
    }

    // The same for Linux, by the rules of System V: a struct of up to 16 bytes travels in one or
    // two registers (see sysv_parts). A larger argument, or one for which there are not enough
    // registers left, is copied to the stack; a larger return value is written to a buffer of
    // the caller, whose address is a hidden first argument.
    fn sysv_sig(&self, mut sig: ir::Signature, params: &[Ty], ret: &Ty, scalar: &dyn Fn(&Ty) -> R<AbiParam>, pos: Pos, what: &str) -> R<(ir::Signature, CAbi)> {
        let is_struct = |t: &Ty| matches!(t, Ty::Struct(_));
        // An `f32x8` and nothing else: with AVX (-mavx), C has it in one register of 32 bytes,
        // which Cranelift does not know, and without AVX in memory.
        let only_vector = |t: &Ty| {
            let mut leaves = Vec::new();
            self.c_leaves(t, 0, &mut leaves);
            self.size_align(t) == (32, 32) && leaves.len() == 2 && leaves.iter().all(|l| l.1.is_vector())
        };
        for t in params.iter().chain([ret]).filter(|t| is_struct(t)) {
            if only_vector(t) {
                return err(pos, format!("{what}: struct `{}` by value is not supported for Linux: how C passes a single vector of 32 bytes depends on its compiler options (pass a pointer instead)", self.show(t)));
            }
        }
        // C may read such an argument with instructions that need its alignment, and Cranelift
        // keeps the stack only at a multiple of 16
        if let Some(t) = params.iter().find(|t| is_struct(t) && self.size_align(t).1 > 16) {
            return err(pos, format!("{what}: struct `{}` as an argument by value is not supported for Linux: it has to be at a multiple of {} on the stack (pass a pointer instead)", self.show(t), self.size_align(t).1));
        }
        let mut abi = CAbi { params: Vec::new(), ret: RetAbi::Unit };
        let (mut ints, mut floats, mut stack) = (6usize, 8usize, 0u32); // registers left; bytes on the stack
        match ret {
            Ty::Unit | Ty::Never => {}
            Ty::Struct(_) => match self.sysv_parts(ret) {
                Some(parts) => {
                    sig.returns.extend(parts.iter().map(|p| AbiParam::new(p.1)));
                    abi.ret = RetAbi::Parts(parts);
                }
                None => {
                    sig.params.push(AbiParam::new(types::I64));
                    ints -= 1;
                    abi.ret = RetAbi::Sret;
                }
            },
            t => {
                sig.returns.push(scalar(t)?);
                abi.ret = RetAbi::Scalar;
            }
        }
        for p in params {
            if !is_struct(p) {
                let to = scalar(p)?;
                let left = if to.value_type.is_int() { &mut ints } else { &mut floats };
                match *left {
                    0 => stack += 8,
                    _ => *left -= 1,
                }
                sig.params.push(to);
                abi.params.push(ArgAbi::Scalar);
                continue;
            }
            // all of it in registers, or nothing
            if let Some(parts) = self.sysv_parts(p) {
                let n = parts.iter().filter(|p| p.1.is_int()).count();
                if n <= ints && parts.len() - n <= floats {
                    ints -= n;
                    floats -= parts.len() - n;
                    sig.params.extend(parts.iter().map(|p| AbiParam::new(p.1)));
                    abi.params.push(ArgAbi::Parts(parts));
                    continue;
                }
            }
            let (size, align) = self.size_align(p);
            let on_stack = |size: u32| AbiParam::special(types::I64, ir::ArgumentPurpose::StructArgument(size));
            let gap = stack.next_multiple_of(align.max(8)) != stack;
            if gap {
                sig.params.push(on_stack(8)); // Cranelift puts one right after the other
                stack += 8;
            }
            sig.params.push(on_stack(size.next_multiple_of(8)));
            stack += size.next_multiple_of(8);
            abi.params.push(ArgAbi::OnStack { gap });
        }
        Ok((sig, abi))
    }
}

// How koto values are passed to / returned from a C-convention function (see Types::c_sig).
#[derive(Clone, Debug)]
enum ArgAbi {
    Scalar,
    InReg(ir::Type), // small struct, packed into one integer
    ByRef,           // struct copied to a stack slot; its address is passed
    // for Linux:
    Parts(Vec<(u32, ir::Type)>), // struct in registers: what is at these offsets
    OnStack { gap: bool }, // struct copied to where the arguments are on the stack; after 8 unused bytes?
}

#[derive(Clone, Debug)]
enum RetAbi {
    Unit,
    Scalar,
    InReg, // small struct in one integer register
    Sret,  // hidden first argument: where the callee writes the struct
    Parts(Vec<(u32, ir::Type)>), // for Linux: struct in registers, as in ArgAbi
}

#[derive(Clone, Debug)]
struct CAbi {
    params: Vec<ArgAbi>,
    ret: RetAbi,
}

enum Callee {
    Direct(ir::FuncRef),
    Indirect(ir::SigRef, Value),
}

struct FnInfo {
    name: String, // with the types of its parameters: `or<i32>`
    idx: usize,   // index into Program::fns
    // `fn f<T>`: only its name can be used here. For the types that a call has or finds, a
    // function is made of it (see `instance_of_fn`), and `type_args` says what they are.
    open: bool,
    type_args: Vec<(String, Option<Ty>)>,
    // For each parameter: the koto function that was given for it. It is known here, so there is
    // no value for it, and it is not in the signature. Empty: none was given.
    given: Vec<Option<&'static FnInfo>>,
    // A parameter is a function that no C function can be, like `fn([u8]) -> u64`: it has to be
    // given by its name. So this one is only checked, and has code only as made for those given.
    by_name: bool,
    used: String, // of one that was made: where, to be added to an error in it
    inline: bool,
    has_return: bool,
    id: FuncId,
    params: Vec<Ty>,
    ret: Ty,
    // Some for functions with the C calling convention (`extern fn`): they can be
    // called from C and used as function pointers
    cabi: Option<CAbi>,
    // of a C function that an earlier file declares with types that extend differently (`i32`
    // and `u32`): how it is called with the types of this declaration
    own_sig: Option<ir::Signature>,
}

impl FnInfo {
    // of one that has no code of its own
    fn no_id() -> FuncId {
        FuncId::from_u32(u32::MAX - 1) // (u32::MAX is not allowed)
    }

    fn no_code(name: &str, idx: usize) -> FnInfo {
        FnInfo { name: name.to_string(), idx, open: false, type_args: Vec::new(), given: Vec::new(), by_name: false, used: String::new(), inline: false, has_return: false, id: Self::no_id(), params: Vec::new(), ret: Ty::Unit, cabi: None, own_sig: None }
    }

    // one that is in the program as it is: not made for types or for functions given to it
    fn is_written(&self) -> bool {
        self.type_args.is_empty() && self.given.is_empty()
    }

    // any function of some type (see `FnCx::function`)
    fn is_unknown(&self) -> bool {
        self.idx == usize::MAX && self.cabi.is_none()
    }

    // the koto function that was given for parameter k
    fn given(&self, k: usize) -> Option<&'static FnInfo> {
        self.given.get(k).copied().flatten()
    }

    // the first parameter that is a function which has to be given by its name, and is not given
    fn missing(&self, types: &Types, module: &dyn Module) -> Option<usize> {
        (0..self.params.len()).find(|&k| self.given(k).is_none() && types.only_by_name(module, &self.params[k]))
    }

    fn koto_sig(&self, types: &Types, module: &dyn Module) -> ir::Signature {
        let passed: Vec<Ty> = self.params.iter().enumerate().filter(|x| self.given(x.0).is_none()).map(|x| x.1.clone()).collect();
        types.koto_sig(module, &passed, &self.ret)
    }
}

// Sizes that the code has in common with the runtime (rt/), which is not in the compiler on Linux
mod rt_sizes {
    pub const HEAP_SIZE: usize = 1 << 36;
    pub const GRANULE_BITS: u32 = 16;
    pub const FIRST: usize = 128;
    #[cfg(windows)]
    const _: () = assert!(HEAP_SIZE == crate::rt::HEAP_SIZE && GRANULE_BITS == crate::rt::GRANULE_BITS && FIRST == crate::rt::FIRST);
}

// ---------------------------------------------------------------- driver

// The system that the code is for. The language is the same on both; what C functions get and
// give back is not, and neither are the object file and what `main` starts with.
pub use crate::ast::Target;

fn for_windows(module: &dyn Module) -> bool {
    module.target_config().default_call_conv == CallConv::WindowsFastcall
}

pub struct Options {
    pub target: Target,
    pub opt_speed: bool,
    pub verify: bool,
    pub print_clif: bool,
    pub print_asm: bool,
    pub debug: bool,  // check indices (rt/bounds.rs)
}

pub struct Stats {
    pub code_bytes: usize,
    pub num_fns: usize,
}

// JIT result: code is in this process's memory
#[cfg(windows)]
pub struct Compiled {
    pub module: JITModule,
    pub main: *const u8,
    pub debug: *const u8, // for the runtime's koto_start
    pub main_returns_i64: bool,
    pub stats: Stats,
}

// AOT result: an object file (COFF or ELF), plus the libraries its `extern` declarations name
pub struct Object {
    pub bytes: Vec<u8>,
    pub libs: Vec<String>,
    pub stats: Stats,
}

struct Host {
    print_i64: FuncId,
    print_u64: FuncId,
    print_f64: FuncId,
    print: FuncId,
    format: FuncId,
    alloc: FuncId,
    free: FuncId,
    grow: FuncId,
    same: FuncId,
    clock: FuncId,
    checks: Option<Checks>,
}

// what the code calls and reads to check indices, with --debug
struct Checks {
    index_failed: FuncId,
    check_pointer: FuncId,
    range_failed: FuncId,
    lengths_failed: FuncId,
    match_failed: FuncId,
    check_range: FuncId,
    heap: DataId,
}

fn make_isa(opts: &Options) -> isa::OwnedTargetIsa {
    let mut flags = settings::builder();
    flags.set("opt_level", if opts.opt_speed { "speed" } else { "none" }).unwrap();
    flags.set("enable_verifier", if opts.verify { "true" } else { "false" }).unwrap();
    flags.set("use_colocated_libcalls", "false").unwrap();
    // an executable of Linux is loaded anywhere (PIE), so there are no addresses in its code
    flags.set("is_pic", if opts.target == Target::Linux { "true" } else { "false" }).unwrap();
    // Windows grows the stack one page at a time: a function with a frame larger than a page
    // has to touch every page in order, or it crashes although there is stack left
    flags.set("enable_probestack", "true").unwrap();
    flags.set("probestack_strategy", "inline").unwrap();
    let isa = match opts.target {
        Target::Windows => cranelift_native::builder().expect("host machine is not supported by Cranelift"),
        // for a processor like this one, as above
        Target::Linux => {
            let mut b = isa::lookup_by_name("x86_64-unknown-linux-gnu").unwrap();
            cranelift_native::infer_native_flags(&mut b).unwrap();
            b
        }
    };
    isa.finish(settings::Flags::new(flags)).unwrap()
}

// libraries named by `extern "lib" fn` declarations, in first-use order
fn extern_libs(prog: &Program) -> Vec<String> {
    let mut libs: Vec<String> = Vec::new();
    for e in &prog.externs {
        if let Some(l) = &e.lib {
            if !libs.contains(l) {
                libs.push(l.clone());
            }
        }
    }
    libs
}

#[cfg(windows)]
mod win {
    use std::ffi::CString;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const u8) -> usize;
        fn GetProcAddress(module: usize, name: *const u8) -> *const u8;
    }
    pub fn load(dll: &str) -> usize {
        let c = CString::new(dll).unwrap();
        unsafe { LoadLibraryA(c.as_ptr() as *const u8) }
    }
    pub fn symbol(module: usize, name: &str) -> Option<*const u8> {
        let c = CString::new(name).ok()?;
        let p = unsafe { GetProcAddress(module, c.as_ptr() as *const u8) };
        (!p.is_null()).then_some(p)
    }
}

#[cfg(windows)]
pub fn compile_jit(prog: &Program, opts: &Options) -> R<Compiled> {
    let mut jb = JITBuilder::with_isa(make_isa(opts), default_libcall_names());
    // the runtime is linked into the compiler itself (same source as koto_rt.lib)
    jb.symbol("koto_print_i64", crate::rt::koto_print_i64 as *const u8);
    jb.symbol("koto_print_u64", crate::rt::koto_print_u64 as *const u8);
    jb.symbol("koto_print_f64", crate::rt::koto_print_f64 as *const u8);
    jb.symbol("koto_print", crate::rt::koto_print as *const u8);
    jb.symbol("koto_format", crate::rt::koto_format as *const u8);
    jb.symbol("koto_alloc", crate::rt::koto_alloc as *const u8);
    jb.symbol("koto_free", crate::rt::koto_free as *const u8);
    jb.symbol("koto_grow", crate::rt::koto_grow as *const u8);
    jb.symbol("koto_join", crate::rt::koto_join as *const u8);
    jb.symbol("koto_format_length", crate::rt::koto_format_length as *const u8);
    jb.symbol("koto_format_into", crate::rt::koto_format_into as *const u8);
    jb.symbol("koto_append_format", crate::rt::koto_append_format as *const u8);
    jb.symbol("koto_print_nested", crate::rt::koto_print_nested as *const u8);
    jb.symbol("koto_format_nested", crate::rt::koto_format_nested as *const u8);
    jb.symbol("koto_format_length_nested", crate::rt::koto_format_length_nested as *const u8);
    jb.symbol("koto_format_into_nested", crate::rt::koto_format_into_nested as *const u8);
    jb.symbol("koto_append_format_nested", crate::rt::koto_append_format_nested as *const u8);
    jb.symbol("koto_copy", crate::rt::koto_copy as *const u8);
    jb.symbol("koto_same", crate::rt::koto_same as *const u8);
    jb.symbol("koto_order", crate::rt::koto_order as *const u8);
    jb.symbol("koto_variant_name", crate::rt::koto_variant_name as *const u8);
    jb.symbol("koto_clock", crate::rt::koto_clock as *const u8);
    jb.symbol("koto_flush_denormals", crate::rt::koto_flush_denormals as *const u8);
    jb.symbol("koto_args", crate::rt::koto_args as *const u8);
    if opts.debug {
        jb.symbol("koto_debug_alloc", crate::rt::koto_debug_alloc as *const u8);
        jb.symbol("koto_debug_free", crate::rt::koto_debug_free as *const u8);
        jb.symbol("koto_debug_grow", crate::rt::koto_debug_grow as *const u8);
        jb.symbol("koto_debug_append_format", crate::rt::koto_debug_append_format as *const u8);
        jb.symbol("koto_debug_append_format_nested", crate::rt::koto_debug_append_format_nested as *const u8);
        jb.symbol("koto_debug_join", crate::rt::koto_debug_join as *const u8);
        jb.symbol("koto_index_failed", crate::rt::koto_index_failed as *const u8);
        jb.symbol("koto_check_pointer", crate::rt::koto_check_pointer as *const u8);
        jb.symbol("koto_range_failed", crate::rt::koto_range_failed as *const u8);
        jb.symbol("koto_lengths_failed", crate::rt::koto_lengths_failed as *const u8);
        jb.symbol("koto_match_failed", crate::rt::koto_match_failed as *const u8);
        jb.symbol("koto_check_range", crate::rt::koto_check_range as *const u8);
        jb.symbol("koto_heap", &raw const crate::rt::koto_heap as *const u8);
    }
    // C functions: look in the DLLs the program names, then the C runtime and kernel32
    let mut handles = Vec::new();
    let dlls = extern_libs(prog).into_iter().map(|l| format!("{l}.dll")).chain(["ucrtbase.dll".into(), "kernel32.dll".into()]);
    for dll in dlls {
        match win::load(&dll) {
            0 => return err(Pos { line: 1, col: 1, file: 0 }, format!("cannot load `{dll}`")),
            h => handles.push(h),
        }
    }
    jb.symbol_lookup_fn(Box::new(move |name| handles.iter().find_map(|&h| win::symbol(h, name))));
    let mut module = JITModule::new(jb);
    let out = lower_program(&mut module, prog, opts, false)?;
    let unwind = debug::define_unwind(&mut module, &out.codes);
    module.finalize_definitions().map_err(|e| CompileError { pos: Pos { line: 1, col: 1, file: 0 }, msg: format!("link error: {e}") })?;
    if let Some(u) = unwind {
        debug::register_unwind(&module, &out.codes, u);
    }
    let main = module.get_finalized_function(out.main_id);
    let debug = module.get_finalized_data(out.debug.expect("the JIT is for Windows")).0;
    Ok(Compiled { module, main, debug, main_returns_i64: out.main_returns_i64, stats: out.stats })
}

pub fn compile_object(prog: &Program, opts: &Options) -> R<Object> {
    let builder = ObjectBuilder::new(make_isa(opts), "koto", default_libcall_names()).unwrap();
    let mut module = ObjectModule::new(builder);
    let out = lower_program(&mut module, prog, opts, true)?;
    // A symbol that is declared has to be defined, or the program does not link: these have no
    // bytes, and are not in the exe.
    for &id in &out.unused.fns {
        module.define_function_bytes(id, 1, &[], &[]).unwrap();
    }
    for &id in &out.unused.texts {
        let mut desc = DataDescription::new();
        desc.define(Box::new([]));
        module.define_data(id, &desc).unwrap();
    }
    let mut product = module.finish();
    if opts.target == Target::Windows {
        debug::unwind_sections(&mut product, &out.codes);
    }
    let bytes = product.emit().map_err(|e| CompileError { pos: Pos { line: 1, col: 1, file: 0 }, msg: format!("cannot write object file: {e}") })?;
    Ok(Object { bytes, libs: extern_libs(prog), stats: out.stats })
}

#[cfg_attr(not(windows), allow(dead_code))] // some of it is for the JIT
struct Lowered {
    main_id: FuncId,
    main_returns_i64: bool,
    stats: Stats,
    codes: Vec<Code>,
    debug: Option<DataId>, // the table for the report of a crash, which only Windows has
    unused: Unused,
}

// declared, but nothing in the program refers to them, so they are not defined
#[derive(Default)]
struct Unused {
    fns: Vec<FuncId>,
    texts: Vec<DataId>,
}

// a function that was checked, and is to become machine code
struct LoweredFn {
    func: ir::Function,
    info: &'static FnInfo,
    pos: Pos,
    expanded: HashSet<usize>, // index in prog.fns of each `inline fn` that is expanded in it
    texts: Vec<(DataId, Vec<u8>)>, // its string literals, not yet defined
}

// Which functions are used: `roots`, and what the used ones call or take the address of.
fn used_fns(lowered: &[LoweredFn], roots: &[FuncId]) -> Vec<bool> {
    let index: HashMap<u32, usize> = lowered.iter().enumerate().map(|(k, l)| (l.info.id.as_u32(), k)).collect();
    let mut used = vec![false; lowered.len()];
    let mut todo: Vec<u32> = roots.iter().map(|id| id.as_u32()).collect();
    while let Some(id) = todo.pop() {
        // (a function of C or of the runtime is not in `index`)
        if let Some(&k) = index.get(&id) {
            if !std::mem::replace(&mut used[k], true) {
                // namespace 0: functions, 1: data (cranelift-module)
                todo.extend(lowered[k].func.params.user_named_funcs().values().filter(|n| n.namespace == 0).map(|n| n.index));
            }
        }
    }
    used
}

// Symbol names are prefixed so they never clash with C/OS symbols (e.g. the C `main`).
fn declare_fn(module: &mut dyn Module, name: &str, sig: &ir::Signature) -> FuncId {
    module.declare_function(&format!("koto_fn_{name}"), Linkage::Local, sig).unwrap()
}

// Declare and define every function of the program in `module` (JIT or object file).
// With `c_entry`, also define the C `main(argc, argv) -> i32` that the C runtime calls.
#[cfg_attr(test, allow(unreachable_code, unused_variables))]
fn lower_program(module: &mut dyn Module, prog: &Program, opts: &Options, c_entry: bool) -> R<Lowered> {
    let types = Types::build(&prog.structs, &prog.enums, &prog.types, &prog.consts)?;
    let ptr_ty = module.target_config().pointer_type();

    // runtime imports (platform C calling convention)
    let import = |m: &mut dyn Module, name: &str, params: &[ir::Type], rets: &[ir::Type]| {
        let mut sig = m.make_signature();
        sig.params.extend(params.iter().map(|&t| AbiParam::new(t)));
        sig.returns.extend(rets.iter().map(|&t| AbiParam::new(t)));
        m.declare_function(name, Linkage::Import, &sig).unwrap()
    };
    let checks = opts.debug.then(|| Checks {
        index_failed: import(module, "koto_index_failed", &[types::I64; 3], &[]),
        check_pointer: import(module, "koto_check_pointer", &[ptr_ty, types::I64, types::I64, types::I64], &[]),
        range_failed: import(module, "koto_range_failed", &[types::I64; 3], &[]),
        lengths_failed: import(module, "koto_lengths_failed", &[types::I64; 2], &[]),
        match_failed: import(module, "koto_match_failed", &[types::I64], &[]),
        check_range: import(module, "koto_check_range", &[ptr_ty, types::I64, types::I64, types::I64], &[]),
        heap: module.declare_data("koto_heap", Linkage::Import, false, false).unwrap(),
    });
    let (alloc, free, grow) = if opts.debug { ("koto_debug_alloc", "koto_debug_free", "koto_debug_grow") } else { ("koto_alloc", "koto_free", "koto_grow") };
    let host = Host {
        print_i64: import(module, "koto_print_i64", &[types::I64], &[]),
        print_u64: import(module, "koto_print_u64", &[types::I64], &[]),
        print_f64: import(module, "koto_print_f64", &[types::F64], &[]),
        print: import(module, "koto_print", &[ptr_ty, ptr_ty], &[]),
        format: import(module, "koto_format", &[ptr_ty, types::I64, ptr_ty, ptr_ty], &[types::I64]),
        alloc: import(module, alloc, &[types::I64], &[ptr_ty]),
        free: import(module, free, &[ptr_ty], &[]),
        clock: import(module, "koto_clock", &[], &[types::F64]),
        grow: import(module, grow, &[ptr_ty, types::I64, types::I64], &[ptr_ty]),
        same: import(module, "koto_same", &[ptr_ty, ptr_ty, types::I64], &[types::I8]),
        checks,
    };

    // declare every function first so calls can go in any order
    let mut fns: HashMap<String, FnInfo> = HashMap::new();
    let mut sigs = Vec::new();
    for f in &prog.fns {
        if fns.contains_key(&f.name) {
            return err(f.pos, format!("function `{}` defined twice", f.name)); // in one file (see names.rs)
        }
        if !f.types.is_empty() {
            let others = f.params.len() - types.takes_format(f) as usize;
            for t in f.params[..others].iter().map(|p| &p.ty).chain(&f.ret) {
                types.check_names(t, &f.types, &mut HashSet::new())?;
            }
            if f.name == "main" {
                return err(f.pos, "`main` cannot have types as parameters");
            }
            fns.insert(f.name.clone(), FnInfo { open: true, inline: f.inline, ..FnInfo::no_code(&f.name, fns.len()) });
            sigs.push(module.make_signature());
            continue;
        }
        let params = types.params(f, &[])?;
        let ret = match &f.ret {
            Some(t) => types.resolve(t)?,
            None => Ty::Unit,
        };
        if f.c_abi && f.name == "main" {
            return err(f.pos, "`main` cannot be `extern`");
        }
        let mut cabi = None;
        let sig = if f.c_abi {
            // callable from C: platform convention, scalars and pointers only
            let (sig, abi) = types.c_sig(&*module, &params, &ret, false, f.pos, &format!("extern fn `{}`", f.name))?;
            cabi = Some(abi);
            sig
        } else {
            let mut sig = types.koto_sig(module, &params, &ret);
            if f.name == "main" {
                sig.call_conv = module.make_signature().call_conv;
            }
            sig
        };
        let by_name = !f.inline && !f.c_abi && params.iter().any(|p| types.only_by_name(module, p));
        // an inline fn is never called, so it gets no symbol (an undefined one would fail to link)
        let id = if f.inline || by_name {
            FnInfo::no_id()
        } else {
            declare_fn(module, &f.name, &sig)
        };
        if f.inline && f.name == "main" {
            return err(f.pos, "`main` cannot be `inline`");
        }
        let idx = fns.len();
        fns.insert(f.name.clone(), FnInfo { name: f.name.clone(), idx, open: false, type_args: Vec::new(), given: Vec::new(), by_name, used: String::new(), inline: f.inline, has_return: block_has_return(&f.body), id, params, ret, cabi, own_sig: None });
        sigs.push(sig);
    }
    // C functions: `extern ["lib"] fn name(...) -> T;` (numbers, pointers, structs by value).
    // `first`: for each function of C, its first declaration.
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (k, e) in prog.externs.iter().enumerate() {
        if prog.fns.iter().any(|f| f.name == e.name) {
            return err(e.pos, format!("function `{}` defined twice", e.name));
        }
        let params: Vec<Ty> = e.params.iter().map(|p| types.resolve(&p.ty)).collect::<R<_>>()?;
        let ret = match &e.ret {
            Some(t) => types.resolve(t)?,
            None => Ty::Unit,
        };
        let earlier = || prog.externs[..k].iter().filter(|x| x.symbol() == e.symbol());
        // it is declared as another type than in `x`, or in another library
        let differs = |x: &ExternDef, f: &FnInfo, why: &str| {
            let show = |ps: &[Ty], r: &Ty| types.show(&Ty::FnPtr(ps.to_vec(), Box::new(r.clone())));
            err(e.pos, format!("`{}` is declared here as `{}`, but as `{}` {}{why}", e.symbol(), show(&params, &ret), show(&f.params, &f.ret), prog.place(x.pos, e.pos)))
        };
        if let (Some(l), Some(x)) = (&e.lib, earlier().find(|x| x.lib.is_some())) {
            let other = x.lib.as_ref().unwrap();
            if !l.eq_ignore_ascii_case(other) {
                return err(e.pos, format!("`{}` is declared here in \"{l}\", but in \"{other}\" {}", e.symbol(), prog.place(x.pos, e.pos)));
            }
        }
        // the same function declared again, under the same name: it has to be the same declaration
        if let Some(f) = fns.get(&e.name) {
            if f.params != params || f.ret != ret {
                return differs(earlier().find(|x| x.name == e.name).unwrap(), f, "");
            }
            continue;
        }
        let (sig, abi) = types.c_sig(&*module, &params, &ret, true, e.pos, &format!("extern fn `{}`", e.name))?;
        let mut own_sig = None;
        // by another file, with types of its own (see names.rs): C has to get the same from both
        let id = match first.get(e.symbol()) {
            Some(&x) => {
                let x = &prog.externs[x];
                let f = &fns[&x.name];
                let passed = |ps: &[Ty], r: &Ty| ps.iter().chain([r]).map(|t| types.passed(&*module, t)).collect::<Vec<_>>();
                if passed(&params, &ret) != passed(&f.params, &f.ret) {
                    return differs(x, f, "; C would get different values from these, so one of them is wrong");
                }
                if sig != module.declarations().get_function_decl(f.id).signature {
                    own_sig = Some(sig);
                }
                f.id
            }
            None => {
                first.insert(e.symbol(), k);
                module.declare_function(e.symbol(), Linkage::Import, &sig).unwrap()
            }
        };
        fns.insert(e.name.clone(), FnInfo { id, params, ret, cabi: Some(abi), own_sig, ..FnInfo::no_code(&e.name, usize::MAX) });
    }
    // kept until the compiler ends, like those that are made for types: they refer to these
    let fns: &'static HashMap<String, FnInfo> = Box::leak(Box::new(fns));
    if let Some(c) = prog.consts.iter().find(|c| fns.contains_key(&c.name)) {
        return err(c.pos, format!("`{}` defined twice", c.name));
    }
    // the functions that are used whatever the code does: `main`, and those that a `static` has
    let mut roots: Vec<FuncId> = Vec::new();
    let statics = define_statics(module, prog, &types, fns, &mut roots)?;
    #[cfg(test)]
    let (structs, enums) = {
        trace::layouts(&types, 0, 0);
        trace::declared(prog, &types, fns, &statics);
        trace::line("functions");
        (types.structs.borrow().len(), types.enums.borrow().len())
    };
    let main = match fns.get("main") {
        Some(m) if m.idx != usize::MAX => m,
        _ => return err(Pos { line: 1, col: 1, file: 0 }, "no `fn main()` found"),
    };
    if !main.params.is_empty() || !matches!(main.ret, Ty::Unit | Ty::I64) {
        return err(prog.fns.iter().find(|f| f.name == "main").unwrap().pos, "main must be `fn main()` or `fn main() -> i64`");
    }
    let main_returns_i64 = main.ret == Ty::I64;
    let main_id = main.id;
    roots.push(main_id);

    // Every function is checked and lowered to CLIF first. Then those that are used become
    // machine code, in the same order.
    let mut fbc = FunctionBuilderContext::new();
    let mut lowered: Vec<LoweredFn> = Vec::new();
    let mut unused = Unused::default();
    let mut dropped: HashSet<FuncId> = HashSet::new(); // functions that were made for a type which a number does not have
    let mut expanded: HashSet<usize> = HashSet::new();
    let made: RefCell<Vec<&'static FnInfo>> = RefCell::default();
    let mut order: Vec<(&FnDef, ir::Signature)> = prog.fns.iter().zip(sigs).collect();
    order.sort_by_key(|(f, _)| f.inline); // stable: non-inline first
    let mut order = order.into_iter();
    let mut done = 0; // of `made`
    let mut by_name: VecDeque<&'static FnInfo> = VecDeque::new();
    loop {
        // First those that are written; they and the ones made for them add to `made`. The last
        // are those that need functions by name, if nothing was made of them.
        let mut check_only = false;
        let (f, sig, info): (&FnDef, ir::Signature, &'static FnInfo) = match order.next() {
            Some((f, sig)) => (f, sig, &fns[&f.name]),
            None => {
                let next = made.borrow().get(done).copied();
                let info = match next {
                    Some(info) => {
                        done += 1;
                        info
                    }
                    None => {
                        let Some(info) = by_name.pop_front() else { break };
                        if made.borrow().iter().any(|m| m.idx == info.idx && m.type_args == info.type_args && !m.given.is_empty()) {
                            continue;
                        }
                        check_only = true;
                        info
                    }
                };
                if info.inline {
                    continue;
                }
                (&prog.fns[info.idx], info.koto_sig(&types, module), info)
            }
        };
        if info.open {
            continue;
        }
        if info.by_name && !check_only {
            by_name.push_back(info);
            continue;
        }
        check_only |= f.inline; // an inline fn is never called; compile it only to type-check it
        if f.inline && expanded.contains(&info.idx) {
            continue;
        }
        // once, or again with the types that were found for its numbers (see later.rs)
        let mut later = later::Later::default();
        let made_before = made.borrow().len();
        let mut spare = VecDeque::new();
        let (func, inside, texts) = loop {
            let mut func = ir::Function::with_name_signature(UserFuncName::user(0, info.id.as_u32()), sig.clone());
            let (mut inside, mut texts) = (HashSet::new(), Vec::new());
            let b = FunctionBuilder::new(&mut func, &mut fbc);
            let mut cx = FnCx {
                b,
                types: &types,
                fns,
                made: &made,
                used: &info.used,
                statics: &statics,
                prog,
                expanded: &mut inside,
                texts: &mut texts,
                spare: &mut spare,
                later: &mut later,
                inline_stack: Vec::new(),
                inline_ret: None,
                host: &host,
                module: &mut *module,
                refs: HashMap::new(),
                scopes: Vec::new(),
                mem_uses: HashMap::new(),
                loops: Vec::new(),
                chains: Vec::new(),
                defers: Vec::new(),
                address_only: false,
                as_arg: false,
                ret: info.ret.clone(),
                ret_to: None,
                ret_slot: None,
                def: f,
                type_args: &info.type_args,
                term: false,
            };
            #[cfg(test)]
            trace::body(&types, info, check_only);
            let result = cx.function(f, info);
            if result.is_ok() && cx.later.is_done() {
                let cfg = cx.module.target_config();
                cx.b.finalize(cfg);
                break (func, inside, texts);
            }
            drop(cx);
            if let Err(mut e) = result {
                if later.is_done() {
                    later.explain(&mut e, &types, prog);
                    e.msg += &info.used;
                    return Err(e);
                }
            }
            later.again();
            fbc = FunctionBuilderContext::new();
            // what was only made for this round
            dropped.extend(made.borrow_mut().drain(made_before..).filter(|m| !m.inline && !m.by_name).map(|m| m.id));
            spare = texts.into_iter().map(|t| t.0).chain(spare).collect();
        };
        unused.texts.extend(spare);
        expanded.extend(&inside);
        if check_only {
            unused.texts.extend(texts.iter().map(|t| t.0));
        } else {
            lowered.push(LoweredFn { func, info, pos: f.pos, expanded: inside, texts });
        }
    }

    for m in made.borrow().iter() {
        dropped.remove(&m.id);
    }
    unused.fns.extend(dropped);

    // Of a function with types as parameters that nothing uses, only the names are checked.
    for (f, k) in prog.fns.iter().zip(0..).filter(|(f, _)| !f.types.is_empty()) {
        if !made.borrow().iter().any(|m| m.idx == k) {
            if let Some((name, pos)) = Names::unknown_in(prog, f) {
                return err(pos, format!("unknown name `{name}`"));
            }
        }
    }

    #[cfg(test)]
    {
        trace::made(&made.borrow());
        trace::layouts(&types, structs, enums);
        if !trace::GO_ON.get() {
            return err(Pos { line: 1, col: 1, file: 0 }, trace::DONE);
        }
    }
    let mut ctx = module.make_context();
    let mut code_bytes = 0;
    let mut num_fns = 0;
    let mut codes: Vec<Code> = Vec::new();
    // Index in prog.fns -> index in codes. `made_code` has the name and the index in codes of
    // each that was made of it, for types or for functions given to it.
    let mut has_code: HashMap<usize, usize> = HashMap::new();
    let mut made_code: HashMap<usize, Vec<(&str, usize)>> = HashMap::new();
    let mut inlined: HashSet<usize> = HashSet::new(); // in one that is used
    let used = used_fns(&lowered, &roots);
    for (LoweredFn { func, info, pos, expanded, texts }, used) in lowered.into_iter().zip(used) {
        if !used {
            if opts.verify {
                cranelift_codegen::verify_function(&func, module.isa()).map_err(|e| CompileError { pos, msg: format!("backend error in `{}`: {e}", info.name) })?;
            }
            unused.fns.push(info.id);
            unused.texts.extend(texts.iter().map(|t| t.0));
            continue;
        }
        inlined.extend(expanded);
        for (id, bytes) in &texts {
            define_string(module, *id, bytes);
        }
        ctx.func = func;
        if opts.print_clif {
            println!("; ---- {} (CLIF)\n{}", info.name, ctx.func.display());
        }
        if opts.print_asm {
            ctx.set_disasm(true);
        }
        module
            .define_function(info.id, &mut ctx)
            .map_err(|e| CompileError { pos, msg: format!("backend error in `{}`: {e:?}", info.name) })?;
        let cc = ctx.compiled_code().unwrap();
        code_bytes += cc.code_info().total_size as usize;
        num_fns += 1;
        if info.is_written() {
            has_code.insert(info.idx, codes.len());
        } else {
            made_code.entry(info.idx).or_default().push((&info.name, codes.len()));
        }
        codes.push(Code::of(info.id, cc, module.isa()));
        if opts.print_asm {
            if let Some(asm) = &cc.vcode {
                println!("; ---- {} (machine code, {} bytes)\n{}", info.name, cc.code_info().total_size, asm);
            }
        }
        module.clear_context(&mut ctx);
    }

    // for the report of a crash: those that have code, and each `inline fn` that is in one
    let mut table = Vec::new();
    for (k, f) in prog.fns.iter().enumerate() {
        let line = prog.line(f.pos);
        let (own, made) = (has_code.get(&k), made_code.get(&k));
        if own.is_some() || inlined.contains(&k) {
            table.push((f.name.as_str(), line, own.map(|&c| &codes[c])));
        }
        table.extend(made.into_iter().flatten().map(|&(name, c)| (name, line, Some(&codes[c]))));
    }
    let debug = for_windows(module).then(|| debug::define_table(module, &prog.files, &table));

    if c_entry {
        // int main(int argc, char **argv) { koto_start(table); [koto_debug_start();] return (int)koto_main(); }
        // (for Linux without koto_start)
        let start = debug.map(|table| (import(module, "koto_start", &[ptr_ty], &[]), table));
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(types::I32));
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I32));
        let id = module.declare_function("main", Linkage::Export, &sig).unwrap();
        ctx.func.signature = sig;
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let blk = b.create_block();
            b.append_block_params_for_function_params(blk);
            b.switch_to_block(blk);
            if let Some((start, table)) = start {
                let start = module.declare_func_in_func(start, b.func);
                let table = module.declare_data_in_func(table, b.func);
                let table = b.ins().symbol_value(ptr_ty, table);
                b.ins().call(start, &[table]);
            }
            if opts.debug {
                let start = import(module, "koto_debug_start", &[], &[]);
                let start = module.declare_func_in_func(start, b.func);
                b.ins().call(start, &[]);
            }
            let callee = module.declare_func_in_func(main_id, b.func);
            let call = b.ins().call(callee, &[]);
            let code = match b.inst_results(call).first().copied() {
                Some(v) => b.ins().ireduce(types::I32, v),
                None => b.ins().iconst(types::I32, 0),
            };
            b.ins().return_(&[code]);
            b.seal_all_blocks();
            b.finalize(module.target_config());
        }
        module.define_function(id, &mut ctx).unwrap();
        let cc = ctx.compiled_code().unwrap();
        code_bytes += cc.code_info().total_size as usize;
        codes.push(Code::of(id, cc, module.isa()));
        module.clear_context(&mut ctx);
    }
    Ok(Lowered { main_id, main_returns_i64, stats: Stats { code_bytes, num_fns }, codes, debug, unused })
}

// ---------------------------------------------------------------- statics (global variables)

struct StaticInfo {
    id: DataId,
    ty: Ty,
    mutable: bool,
}

// Each static is one object with C layout: `static mut` in writable data, `static` in
// read-only data, all zeros in .bss. The initial bytes are computed here, at compile time;
// no code runs before `main`. `used`: gets the functions whose addresses are in them.
fn define_statics(module: &mut dyn Module, prog: &Program, types: &Types, fns: &HashMap<String, FnInfo>, used: &mut Vec<FuncId>) -> R<HashMap<String, StaticInfo>> {
    let mut out = HashMap::new();
    for s in &prog.statics {
        if out.contains_key(&s.name) || types.consts.contains_key(&s.name) || fns.contains_key(&s.name) {
            return err(s.pos, format!("`{}` defined twice", s.name));
        }
        let ty = types.resolve(&s.ty)?;
        let (size, align) = types.size_align(&ty);
        if size == 0 {
            return err(s.pos, format!("static `{}` has size 0", s.name));
        }
        let id = module.declare_data(&format!("koto_static_{}", s.name), Linkage::Local, s.mutable, false).unwrap();
        let mut desc = DataDescription::new();
        desc.set_align(align.max(8) as u64);
        let mut image = StaticImage { module: &mut *module, types, fns, desc: &mut desc, bytes: Vec::new(), relocs: false, used: &mut *used };
        if let Some(e) = &s.init {
            image.bytes = vec![0; size as usize];
            image.value(e, &ty, 0)?;
        }
        let (bytes, relocs) = (image.bytes, image.relocs);
        if relocs || bytes.iter().any(|&b| b != 0) {
            desc.define(bytes.into_boxed_slice());
        } else {
            desc.define_zeroinit(size as usize);
        }
        module.define_data(id, &desc).map_err(|e| CompileError { pos: s.pos, msg: format!("static `{}`: {e}", s.name) })?;
        out.insert(s.name.clone(), StaticInfo { id, ty, mutable: s.mutable });
    }
    Ok(out)
}

// a string literal: NUL-terminated bytes in read-only data
fn string_data(module: &mut dyn Module, bytes: &[u8]) -> DataId {
    let id = module.declare_anonymous_data(false, false).unwrap();
    define_string(module, id, bytes);
    id
}

fn define_string(module: &mut dyn Module, id: DataId, bytes: &[u8]) {
    let mut desc = DataDescription::new();
    let mut data = bytes.to_vec();
    data.push(0);
    desc.define(data.into_boxed_slice());
    module.define_data(id, &desc).unwrap();
}

// The initial contents of one static, filled in from its constant initializer.
struct StaticImage<'a> {
    module: &'a mut dyn Module,
    types: &'a Types,
    fns: &'a HashMap<String, FnInfo>,
    desc: &'a mut DataDescription, // receives the addresses (relocations)
    bytes: Vec<u8>,
    relocs: bool,
    used: &'a mut Vec<FuncId>, // the functions among those
}

impl StaticImage<'_> {
    fn put(&mut self, off: u32, b: &[u8]) {
        self.bytes[off as usize..off as usize + b.len()].copy_from_slice(b);
    }

    fn mismatch<T>(&self, pos: Pos, want: &Ty, got: &Ty) -> R<T> {
        err(pos, format!("static initializer: expected `{}`, found `{}`", self.types.show(want), self.types.show(got)))
    }

    // write the constant `e`, which must have type `ty`, at byte offset `off`
    fn value(&mut self, e: &Expr, ty: &Ty, off: u32) -> R<()> {
        match (&e.kind, ty) {
            (ExprKind::Var(n), _) if self.fns.get(n).is_some_and(|f| f.cabi.is_some()) => {
                let f = &self.fns[n];
                let fty = Ty::FnPtr(f.params.clone(), Box::new(f.ret.clone()));
                if fty != *ty {
                    return self.mismatch(e.pos, ty, &fty);
                }
                let fr = self.module.declare_func_in_data(f.id, self.desc);
                self.desc.write_function_addr(off, fr);
                self.used.push(f.id);
                self.relocs = true;
                Ok(())
            }
            (ExprKind::Null, Ty::Ptr(_) | Ty::FnPtr(..)) => Ok(()), // the bytes are zero already
            (ExprKind::Str(s), Ty::Ptr(t)) if matches!(**t, Ty::U8 | Ty::Void) => {
                let id = string_data(self.module, s);
                let gv = self.module.declare_data_in_data(id, self.desc);
                self.desc.write_data_addr(off, gv, 0);
                self.relocs = true;
                Ok(())
            }
            (ExprKind::Str(s), Ty::Slice(t)) if **t == Ty::U8 => {
                self.put(off + 8, &(s.len() as i64).to_le_bytes());
                self.value(e, &Ty::Ptr(t.clone()), off)
            }
            (ExprKind::Variant(x), _) if x.list.is_some() || x.ty == "Vec" && matches!(ty, Ty::List(_)) => match &x.list {
                Some(t) if x.name == "new" && x.form == Form::Tuple && x.fields.is_empty() => {
                    let t = self.types.resolve(t)?;
                    if t == *ty { Ok(()) } else { self.mismatch(e.pos, ty, &t) } // (the bytes are zero already)
                }
                _ => err(e.pos, "a `Vec` in a `static` is made by `Vec<T>::new()`"),
            },
            (ExprKind::Variant(x), _) => self.variant(x, ty, off, e.pos),
            (_, t) if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Enum(_, Some(_))) => {
                match self.types.constant(e, ty)? {
                    Const::Int(x) => self.put(off, &x.to_le_bytes()[..self.types.size_align(ty).0 as usize]),
                    Const::Float(x) if *t == Ty::F32 => self.put(off, &(x as f32).to_le_bytes()),
                    Const::Float(x) => self.put(off, &x.to_le_bytes()),
                    Const::Bool(b) => self.put(off, &[b as u8]),
                }
                Ok(())
            }
            (ExprKind::ArrayLit(xs), Ty::Array(t, n)) => {
                if xs.len() != *n as usize {
                    return err(e.pos, format!("expected {n} elements, found {}", xs.len()));
                }
                let (es, _) = self.types.size_align(t);
                for (k, x) in xs.iter().enumerate() {
                    self.value(x, t, off + k as u32 * es)?;
                }
                Ok(())
            }
            (ExprKind::ArrayRepeat(x, m), Ty::Array(t, n)) => {
                let m = self.types.array_len(m, &[])?;
                if m != *n {
                    return err(e.pos, format!("expected {n} elements, found {m}"));
                }
                let (es, _) = self.types.size_align(t);
                for k in 0..*n {
                    self.value(x, t, off + k * es)?;
                }
                Ok(())
            }
            (ExprKind::StructLit { name, fields, rest }, Ty::Struct(si)) => {
                let types = self.types;
                let s = types.struct_info(*si);
                if !matches!(types.struct_named(name, Some(ty)), Some(Which::Known(i, _)) if i == *si) {
                    return err(e.pos, format!("static initializer: expected `{}`, found `{name}`", s.name));
                }
                for (f, fe) in s.match_fields(fields, *rest, e.pos)?.into_iter().zip(fields) {
                    self.value(&fe.1, &s.fields[f].ty, off + s.fields[f].offset)?;
                }
                Ok(())
            }
            _ => self.not_constant(e, ty),
        }
    }

    fn not_constant<T>(&self, e: &Expr, ty: &Ty) -> R<T> {
        err(e.pos, format!("a static needs a constant `{}` here: constant expressions, structs, arrays, strings, `null` and `extern fn` names (set anything else in `main`)", self.types.show(ty)))
    }
}

// ---------------------------------------------------------------- per-function lowering

#[derive(Clone, PartialEq)]
struct V {
    ty: Ty,
    vals: Vec<Value>,
}

impl V {
    fn unit() -> V {
        V { ty: Ty::Unit, vals: vec![] }
    }
    fn never() -> V {
        V { ty: Ty::Never, vals: vec![] }
    }
    fn one(ty: Ty, v: Value) -> V {
        V { ty, vals: vec![v] }
    }
}

struct Local {
    ty: Ty,
    vars: Vec<Variable>,
    mutable: bool,
    // Some(address of its stack slot) for a local kept in memory: one whose address is
    // taken, or an array indexed by a variable (see mem_uses). Otherwise it is registers.
    // The name of an element in a `for` is kept there as well: at the address of the element.
    mem: Option<Value>,
    element: bool,
    // A koto function that was given to this function, or to the `inline fn` that is being expanded. It is known here,
    // so there is no value for it: a call is a call of that function.
    func: Option<&'static FnInfo>,
    open: Open, // the numbers in its type that are written without one (see later.rs)
}

impl Local {
    fn function(ty: Ty, func: &'static FnInfo) -> Local {
        Local { ty, vars: Vec::new(), mutable: false, mem: None, element: false, func: Some(func), open: Open::Firm }
    }
}

// A text that the runtime is to format: the description (see format.rs) and the address of the
// values. `nested`: a value is a `Format`, or this is one, so that nothing is known of the values.
struct Text {
    desc: Value,
    vals: Value,
    nested: bool,
}

// An argument: a value, or a koto function (then `v` has only its type).
struct Arg {
    v: V,
    func: Option<&'static FnInfo>,
}

// What `x[..]` and `for _ in x` go over: `n` or `len` elements at addr + off (neither is
// known for a pointer).
struct Elements {
    elem: Ty,
    addr: Value,
    off: u32,
    n: Option<i64>,
    len: Option<Value>,
    ro: Option<String>, // names an immutable array
    unnamed: bool,      // an array that only this `for` has
}

#[derive(Clone, PartialEq)]
enum Place {
    Vars { ty: Ty, vars: Vec<Variable>, mutable: bool, name: String },
    // memory at addr + off; `ro` names an immutable local kept in memory (not assignable)
    Mem { ty: Ty, addr: Value, off: u32, ro: Option<String> },
    // one lane of a vector held in a variable (read = extractlane, write = insertlane)
    Lane { ty: Ty, var: Variable, lane: u8, mutable: bool, name: String },
    // a temporary value (read-only), e.g. `f(x).y`
    Val(V),
    // `v.pop()`, only while patterns or `?` look at it (see list.rs)
    Popped(Box<list::Popped>),
}

impl Place {
    fn ty(&self) -> &Ty {
        match self {
            Place::Vars { ty, .. } | Place::Mem { ty, .. } | Place::Lane { ty, .. } => ty,
            Place::Val(v) => &v.ty,
            Place::Popped(p) => &p.ty,
        }
    }
}

struct LoopCx {
    cont: ir::Block,
    exit: ir::Block,
    breaks: usize,
    defers: usize, // how many were waiting when the loop started
}

// A `defer` whose block is still open.
struct Deferred {
    body: Rc<Block>,
    pos: Pos,
    scopes: usize, // it sees the names in the first so many scopes
    // `return`, `?`, `break` and `continue` jump to a block that runs `body` and goes on from there.
    // There is one for each destination, so `body` is not repeated for every `return`.
    exits: Vec<(Exit, ir::Block)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Exit {
    Return,
    Jump(ir::Block, usize), // in a loop: with so many `defer`s still waiting
}

struct FnCx<'a, 'f> {
    b: FunctionBuilder<'f>,
    types: &'a Types,
    fns: &'static HashMap<String, FnInfo>,
    made: &'a RefCell<Vec<&'static FnInfo>>, // of those with types as parameters; kept until the compiler ends
    statics: &'a HashMap<String, StaticInfo>,
    prog: &'a Program,
    expanded: &'a mut HashSet<usize>, // inline fns expanded in this function
    texts: &'a mut Vec<(DataId, Vec<u8>)>, // its string literals
    spare: &'a mut VecDeque<DataId>, // for string literals: declared when the function was lowered before
    later: &'a mut later::Later,
    inline_stack: Vec<(&'a FnInfo, Pos)>, // inline fns being expanded right now, and where they are used
    used: &'a str,                    // `FnInfo::used` of the function
    inline_ret: Option<ir::Block>,    // `return` inside an expanded inline fn jumps here
    host: &'a Host,
    module: &'a mut dyn Module,
    refs: HashMap<FuncId, ir::FuncRef>,
    scopes: Vec<HashMap<String, Local>>,
    mem_uses: MemUses, // locals that need memory, by name (of the function being compiled)
    loops: Vec<LoopCx>,
    chains: Vec<(ir::Block, u32)>, // where `Otherwise` goes, and how many of them went there
    defers: Vec<Deferred>, // of the function, or of the inline fn being expanded
    ret: Ty,
    ret_to: Option<Value>, // where the function writes what it returns, if that does not fit in registers
    ret_slot: Option<ir::StackSlot>, // where the functions called here write such values (see koto_call)
    def: &'a FnDef,               // the function, or the inline fn being expanded
    type_args: &'a generic::Args, // what the types that are parameters of the function stand for
    as_arg: bool, // the expression that comes now is an argument, a slice of an array that has no name
    address_only: bool, // the place being evaluated is the operand of `&`: no access, only its address
    term: bool, // current block already ended (return/break/continue)
}

fn mem() -> MemFlagsData {
    MemFlagsData::trusted()
}

impl<'a, 'f> FnCx<'a, 'f> {
    fn show(&self, t: &Ty) -> String {
        self.types.show(t)
    }

    // a type that is written in the function
    fn resolve(&self, t: &TypeAst) -> R<Ty> {
        self.types.resolve_in(t, self.type_args)
    }

    fn expect_ty(&self, pos: Pos, want: &Ty, got: &Ty, what: &str) -> R<()> {
        if want == got || *got == Ty::Never {
            Ok(())
        } else {
            let hint = match (want, got) {
                (Ty::Slice(w), Ty::Array(g, _)) if w == g => " (`x[..]` is a slice of the whole array `x`)",
                (Ty::Slice(w), Ty::Ptr(g)) if w == g => " (`p[0..n]` is a slice of `n` elements)",
                (Ty::Slice(w), Ty::List(g)) if w == g => " (`v[..]` is a slice of the elements of a `Vec`)",
                (Ty::Slice(w), Ty::Slice(g)) if matches!(&**g, Ty::List(t) if t == w) => " (of a pointer to a `Vec`, `v[0][a..b]` is a slice of the elements)",
                (Ty::Ptr(w), Ty::Slice(g)) if w == g => " (`s.ptr` is the pointer in a slice `s`)",
                (w, g) if self.types.ours(g).is_some_and(|of| of.1[0] == *w) => " (get the value out with `?`, `let .. else` or `match`)",
                _ => "",
            };
            err(pos, format!("{what}: expected `{}`, found `{}`{hint}", self.show(want), self.show(got)))
        }
    }

    // a string literal of this function: it is in the program only if the function is
    fn text_data(&mut self, bytes: &[u8]) -> ir::GlobalValue {
        let id = self.spare.pop_front().unwrap_or_else(|| self.module.declare_anonymous_data(false, false).unwrap());
        self.texts.push((id, bytes.to_vec()));
        self.module.declare_data_in_func(id, self.b.func)
    }

    fn func_ref(&mut self, id: FuncId) -> ir::FuncRef {
        if let Some(r) = self.refs.get(&id) {
            return *r;
        }
        let r = self.module.declare_func_in_func(id, self.b.func);
        self.refs.insert(id, r);
        r
    }

    fn new_vars(&mut self, ty: &Ty) -> Vec<Variable> {
        self.types.leaf_list(ty).into_iter().map(|(_, t)| self.b.declare_var(t)).collect()
    }

    // A new local holding `vals`. It lives in registers (one SSA variable per leaf) unless
    // the function takes its address or indexes an array in it by a variable: then it gets
    // a stack slot, decided per name before the function is compiled (see mem_uses).
    fn bind(&mut self, name: &str, ty: &Ty, vals: &[Value], mutable: bool) -> Local {
        let in_mem = *ty != Ty::Format && self.mem_uses.get(name).is_some_and(|paths| paths.iter().any(|p| self.types.path_in_value(ty, p)));
        if in_mem {
            let addr = self.put_in_slot(V { ty: ty.clone(), vals: vals.to_vec() });
            return Local { ty: ty.clone(), vars: Vec::new(), mutable, mem: Some(addr), element: false, func: None, open: Open::Firm };
        }
        let vars = self.new_vars(ty);
        for (var, val) in vars.iter().zip(vals) {
            self.b.def_var(*var, *val);
        }
        Local { ty: ty.clone(), vars, mutable, mem: None, element: false, func: None, open: Open::Firm }
    }

    // The address of a new place on the stack for a value of type `ty`. The stack is aligned to 16. Where that is
    // not enough (an `f32x8`, which C may read as a whole), the place is larger and the address in it rounded up.
    fn room(&mut self, ty: &Ty) -> Value {
        let (size, align) = self.types.size_align(ty);
        let more = align.saturating_sub(16);
        let ss = self.slot(size + more, align.min(16));
        let addr = self.b.ins().stack_addr(types::I64, ss, 0);
        if more == 0 {
            return addr;
        }
        let last = self.b.ins().iadd_imm_s(addr, more as i64);
        self.b.ins().band_imm_s(last, -(align as i64))
    }

    // put `v` in a stack slot of its own, and give the address
    fn put_in_slot(&mut self, v: V) -> Value {
        let addr = self.room(&v.ty);
        self.write(&Place::Mem { ty: v.ty.clone(), addr, off: 0, ro: None }, &v);
        addr
    }

    fn lookup(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn function(&mut self, f: &FnDef, info: &FnInfo) -> R<()> {
        let entry = self.b.create_block();
        self.b.append_block_params_for_function_params(entry);
        self.b.switch_to_block(entry);
        // Cranelift keeps lines as the distance from the first one that it sees, and -1 means
        // none: the line above, which may be an `inline fn`, would be lost
        self.b.func.params.ensure_base_srcloc(SourceLoc::new(0));
        self.at_line(f.pos);
        let args = self.b.block_params(entry).to_vec();
        self.mem_uses = mem_uses(&f.body, &self.types.consts);
        let mut scope = HashMap::new();
        let mut k = 0;
        if self.types.ret_in_memory(&info.ret) {
            self.ret_to = Some(args[0]);
            k = 1;
        }
        for (i, (p, ty)) in f.params.iter().zip(&info.params).enumerate() {
            if let Some(func) = info.given(i) {
                scope.insert(p.name.clone(), Local::function(ty.clone(), func));
                continue;
            }
            let n = self.types.nleaves(ty);
            let mut local = self.bind(&p.name, ty, &args[k..k + n], p.mutable);
            if let (true, Ty::FnPtr(ps, r)) = (f.inline || info.by_name && self.types.only_by_name(self.module, ty), ty) {
                // only the types are checked here: any function of this type
                let any = FnInfo { params: ps.clone(), ret: (**r).clone(), ..FnInfo::no_code(&p.name, usize::MAX) };
                local.func = Some(Box::leak(Box::new(any)));
            }
            k += n;
            scope.insert(p.name.clone(), local);
        }
        self.scopes.push(scope);
        let ret = self.ret.clone();
        let v = self.block_to(&f.body, Some(&ret), Some(Exit::Return))?;
        if !self.term {
            if ret == Ty::Never {
                return Self::returns(f);
            }
            if v.ty != ret {
                let pos = f.body.tail.as_ref().map(|t| t.pos).unwrap_or(f.pos);
                return err(pos, format!("function `{}` must return `{}`, but its body ends with `{}`", info.name, self.show(&ret), self.show(&v.ty)));
            }
            self.give_back(&v.vals);
        }
        self.b.seal_all_blocks();
        Ok(())
    }

    // the `ret` instruction, with the value of the function in registers or written for the caller
    fn give_back(&mut self, vals: &[Value]) {
        match self.ret_to {
            Some(addr) => {
                let v = V { ty: self.ret.clone(), vals: vals.to_vec() };
                self.write(&Place::Mem { ty: v.ty.clone(), addr, off: 0, ro: None }, &v);
                self.b.ins().return_(&[]);
            }
            None => {
                self.b.ins().return_(vals);
            }
        }
    }

    // the end of a function that returns `!` is reached
    fn returns<T>(f: &FnDef) -> R<T> {
        let pos = f.body.tail.as_ref().map_or(f.pos, |t| t.pos);
        err(pos, format!("function `{}` must not return (`-> !`): end it with a `loop` without `break`, or a call that does not return", f.name))
    }

    // `return` with this value, which has the right type
    fn leave(&mut self, v: &V) {
        self.go(Exit::Return, &v.vals);
    }

    // leave for `to`, by way of the last `defer` that waits inside of it
    fn go(&mut self, to: Exit, vals: &[Value]) {
        let outside = match to {
            Exit::Return => 0,
            Exit::Jump(_, n) => n,
        };
        let next = if self.defers.len() > outside {
            let known = self.defers.last().unwrap().exits.iter().find(|x| x.0 == to).map(|x| x.1);
            Some(known.unwrap_or_else(|| {
                let blk = self.b.create_block();
                if to == Exit::Return {
                    for (_, t) in self.types.leaf_list(&self.ret) {
                        self.b.append_block_param(blk, t);
                    }
                }
                self.defers.last_mut().unwrap().exits.push((to, blk));
                blk
            }))
        } else {
            match to {
                Exit::Return => self.inline_ret,
                Exit::Jump(blk, _) => Some(blk),
            }
        };
        match next {
            Some(blk) => {
                let args: Vec<BlockArg> = vals.iter().map(|&x| BlockArg::Value(x)).collect();
                self.b.ins().jump(blk, &args);
            }
            None => self.give_back(vals),
        }
        self.term = true;
    }

    fn run_deferred(&mut self, body: &Block, pos: Pos, scopes: usize) -> R<()> {
        let hidden = self.scopes.split_off(scopes);
        let outer = self.at_line(pos);
        self.block(body, None).and_then(|v| match &body.tail {
            Some(t) => self.dropped(&v.ty, t),
            None => Ok(()),
        })?;
        self.b.set_srcloc(outer);
        self.scopes.extend(hidden);
        Ok(())
    }

    // The end of a block with `defer`s, those after the first `from`: they run, the last one first.
    // Then come the blocks for what leaves from inside. `then`: see `block_to`; `v`: the block's value.
    fn end_deferred(&mut self, from: usize, v: &V, then: Option<Exit>) -> R<()> {
        let then = then.filter(|t| v.ty == if *t == Exit::Return { self.ret.clone() } else { Ty::Unit });
        let mut unseen = self.defers.len(); // those from here on have been compiled
        while !self.term && unseen > from {
            let d = &self.defers[unseen - 1];
            if let Some(&(_, blk)) = d.exits.iter().find(|x| Some(x.0) == then) {
                // from here on it is the same as for a `return` (or `continue`)
                let args: Vec<BlockArg> = v.vals.iter().map(|&x| BlockArg::Value(x)).collect();
                self.b.ins().jump(blk, &args);
                self.term = true;
                break;
            }
            let (body, pos, scopes) = (d.body.clone(), d.pos, d.scopes);
            self.run_deferred(&body, pos, scopes)?;
            unseen -= 1;
        }
        let after = if !self.term && self.defers[from..].iter().any(|d| !d.exits.is_empty()) {
            let blk = self.b.create_block();
            self.b.ins().jump(blk, &[]);
            Some(blk)
        } else {
            None
        };
        let term = self.term;
        while self.defers.len() > from {
            let d = self.defers.pop().unwrap();
            for &(to, blk) in &d.exits {
                self.enter(blk);
                let vals = self.b.block_params(blk).to_vec();
                self.run_deferred(&d.body, d.pos, d.scopes)?;
                if !self.term {
                    self.go(to, &vals);
                }
            }
            if d.exits.is_empty() && self.defers.len() < unseen {
                // it never runs (e.g. before a `loop` without `break`): only check it
                let blk = self.b.create_block();
                self.enter(blk);
                self.run_deferred(&d.body, d.pos, d.scopes)?;
                if !self.term {
                    self.b.ins().trap(ir::TrapCode::unwrap_user(1));
                }
            }
        }
        self.term = term;
        if let Some(blk) = after {
            self.enter(blk);
        }
        Ok(())
    }

    fn block(&mut self, blk: &Block, exp: Option<&Ty>) -> R<V> {
        self.block_to(blk, exp, None)
    }

    // `then`: where the program goes after the block, if that is known. Its end may then share the
    // code of its `defer`s with what leaves for the same place earlier.
    fn block_to(&mut self, blk: &Block, exp: Option<&Ty>, then: Option<Exit>) -> R<V> {
        let (scopes, defers) = (self.scopes.len(), self.defers.len());
        self.scopes.push(HashMap::new());
        for s in &blk.stmts {
            if self.term {
                break; // unreachable code after return/break is dropped
            }
            self.stmt(s)?;
        }
        let v = if self.term {
            V::never()
        } else if let Some(t) = &blk.tail {
            self.expr(t, exp)?
        } else {
            V::unit()
        };
        if self.defers.len() > defers {
            self.end_deferred(defers, &v, then)?;
        }
        self.scopes.truncate(scopes);
        Ok(if self.term { V::never() } else { v })
    }

    // the body of a loop, which goes on at `cont`: a value at its end is dropped
    fn round(&mut self, body: &Block, cont: ir::Block, exit: ir::Block) -> R<LoopCx> {
        let defers = self.defers.len();
        self.loops.push(LoopCx { cont, exit, breaks: 0, defers });
        let v = self.block_to(body, None, Some(Exit::Jump(cont, defers)))?;
        let done = self.loops.pop().unwrap();
        if let Some(t) = &body.tail {
            self.dropped(&v.ty, t)?;
        }
        Ok(done)
    }

    // The value of `e`, of type `ty`, is not used: not allowed for a `Result`, which may be
    // an `Err` that nobody sees (`let _ = e;` says that this is meant).
    fn dropped(&self, ty: &Ty, e: &Expr) -> R<()> {
        // where the value is written
        fn end(e: &Expr) -> Pos {
            match &e.kind {
                ExprKind::Block(Block { tail: Some(t), .. }) | ExprKind::If { then: Block { tail: Some(t), .. }, .. } => end(t),
                ExprKind::Match(_, arms) => arms.first().map_or(e.pos, |a| end(&a.body)),
                ExprKind::Chain(x, _) => end(x),
                _ => e.pos,
            }
        }
        match self.types.ours(ty) {
            Some(("Result", _)) => err(end(e), format!("this `{}` may be an `Err`, and nothing looks at it: hand it on with `?`, use `match` or `if let`, or write `let _ = ..;` to ignore it", self.show(ty))),
            _ => Ok(()),
        }
    }

    // start emitting into `blk` (a block that has predecessors)
    fn enter(&mut self, blk: ir::Block) {
        self.b.switch_to_block(blk);
        self.term = false;
    }

    // the source line of the code that follows, for crash reports; returns the previous one
    fn at_line(&mut self, pos: Pos) -> SourceLoc {
        let old = self.b.srcloc();
        self.b.set_srcloc(SourceLoc::new(self.prog.line(pos)));
        old
    }

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        if let Stmt::Let { pos, .. } | Stmt::Assign { pos, .. } | Stmt::For { pos, .. } | Stmt::ForEach { pos, .. } | Stmt::Return(_, pos) = s {
            self.at_line(*pos);
        }
        match s {
            Stmt::Let { name, mutable, ty, init, pos } => {
                let declared = match ty {
                    Some(t) => Some(self.resolve(t)?),
                    None => None,
                };
                let (number, known) = if ty.is_none() { self.open_number() } else { (0, None) };
                let v = self.expr(init, declared.as_ref().or(known.as_ref())).map_err(|e| self.first_value_error(e, number, &known))?;
                if self.term {
                    return Ok(());
                }
                if let Some(d) = &declared {
                    self.expect_ty(init.pos, d, &v.ty, &format!("initializer of `{name}`"))?;
                }
                if v.ty == Ty::Unit && self.type_args.is_empty() { // (a `T` may be `()`)
                    return err(*pos, format!("`{name}` would have type `()`"));
                }
                let mut local = self.bind(name, &v.ty, &v.vals, *mutable);
                if ty.is_none() {
                    local.open = self.opened(number, &[init], &v.ty);
                }
                self.scopes.last_mut().unwrap().insert(name.clone(), local);
            }
            Stmt::LetElse(l) => {
                self.at_line(l.pos);
                self.let_else(l)?;
            }
            Stmt::Assign { target, op, value, pos } => {
                let place = match self.place(target)? {
                    Some(p) => p,
                    None => return err(target.pos, "left side of assignment is not assignable"),
                };
                if self.term {
                    return Ok(());
                }
                self.assignable(&place, target.pos, *pos)?;
                let pty = place.ty().clone();
                let lane = op.and_then(|_| self.lane_of(value, Some(&pty)));
                let mut rhs = self.expr_like(value, lane.as_ref().unwrap_or(&pty), target)?;
                if self.term {
                    return Ok(());
                }
                let newv = match op {
                    None => rhs,
                    Some(op) => {
                        rhs = self.in_all_lanes(value, rhs, &pty);
                        let cur = self.read(&place);
                        self.binop_values(*op, cur, rhs, *pos)?
                    }
                };
                self.expect_ty(value.pos, &pty, &newv.ty, "assignment")?;
                self.write(&place, &newv);
            }
            Stmt::Expr(e) => {
                let v = self.expr(e, None)?;
                self.dropped(&v.ty, e)?;
            }
            Stmt::Ended(e) => {
                let v = self.expr(e, None)?;
                self.dropped(&v.ty, e)?;
                if !self.term && v.ty != Ty::Unit {
                    return err(e.pos, format!("this statement ends after its `}}`, and its value (`{}`) would be lost: write `( )` around it to go on with the value, or `;` after it", self.show(&v.ty)));
                }
            }
            Stmt::While { cond, body } => {
                let header = self.b.create_block();
                let body_b = self.b.create_block();
                let exit = self.b.create_block();
                self.b.ins().jump(header, &[]);
                self.enter(header);
                let c = self.expr(cond, Some(&Ty::Bool))?;
                if self.term {
                    return Ok(());
                }
                self.expect_ty(cond.pos, &Ty::Bool, &c.ty, "while condition")?;
                self.b.ins().brif(c.vals[0], body_b, &[], exit, &[]);
                self.enter(body_b);
                self.round(body, header, exit)?;
                if !self.term {
                    self.b.ins().jump(header, &[]);
                }
                self.enter(exit);
            }
            Stmt::Loop { body } => {
                let body_b = self.b.create_block();
                let exit = self.b.create_block();
                self.b.ins().jump(body_b, &[]);
                self.enter(body_b);
                let lc = self.round(body, body_b, exit)?;
                if !self.term {
                    self.b.ins().jump(body_b, &[]);
                }
                if lc.breaks > 0 {
                    self.enter(exit);
                } else {
                    self.term = true; // infinite loop: code after it is unreachable
                }
            }
            Stmt::For { rev, var, start, end, body, pos } => {
                // for i in a..b  ==  let i = a; let end = b; while i < end { body; i += 1 }
                // `0..n`: an untyped literal start takes the type of the end (a literal has
                // no side effects, so evaluating the end first changes nothing)
                // for rev i in a..b  ==  let a = a; let i = b; while a < i { i -= 1; body }
                let (number, known) = self.open_number();
                let (s, e) = if let Some(t) = &known {
                    let s = self.expr(start, Some(t)).map_err(|e| self.first_value_error(e, number, &known))?;
                    (s, self.expr(end, Some(t)).map_err(|e| self.first_value_error(e, number, &known))?)
                } else if Self::is_untyped_literal(start) && !Self::is_untyped_literal(end) {
                    let e = self.expr(end, None)?;
                    if self.term {
                        return Ok(());
                    }
                    let s = self.expr(start, Some(&e.ty))?;
                    (s, e)
                } else {
                    let st = self.type_from(start, end);
                    let s = self.expr(start, st.as_ref())?;
                    if self.term {
                        return Ok(());
                    }
                    let e = self.expr_like(end, &s.ty, start)?;
                    (s, e)
                };
                if self.term {
                    return Ok(());
                }
                if !s.ty.is_int() {
                    return err(*pos, format!("for-range must be over integers, found `{}`", self.show(&s.ty)));
                }
                self.expect_ty(end.pos, &s.ty, &e.ty, "range end")?;
                let ity = s.ty.clone();
                let open = self.opened(number, &[start, end], &ity);
                let iv = self.b.declare_var(Types::scalar_ir(&ity).unwrap());
                let (first, last) = if *rev { (e.vals[0], s.vals[0]) } else { (s.vals[0], e.vals[0]) };
                self.b.def_var(iv, first);
                let cc = if ity.is_unsigned() { IntCC::UnsignedLessThan } else { IntCC::SignedLessThan };
                self.count(*rev, &[iv], cc, last, body, |_| {
                    HashMap::from([(var.clone(), Local { ty: ity, vars: vec![iv], mutable: false, mem: None, element: false, func: None, open })])
                })?;
            }
            Stmt::ForEach { rev, items, body, .. } => self.for_each(*rev, items, body)?,
            Stmt::Break(pos) | Stmt::Continue(pos) => {
                let is_break = matches!(s, Stmt::Break(_));
                let Some(lc) = self.loops.last_mut() else {
                    return err(*pos, "`break`/`continue` outside of a loop");
                };
                let target = if is_break {
                    lc.breaks += 1;
                    lc.exit
                } else {
                    lc.cont
                };
                let to = Exit::Jump(target, lc.defers);
                self.go(to, &[]);
            }
            Stmt::Defer(body, pos) => {
                // names that come later go to a scope of their own, which it does not see
                self.defers.push(Deferred { body: body.clone(), pos: *pos, scopes: self.scopes.len(), exits: Vec::new() });
                self.scopes.push(HashMap::new());
            }
            Stmt::Return(e, pos) => {
                let ret = self.ret.clone();
                let v = match e {
                    Some(e) => self.expr(e, Some(&ret))?,
                    None => V::unit(),
                };
                if self.term {
                    return Ok(());
                }
                self.expect_ty(e.as_ref().map(|e| e.pos).unwrap_or(*pos), &ret, &v.ty, "return value")?;
                self.leave(&v);
            }
        }
        Ok(())
    }

    // while counters[0] < end { names(); body; add 1 to all counters }
    // rev: while end < counters[0] { take 1 from all counters; names(); body }
    fn count(&mut self, rev: bool, counters: &[Variable], cc: IntCC, end: Value, body: &Block, names: impl FnOnce(&mut Self) -> HashMap<String, Local>) -> R<()> {
        let header = self.b.create_block();
        let body_b = self.b.create_block();
        let inc = self.b.create_block();
        let exit = self.b.create_block();
        self.b.ins().jump(header, &[]);
        self.enter(header);
        let i = self.b.use_var(counters[0]);
        let c = if rev { self.b.ins().icmp(cc, end, i) } else { self.b.ins().icmp(cc, i, end) };
        self.b.ins().brif(c, body_b, &[], exit, &[]);
        self.enter(body_b);
        if rev {
            self.step(counters, -1);
        }
        let scope = names(self);
        self.scopes.push(scope);
        self.round(body, inc, exit)?;
        self.scopes.pop();
        if !self.term {
            self.b.ins().jump(inc, &[]);
        }
        self.enter(inc);
        if !rev {
            self.step(counters, 1);
        }
        self.b.ins().jump(header, &[]);
        self.enter(exit);
        Ok(())
    }

    fn step(&mut self, counters: &[Variable], by: i64) {
        for &v in counters {
            let i = self.b.use_var(v);
            let i1 = self.b.ins().iadd_imm_s(i, by);
            self.b.def_var(v, i1);
        }
    }

    // `for x in xs, mut y in ys, i in 0.. { body }`  ==
    // `for k in 0..xs.len { body }` where x means xs[k], y means ys[k] and i means 0 + k.
    // The slices are evaluated once, in written order. The first one says how many times;
    // with --debug the others must have the same length. The elements need no check then.
    // An array without a name, like `[a, b]`, is kept in memory as a local one would be.
    // rev: k goes from xs.len - 1 to 0, and what i means is the same for each k.
    fn for_each(&mut self, rev: bool, items: &[ForItem], body: &Block) -> R<()> {
        let mut over = Vec::new(); // in the order of the items; numbers: type, variable, does it start at 0
        let mut count: Option<(Option<i64>, Value)> = None;
        let k = self.b.declare_var(types::I64);
        let mut counters = vec![k];
        for it in items {
            if it.number {
                let (number, known) = self.open_number();
                let v = self.expr(&it.over, known.as_ref()).map_err(|e| self.first_value_error(e, number, &known))?;
                if self.term {
                    return Ok(());
                }
                if !v.ty.is_int() {
                    return err(it.over.pos, format!("for-range must be over integers, found `{}`", self.show(&v.ty)));
                }
                let var = self.b.declare_var(Types::scalar_ir(&v.ty).unwrap());
                let from_zero = matches!(it.over.kind, ExprKind::Int(0, ..));
                if !from_zero {
                    self.b.def_var(var, v.vals[0]);
                    counters.push(var);
                }
                let open = self.opened(number, &[&it.over], &v.ty);
                over.push((Err((v.ty, var, from_zero)), open));
                continue;
            }
            let ExprKind::SliceOf(base, None, None) = &it.over.kind else { unreachable!("made by the parser") };
            let (number, known) = self.open_number();
            let e = self.elements(base, true, known.as_ref(), "a `for` goes over arrays, slices and ranges (`a..b`)").map_err(|e| self.first_value_error(e, number, &known))?;
            let Some(e) = e else { return Ok(()) };
            self.sized(&e.elem, base.pos)?;
            if let (true, Some(name)) = (it.mutable, &e.ro) {
                return err(it.pos, format!("`{}` cannot be `mut`: declare `{name}` with `{}`", it.name, self.how_mutable(name)));
            }
            if it.mutable && e.unnamed {
                return err(it.pos, format!("`{}` cannot be `mut`: the array has no name, so nothing could read what is stored in it", it.name));
            }
            let len = match (e.len, e.n) {
                (Some(len), _) => len,
                (None, Some(n)) => self.b.ins().iconst(types::I64, n),
                (None, None) if Self::has_length(&e.elem) => return err(base.pos, format!("this is a pointer to a `{}`: go over what it points to (`p[0]`)", self.show(&e.elem))),
                (None, None) => return err(base.pos, "a pointer does not know how many elements there are: go over a slice of it (`p[0..n]`)"),
            };
            match count {
                None => count = Some((e.n, len)),
                Some((Some(first), _)) if e.n.is_some_and(|n| n != first) => {
                    return err(base.pos, format!("this `for` goes over {first} elements, but here the length is {}", e.n.unwrap()));
                }
                Some((first, _)) if first.is_some() && e.n.is_some() => {}
                Some((_, first)) => self.check_lengths(first, len, base.pos),
            }
            let open = self.opened(number, &[base], &e.elem);
            over.push((Ok(e), open));
        }
        let zero = self.b.ins().iconst(types::I64, 0);
        let len = count.unwrap().1;
        let (first, last) = if rev { (len, zero) } else { (zero, len) };
        self.b.def_var(k, first);
        if rev {
            for &v in &counters[1..] {
                let start = self.b.use_var(v);
                let t = self.b.func.dfg.value_type(start);
                let n = if t == types::I64 { len } else { self.b.ins().ireduce(t, len) };
                let end = self.b.ins().iadd(start, n);
                self.b.def_var(v, end);
            }
        }
        self.count(rev, &counters, IntCC::SignedLessThan, last, body, |s| {
            let k = s.b.use_var(k);
            let mut names = HashMap::new();
            for (it, (e, open)) in items.iter().zip(over) {
                let local = match e {
                    Err((ty, var, from_zero)) => {
                        // `0..` is the loop's own counter, or its low bits: no second one to keep
                        if from_zero {
                            let t = Types::scalar_ir(&ty).unwrap();
                            let i = if t == types::I64 { k } else { s.b.ins().ireduce(t, k) };
                            s.b.def_var(var, i);
                        }
                        Local { ty, vars: vec![var], mutable: false, mem: None, element: false, func: None, open }
                    }
                    Ok(e) => {
                        let (size, _) = s.types.size_align(&e.elem);
                        let byte = s.b.ins().imul_imm_s(k, size as i64);
                        let mut addr = s.b.ins().iadd(e.addr, byte);
                        if e.off != 0 {
                            addr = s.b.ins().iadd_imm_s(addr, e.off as i64);
                        }
                        Local { ty: e.elem, vars: Vec::new(), mutable: it.mutable, mem: Some(addr), element: true, func: None, open }
                    }
                };
                names.insert(it.name.clone(), local);
            }
            names
        })
    }

    // With --debug: stop unless both slices of a `for` have the same length.
    fn check_lengths(&mut self, first: Value, len: Value, pos: Pos) {
        let Some(c) = &self.host.checks else { return };
        let failed = c.lengths_failed;
        let outer = self.at_line(pos);
        let ok = self.b.ins().icmp(IntCC::Equal, first, len);
        let (fail, go_on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(fail);
        self.b.ins().brif(ok, go_on, &[], fail, &[]);
        self.b.switch_to_block(fail);
        self.call_host(failed, &[first, len]);
        self.b.ins().trap(ir::TrapCode::unwrap_user(1)); // it does not return
        self.b.switch_to_block(go_on);
        self.b.set_srcloc(outer);
    }

    fn assignable(&self, place: &Place, at: Pos, pos: Pos) -> R<()> {
        match place {
            Place::Vars { mutable: false, name, .. } | Place::Lane { mutable: false, name, .. } => {
                err(pos, format!("cannot assign to `{name}`: declare it with `let mut`"))
            }
            Place::Val(_) => err(at, "cannot assign to a temporary value"),
            Place::Mem { ro: Some(name), .. } => err(pos, format!("cannot assign to `{name}`: declare it with `{}`", self.how_mutable(name))),
            _ => Ok(()),
        }
    }

    // how to declare the immutable `name` to make it assignable
    fn how_mutable(&self, name: &str) -> &'static str {
        match self.lookup(name) {
            None => "static mut",
            Some(l) if l.element => "for mut",
            Some(_) => "let mut",
        }
    }

    // ---- places (things that can be read and assigned)

    fn is_place(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(_) | ExprKind::Index(..) => true,
            ExprKind::Field(b, _) => Self::is_place(b),
            _ => false,
        }
    }

    fn place(&mut self, e: &Expr) -> R<Option<Place>> {
        Ok(Some(match &e.kind {
            ExprKind::Var(name) => match self.lookup(name) {
                Some(l) if l.func.is_some() && l.vars.is_empty() && l.mem.is_none() => {
                    return err(e.pos, format!("`{name}` is a koto function here, not a value: it can be called, or given to an `fn` that is not `extern`"));
                }
                Some(Local { ty: Ty::Format, .. }) => {
                    return err(e.pos, format!("`{name}` is a `Format`: it can only stand where a format string does, for a `{{}}`, or as the argument for another `Format`"));
                }
                // a local kept in memory (its address is taken somewhere)
                Some(Local { ty, mem: Some(addr), mutable, .. }) => {
                    Place::Mem { ty: ty.clone(), addr: *addr, off: 0, ro: (!*mutable).then(|| name.clone()) }
                }
                Some(l) => Place::Vars { ty: l.ty.clone(), vars: l.vars.clone(), mutable: l.mutable, name: name.clone() },
                None => {
                    let (types, fns, statics) = (self.types, self.fns, self.statics);
                    if let Some(s) = statics.get(name) {
                        let gv = self.module.declare_data_in_func(s.id, self.b.func);
                        let addr = self.b.ins().symbol_value(types::I64, gv);
                        return Ok(Some(Place::Mem { ty: s.ty.clone(), addr, off: 0, ro: (!s.mutable).then(|| name.clone()) }));
                    }
                    if let Some((ty, value)) = types.consts.get(name) {
                        let v = self.const_value(ty, *value);
                        return Ok(Some(Place::Val(V::one(ty.clone(), v))));
                    }
                    if let Some(f) = fns.get(name) {
                        // a function used as a value: its address
                        if f.cabi.is_none() {
                            return err(e.pos, format!("`{name}` uses koto's own calling convention; only an `extern fn` can be used as a function pointer (an `fn` that is not `extern` can take any function as an argument)"));
                        }
                        let fr = self.func_ref(f.id);
                        let a = self.b.ins().func_addr(types::I64, fr);
                        return Ok(Some(Place::Val(V::one(Ty::FnPtr(f.params.clone(), Box::new(f.ret.clone())), a))));
                    }
                    return err(e.pos, format!("unknown variable `{name}`"));
                }
            },
            ExprKind::Field(base, fname) => {
                let Some(bp) = self.base_place(base)? else { return Ok(None) };
                self.field_place(bp, fname, e.pos)?
            }
            ExprKind::Index(base, idx) => {
                let bp = if Self::is_place(base) {
                    match self.base_place(base)? {
                        Some(p) => p,
                        None => return Ok(None),
                    }
                } else {
                    let v = self.expr(base, None)?;
                    if self.term {
                        return Ok(None);
                    }
                    Place::Val(v)
                };
                if let Ty::Vec(_, n) = bp.ty() {
                    let n = *n as i64;
                    let k = match idx.kind {
                        ExprKind::Int(k, ..) if (0..n).contains(&k) => k,
                        _ => return err(idx.pos, format!("vector lane index must be a constant 0..{}", n - 1)),
                    };
                    return Ok(Some(self.lane_place(bp, k as u32)));
                }
                if let Ty::Array(elem, n) = bp.ty().clone() {
                    return self.array_index(bp, *elem, n, idx);
                }
                let p = self.read(&bp);
                let (Ty::Ptr(elem) | Ty::Slice(elem) | Ty::List(elem)) = &p.ty else {
                    return err(base.pos, format!("only pointers, arrays and slices can be indexed, found `{}`", self.show(&p.ty)));
                };
                let elem = (**elem).clone();
                self.sized(&elem, base.pos)?;
                let i = self.expr(idx, Some(&Ty::I64))?;
                if self.term {
                    return Ok(None);
                }
                if !i.ty.is_int() {
                    return err(idx.pos, format!("index must be an integer, found `{}`", self.show(&i.ty)));
                }
                let iv = self.widen(&i.ty, i.vals[0]);
                let (size, _) = self.types.size_align(&elem);
                if let Ty::Slice(_) | Ty::List(_) = p.ty {
                    self.check_index(iv, p.vals[1], i.ty.is_unsigned(), idx.pos);
                }
                let byte = self.b.ins().imul_imm_s(iv, size as i64);
                let addr = self.b.ins().iadd(p.vals[0], byte);
                if let Ty::Ptr(_) = p.ty {
                    self.check_pointer(p.vals[0], iv, addr, size, idx.pos);
                }
                Place::Mem { ty: elem, addr, off: 0, ro: None }
            }
            _ => return Ok(None),
        }))
    }

    // The place that a field or an element is taken of. If it holds a pointer or slice to follow, that
    // is read, even in `&base.x` and `&base[i]`.
    fn base_place(&mut self, base: &Expr) -> R<Option<Place>> {
        let outer = self.address_only;
        if outer && matches!(self.type_of(base), Some(Ty::Ptr(_) | Ty::Slice(_) | Ty::List(_))) {
            self.address_only = false;
        }
        let p = self.place(base);
        self.address_only = outer;
        p
    }

    // With --debug: stop the program here unless 0 <= i < n (`&a[n]` is allowed as well,
    // the address just after the last element).
    fn check_index(&mut self, i: Value, n: Value, unsigned: bool, pos: Pos) {
        let Some(c) = &self.host.checks else { return };
        let failed = c.index_failed;
        let outer = self.at_line(pos);
        let within = if self.address_only { IntCC::UnsignedLessThanOrEqual } else { IntCC::UnsignedLessThan };
        let ok = self.b.ins().icmp(within, i, n);
        let (fail, go_on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(fail);
        self.b.ins().brif(ok, go_on, &[], fail, &[]);
        self.b.switch_to_block(fail);
        let unsigned = self.b.ins().iconst(types::I64, unsigned as i64);
        self.call_host(failed, &[i, n, unsigned]);
        self.b.ins().trap(ir::TrapCode::unwrap_user(1)); // it does not return
        self.b.switch_to_block(go_on);
        self.b.set_srcloc(outer);
    }

    // (for errors: such a thing knows how many elements it has, a pointer to it does not)
    fn has_length(t: &Ty) -> bool {
        matches!(t, Ty::Array(..) | Ty::Slice(_) | Ty::List(_))
    }

    // An argument. Only here can it be a slice of an array that has no name: that is put into
    // memory which is there until this function returns.
    fn arg(&mut self, e: &Expr, want: Option<&Ty>) -> R<V> {
        self.as_arg = matches!(&e.kind, ExprKind::SliceOf(base, ..) if !Self::is_place(base));
        self.expr(e, want)
    }

    // The elements that `base` has or points to; None if the code there does not go on.
    // `other` is the error for a value without elements. `unnamed`: an array that is a value is put
    // into memory; its elements are of the type `want`, if that is known.
    fn elements(&mut self, base: &Expr, unnamed: bool, want: Option<&Ty>, other: &str) -> R<Option<Elements>> {
        let bp = if Self::is_place(base) {
            match self.base_place(base)? {
                Some(p) => p,
                None => return Ok(None),
            }
        } else {
            let of = |t: Ty, n: u32| Ty::Array(Box::new(t), n);
            let want = match &base.kind {
                ExprKind::ArrayLit(xs) if unnamed => want.cloned().map(|t| of(t, xs.len() as u32)),
                ExprKind::ArrayRepeat(_, n) if unnamed => want.cloned().zip(self.types.array_len(n, self.type_args).ok()).map(|(t, n)| of(t, n)),
                _ => None,
            };
            let v = self.expr(base, want.as_ref())?;
            if self.term {
                return Ok(None);
            }
            Place::Val(v)
        };
        Ok(Some(match bp.ty().clone() {
            Ty::Array(elem, n) => {
                if let (true, Place::Val(v)) = (unnamed, &bp) {
                    let addr = self.put_in_slot(v.clone());
                    return Ok(Some(Elements { elem: *elem, addr, off: 0, n: Some(n as i64), len: None, ro: None, unnamed: true }));
                }
                let Place::Mem { addr, off, ro, .. } = bp else {
                    return err(base.pos, "cannot take a slice of a temporary array, except as an argument (store it in a variable first)");
                };
                Elements { elem: *elem, addr, off, n: Some(n as i64), len: None, ro, unnamed: false }
            }
            Ty::Slice(elem) | Ty::List(elem) => {
                let s = self.read(&bp);
                Elements { elem: *elem, addr: s.vals[0], off: 0, n: None, len: Some(s.vals[1]), ro: None, unnamed: false }
            }
            Ty::Ptr(elem) => {
                self.sized(&elem, base.pos)?;
                Elements { elem: *elem, addr: self.read(&bp).vals[0], off: 0, n: None, len: None, ro: None, unnamed: false }
            }
            t => return err(base.pos, format!("{other}, found `{}`", self.show(&t))),
        }))
    }

    // `x[from..to]`: a slice of an array in memory, of another slice, or of what a pointer
    // points to (which has no end of its own, so `to` must be given).
    fn slice_of(&mut self, base: &Expr, from: Option<&Expr>, to: Option<&Expr>, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let as_arg = std::mem::take(&mut self.as_arg);
        let want = if let Some(Ty::Slice(t)) = exp { Some(&**t) } else { None };
        let Some(e) = self.elements(base, as_arg, want, "only arrays, slices and pointers have slices")? else { return Ok(V::never()) };
        let Elements { elem, addr, off, n, len, .. } = e;
        if n.is_none() && len.is_none() && to.is_none() {
            if Self::has_length(&elem) {
                return err(pos, format!("this is a pointer to a `{}`: take the slice of what it points to (`p[0][a..]`)", self.show(&elem)));
            }
            return err(pos, "a pointer does not know how many elements there are: write where the slice ends (`p[0..n]`)");
        }
        let ptr = if off == 0 { addr } else { self.b.ins().iadd_imm_s(addr, off as i64) };
        // both ends, as a value and, if known at compile time, as a number
        let mut ends = [None; 2];
        for (end, e) in ends.iter_mut().zip([from, to]) {
            let Some(e) = e else { continue };
            let v = val!(self, e, Some(&Ty::I64));
            if !v.ty.is_int() {
                return err(e.pos, format!("the ends of a slice must be integers, found `{}`", self.show(&v.ty)));
            }
            let known = const_index(e, &self.types.consts).filter(|_| self.no_hidden_const(e).is_ok());
            *end = Some((self.widen(&v.ty, v.vals[0]), known));
        }
        let [a, b] = ends;
        let ka = a.map_or(Some(0), |x| x.1);
        let kb = b.map_or(n, |x| x.1);
        let known = ka.zip(kb);
        if let Some((ka, kb)) = known {
            if ka < 0 || ka > kb || n.is_some_and(|n| kb > n) {
                let of = n.map_or(String::new(), |n| format!(" for `[{}; {n}]`", self.show(&elem)));
                return err(pos, format!("range {ka}..{kb} is out of bounds{of}"));
            }
        }
        let (size, _) = self.types.size_align(&elem);
        if self.host.checks.is_some() && (a.is_some() || b.is_some()) && !(known.is_some() && n.is_some()) {
            let a = a.map_or_else(|| self.b.ins().iconst(types::I64, 0), |x| x.0);
            let len = len.or_else(|| n.map(|n| self.b.ins().iconst(types::I64, n)));
            self.check_range(ptr, a, b.map(|x| x.0), len, size, pos);
        }
        let end = match (b, len) {
            (Some((v, _)), _) | (None, Some(v)) => v,
            (None, None) => self.b.ins().iconst(types::I64, n.unwrap()),
        };
        let vals = match a {
            Some((a, k)) if k != Some(0) => {
                let byte = self.b.ins().imul_imm_s(a, size as i64);
                vec![self.b.ins().iadd(ptr, byte), self.b.ins().isub(end, a)]
            }
            _ => vec![ptr, end],
        };
        Ok(V { ty: Ty::Slice(Box::new(elem)), vals })
    }

    // With --debug: stop unless 0 <= from <= to <= len, or for a pointer (no `len`), unless
    // the range is inside the block that it points into.
    fn check_range(&mut self, ptr: Value, from: Value, to: Option<Value>, len: Option<Value>, size: u32, pos: Pos) {
        let Some(c) = &self.host.checks else { return };
        let (failed, check) = (c.range_failed, c.check_range);
        let outer = self.at_line(pos);
        if let Some(len) = len {
            let to = to.unwrap_or(len);
            let ok1 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, from, to);
            let ok2 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, to, len);
            let ok = self.b.ins().band(ok1, ok2);
            let (fail, go_on) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(fail);
            self.b.ins().brif(ok, go_on, &[], fail, &[]);
            self.b.switch_to_block(fail);
            self.call_host(failed, &[from, to, len]);
            self.b.ins().trap(ir::TrapCode::unwrap_user(1)); // it does not return
            self.b.switch_to_block(go_on);
        } else {
            let size = self.b.ins().iconst(types::I64, size as i64);
            self.call_host(check, &[ptr, from, to.unwrap(), size]);
        }
        self.b.set_srcloc(outer);
    }

    // With --debug: `p[i]`, at `addr`. If p points into the range of addresses that `alloc`
    // uses, the table there gives the block it is in (rt/bounds.rs), and the element must be
    // inside it. The runtime has the last word on one that is not.
    fn check_pointer(&mut self, p: Value, i: Value, addr: Value, size: u32, pos: Pos) {
        let Some(c) = &self.host.checks else { return };
        let (check, heap) = (c.check_pointer, c.heap);
        let outer = self.at_line(pos);
        let [look_up, fail, go_on] = [(); 3].map(|_| self.b.create_block());
        self.b.set_cold_block(fail);
        // set once, before `main`
        let fixed = mem().with_readonly(true).with_can_move(true);
        let gv = self.module.declare_data_in_func(heap, self.b.func);
        let heap = self.b.ins().symbol_value(types::I64, gv);
        let base = self.b.ins().load(types::I64, fixed, heap, 0);
        let at = self.b.ins().isub(p, base);
        let size_of_heap = self.b.ins().iconst(types::I64, rt_sizes::HEAP_SIZE as i64);
        let ours = self.b.ins().icmp(IntCC::UnsignedLessThan, at, size_of_heap);
        self.b.ins().brif(ours, look_up, &[], go_on, &[]);

        self.b.switch_to_block(look_up);
        let table = self.b.ins().load(types::I64, fixed, heap, 8);
        let k = self.b.ins().ushr_imm_u(at, rt_sizes::GRANULE_BITS as i64);
        let k = self.b.ins().ishl_imm_u(k, 4); // 16 bytes each: start, end
        let granule = self.b.ins().iadd(table, k);
        let start = self.b.ins().load(types::I64, mem(), granule, 0);
        let end = self.b.ins().load(types::I64, mem(), granule, 8);
        let after = if self.address_only { addr } else { self.b.ins().iadd_imm_s(addr, size as i64) };
        let ok1 = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, addr, start);
        let ok2 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, after, end);
        let ok = self.b.ins().band(ok1, ok2);
        self.b.ins().brif(ok, go_on, &[], fail, &[]);

        self.b.switch_to_block(fail);
        let size = self.b.ins().iconst(types::I64, size as i64);
        let address_only = self.b.ins().iconst(types::I64, self.address_only as i64);
        self.call_host(check, &[p, i, size, address_only]);
        self.b.ins().jump(go_on, &[]);
        self.b.switch_to_block(go_on);
        self.b.set_srcloc(outer);
    }

    // what the pointer `p` points to
    fn follow(&mut self, p: Place, pos: Pos) -> Place {
        let Ty::Ptr(t) = p.ty().clone() else { unreachable!("a pointer") };
        let p = self.read(&p).vals[0];
        if self.host.checks.is_some() {
            let zero = self.b.ins().iconst(types::I64, 0);
            let (size, _) = self.types.size_align(&t);
            self.check_pointer(p, zero, p, size, pos);
        }
        Place::Mem { ty: *t, addr: p, off: 0, ro: None }
    }

    // `base.name`: a struct field or a vector lane; through a pointer, `p.x` means `p[0].x`
    fn field_place(&mut self, bp: Place, fname: &str, pos: Pos) -> R<Place> {
        let bp = match bp.ty() {
            Ty::Ptr(t) if matches!(**t, Ty::Struct(_) | Ty::Vec(..) | Ty::Slice(_) | Ty::List(_)) => self.follow(bp, pos),
            _ => bp,
        };
        if let Ty::Vec(_, n) = bp.ty() {
            let Some(k) = ["x", "y", "z", "w"].iter().position(|l| *l == fname).filter(|&k| k < *n as usize) else {
                return err(pos, format!("vector `{}` has no lane `{fname}` (lanes: x y z w or [k])", self.show(bp.ty())));
            };
            return Ok(self.lane_place(bp, k as u32));
        }
        if let Ty::List(_) = bp.ty() {
            return self.list_field(bp, fname, pos);
        }
        if let Ty::Slice(elem) = bp.ty() {
            // read-only: a different slice is made with `s[a..b]`
            let (k, ty) = match fname {
                "ptr" => (0, Ty::Ptr(elem.clone())),
                "len" => (1, Ty::I64),
                _ => return err(pos, format!("a slice has `.ptr` and `.len`, no `{fname}`")),
            };
            return Ok(Place::Val(V::one(ty, self.read(&bp).vals[k])));
        }
        let (fty, foff, lstart) = self.field_of(bp.ty(), fname, pos)?;
        let n = self.types.nleaves(&fty);
        Ok(match bp {
            Place::Vars { vars, mutable, name, .. } => Place::Vars { ty: fty, vars: vars[lstart..lstart + n].to_vec(), mutable, name },
            Place::Mem { addr, off, ro, .. } => Place::Mem { ty: fty, addr, off: off + foff, ro },
            Place::Val(v) => Place::Val(V { ty: fty, vals: v.vals[lstart..lstart + n].to_vec() }),
            Place::Lane { .. } | Place::Popped(_) => unreachable!("lanes are scalars"),
        })
    }

    // `a[i]` on an array value. A constant index selects registers or a fixed offset;
    // a variable index needs the array in memory (address + i * element size; checked only
    // with --debug, like pointer indexing).
    // Array lengths and constant indices are found by name, without looking at the locals:
    // a local with the name of a constant must not silently mean the constant.
    fn no_hidden_const(&self, e: &Expr) -> R<()> {
        let mut hidden = None;
        walk_expr(e, &mut |x| match &x.kind {
            ExprKind::Var(n) if self.types.consts.contains_key(n) && self.lookup(n).is_some() => hidden = Some((x.pos, n.clone())),
            _ => {}
        });
        match hidden {
            Some((pos, n)) => err(pos, format!("the variable `{n}` hides the constant `{n}` here: rename it")),
            None => Ok(()),
        }
    }

    fn array_index(&mut self, bp: Place, elem: Ty, n: u32, idx: &Expr) -> R<Option<Place>> {
        let (es, _) = self.types.size_align(&elem);
        let nl = self.types.nleaves(&elem);
        if let Some(k) = const_index(idx, &self.types.consts) {
            self.no_hidden_const(idx)?;
            if k < 0 || k >= n as i64 {
                return err(idx.pos, format!("index {k} is out of bounds for `[{}; {n}]`", self.show(&elem)));
            }
            let (k, r) = (k as usize, k as usize * nl..(k as usize + 1) * nl);
            return Ok(Some(match bp {
                Place::Vars { vars, mutable, name, .. } => Place::Vars { ty: elem, vars: vars[r].to_vec(), mutable, name },
                Place::Mem { addr, off, ro, .. } => Place::Mem { ty: elem, addr, off: off + k as u32 * es, ro },
                Place::Val(v) => Place::Val(V { ty: elem, vals: v.vals[r].to_vec() }),
                Place::Lane { .. } | Place::Popped(_) => unreachable!("lanes are scalars"),
            }));
        }
        let Place::Mem { addr, off, ro, .. } = bp else {
            return err(idx.pos, "a temporary array can only be indexed by a constant (store it in a variable first)");
        };
        let i = self.expr(idx, Some(&Ty::I64))?;
        if self.term {
            return Ok(None);
        }
        if !i.ty.is_int() {
            return err(idx.pos, format!("index must be an integer, found `{}`", self.show(&i.ty)));
        }
        let iv = self.widen(&i.ty, i.vals[0]);
        if self.host.checks.is_some() {
            let n = self.b.ins().iconst(types::I64, n as i64);
            self.check_index(iv, n, i.ty.is_unsigned(), idx.pos);
        }
        let byte = self.b.ins().imul_imm_s(iv, es as i64);
        let addr = self.b.ins().iadd(addr, byte);
        Ok(Some(Place::Mem { ty: elem, addr, off, ro }))
    }

    fn lane_place(&mut self, bp: Place, k: u32) -> Place {
        let lty = bp.ty().lane_ty().unwrap();
        match bp {
            Place::Vars { vars, mutable, name, .. } => Place::Lane { ty: lty, var: vars[(k / 4) as usize], lane: (k % 4) as u8, mutable, name },
            Place::Mem { addr, off, ro, .. } => Place::Mem { ty: lty, addr, off: off + 4 * k, ro },
            Place::Val(v) => Place::Val(V::one(lty, self.b.ins().extractlane(v.vals[(k / 4) as usize], (k % 4) as u8))),
            Place::Lane { .. } | Place::Popped(_) => unreachable!("lanes are scalars"),
        }
    }

    fn field_of(&self, ty: &Ty, fname: &str, pos: Pos) -> R<(Ty, u32, usize)> {
        if let Ty::Enum(..) = ty {
            return err(pos, format!("`{}` is an enum: get at its values with `match`", self.show(ty)));
        }
        let Ty::Struct(si) = ty else {
            return err(pos, format!("`{}` has no field `{fname}` (not a struct)", self.show(ty)));
        };
        let s = self.types.struct_info(*si);
        match s.fields.iter().find(|f| f.name == fname) {
            Some(f) => Ok((f.ty.clone(), f.offset, f.leaf_start)),
            None if s.opaque => err(pos, format!("the fields of `{}` are not known (`struct {0};`)", s.name)),
            None => err(pos, format!("struct `{}` has no field `{fname}`", s.name)),
        }
    }

    fn read(&mut self, p: &Place) -> V {
        match p {
            Place::Vars { ty, vars, .. } => V { ty: ty.clone(), vals: vars.iter().map(|v| self.b.use_var(*v)).collect() },
            Place::Mem { ty, addr, off, .. } => {
                let vals = self.types.leaf_list(ty).into_iter().map(|(o, t)| self.b.ins().load(t, mem(), *addr, (off + o) as i32)).collect();
                V { ty: ty.clone(), vals }
            }
            Place::Lane { ty, var, lane, .. } => {
                let v = self.b.use_var(*var);
                V::one(ty.clone(), self.b.ins().extractlane(v, *lane))
            }
            Place::Val(v) => v.clone(),
            Place::Popped(p) => self.take_popped(p),
        }
    }

    fn write(&mut self, p: &Place, v: &V) {
        match p {
            Place::Vars { vars, .. } => {
                for (var, val) in vars.iter().zip(&v.vals) {
                    self.b.def_var(*var, *val);
                }
            }
            Place::Mem { ty, addr, off, .. } => {
                for ((o, _), val) in self.types.leaf_list(ty).into_iter().zip(&v.vals) {
                    self.b.ins().store(mem(), *val, *addr, (off + o) as i32);
                }
            }
            Place::Lane { var, lane, .. } => {
                let cur = self.b.use_var(*var);
                let nv = self.b.ins().insertlane(cur, v.vals[0], *lane);
                self.b.def_var(*var, nv);
            }
            Place::Val(_) | Place::Popped(_) => unreachable!("checked before write"),
        }
    }

    // ---- expressions

    // `exp` is the type the context wants, if known: it types literals, and any `*T` becomes
    // `*void` where that is wanted (the one implicit conversion; the address is unchanged)
    fn expr(&mut self, e: &Expr, exp: Option<&Ty>) -> R<V> {
        let outer = self.at_line(e.pos);
        let address_only = std::mem::replace(&mut self.address_only, false);
        let mut v = self.expr_as_written(e, exp)?;
        self.address_only = address_only;
        self.b.set_srcloc(outer); // e.g. a call after the last of its arguments, on a later line
        if let (Some(want @ Ty::Ptr(w)), Ty::Ptr(_)) = (exp, &v.ty) {
            if **w == Ty::Void {
                v.ty = want.clone();
            }
        }
        if let Some(want) = exp.filter(|t| **t != v.ty) {
            v = self.needed(e, v, want);
        }
        #[cfg(test)]
        trace::line(&format!("{}:{}:{} {}", e.pos.file, e.pos.line, e.pos.col, self.show(&v.ty)));
        Ok(v)
    }

    fn const_value(&mut self, ty: &Ty, value: Const) -> Value {
        let it = Types::scalar_ir(ty).unwrap();
        match value {
            // iconst wants the bits zero-extended
            Const::Int(x) if it.bits() < 64 => self.b.ins().iconst(it, x & ((1i64 << it.bits()) - 1)),
            Const::Int(x) => self.b.ins().iconst(it, x),
            Const::Float(x) if *ty == Ty::F32 => self.b.ins().f32const(x as f32),
            Const::Float(x) => self.b.ins().f64const(x),
            Const::Bool(b) => self.b.ins().iconst(it, b as i64),
        }
    }

    // does this name mean a `const` without a type here?
    fn is_untyped(&self, name: &str) -> bool {
        self.types.untyped.contains_key(name) && self.lookup(name).is_none()
    }

    fn expr_as_written(&mut self, e: &Expr, exp: Option<&Ty>) -> R<V> {
        if let ExprKind::Var(n) = &e.kind {
            if self.is_untyped(n) {
                // like a literal: in all lanes where a vector is wanted
                let lane = exp.and_then(|t| t.lane_ty());
                let (ty, c) = self.types.const_expr(e, lane.as_ref().or(exp), &[])?;
                let v = self.const_value(&ty, c);
                return Ok(match exp {
                    Some(vt) if lane == Some(ty.clone()) => self.splat(vt.clone(), v),
                    _ => V::one(ty, v),
                });
            }
        }
        if Self::is_place(e) {
            let p = self.place(e)?;
            if self.term {
                return Ok(V::never());
            }
            return Ok(self.read(&p.unwrap()));
        }
        match &e.kind {
            ExprKind::Int(v, suf, digits) => self.int_lit(*v, suf.as_deref(), *digits, exp, e.pos),
            ExprKind::Float(v, suf) => {
                if let (None, Some(vt @ Ty::Vec(Lane::F32, _))) = (suf, exp) {
                    let x = self.b.ins().f32const(*v as f32);
                    return Ok(self.splat(vt.clone(), x));
                }
                let ty = match suf.as_deref() {
                    Some("f32") => Ty::F32,
                    Some("f64") => Ty::F64,
                    _ => match exp {
                        Some(t) if t.is_float() => t.clone(),
                        _ => Ty::F64,
                    },
                };
                let val = if ty == Ty::F32 { self.b.ins().f32const(*v as f32) } else { self.b.ins().f64const(*v) };
                Ok(V::one(ty, val))
            }
            ExprKind::Str(bytes) => {
                // its value is the address, a *u8
                let gv = self.text_data(bytes);
                let p = self.b.ins().symbol_value(types::I64, gv);
                // where a `[u8]` is wanted: that address and the length
                if let Some(t @ Ty::Slice(e)) = exp {
                    if **e == Ty::U8 {
                        let n = self.b.ins().iconst(types::I64, bytes.len() as i64);
                        return Ok(V { ty: t.clone(), vals: vec![p, n] });
                    }
                }
                Ok(V::one(Ty::Ptr(Box::new(Ty::U8)), p))
            }
            ExprKind::Bool(bv) => Ok(V::one(Ty::Bool, self.b.ins().iconst(types::I8, *bv as i64))),
            ExprKind::Null => match exp {
                Some(t @ (Ty::Ptr(_) | Ty::FnPtr(..))) => Ok(V::one(t.clone(), self.b.ins().iconst(types::I64, 0))),
                Some(t) => err(e.pos, format!("`null` is a pointer, but `{}` is needed here", self.show(t))),
                None => err(e.pos, "the pointer type of `null` is not known here (write `null as *T`, or give the variable a type)"),
            },
            ExprKind::Var(_) | ExprKind::Index(..) => unreachable!(),
            ExprKind::SliceOf(base, from, to) => self.slice_of(base, from.as_deref(), to.as_deref(), exp, e.pos),
            ExprKind::Field(base, fname) => {
                // field of a non-place value, e.g. `make_vec().x` or `(lp as *CREATESTRUCT).x`
                let v = val!(self, base, None);
                let p = self.field_place(Place::Val(v), fname, e.pos)?;
                Ok(self.read(&p))
            }
            ExprKind::AddrOf(inner) => {
                if let ExprKind::SliceOf(..) = inner.kind {
                    return err(e.pos, "a slice is written without `&`: `x[..]`");
                }
                if !Self::is_place(inner) {
                    return err(e.pos, "`&` needs a variable, a field or an element");
                }
                self.address_only = true;
                let p = self.place(inner)?;
                self.address_only = false;
                if self.term {
                    return Ok(V::never());
                }
                match p.unwrap() {
                    Place::Mem { ty, addr, off, .. } => {
                        let a = if off == 0 { addr } else { self.b.ins().iadd_imm_s(addr, off as i64) };
                        Ok(V::one(Ty::Ptr(Box::new(ty)), a))
                    }
                    Place::Vars { name, .. } | Place::Lane { name, .. } => {
                        err(e.pos, format!("cannot take the address of `{name}` (a `for` loop variable lives in a register)"))
                    }
                    Place::Val(_) | Place::Popped(_) => err(e.pos, "cannot take the address of a temporary value (a constant or a call result)"),
                }
            }
            ExprKind::ArrayLit(elems) => {
                let want = match exp {
                    Some(Ty::Array(t, n)) => {
                        if *n as usize != elems.len() {
                            return err(e.pos, format!("expected {n} elements, found {}", elems.len()));
                        }
                        Some((**t).clone())
                    }
                    _ => None,
                };
                // no type from outside: the first element that has one of its own gives it
                let mut et = want.or_else(|| elems[1..].iter().find(|x| !self.flexible(x)).and_then(|x| self.type_from(&elems[0], x)));
                let mut vals = Vec::new();
                for x in elems {
                    let v = match &et {
                        Some(t) => self.expr_like(x, t, &elems[0])?,
                        None => self.expr(x, None)?,
                    };
                    if self.term {
                        return Ok(V::never());
                    }
                    match &et {
                        Some(t) => self.expect_ty(x.pos, t, &v.ty, "array element")?,
                        None => et = Some(v.ty.clone()),
                    }
                    vals.extend(v.vals);
                }
                Ok(V { ty: Ty::Array(Box::new(et.unwrap()), elems.len() as u32), vals })
            }
            ExprKind::ArrayRepeat(x, n) => {
                let want = match exp {
                    Some(Ty::Array(t, _)) => Some((**t).clone()),
                    _ => None,
                };
                let v = val!(self, x, want.as_ref());
                if let Some(t) = &want {
                    self.expect_ty(x.pos, t, &v.ty, "array element")?;
                }
                self.no_hidden_const(n)?;
                let n = self.types.array_len(n, self.type_args)?;
                let vals = (0..n).flat_map(|_| v.vals.iter().copied()).collect();
                Ok(V { ty: Ty::Array(Box::new(v.ty), n), vals })
            }
            ExprKind::Unary(op, inner) => {
                // `-128` is one literal (so it fits in i8), not the negation of 128
                if let (UnOp::Neg, ExprKind::Int(v, suf, Digits::Decimal)) = (op, &inner.kind) {
                    return self.int_lit(v.wrapping_neg(), suf.as_deref(), Digits::Decimal, exp, e.pos);
                }
                let v = val!(self, inner, exp);
                if let Ty::Vec(l, _) = v.ty {
                    let vals = v.vals.iter().map(|&x| match (op, l) {
                        (UnOp::Neg, Lane::F32) => Ok(self.b.ins().fneg(x)),
                        (UnOp::Neg, Lane::I32) => Ok(self.b.ins().ineg(x)),
                        (UnOp::Not, Lane::I32 | Lane::Mask) => Ok(self.b.ins().bnot(x)),
                        _ => err(e.pos, format!("cannot apply {:?} to `{}`", op, self.types.show(&v.ty))),
                    }).collect::<R<Vec<_>>>()?;
                    return Ok(V { ty: v.ty, vals });
                }
                let x = v.vals.first().copied();
                let r = match (op, &v.ty) {
                    (UnOp::Neg, t) if t.is_int() => self.b.ins().ineg(x.unwrap()),
                    (UnOp::Neg, t) if t.is_float() => self.b.ins().fneg(x.unwrap()),
                    (UnOp::Not, Ty::Bool) => self.b.ins().bxor_imm_s(x.unwrap(), 1),
                    (UnOp::Not, t) if t.is_int() => self.b.ins().bnot(x.unwrap()),
                    _ => return err(e.pos, format!("cannot apply {:?} to `{}`", op, self.show(&v.ty))),
                };
                Ok(V::one(v.ty, r))
            }
            ExprKind::Binary(op, l, r) => self.binary(*op, l, r, exp, e.pos),
            ExprKind::Cast(inner, t) => {
                let to = self.resolve(t)?;
                let v = val!(self, inner, if matches!(inner.kind, ExprKind::Null) { Some(&to) } else { None });
                self.cast(v, to, e.pos)
            }
            ExprKind::StructLit { name, fields, rest } => {
                let types = self.types;
                let mut early = None; // the values, if they had to tell the types
                let si = match types.struct_named(name, exp) {
                    Some(Which::Known(i, _)) if !types.struct_tag(i).opaque => i,
                    Some(Which::Open(g, _)) => {
                        let Some((Ty::Struct(i), values)) = self.infer_struct(g, fields, *rest, e.pos)? else { return Ok(V::never()) };
                        early = Some(values.into_iter());
                        i
                    }
                    _ => return err(e.pos, format!("unknown struct `{name}`")),
                };
                let s = types.struct_info(si);
                let mut got: Vec<Option<V>> = vec![None; s.fields.len()];
                for (k, (fname, fe)) in s.match_fields(fields, *rest, e.pos)?.into_iter().zip(fields) {
                    let v = match &mut early {
                        Some(values) => values.next().unwrap(),
                        None => val!(self, fe, Some(&s.fields[k].ty)),
                    };
                    self.expect_ty(fe.pos, &s.fields[k].ty, &v.ty, &format!("field `{fname}`"))?;
                    got[k] = Some(v);
                }
                let mut vals = Vec::new();
                for (k, g) in got.into_iter().enumerate() {
                    match g {
                        Some(v) => vals.extend(v.vals),
                        None => self.zeros(&s.fields[k].ty, &mut vals), // `..`
                    }
                }
                Ok(V { ty: Ty::Struct(si), vals })
            }
            ExprKind::Variant(x) if x.list.is_some() || x.ty == "Vec" && !self.types.enum_names.contains_key("Vec") => self.new_list(x, e.pos),
            ExprKind::Variant(x) => self.variant_value(x, exp, e.pos),
            ExprKind::Match(on, arms) => self.match_expr(on, arms, exp, e.pos),
            ExprKind::Try(x) => self.try_expr(x, e.pos),
            ExprKind::Block(b) => self.block(b, exp),
            ExprKind::If { cond, then, els } => self.if_expr(cond, then, els.as_deref(), exp, e.pos),
            ExprKind::Chain(x, els) => self.chain(x, els.as_deref(), exp, e.pos),
            ExprKind::Otherwise => {
                let (to, count) = self.chains.last_mut().expect("inside of a chain");
                *count += 1;
                self.b.ins().jump(*to, &[]);
                self.term = true;
                Ok(V::never())
            }
            ExprKind::Call { name, type_args, args } => self.call(name, type_args, args, exp, e.pos),
            ExprKind::CallPtr(callee, args) => {
                if let ExprKind::Field(base, m) = &callee.kind {
                    if self.is_list(base) {
                        return self.list_method(base, m, args, e.pos);
                    }
                }
                // the pointer is evaluated first, then the arguments: `let f = callee; f(args)`
                let f = val!(self, callee, None);
                let name = match &callee.kind {
                    ExprKind::Field(_, m) => m.as_str(),
                    _ => "function pointer",
                };
                let Ty::FnPtr(ps, r) = &f.ty else {
                    return err(e.pos, format!("only function pointers can be called, found `{}`", self.show(&f.ty)));
                };
                let (sig, abi) = self.types.c_sig(&*self.module, ps, r, true, e.pos, &format!("call through `{name}`"))?;
                let Some(argv) = self.args(name, ps, args, e.pos)? else { return Ok(V::never()) };
                let sig = self.b.import_signature(sig);
                Ok(self.c_call(Callee::Indirect(sig, f.vals[0]), &abi, argv, r))
            }
        }
    }

    // what `p[i]` and `p + i` step over must have a size
    fn sized(&self, elem: &Ty, pos: Pos) -> R<()> {
        if *elem == Ty::Void {
            return err(pos, "a `*void` has no elements: convert it first (`p as *T`)");
        }
        if let Ty::Struct(i) = elem {
            if self.types.struct_tag(*i).opaque {
                return err(pos, format!("the size of `{}` is not known (`struct {0};`)", self.show(elem)));
            }
        }
        Ok(())
    }

    // append the leaves of an all-zero value of type `ty` (one zero constant per machine type)
    fn zeros(&mut self, ty: &Ty, vals: &mut Vec<Value>) {
        let mut made: Vec<(ir::Type, Value)> = Vec::new();
        for (_, t) in self.types.leaf_list(ty) {
            let z = match made.iter().find(|(m, _)| *m == t) {
                Some(&(_, z)) => z,
                None => {
                    let z = self.zero(t);
                    made.push((t, z));
                    z
                }
            };
            vals.push(z);
        }
    }

    fn zero(&mut self, t: ir::Type) -> Value {
        match t {
            types::F32 => self.b.ins().f32const(0.0),
            types::F64 => self.b.ins().f64const(0.0),
            t if t.is_int() => self.b.ins().iconst(t, 0),
            t => {
                let c = self.b.func.dfg.constants.insert(ir::ConstantData::from(vec![0u8; 16]));
                self.b.ins().vconst(t, c)
            }
        }
    }

    fn int_lit(&mut self, v: i64, suf: Option<&str>, digits: Digits, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let ty = match suf {
            Some(sf) => self.types.resolve(&TypeAst::Named(sf.to_string(), pos))?,
            None => match exp {
                Some(t) if t.is_int() => t.clone(),
                Some(Ty::Vec(Lane::I32, _)) => Ty::I32, // splat below
                _ => own_type(digits),
            },
        };
        let (bits, signed) = ty.int_bits().unwrap();
        let Some(x) = int_literal(v, bits, signed, digits) else {
            return err(pos, format!("{v} does not fit in {}", self.show(&ty)));
        };
        let it = Types::scalar_ir(&ty).unwrap();
        let c = self.b.ins().iconst(it, x);
        if let (None, Some(vt @ Ty::Vec(Lane::I32, _))) = (suf, exp) {
            return Ok(self.splat(vt.clone(), c));
        }
        Ok(V::one(ty, c))
    }

    fn if_expr(&mut self, cond: &Expr, then: &Block, els: Option<&Expr>, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let c = val!(self, cond, Some(&Ty::Bool));
        self.expect_ty(cond.pos, &Ty::Bool, &c.ty, "if condition")?;
        let then_b = self.b.create_block();
        let else_b = self.b.create_block();
        let merge = self.b.create_block();
        self.b.ins().brif(c.vals[0], then_b, &[], else_b, &[]);

        let from_else = match (exp, &then.tail, els) {
            (None, Some(t), Some(e)) => self.type_from(t, e),
            _ => None,
        };
        let exp = from_else.as_ref().or(exp);
        self.enter(then_b);
        let tv = self.block(then, exp)?;
        self.or_else(tv, then.tail.as_deref(), else_b, merge, els, exp, pos)
    }

    // Conditions with a `let` among them: `x` does the comparing, and the value if all are met.
    fn chain(&mut self, x: &Expr, els: Option<&Expr>, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let else_b = self.b.create_block();
        let merge = self.b.create_block();
        let from_else = match (exp, els) {
            (None, Some(e)) => self.type_from(x, e),
            _ => None,
        };
        let exp = from_else.as_ref().or(exp);
        self.chains.push((else_b, 0));
        let v = self.expr(x, exp)?;
        if self.chains.pop().unwrap().1 == 0 {
            return Ok(v); // the first condition does not go on
        }
        self.or_else(v, Some(x), else_b, merge, els, exp, pos)
    }

    // The rest of an `if`: `tv` is the value of its first block, which comes from `first`.
    fn or_else(&mut self, tv: V, first: Option<&Expr>, else_b: ir::Block, merge: ir::Block, els: Option<&Expr>, exp: Option<&Ty>, pos: Pos) -> R<V> {
        let mut result: Option<Ty> = None;
        let then_term = self.term;
        if !then_term {
            for (_, t) in self.types.leaf_list(&tv.ty) {
                self.b.append_block_param(merge, t);
            }
            let args: Vec<BlockArg> = tv.vals.iter().map(|&v| BlockArg::Value(v)).collect();
            self.b.ins().jump(merge, &args);
            result = Some(tv.ty);
        }

        self.enter(else_b);
        let ev = match els {
            Some(e) => self.expr(e, result.as_ref().or(exp))?,
            None => V::unit(),
        };
        let ev = match (&result, first) {
            (Some(t), Some(first)) if *t != ev.ty => self.like(first, t, ev, pos),
            _ => ev,
        };
        let else_term = self.term;
        if !else_term {
            match &result {
                Some(t) => {
                    if *t != ev.ty {
                        let msg = if els.is_none() {
                            format!("`if` without `else` must have type `()`, found `{}`", self.show(t))
                        } else {
                            format!("`if` branches differ: `{}` vs `{}`", self.show(t), self.show(&ev.ty))
                        };
                        return err(pos, msg);
                    }
                }
                None => {
                    for (_, t) in self.types.leaf_list(&ev.ty) {
                        self.b.append_block_param(merge, t);
                    }
                    result = Some(ev.ty.clone());
                }
            }
            let args: Vec<BlockArg> = ev.vals.iter().map(|&v| BlockArg::Value(v)).collect();
            self.b.ins().jump(merge, &args);
        }
        if then_term && else_term {
            self.term = true;
            return Ok(V::never());
        }
        self.enter(merge);
        Ok(V { ty: result.unwrap(), vals: self.b.block_params(merge).to_vec() })
    }

    fn is_builtin(&self, name: &str) -> bool {
        self.lookup(name).is_none() && !self.statics.contains_key(name) && !self.fns.contains_key(name)
    }

    fn flexible(&self, e: &Expr) -> bool {
        is_flexible(e, &|n| self.is_builtin(n), &|n| self.is_untyped(n), &|n| self.types.generic_names.contains_key(n))
    }

    // The type for `e` when it is flexible and the operand `other`, which must have the same
    // type, is not. Emits no code, so `e` and `other` are still evaluated in written order.
    fn type_from(&self, e: &Expr, other: &Expr) -> Option<Ty> {
        if self.flexible(e) && !self.flexible(other) { self.type_of(other) } else { None }
    }

    // A number and a vector whose lanes have its type can be the two sides of an operator, of `min` and
    // `max`, and the two values of `select`: the number is in all lanes then (`v - x`). It has its own
    // type until there: `v + a * b` is `a * b` as numbers, and then one splat. Nowhere else: `let`, `=`,
    // arguments and what a function gives take a vector only as it is.
    //
    // `v` is the value of `e`, and `other` the type of the other side.
    fn in_all_lanes(&mut self, e: &Expr, v: V, other: &Ty) -> V {
        let Some(lane) = other.number_lane().filter(|_| !self.term) else { return v };
        let v = self.needed(e, v, &lane); // (`let k = 2.0; v * k`: `k` is an f32)
        if v.ty == lane { self.splat(other.clone(), v.vals[0]) } else { v }
    }

    // The type of the lanes, if `exp` is a vector and `e` such a number: that is what its parts are
    // expected to be, as in `v * if c { 1.0 } else { x }`.
    fn lane_of(&self, e: &Expr, exp: Option<&Ty>) -> Option<Ty> {
        let lane = exp?.number_lane()?;
        (!self.flexible(e) && self.type_of(e)? == lane).then_some(lane)
    }

    // the type of an operator where one side has the type `ty`, and `other` is the other side
    fn or_vector(&self, ty: Ty, other: &Expr) -> Option<Ty> {
        if !matches!(ty, Ty::F32 | Ty::I32 | Ty::F64 | Ty::I64) || self.flexible(other) {
            return Some(ty);
        }
        self.type_of(other).filter(|t| t.number_lane().is_some()).or(Some(ty))
    }

    // The type `e` will have when nothing is expected of it, or None if that is only known
    // by compiling it (or it is an error, which is reported when `e` is compiled).
    fn type_of(&self, e: &Expr) -> Option<Ty> {
        self.type_if_any(e).filter(|t| *t != Ty::Never)
    }

    fn type_if_any(&self, e: &Expr) -> Option<Ty> {
        let types = self.types;
        match &e.kind {
            ExprKind::Int(_, suf, _) | ExprKind::Float(_, suf) => {
                suf.as_ref().and_then(|s| types.resolve(&TypeAst::Named(s.clone(), e.pos)).ok())
            }
            ExprKind::Bool(_) => Some(Ty::Bool),
            ExprKind::Str(_) => Some(Ty::Ptr(Box::new(Ty::U8))),
            ExprKind::Null => None,
            ExprKind::Var(n) if self.is_untyped(n) => None,
            ExprKind::Var(n) => {
                if let Some(l) = self.lookup(n) {
                    return Some(l.ty.clone());
                }
                let global = self.statics.get(n).map(|s| &s.ty).or_else(|| types.consts.get(n).map(|c| &c.0));
                global.cloned().or_else(|| {
                    self.fns.get(n).filter(|f| !f.open).map(|f| Ty::FnPtr(f.params.clone(), Box::new(f.ret.clone())))
                })
            }
            ExprKind::Field(b, f) => {
                let t = match self.type_of(b)? {
                    Ty::Ptr(t) => *t,
                    t => t,
                };
                match &t {
                    Ty::Struct(i) => types.struct_info(*i).fields.iter().find(|x| x.name == *f).map(|x| x.ty.clone()),
                    Ty::Slice(e) | Ty::List(e) if f == "ptr" => Some(Ty::Ptr(e.clone())),
                    Ty::Slice(_) | Ty::List(_) => Some(Ty::I64),
                    t => t.lane_ty(),
                }
            }
            ExprKind::Index(b, _) => match self.type_of(b)? {
                Ty::Ptr(t) | Ty::Array(t, _) | Ty::Slice(t) | Ty::List(t) => Some(*t),
                t => t.lane_ty(),
            },
            ExprKind::SliceOf(b, ..) => match self.type_of(b)? {
                Ty::Ptr(t) | Ty::Array(t, _) | Ty::Slice(t) | Ty::List(t) => Some(Ty::Slice(t)),
                _ => None,
            },
            ExprKind::AddrOf(x) => Some(Ty::Ptr(Box::new(self.type_of(x)?))),
            ExprKind::Try(x) => match self.type_of(x)? {
                Ty::Enum(i, _) => types.tag(i).of.as_ref()?.1.first().cloned(),
                _ => None,
            },
            ExprKind::Unary(_, x) => self.type_of(x),
            ExprKind::Binary(op, l, r) => {
                let side = || {
                    if self.flexible(l) {
                        return self.type_of(r);
                    }
                    let ty = self.type_of(l)?;
                    self.or_vector(ty, r)
                };
                match op {
                    BinOp::And | BinOp::Or => Some(Ty::Bool),
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => match side()? {
                        Ty::Vec(_, n) => Some(Ty::Vec(Lane::Mask, n)),
                        _ => Some(Ty::Bool),
                    },
                    _ => side(),
                }
            }
            ExprKind::Cast(_, t) => self.resolve(t).ok(),
            ExprKind::StructLit { name, fields, .. } => match types.struct_named(name, None)? {
                Which::Known(i, _) => Some(Ty::Struct(i)),
                Which::Open(g, _) => types.infer(g, 0, fields, |e| self.type_of(e), e.pos),
            },
            ExprKind::Variant(x) if x.list.is_some() => self.resolve(x.list.as_ref()?).ok(),
            ExprKind::Variant(x) => match types.variant(&x.ty, &x.name, None, e.pos).ok()? {
                Which::Known(i, _) => Some(types.enum_ty(i)),
                Which::Open(g, k) => types.infer(g, k, &x.fields, |e| self.type_of(e), e.pos),
            },
            // an arm without names of its own
            ExprKind::Match(_, arms) => arms
                .iter()
                .filter(|a| {
                    let mut named = false;
                    a.pat.names(&mut |_, _| named = true);
                    !named && !self.flexible(&a.body)
                })
                .find_map(|a| self.type_of(&a.body)),
            ExprKind::ArrayLit(xs) => {
                let t = self.type_of(xs.iter().find(|x| !self.flexible(x))?)?;
                Some(Ty::Array(Box::new(t), xs.len() as u32))
            }
            ExprKind::ArrayRepeat(x, n) => Some(Ty::Array(Box::new(self.type_of(x)?), types.array_len(n, self.type_args).ok()?)),
            // the tail of a block may name the block's own variables
            ExprKind::Block(b) if b.stmts.is_empty() => self.type_of(b.tail.as_ref()?),
            ExprKind::Block(_) => None,
            ExprKind::If { then, els, .. } => {
                let t = then.tail.as_ref().filter(|t| !self.flexible(t));
                match t {
                    Some(t) if then.stmts.is_empty() => self.type_of(t),
                    _ => self.type_of(els.as_ref()?),
                }
            }
            ExprKind::Chain(x, els) => {
                let ty = if self.flexible(x) { None } else { self.type_of(x) };
                ty.or_else(|| self.type_of(els.as_ref()?))
            }
            ExprKind::Otherwise => None,
            ExprKind::CallPtr(f, _) if self.pop_of(e).is_some() => {
                let ExprKind::Field(v, _) = &f.kind else { unreachable!("see pop_of") };
                let elem = match self.type_of(v)? {
                    Ty::Ptr(l) => *l,
                    l => l,
                };
                let Ty::List(t) = elem else { unreachable!("see is_list") };
                types.option_of(*t, "pop", e.pos).ok()
            }
            ExprKind::CallPtr(f, _) => match self.type_of(f)? {
                Ty::FnPtr(_, r) => Some(*r),
                _ => None,
            },
            ExprKind::Call { name, type_args, args } => {
                let (local, name) = local_and_global(name);
                if !self.is_builtin(name) || self.lookup(local).is_some() {
                    let var = self.lookup(local).map(|l| &l.ty).or_else(|| self.statics.get(name).map(|s| &s.ty));
                    return match var {
                        Some(Ty::FnPtr(_, r)) => Some((**r).clone()),
                        _ => match self.fns.get(name)? {
                            f if f.open => self.type_of_call(f, type_args, args),
                            f => Some(f.ret.clone()),
                        },
                    };
                }
                let arg = |k: usize| args.get(k).filter(|a| !self.flexible(a)).and_then(|a| self.type_of(a));
                let named = type_args.first().and_then(|t| self.resolve(t).ok());
                match name {
                    "alloc" => named.map(|t| Ty::Ptr(Box::new(t))),
                    "splat" => named,
                    "clock" => Some(Ty::F64),
                    "args" => Some(Self::args_type()),
                    "format" => Some(if self.gives_room(args) { Ty::Slice(Box::new(Ty::U8)) } else { Ty::I64 }),
                    "any" | "all" | "flush_denormals" => Some(Ty::Bool),
                    "first" => types.option_of(Ty::I64, name, e.pos).ok(),
                    "bits" => Some(Ty::U32),
                    "hsum" => arg(0)?.lane_ty(),
                    "sqrt" | "abs" | "floor" | "shuffle" => arg(0),
                    "min" | "max" | "select" => {
                        let first = if name == "select" { 1 } else { 0 };
                        match arg(first) {
                            Some(t) if args.len() == first + 2 => self.or_vector(t, &args[first + 1]),
                            Some(t) => Some(t),
                            None => arg(first + 1),
                        }
                    }
                    _ => types.resolve(&TypeAst::Named(name.to_string(), e.pos)).ok().filter(|t| matches!(t, Ty::Vec(..))),
                }
            }
        }
    }

    fn is_untyped_literal(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_, None, _) | ExprKind::Float(_, None) | ExprKind::Null => true,
            ExprKind::Unary(UnOp::Neg, x) => Self::is_untyped_literal(x),
            _ => false,
        }
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, exp: Option<&Ty>, pos: Pos) -> R<V> {
        if matches!(op, BinOp::And | BinOp::Or) {
            let lv = val!(self, l, Some(&Ty::Bool));
            self.expect_ty(l.pos, &Ty::Bool, &lv.ty, "operand of && / ||")?;
            let rhs_b = self.b.create_block();
            let merge = self.b.create_block();
            self.b.append_block_param(merge, types::I8);
            let a = [BlockArg::Value(lv.vals[0])];
            if op == BinOp::And {
                self.b.ins().brif(lv.vals[0], rhs_b, &[], merge, &a);
            } else {
                self.b.ins().brif(lv.vals[0], merge, &a, rhs_b, &[]);
            }
            self.enter(rhs_b);
            let rv = self.expr(r, Some(&Ty::Bool))?;
            if !self.term {
                self.expect_ty(r.pos, &Ty::Bool, &rv.ty, "operand of && / ||")?;
                self.b.ins().jump(merge, &[BlockArg::Value(rv.vals[0])]);
            }
            self.enter(merge);
            return Ok(V::one(Ty::Bool, self.b.block_params(merge)[0]));
        }
        // text: `s == "abc"`
        if let (BinOp::Eq | BinOp::Ne, Some((s, text))) = (op, match (&l.kind, &r.kind) {
            (_, ExprKind::Str(t)) => Some((l, t)),
            (ExprKind::Str(t), _) => Some((r, t)),
            _ => None,
        }) {
            match self.type_of(s) {
                Some(Ty::Slice(e)) if *e == Ty::U8 => {
                    let v = val!(self, s, None);
                    let same = self.is_text(&v, text);
                    let r = if op == BinOp::Eq { same } else { self.b.ins().bxor_imm_s(same, 1) };
                    return Ok(V::one(Ty::Bool, r));
                }
                Some(Ty::Ptr(e)) if *e == Ty::U8 => {
                    return err(pos, "this would compare addresses, not text: compare a `[u8]` (`p[0..n] == \"..\"`)");
                }
                _ => {}
            }
        }
        if let (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, Some(s)) = (op, match (&l.kind, &r.kind) {
            (_, ExprKind::Str(_)) => Some(l),
            (ExprKind::Str(_), _) => Some(r),
            _ => None,
        }) {
            match self.type_of(s) {
                Some(t @ Ty::Slice(_)) => {
                    let lv = val!(self, l, Some(&t));
                    let rv = val!(self, r, Some(&t));
                    return self.binop_values(op, lv, rv, pos);
                }
                Some(Ty::Ptr(e)) if *e == Ty::U8 => {
                    return err(pos, "this would compare addresses, not text: compare a `[u8]` (`p[0..n] < \"..\"`)");
                }
                _ => {}
            }
        }
        let arith = !matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        // literal typing: `x * 2.0` gives the literal x's type, whichever side it is on
        let (mut lv, mut rv) = if Self::is_untyped_literal(l) && !Self::is_untyped_literal(r) {
            let rv = val!(self, r, if arith { exp } else { None });
            let lv = val!(self, l, Some(&rv.ty));
            (lv, rv)
        } else {
            let exp = if arith { exp } else { None };
            let lt = self.type_from(l, r).or_else(|| self.lane_of(l, exp));
            let lv = val!(self, l, lt.as_ref().or(exp));
            let rt = self.lane_of(r, Some(&lv.ty));
            let rv = self.expr_like(r, rt.as_ref().unwrap_or(&lv.ty), l)?;
            if self.term {
                return Ok(V::never());
            }
            (lv, rv)
        };
        lv = self.in_all_lanes(l, lv, &rv.ty);
        rv = self.in_all_lanes(r, rv, &lv.ty);
        if !arith && lv.ty == rv.ty && !matches!((&l.kind, &r.kind), (ExprKind::Null, _) | (_, ExprKind::Null)) {
            self.not_by_address(&lv.ty, pos)?;
        }
        // comparing any pointer with a `*void` compares the addresses
        if let (false, Ty::Ptr(_), Ty::Ptr(t)) = (arith, &lv.ty, &rv.ty) {
            if **t == Ty::Void {
                lv.ty = rv.ty.clone();
            }
        }
        if let (BinOp::Eq | BinOp::Ne, Ty::Enum(_, None), true) = (op, &lv.ty, lv.ty == rv.ty) {
            // where one side is a variant as it is written, only that one has to be compared
            let written = |e: &Expr| {
                let ExprKind::Variant(x) = &e.kind else { return None };
                match self.types.variant(&x.ty, &x.name, Some(&lv.ty), e.pos) {
                    Ok(Which::Known(_, k)) => Some(k),
                    _ => None,
                }
            };
            let same = match (written(l), written(r)) {
                (Some(k), None) => self.same_enums(&rv, &lv, Some(k), pos)?,
                (_, k) => self.same_enums(&lv, &rv, k, pos)?,
            };
            let r = if op == BinOp::Eq { same } else { self.b.ins().bxor_imm_s(same, 1) };
            return Ok(V::one(Ty::Bool, r));
        }
        self.binop_values(op, lv, rv, pos)
    }

    // `y == x` where `T` is `*u8`, as in `has(["a", "b"][..], "b")`: whoever calls that means the
    // text. The same for `a == b` of two `[T]`.
    fn not_by_address(&self, compared: &Ty, pos: Pos) -> R<()> {
        fn text(t: &Ty) -> Option<&'static str> {
            match t {
                Ty::Ptr(e) if **e == Ty::U8 => Some("[u8]"),
                Ty::Slice(e) if text(e) == Some("[u8]") => Some("[[u8]]"),
                _ => None,
            }
        }
        let decided = self.type_args.iter().find_map(|(p, t)| Some((p, t.as_ref()?, text(t.as_ref()?)?)));
        let (Some(_), Some((p, t, _))) = (text(compared), decided) else { return Ok(()) };
        let types: Vec<&str> = self.type_args.iter().map(|a| a.1.as_ref().and_then(text).unwrap_or("..")).collect();
        err(pos, format!("this would compare addresses, not text: `{p}` is `{}` here. Write the type in the call that decides it: `{}::<{}>(..)`", self.show(t), self.def.name, types.join(", ")))
    }

    fn binop_values(&mut self, op: BinOp, lv: V, rv: V, pos: Pos) -> R<V> {
        if let (Ty::Ptr(_), BinOp::Add | BinOp::Sub, true) = (&lv.ty, op, rv.ty.is_int()) {
            return err(pos, "a pointer is not a number: the address of an element is `&p[i]` (`&p[-i]` for one before it)");
        }
        if lv.ty != rv.ty {
            return err(pos, format!("operands of {:?} differ: `{}` vs `{}` (use `as` to convert)", op, self.show(&lv.ty), self.show(&rv.ty)));
        }
        if let Ty::Vec(..) = lv.ty {
            return self.vec_binop(op, lv, rv, pos);
        }
        if let (Ty::Slice(_), BinOp::Eq | BinOp::Ne) = (&lv.ty, op) {
            let same = self.same_slices(&lv, &rv, pos)?;
            let r = if op == BinOp::Eq { same } else { self.b.ins().bxor_imm_s(same, 1) };
            return Ok(V::one(Ty::Bool, r));
        }
        if let (Ty::Slice(e), Some(cc)) = (&lv.ty, match op {
            BinOp::Lt => Some(IntCC::SignedLessThan),
            BinOp::Le => Some(IntCC::SignedLessThanOrEqual),
            BinOp::Gt => Some(IntCC::SignedGreaterThan),
            BinOp::Ge => Some(IntCC::SignedGreaterThanOrEqual),
            _ => None,
        }) {
            if **e == Ty::U8 {
                return Ok(V::one(Ty::Bool, self.text_order(cc, &lv, &rv)));
            }
        }
        let ty = lv.ty;
        let (Some(&a), Some(&b)) = (lv.vals.first(), rv.vals.first()) else {
            return err(pos, format!("{:?} is not defined for `{}`", op, self.show(&ty)));
        };
        if matches!(ty, Ty::Enum(_, None)) {
            return err(pos, format!("{:?} is not defined for `{}`, which has values (use `match`)", op, self.show(&ty)));
        }
        if matches!(ty, Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_) | Ty::List(_)) {
            return err(pos, format!("{:?} is not defined for `{}` (write a function)", op, self.show(&ty)));
        }
        let ins = self.b.ins();
        use BinOp::*;
        let int_like = ty.is_int() || ty == Ty::Bool || matches!(ty, Ty::Ptr(_) | Ty::FnPtr(..) | Ty::Enum(..));
        // u8 and pointers compare unsigned; i32/i64 signed
        let unsigned = ty.is_unsigned() || matches!(ty, Ty::Ptr(_) | Ty::FnPtr(..));
        let cmp_int = |op| match (op, unsigned) {
            (Eq, _) => IntCC::Equal,
            (Ne, _) => IntCC::NotEqual,
            (Lt, false) => IntCC::SignedLessThan,
            (Le, false) => IntCC::SignedLessThanOrEqual,
            (Gt, false) => IntCC::SignedGreaterThan,
            (_, false) => IntCC::SignedGreaterThanOrEqual,
            (Lt, true) => IntCC::UnsignedLessThan,
            (Le, true) => IntCC::UnsignedLessThanOrEqual,
            (Gt, true) => IntCC::UnsignedGreaterThan,
            (_, true) => IntCC::UnsignedGreaterThanOrEqual,
        };
        let cmp_f = |op| match op {
            Eq => FloatCC::Equal,
            Ne => FloatCC::NotEqual,
            Lt => FloatCC::LessThan,
            Le => FloatCC::LessThanOrEqual,
            Gt => FloatCC::GreaterThan,
            _ => FloatCC::GreaterThanOrEqual,
        };
        let bad = || err(pos, format!("{:?} is not defined for `{}`", op, self.types.show(&ty)));
        let r = match op {
            Eq | Ne | Lt | Le | Gt | Ge => {
                let c = if int_like {
                    if matches!(ty, Ty::Bool | Ty::Enum(..)) && !matches!(op, Eq | Ne) {
                        return bad();
                    }
                    ins.icmp(cmp_int(op), a, b)
                } else {
                    ins.fcmp(cmp_f(op), a, b)
                };
                return Ok(V::one(Ty::Bool, c));
            }
            _ if ty.is_int() => match op {
                Add => ins.iadd(a, b),
                Sub => ins.isub(a, b),
                Mul => ins.imul(a, b),
                Div if unsigned => ins.udiv(a, b),
                Rem if unsigned => ins.urem(a, b),
                Div => ins.sdiv(a, b),
                Rem => ins.srem(a, b),
                BitAnd => ins.band(a, b),
                BitOr => ins.bor(a, b),
                BitXor => ins.bxor(a, b),
                Shl => ins.ishl(a, b),
                Shr if unsigned => ins.ushr(a, b),
                Shr => ins.sshr(a, b),
                _ => unreachable!(),
            },
            _ if ty.is_float() => match op {
                Add => ins.fadd(a, b),
                Sub => ins.fsub(a, b),
                Mul => ins.fmul(a, b),
                Div => ins.fdiv(a, b),
                _ => return bad(),
            },
            BitAnd | BitOr | BitXor if ty == Ty::Bool => match op {
                BitAnd => ins.band(a, b),
                BitOr => ins.bor(a, b),
                _ => ins.bxor(a, b),
            },
            _ => return bad(),
        };
        Ok(V::one(ty, r))
    }

    fn cast(&mut self, v: V, to: Ty, pos: Pos) -> R<V> {
        let from = match &v.ty {
            Ty::Enum(i, Some(_)) if to.is_int() => self.types.tag(*i).ty.clone(), // its number
            t => t.clone(),
        };
        if from == to {
            return Ok(V { ty: to, vals: v.vals });
        }
        let x = match v.vals.first() {
            Some(&x) => x,
            None => return err(pos, format!("cannot cast `{}`", self.show(&from))),
        };
        if let (Ty::Vec(lf, nf), Ty::Vec(lt, nt)) = (&from, &to) {
            if nf != nt {
                return err(pos, format!("cannot cast `{}` to `{}` (lane counts differ)", self.show(&from), self.show(&to)));
            }
            let vals = v.vals.iter().map(|&x| match (lf, lt) {
                (Lane::I32, Lane::F32) => self.b.ins().fcvt_from_sint(types::F32X4, x),
                (Lane::F32, Lane::I32) => self.b.ins().fcvt_to_sint_sat(types::I32X4, x),
                _ => x, // mask -> i32xN: same bits (-1 / 0)
            }).collect();
            if matches!((lf, lt), (_, Lane::Mask) | (Lane::F32, Lane::F32)) {
                return err(pos, format!("cannot cast `{}` to `{}`", self.show(&from), self.show(&to)));
            }
            return Ok(V { ty: to, vals });
        }
        let ti = Types::scalar_ir(&to);
        let ins = self.b.ins();
        let r = match (&from, &to) {
            // integer <-> integer: widen by sign (u8 and bool zero-extend), narrow by truncation
            (f, t) if (f.is_int() || *f == Ty::Bool) && t.is_int() => {
                let (fw, tw) = (Types::scalar_ir(f).unwrap().bits(), ti.unwrap().bits());
                if fw == tw {
                    x
                } else if tw < fw {
                    ins.ireduce(ti.unwrap(), x)
                } else if f.is_unsigned() || *f == Ty::Bool {
                    ins.uextend(ti.unwrap(), x)
                } else {
                    ins.sextend(ti.unwrap(), x)
                }
            }
            (f, t) if f.is_unsigned() && t.is_float() => ins.fcvt_from_uint(ti.unwrap(), x),
            (f, t) if f.is_float() && t.is_unsigned() => ins.fcvt_to_uint_sat(ti.unwrap(), x),
            (f, t) if f.is_int() && t.is_float() => ins.fcvt_from_sint(ti.unwrap(), x),
            (f, t) if f.is_float() && t.is_int() => ins.fcvt_to_sint_sat(ti.unwrap(), x),
            (Ty::F32, Ty::F64) => ins.fpromote(types::F64, x),
            (Ty::F64, Ty::F32) => ins.fdemote(types::F32, x),
            (Ty::Ptr(_), Ty::Ptr(_)) | (Ty::Ptr(_), Ty::I64) | (Ty::I64, Ty::Ptr(_)) => x,
            // function pointers are addresses too (a C callback stored as an integer, e.g. in a window's user data)
            (Ty::FnPtr(..), Ty::FnPtr(..) | Ty::Ptr(_) | Ty::I64) | (Ty::Ptr(_) | Ty::I64, Ty::FnPtr(..)) => x,
            _ => return err(pos, format!("cannot cast `{}` to `{}`", self.show(&from), self.show(&to))),
        };
        Ok(V::one(to, r))
    }

    // an integer as an i64 (sign- or zero-extended by its type)
    fn widen(&mut self, t: &Ty, x: Value) -> Value {
        match t.int_bits() {
            Some((64, _)) => x,
            Some((_, true)) => self.b.ins().sextend(types::I64, x),
            _ => self.b.ins().uextend(types::I64, x),
        }
    }

    fn call_host(&mut self, id: FuncId, args: &[Value]) -> Option<Value> {
        let fr = self.func_ref(id);
        let c = self.b.ins().call(fr, args);
        self.b.inst_results(c).first().copied()
    }

    // `args()`: the arguments of the program, without its name
    fn args_type() -> Ty {
        Ty::Slice(Box::new(Ty::Slice(Box::new(Ty::U8))))
    }

    // evaluate call arguments against the parameter types
    fn args(&mut self, name: &str, params: &[Ty], args: &[Expr], pos: Pos) -> R<Option<Vec<V>>> {
        if args.len() != params.len() {
            return err(pos, format!("`{name}` takes {} argument(s), {} given", params.len(), args.len()));
        }
        let mut out = Vec::new();
        for (a, pty) in args.iter().zip(params) {
            let v = self.expr(a, Some(pty))?;
            if self.term {
                return Ok(None);
            }
            self.expect_ty(a.pos, pty, &v.ty, &format!("argument of `{name}`"))?;
            out.push(v);
        }
        Ok(Some(out))
    }

    fn slot(&mut self, size: u32, align: u32) -> ir::StackSlot {
        self.b.create_sized_stack_slot(Self::slot_data(size, align))
    }

    fn slot_data(size: u32, align: u32) -> ir::StackSlotData {
        let align = align.max(8);
        ir::StackSlotData::new(ir::StackSlotKind::ExplicitSlot, size.max(8).next_multiple_of(align), align.trailing_zeros() as u8)
    }

    // copy a struct value to a fresh stack slot (field layout as in memory)
    fn spill(&mut self, v: &V) -> ir::StackSlot {
        let (size, align) = self.types.size_align(&v.ty);
        let ss = self.slot(size, align);
        for ((o, _), &x) in self.types.leaf_list(&v.ty).into_iter().zip(&v.vals) {
            self.b.ins().stack_store(types::I64, x, ss, o as i32);
        }
        ss
    }

    fn unspill(&mut self, ty: &Ty, ss: ir::StackSlot) -> V {
        let vals = self.types.leaf_list(ty).into_iter().map(|(o, t)| self.b.ins().stack_load(types::I64, t, ss, o as i32)).collect();
        V { ty: ty.clone(), vals }
    }

    // a call with the platform C convention (see Types::c_sig for the struct rules)
    fn c_call(&mut self, callee: Callee, abi: &CAbi, args: Vec<V>, ret: &Ty) -> V {
        let mut flat = Vec::new();
        let sret = match abi.ret {
            RetAbi::Sret => {
                let to = self.room(ret);
                flat.push(to);
                Some(to)
            }
            _ => None,
        };
        for (a, k) in args.iter().zip(&abi.params) {
            match k {
                ArgAbi::Scalar => flat.push(a.vals[0]),
                ArgAbi::InReg(t) => {
                    let ss = self.spill(a);
                    flat.push(self.b.ins().stack_load(types::I64, *t, ss, 0));
                }
                ArgAbi::ByRef => flat.push(self.put_in_slot(a.clone())),
                ArgAbi::Parts(parts) => {
                    let ss = self.spill(a);
                    flat.extend(parts.iter().map(|&(off, t)| self.b.ins().stack_load(types::I64, t, ss, off as i32)));
                }
                ArgAbi::OnStack { gap } => {
                    let ss = self.spill(a);
                    let from = self.b.ins().stack_addr(types::I64, ss, 0);
                    flat.extend(gap.then_some(from)); // whatever is there
                    flat.push(from);
                }
            }
        }
        let inst = match callee {
            Callee::Direct(fr) => self.b.ins().call(fr, &flat),
            Callee::Indirect(sig, addr) => self.b.ins().call_indirect(sig, addr, &flat),
        };
        let res = self.b.inst_results(inst).to_vec();
        match &abi.ret {
            RetAbi::Unit if *ret == Ty::Never => self.no_return(),
            RetAbi::Unit => V::unit(),
            RetAbi::Scalar => V::one(ret.clone(), res[0]),
            RetAbi::InReg => {
                let ss = self.slot(8, 8);
                self.b.ins().stack_store(types::I64, res[0], ss, 0);
                self.unspill(ret, ss)
            }
            RetAbi::Parts(parts) => {
                let ss = self.slot(16, 16);
                for (&(off, _), &x) in parts.iter().zip(&res) {
                    self.b.ins().stack_store(types::I64, x, ss, off as i32);
                }
                self.unspill(ret, ss)
            }
            RetAbi::Sret => self.read(&Place::Mem { ty: ret.clone(), addr: sret.unwrap(), off: 0, ro: None }),
        }
    }

    fn koto_call(&mut self, f: &FnInfo, args: &[Value]) -> V {
        // The value is read right after the call, so all calls in a function share one place.
        let to = self.types.ret_in_memory(&f.ret).then(|| self.ret_place(&f.ret));
        let with_to: Vec<Value>;
        let args = match to {
            Some(to) => {
                with_to = [to].into_iter().chain(args.iter().copied()).collect();
                &with_to
            }
            None => args,
        };
        let c = if f.id == FnInfo::no_id() {
            // the unknown function in an `inline fn` that is only checked, or one that it is given
            // to: this code is not kept
            let sig = f.koto_sig(self.types, self.module);
            let sig = self.b.import_signature(sig);
            let to = self.b.ins().iconst(types::I64, 0);
            self.b.ins().call_indirect(sig, to, args)
        } else {
            let fr = self.func_ref(f.id);
            self.b.ins().call(fr, args)
        };
        if f.ret == Ty::Never {
            return self.no_return();
        }
        if let Some(addr) = to {
            return self.read(&Place::Mem { ty: f.ret.clone(), addr, off: 0, ro: None });
        }
        V { ty: f.ret.clone(), vals: self.b.inst_results(c).to_vec() }
    }

    // the address of `ret_slot`, which gets large enough for `ty`
    fn ret_place(&mut self, ty: &Ty) -> Value {
        let (size, align) = self.types.size_align(ty);
        // the stack is aligned to 16, which is enough: an `f32x8` is written and read in halves
        let need = Self::slot_data(size, align.min(16));
        let ss = *self.ret_slot.get_or_insert_with(|| self.b.create_sized_stack_slot(need.clone()));
        let slot = &mut self.b.func.sized_stack_slots[ss];
        slot.size = slot.size.max(need.size);
        slot.align_shift = slot.align_shift.max(need.align_shift);
        self.b.ins().stack_addr(types::I64, ss, 0)
    }

    // after a call of a function that returns `!`: the code there does not go on
    fn no_return(&mut self) -> V {
        self.b.ins().trap(ir::TrapCode::unwrap_user(1));
        self.term = true;
        V::never()
    }

    fn call(&mut self, name: &str, type_args: &[TypeAst], args: &[Expr], exp: Option<&Ty>, pos: Pos) -> R<V> {
        // call through a function pointer held in a variable (local or static)
        let statics = self.statics;
        let (local, name) = local_and_global(name);
        let given = self.lookup(local).and_then(|l| l.func);
        let ptr_ty = match self.lookup(local) {
            _ if given.is_some() => None,
            Some(l) => Some(&l.ty),
            None => statics.get(name).map(|s| &s.ty),
        };
        if let Some(Ty::FnPtr(ps, r)) = ptr_ty {
            let (ps, r) = (ps.clone(), (**r).clone());
            if !type_args.is_empty() {
                return err(pos, format!("`{name}` takes no type argument"));
            }
            let var = if self.lookup(local).is_some() { local } else { name };
            let (sig, abi) = self.types.c_sig(&*self.module, &ps, &r, true, pos, &format!("call through `{name}`"))?;
            let Some(argv) = self.args(name, &ps, args, pos)? else { return Ok(V::never()) };
            let sig = self.b.import_signature(sig);
            let var = self.place(&Expr { kind: ExprKind::Var(var.to_string()), pos })?.unwrap();
            let addr = self.read(&var).vals[0];
            return Ok(self.c_call(Callee::Indirect(sig, addr), &abi, argv, &r));
        }
        if let Some(f) = given.or_else(|| self.fns.get(name)) {
            if f.open {
                let Some((f, argv)) = self.instance_of_fn(f, type_args, args, exp, pos)? else { return Ok(V::never()) };
                if f.inline {
                    return self.expand_inline(f, argv, pos);
                }
                self.all_given(f, args)?;
                let flat: Vec<Value> = argv.into_iter().flat_map(|a| a.v.vals).collect();
                return Ok(self.koto_call(f, &flat));
            }
            if !type_args.is_empty() {
                return err(pos, format!("`{name}` takes no type argument"));
            }
            if let Some(abi) = &f.cabi {
                let Some(argv) = self.args(name, &f.params, args, pos)? else { return Ok(V::never()) };
                let mut fr = self.func_ref(f.id);
                if let Some(sig) = &f.own_sig {
                    let signature = self.b.import_signature(sig.clone());
                    let data = self.b.func.dfg.ext_funcs[fr].clone();
                    fr = self.b.import_function(ir::ExtFuncData { signature, ..data });
                }
                return Ok(self.c_call(Callee::Direct(fr), abi, argv, &f.ret));
            }
            let text = f.params.last() == Some(&Ty::Format);
            Self::check_count(name, f.params.len(), text, args, pos)?;
            let mut argv = Vec::new();
            for (k, (a, pty)) in args.iter().zip(&f.params).enumerate() {
                if *pty == Ty::Format {
                    let Some(v) = self.format_arg(name, &args[k..], pos)? else { return Ok(V::never()) };
                    argv.push(Arg { v, func: None });
                    break;
                }
                let arg = match self.function_arg(a, None, &[], Some(pty))? {
                    Some(f) => f,
                    None => {
                        let v = self.arg(a, Some(pty))?;
                        if self.term {
                            return Ok(V::never());
                        }
                        Arg { v, func: None }
                    }
                };
                self.expect_ty(a.pos, pty, &arg.v.ty, &format!("argument of `{name}`"))?;
                argv.push(arg);
            }
            if f.inline {
                return self.expand_inline(f, argv, pos);
            }
            let f = self.made_for(f, &argv, pos)?;
            self.all_given(f, args)?;
            let flat: Vec<Value> = argv.into_iter().flat_map(|a| a.v.vals).collect();
            return Ok(self.koto_call(f, &flat));
        }

        if type_args.len() > 1 {
            return err(pos, format!("`{name}` takes one type at most, {} given", type_args.len()));
        }
        let type_arg = type_args.first();
        // vector constructors: f32x4(a, b, c, d) etc.
        if let Ok(vt @ Ty::Vec(l, n)) = self.types.resolve(&TypeAst::Named(name.to_string(), pos)) {
            if l == Lane::Mask {
                return err(pos, "masks come from comparisons; they cannot be constructed");
            }
            if args.len() != n as usize {
                return err(pos, format!("`{name}` takes {n} lanes, {} given", args.len()));
            }
            let lty = vt.lane_ty().unwrap();
            let mut lanes = Vec::new();
            for a in args {
                let v = val!(self, a, Some(&lty));
                self.expect_ty(a.pos, &lty, &v.ty, &format!("lane of `{name}`"))?;
                lanes.push(v.vals[0]);
            }
            let mut vals = Vec::new();
            for c in lanes.chunks(4) {
                let mut x = self.b.ins().splat(chunk_ir(l), c[0]);
                for (k, &y) in c.iter().enumerate().skip(1) {
                    x = self.b.ins().insertlane(x, y, k as u8);
                }
                vals.push(x);
            }
            return Ok(V { ty: vt, vals });
        }
        match name {
            "splat" | "select" | "hsum" | "any" | "all" | "first" | "bits" | "shuffle" => return self.vec_builtin(name, type_arg, args, exp, pos),
            _ => {}
        }

        if name == "size_of" {
            // size_of::<T>(): size in bytes of T as laid out in memory (an i64 constant)
            let Some(t) = type_arg else {
                return err(pos, "write `size_of::<T>()`");
            };
            if !args.is_empty() {
                return err(pos, "`size_of` takes no arguments");
            }
            let t = self.resolve(t)?;
            let (size, _) = self.types.size_align(&t);
            let it = match exp {
                Some(t) if t.is_int() => t.clone(),
                _ => Ty::I64,
            };
            return Ok(V::one(it.clone(), self.b.ins().iconst(Types::scalar_ir(&it).unwrap(), size as i64)));
        }

        // print("text {} ..", values..): a literal is always a format string
        if name == "print" && type_arg.is_none() && !args.is_empty() {
            if self.starts_format(&args[0]) {
                let Some(t) = self.formatted(args, pos)? else { return Ok(V::never()) };
                if t.nested {
                    self.call_runtime("koto_print_nested", &[t.desc, t.vals], &[]);
                } else {
                    self.call_host(self.host.print, &[t.desc, t.vals]);
                }
                return Ok(V::unit());
            }
            if args.len() > 1 {
                return err(args[0].pos, "to print several values, start with a format string: `print(\"{} {}\", a, b)`");
            }
        }
        if name == "format" && type_arg.is_none() {
            if self.gives_room(args) {
                return self.format_where(args, pos);
            }
            // format(buf, size, "text {} ..", values..): the same into memory;
            // format(slice, "text {} ..", values..): into a `[u8]`, which has its size with it
            if args.get(1).is_some_and(|a| self.starts_format(a)) {
                let bytes = Ty::Slice(Box::new(Ty::U8));
                let buf = val!(self, &args[0], Some(&bytes));
                self.expect_ty(args[0].pos, &bytes, &buf.ty, "buffer of `format`")?;
                let Some(t) = self.formatted(&args[1..], pos)? else { return Ok(V::never()) };
                return Ok(self.format_to(buf.vals[0], buf.vals[1], t));
            }
            if !args.get(2).is_some_and(|a| self.starts_format(a)) {
                return err(pos, "write `format(buffer, size, \"text {}\", values..)`, or `format(slice, \"text {}\", values..)`, or `format(f, x, \"text {}\", values..)` with a function that gives the memory: the text is a string literal");
            }
            let bytes = Ty::Ptr(Box::new(Ty::U8));
            let buf = val!(self, &args[0], Some(&bytes));
            self.expect_ty(args[0].pos, &bytes, &buf.ty, "buffer of `format`")?;
            let size = val!(self, &args[1], Some(&Ty::I64));
            if !size.ty.is_int() {
                return err(args[1].pos, format!("buffer size must be an integer, found `{}`", self.show(&size.ty)));
            }
            let size = self.widen(&size.ty, size.vals[0]);
            let Some(t) = self.formatted(&args[2..], pos)? else { return Ok(V::never()) };
            return Ok(self.format_to(buf.vals[0], size, t));
        }

        // builtins
        let nargs = match name {
            "print" | "sqrt" | "abs" | "floor" | "alloc" | "free" | "flush_denormals" => 1,
            "min" | "max" => 2,
            "clock" | "args" => 0,
            _ => return err(pos, format!("unknown function `{name}`")),
        };
        if args.len() != nargs {
            return err(pos, format!("`{name}` takes {nargs} argument(s), {} given", args.len()));
        }
        if name == "alloc" {
            // alloc::<T>(n): n zeroed elements of T, 64-byte aligned
            let Some(t) = type_arg else {
                return err(pos, "write `alloc::<T>(count)`");
            };
            let elem = self.resolve(t)?;
            let n = val!(self, &args[0], Some(&Ty::I64));
            if !n.ty.is_int() {
                return err(args[0].pos, format!("alloc count must be an integer, found `{}`", self.show(&n.ty)));
            }
            let n = self.widen(&n.ty, n.vals[0]);
            let (size, _) = self.types.size_align(&elem);
            let bytes = self.b.ins().imul_imm_s(n, size as i64);
            let p = self.call_host(self.host.alloc, &[bytes]).unwrap();
            return Ok(V::one(Ty::Ptr(Box::new(elem)), p));
        }
        if type_arg.is_some() {
            return err(pos, format!("`{name}` takes no type argument"));
        }
        if name == "clock" {
            let t = self.call_host(self.host.clock, &[]).unwrap();
            return Ok(V::one(Ty::F64, t));
        }
        if name == "flush_denormals" {
            // the setting of the CPU, for this thread; gives what it was
            let on = val!(self, &args[0], Some(&Ty::Bool));
            self.expect_ty(args[0].pos, &Ty::Bool, &on.ty, "argument of `flush_denormals`")?;
            let on = self.b.ins().uextend(types::I64, on.vals[0]);
            let was = self.call_runtime("koto_flush_denormals", &[on], &[types::I64]).unwrap();
            let was = self.b.ins().ireduce(types::I8, was);
            return Ok(V::one(Ty::Bool, was));
        }
        if name == "args" {
            // only a program that calls it gets the import
            let mut sig = self.module.make_signature();
            sig.returns.push(AbiParam::new(types::I64));
            let id = self.module.declare_function("koto_args", Linkage::Import, &sig).unwrap();
            let at = self.call_host(id, &[]).unwrap();
            return Ok(self.read(&Place::Mem { ty: Self::args_type(), addr: at, off: 0, ro: None }));
        }
        let from_second = args.get(1).and_then(|b| self.type_from(&args[0], b).or_else(|| self.lane_of(&args[0], exp)));
        let a = val!(self, &args[0], if name == "print" || name == "free" { None } else { from_second.as_ref().or(exp) });
        let x = a.vals.first().copied();
        let ty = a.ty.clone();
        if let Ty::Vec(l, _) = ty {
            let mut b = None;
            if let Some(e) = args.get(1) {
                let lane = self.lane_of(e, Some(&a.ty));
                let v = val!(self, e, lane.as_ref().or(Some(&a.ty)));
                b = Some((self.in_all_lanes(e, v, &a.ty), e.pos));
            }
            return self.vec_math(name, l, a, b, pos);
        }
        match name {
            "print" if matches!(ty, Ty::Ptr(_) | Ty::FnPtr(..) | Ty::Slice(_) | Ty::Enum(..)) => {
                let (kind, v) = self.printable(&a, &format::PLAIN, args[0].pos)?;
                let (desc, vals) = self.format_call(&[Piece::Value(format::PLAIN)], &[kind], &[v]);
                self.call_host(self.host.print, &[desc, vals]);
                Ok(V::unit())
            }
            "print" => {
                let x = match &ty {
                    Ty::I64 | Ty::U64 => x.unwrap(),
                    t if t.is_int() => self.widen(t, x.unwrap()),
                    Ty::Bool => self.b.ins().uextend(types::I64, x.unwrap()),
                    Ty::F64 => x.unwrap(),
                    Ty::F32 => self.b.ins().fpromote(types::F64, x.unwrap()),
                    t => return err(args[0].pos, format!("cannot print `{}`", self.show(t))),
                };
                let id = if ty.is_float() {
                    self.host.print_f64
                } else if ty == Ty::U64 {
                    self.host.print_u64
                } else {
                    self.host.print_i64
                };
                self.call_host(id, &[x]);
                Ok(V::unit())
            }
            "free" => {
                if !matches!(ty, Ty::Ptr(_)) {
                    return err(args[0].pos, "free expects a pointer");
                }
                self.call_host(self.host.free, &[x.unwrap()]);
                Ok(V::unit())
            }
            "sqrt" | "floor" | "abs" => {
                let x = x.unwrap_or_else(|| self.b.ins().iconst(types::I8, 0));
                let r = match (name, &ty) {
                    ("sqrt", t) if t.is_float() => self.b.ins().sqrt(x),
                    ("floor", t) if t.is_float() => self.b.ins().floor(x),
                    ("abs", t) if t.is_float() => self.b.ins().fabs(x),
                    ("abs", t) if t.is_int() && !t.is_unsigned() => self.b.ins().iabs(x),
                    _ => return err(args[0].pos, format!("`{name}` is not defined for `{}`", self.show(&ty))),
                };
                Ok(V::one(ty, r))
            }
            _ => {
                // min / max
                let bv = self.expr_like(&args[1], &ty, &args[0])?;
                if self.term {
                    return Ok(V::never());
                }
                let a = self.in_all_lanes(&args[0], a, &bv.ty);
                if let Ty::Vec(l, _) = a.ty {
                    return self.vec_math(name, l, a, Some((bv, args[1].pos)), pos);
                }
                self.expect_ty(args[1].pos, &ty, &bv.ty, &format!("second argument of `{name}`"))?;
                let (x, y) = match (x, bv.vals.first()) {
                    (Some(x), Some(&y)) => (x, y),
                    _ => return err(pos, format!("`{name}` is not defined for `{}`", self.show(&ty))),
                };
                let r = match (name, &ty) {
                    ("min", t) if t.is_float() => self.b.ins().fmin(x, y),
                    ("max", t) if t.is_float() => self.b.ins().fmax(x, y),
                    ("min", t) if t.is_unsigned() => self.b.ins().umin(x, y),
                    ("max", t) if t.is_unsigned() => self.b.ins().umax(x, y),
                    ("min", t) if t.is_int() => self.b.ins().smin(x, y),
                    ("max", t) if t.is_int() => self.b.ins().smax(x, y),
                    _ => return err(pos, format!("`{name}` is not defined for `{}`", self.show(&ty))),
                };
                Ok(V::one(ty, r))
            }
        }
    }

    // ------------------------------------------------------------ print, format

    // `format(f, x, "text {} ..", values..)`?
    fn gives_room(&self, args: &[Expr]) -> bool {
        args.get(2).is_some_and(|a| self.starts_format(a)) && self.koto_fn(&args[0]).is_some()
    }

    // `format(f, x, "text {} ..", values..)`: the length is counted, `f(x, length)` gives memory
    // for it, and the text is written there. The value is that `[u8]`.
    fn format_where(&mut self, args: &[Expr], pos: Pos) -> R<V> {
        let (name, f) = self.koto_fn(&args[0]).expect("see gives_room");
        let x = val!(self, &args[1], f.params.first());
        let bytes = Ty::Slice(Box::new(Ty::U8));
        let want = Ty::FnPtr(vec![x.ty.clone(), Ty::I64], Box::new(bytes));
        let f = self.function_arg(&args[0], None, &[], Some(&want))?.expect("a function");
        self.expect_ty(args[0].pos, &want, &f.v.ty, &format!("`{name}`, which gives `format` its memory"))?;
        let f = f.func.expect("a function");
        let Some(Text { desc, vals, nested }) = self.formatted(&args[2..], pos)? else { return Ok(V::never()) };
        let (count, write) = if nested { ("koto_format_length_nested", "koto_format_into_nested") } else { ("koto_format_length", "koto_format_into") };
        let first = self.slot(rt_sizes::FIRST as u32, 1);
        let first = self.b.ins().stack_addr(types::I64, first, 0);
        let n = self.call_runtime(count, &[first, desc, vals], &[types::I64]).unwrap();
        let to = if f.inline {
            self.expand_inline(f, vec![Arg { v: x, func: None }, Arg { v: V::one(Ty::I64, n), func: None }], pos)?
        } else {
            let flat: Vec<Value> = x.vals.into_iter().chain([n]).collect();
            self.koto_call(f, &flat)
        };
        if self.term {
            return Ok(V::never());
        }
        let n = self.call_runtime(write, &[to.vals[0], to.vals[1], first, n, desc, vals], &[types::I64]).unwrap();
        Ok(V { ty: to.ty, vals: vec![to.vals[0], n] })
    }

    // Is `e` what a text to be formatted starts with: a string literal, or a parameter that is a `Format`?
    fn starts_format(&self, e: &Expr) -> bool {
        matches!(e.kind, ExprKind::Str(_)) || self.format_param(e).is_some()
    }

    fn format_param(&self, e: &Expr) -> Option<[Variable; 2]> {
        let ExprKind::Var(name) = &e.kind else { return None };
        self.lookup(name).filter(|l| l.ty == Ty::Format).map(|l| [l.vars[0], l.vars[1]])
    }

    // `args[0]` is a format string literal, the rest its values; or it is a `Format`, which has
    // them already. (None: diverged.)
    fn formatted(&mut self, args: &[Expr], pos: Pos) -> R<Option<Text>> {
        if let Some(vars) = self.format_param(&args[0]) {
            if args.len() > 1 {
                return err(args[1].pos, "a `Format` has its values already: write `\"{} ..\"` before it to add others");
            }
            let [desc, vals] = vars.map(|x| self.b.use_var(x));
            return Ok(Some(Text { desc, vals, nested: true }));
        }
        let ExprKind::Str(text) = &args[0].kind else { unreachable!("see starts_format") };
        let pieces = format::parse(text, args[0].pos)?;
        let specs: Vec<&Spec> = pieces.iter().filter_map(|p| if let Piece::Value(s) = p { Some(s) } else { None }).collect();
        if specs.len() != args.len() - 1 {
            return err(pos, format!("the format string has {} `{{}}`, but {} value(s) are given", specs.len(), args.len() - 1));
        }
        let (mut kinds, mut vals) = (Vec::new(), Vec::new());
        for (a, s) in args[1..].iter().zip(specs) {
            let v = match self.format_param(a) {
                Some(vars) => V { ty: Ty::Format, vals: vars.map(|x| self.b.use_var(x)).to_vec() },
                None => self.expr(a, None)?,
            };
            if self.term {
                return Ok(None);
            }
            let (k, x) = self.printable(&v, s, a.pos)?;
            kinds.push(k);
            vals.push(x);
        }
        let (desc, vals) = self.format_call(&pieces, &kinds, &vals);
        Ok(Some(Text { desc, vals, nested: kinds.contains(&b'd') }))
    }

    // `format(buf, size, ..)`
    fn format_to(&mut self, buf: Value, size: Value, t: Text) -> V {
        let args = [buf, size, t.desc, t.vals];
        let n = if t.nested { self.call_runtime("koto_format_nested", &args, &[types::I64]) } else { self.call_host(self.host.format, &args) };
        V::one(Ty::I64, n.unwrap())
    }

    // The arguments for a parameter that is a `Format`: all that are left. The values are in the
    // frame of this function, which is there until the called one returns.
    fn format_arg(&mut self, name: &str, args: &[Expr], pos: Pos) -> R<Option<V>> {
        if !self.starts_format(&args[0]) {
            return err(args[0].pos, format!("argument of `{name}`: a `Format` starts with a string literal: write `{name}(.. \"{{}}\", ..)`"));
        }
        Ok(self.formatted(args, pos)?.map(|t| V { ty: Ty::Format, vals: vec![t.desc, t.vals] }))
    }

    // `text`: the last of the `n` parameters is a `Format`
    fn check_count(name: &str, n: usize, text: bool, args: &[Expr], pos: Pos) -> R<()> {
        if text && args.len() < n {
            return err(pos, format!("`{name}` takes {} argument(s) and then a format string with its values, {} given", n - 1, args.len()));
        }
        if !text && args.len() != n {
            return err(pos, format!("`{name}` takes {n} argument(s), {} given", args.len()));
        }
        Ok(())
    }

    fn format_call(&mut self, pieces: &[Piece], kinds: &[u8], vals: &[Value]) -> (Value, Value) {
        let gv = self.text_data(&format::encode(pieces, kinds));
        let desc = self.b.ins().symbol_value(types::I64, gv);
        if vals.is_empty() {
            return (desc, self.b.ins().iconst(types::I64, 0));
        }
        let ss = self.slot(vals.len() as u32 * 8, 8);
        for (k, &v) in vals.iter().enumerate() {
            self.b.ins().stack_store(types::I64, v, ss, k as i32 * 8);
        }
        (desc, self.b.ins().stack_addr(types::I64, ss, 0))
    }

    // how the runtime shows a value (see write_desc in koto_rt.rs), and its 8 bytes
    fn printable(&mut self, v: &V, spec: &Spec, pos: Pos) -> R<(u8, Value)> {
        let x = v.vals.first().copied();
        let bad = |what: &str| err(pos, format!("cannot print `{}` {what}", self.types.show(&v.ty)));
        if spec.decimals.is_some() && !v.ty.is_float() {
            return bad("with a number of decimals (`.N`)");
        }
        Ok(match &v.ty {
            Ty::U8 if spec.char => (b'c', self.b.ins().uextend(types::I64, x.unwrap())),
            _ if spec.char => return bad("as a character (`{:c}` takes a `u8`)"),
            t if t.is_int() || *t == Ty::Bool => match (spec.hex, x.unwrap()) {
                (false, x) if *t == Ty::Bool => (b'i', self.b.ins().uextend(types::I64, x)),
                (false, x) => (if t.is_unsigned() { b'u' } else { b'i' }, self.widen(t, x)),
                // the bits of the value's own width: -1i32 is ffffffff
                (true, x) if matches!(t, Ty::I64 | Ty::U64) => (b'x', x),
                (true, x) => (b'x', self.b.ins().uextend(types::I64, x)),
            },
            Ty::Format if spec.width > 0 || spec.zero || spec.hex => return bad("in a width or in hexadecimal"),
            Ty::Format => {
                let ss = self.spill(v);
                (b'd', self.b.ins().stack_addr(types::I64, ss, 0))
            }
            Ty::Slice(e) if **e == Ty::U8 && !spec.hex => {
                let ss = self.spill(v);
                (b't', self.b.ins().stack_addr(types::I64, ss, 0))
            }
            _ if spec.hex && !matches!(v.ty, Ty::Ptr(_) | Ty::FnPtr(..)) => return bad("in hexadecimal"),
            Ty::F64 => (b'f', x.unwrap()),
            Ty::F32 => (b'f', self.b.ins().fpromote(types::F64, x.unwrap())),
            Ty::Ptr(_) | Ty::FnPtr(..) if spec.hex => (b'x', x.unwrap()),
            Ty::Ptr(t) if **t == Ty::U8 => (b's', x.unwrap()),
            Ty::Ptr(_) | Ty::FnPtr(..) => (b'p', x.unwrap()),
            Ty::Enum(i, _) => (b's', self.variant_name(*i, x.unwrap())),
            _ => return bad("(print its parts)"),
        })
    }

    // ------------------------------------------------------------ SIMD helpers

    fn splat(&mut self, vt: Ty, x: Value) -> V {
        let Ty::Vec(l, n) = vt else { unreachable!() };
        let c = self.b.ins().splat(chunk_ir(l), x);
        V { ty: vt, vals: vec![c; n as usize / 4] }
    }

    fn mask_as_f32(&mut self, m: Value) -> Value {
        let le = MemFlagsData::new().with_endianness(ir::Endianness::Little);
        self.b.ins().bitcast(types::F32X4, le, m)
    }

    // lane-wise `m ? a : b` on one 128-bit chunk
    fn select_chunk(&mut self, l: Lane, m: Value, a: Value, b: Value) -> Value {
        let m = if l == Lane::F32 { self.mask_as_f32(m) } else { m };
        self.b.ins().bitselect(m, a, b)
    }

    // `a << b` / `a >> b` on 4 lanes, each lane by its own amount (modulo 32, like i32).
    // If all amounts are one splatted value (a literal, `splat(n)`) it is one instruction.
    // The x64 backend has no shift with an amount per lane, so otherwise the lanes are
    // shifted one by one.
    fn shift_chunk(&mut self, op: BinOp, a: Value, b: Value) -> Value {
        let shift = |s: &mut Self, x: Value, by: Value| if op == BinOp::Shl { s.b.ins().ishl(x, by) } else { s.b.ins().sshr(x, by) };
        let dfg = &self.b.func.dfg;
        let uniform = dfg.value_def(b).inst().is_some_and(|i| dfg.insts[i].opcode() == ir::Opcode::Splat);
        if uniform {
            let by = self.b.ins().extractlane(b, 0);
            return shift(self, a, by);
        }
        let mut r = a;
        for k in 0..4u8 {
            let x = self.b.ins().extractlane(a, k);
            let by = self.b.ins().extractlane(b, k);
            let y = shift(self, x, by);
            r = self.b.ins().insertlane(r, y, k);
        }
        r
    }

    fn vec_binop(&mut self, op: BinOp, lv: V, rv: V, pos: Pos) -> R<V> {
        let Ty::Vec(l, n) = lv.ty else { unreachable!() };
        use BinOp::*;
        let is_cmp = matches!(op, Eq | Ne | Lt | Le | Gt | Ge);
        let mut vals = Vec::new();
        for (&a, &b) in lv.vals.iter().zip(&rv.vals) {
            let ins = self.b.ins();
            let r = match (l, op) {
                (Lane::F32, Add) => ins.fadd(a, b),
                (Lane::F32, Sub) => ins.fsub(a, b),
                (Lane::F32, Mul) => ins.fmul(a, b),
                (Lane::F32, Div) => ins.fdiv(a, b),
                (Lane::F32, _) if is_cmp => ins.fcmp(
                    match op {
                        Eq => FloatCC::Equal,
                        Ne => FloatCC::NotEqual,
                        Lt => FloatCC::LessThan,
                        Le => FloatCC::LessThanOrEqual,
                        Gt => FloatCC::GreaterThan,
                        _ => FloatCC::GreaterThanOrEqual,
                    },
                    a,
                    b,
                ),
                (Lane::I32, Add) => ins.iadd(a, b),
                (Lane::I32, Sub) => ins.isub(a, b),
                (Lane::I32, Mul) => ins.imul(a, b),
                (Lane::I32, Shl | Shr) => self.shift_chunk(op, a, b),
                (Lane::I32, _) if is_cmp => ins.icmp(
                    match op {
                        Eq => IntCC::Equal,
                        Ne => IntCC::NotEqual,
                        Lt => IntCC::SignedLessThan,
                        Le => IntCC::SignedLessThanOrEqual,
                        Gt => IntCC::SignedGreaterThan,
                        _ => IntCC::SignedGreaterThanOrEqual,
                    },
                    a,
                    b,
                ),
                (Lane::I32 | Lane::Mask, BitAnd) => ins.band(a, b),
                (Lane::I32 | Lane::Mask, BitOr) => ins.bor(a, b),
                (Lane::I32 | Lane::Mask, BitXor) => ins.bxor(a, b),
                _ => return err(pos, format!("{:?} is not defined for `{}`", op, self.types.show(&lv.ty))),
            };
            vals.push(r);
        }
        let ty = if is_cmp { Ty::Vec(Lane::Mask, n) } else { lv.ty };
        Ok(V { ty, vals })
    }

    // sqrt / abs / floor / min / max on vectors
    fn vec_math(&mut self, name: &str, l: Lane, a: V, second: Option<(V, Pos)>, pos: Pos) -> R<V> {
        let ty = a.ty.clone();
        let bad = |s: &Self| err(pos, format!("`{name}` is not defined for `{}`", s.show(&ty)));
        match name {
            "sqrt" | "abs" | "floor" => {
                let vals = a.vals.iter().map(|&x| match (name, l) {
                    ("sqrt", Lane::F32) => Some(self.b.ins().sqrt(x)),
                    ("floor", Lane::F32) => Some(self.b.ins().floor(x)),
                    ("abs", Lane::F32) => Some(self.b.ins().fabs(x)),
                    ("abs", Lane::I32) => Some(self.b.ins().iabs(x)),
                    _ => None,
                }).collect::<Option<Vec<_>>>();
                match vals {
                    Some(vals) => Ok(V { ty, vals }),
                    None => bad(self),
                }
            }
            "min" | "max" => {
                let (b, at) = second.unwrap();
                self.expect_ty(at, &ty, &b.ty, &format!("second argument of `{name}`"))?;
                let mut vals = Vec::new();
                for (&x, &y) in a.vals.iter().zip(&b.vals) {
                    let r = match l {
                        // min(x, y) = x < y ? x : y  (x86 minps semantics; no NaN fix-ups)
                        Lane::F32 => {
                            let m = if name == "min" { self.b.ins().fcmp(FloatCC::LessThan, x, y) } else { self.b.ins().fcmp(FloatCC::LessThan, y, x) };
                            self.select_chunk(l, m, x, y)
                        }
                        Lane::I32 if name == "min" => self.b.ins().smin(x, y),
                        Lane::I32 => self.b.ins().smax(x, y),
                        Lane::Mask => return bad(self),
                    };
                    vals.push(r);
                }
                Ok(V { ty, vals })
            }
            _ => bad(self),
        }
    }

    // `bits(m)`: a u32 with bit k set where lane k is true. `first(m)`: the number of the lowest one, as an `Option<i64>`
    // without a branch: the tag is whether there is one (what is beside a `None` is never looked at).
    fn mask_bits(&mut self, m: &V, first: bool, pos: Pos) -> R<V> {
        let mut bits = self.b.ins().vhigh_bits(types::I32, m.vals[0]);
        for (k, &x) in m.vals.iter().enumerate().skip(1) {
            let more = self.b.ins().vhigh_bits(types::I32, x);
            let more = self.b.ins().ishl_imm_u(more, 4 * k as i64);
            bits = self.b.ins().bor(bits, more);
        }
        if !first {
            return Ok(V::one(Ty::U32, bits));
        }
        let ty = self.types.option_of(Ty::I64, "first", pos)?;
        let found = self.b.ins().icmp_imm_u(IntCC::NotEqual, bits, 0);
        let k = self.b.ins().ctz(bits);
        let k = self.b.ins().uextend(types::I64, k);
        Ok(V { ty, vals: vec![found, k] })
    }

    fn vec_builtin(&mut self, name: &str, type_arg: Option<&TypeAst>, args: &[Expr], exp: Option<&Ty>, pos: Pos) -> R<V> {
        let want = match name {
            "splat" | "hsum" | "any" | "all" | "first" | "bits" => 1,
            "select" => 3,
            _ => 5, // shuffle(v, i0, i1, i2, i3)
        };
        if args.len() != want {
            return err(pos, format!("`{name}` takes {want} argument(s), {} given", args.len()));
        }
        match name {
            "splat" => {
                // splat::<f32x8>(x): every lane = x
                let vt = match type_arg {
                    Some(t) => self.resolve(t)?,
                    None => match exp {
                        Some(t @ Ty::Vec(..)) => t.clone(),
                        _ => return err(pos, "write `splat::<f32x4>(x)` (vector type unknown here)"),
                    },
                };
                let Some(lty) = vt.lane_ty().filter(|_| !matches!(vt, Ty::Vec(Lane::Mask, _))) else {
                    return err(pos, format!("cannot splat into `{}`", self.show(&vt)));
                };
                let x = val!(self, &args[0], Some(&lty));
                self.expect_ty(args[0].pos, &lty, &x.ty, "splat value")?;
                Ok(self.splat(vt, x.vals[0]))
            }
            "select" => {
                // select(mask, a, b): lane-wise mask ? a : b  (no branch)
                let m = val!(self, &args[0], None);
                let Ty::Vec(Lane::Mask, n) = m.ty else {
                    return err(args[0].pos, format!("select needs a mask (from a vector comparison), found `{}`", self.show(&m.ty)));
                };
                let from_b = self.type_from(&args[1], &args[2]).or_else(|| self.lane_of(&args[1], exp));
                let a = val!(self, &args[1], from_b.as_ref().or(exp));
                let lane = self.lane_of(&args[2], Some(&a.ty));
                let b = val!(self, &args[2], lane.as_ref().or(Some(&a.ty)));
                let a = self.in_all_lanes(&args[1], a, &b.ty);
                let b = self.in_all_lanes(&args[2], b, &a.ty);
                self.expect_ty(args[2].pos, &a.ty, &b.ty, "select branches")?;
                let Ty::Vec(l, na) = a.ty else {
                    return err(args[1].pos, "select works on vectors");
                };
                if na != n {
                    return err(pos, "mask and values have different lane counts");
                }
                let vals = (0..m.vals.len()).map(|k| self.select_chunk(l, m.vals[k], a.vals[k], b.vals[k])).collect();
                Ok(V { ty: a.ty, vals })
            }
            "hsum" => {
                // sum of lanes, strictly in lane order 0,1,2,...
                let v = val!(self, &args[0], None);
                let Some(lty @ (Ty::F32 | Ty::I32)) = v.ty.lane_ty().filter(|_| !matches!(v.ty, Ty::Vec(Lane::Mask, _))) else {
                    return err(args[0].pos, format!("hsum needs f32xN or i32xN, found `{}`", self.show(&v.ty)));
                };
                let mut acc: Option<Value> = None;
                for &c in &v.vals {
                    for k in 0..4u8 {
                        let x = self.b.ins().extractlane(c, k);
                        acc = Some(match acc {
                            None => x,
                            Some(s) if lty == Ty::F32 => self.b.ins().fadd(s, x),
                            Some(s) => self.b.ins().iadd(s, x),
                        });
                    }
                }
                Ok(V::one(lty, acc.unwrap()))
            }
            "any" | "all" | "first" | "bits" => {
                let m = val!(self, &args[0], None);
                if !matches!(m.ty, Ty::Vec(Lane::Mask, _)) {
                    return err(args[0].pos, format!("`{name}` needs a mask, found `{}`", self.show(&m.ty)));
                }
                if name == "first" || name == "bits" {
                    return self.mask_bits(&m, name == "first", pos);
                }
                let mut c = m.vals[0];
                for &x in &m.vals[1..] {
                    c = if name == "any" { self.b.ins().bor(c, x) } else { self.b.ins().band(c, x) };
                }
                let r = if name == "any" { self.b.ins().vany_true(c) } else { self.b.ins().vall_true(c) };
                Ok(V::one(Ty::Bool, r))
            }
            _ => {
                // shuffle(v, i0, i1, i2, i3): 4-lane permutation with constant lane numbers (pshufd)
                let v = val!(self, &args[0], exp);
                let Ty::Vec(l, 4) = v.ty else {
                    return err(args[0].pos, format!("shuffle works on 4-lane vectors, found `{}`", self.show(&v.ty)));
                };
                let mut bytes = Vec::with_capacity(16);
                for a in &args[1..] {
                    let k = match a.kind {
                        ExprKind::Int(k, ..) if (0..4).contains(&k) => k as u8,
                        _ => return err(a.pos, "shuffle lanes must be constants 0..3"),
                    };
                    for byte in 0..4 {
                        bytes.push(k * 4 + byte);
                    }
                }
                let le = MemFlagsData::new().with_endianness(ir::Endianness::Little);
                let x = self.b.ins().bitcast(types::I8X16, le, v.vals[0]);
                let imm = self.b.func.dfg.immediates.push(ir::ConstantData::from(bytes));
                let sh = self.b.ins().shuffle(x, x, imm);
                let r = self.b.ins().bitcast(chunk_ir(l), le, sh);
                Ok(V::one(v.ty, r))
            }
        }
    }

    // ------------------------------------------------------------ inline fn

    // Expand the body of an `inline fn` at the call site. The callee sees only its own
    // parameters (fresh variables bound to the evaluated arguments), exactly as in a call.
    fn expand_inline(&mut self, f: &'a FnInfo, args: Vec<Arg>, pos: Pos) -> R<V> {
        let def = &self.prog.fns[f.idx];
        if self.inline_stack.iter().any(|x| x.0.idx == f.idx) {
            return err(pos, format!("`inline fn {}` calls itself; recursive functions cannot be inline", def.name));
        }
        self.expanded.insert(f.idx);
        self.inline_stack.push((f, pos));
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_loops = std::mem::take(&mut self.loops);
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_ret = std::mem::replace(&mut self.ret, f.ret.clone());
        let saved_types = std::mem::replace(&mut self.type_args, &f.type_args);
        let saved_def = std::mem::replace(&mut self.def, def);

        let saved_mem = std::mem::replace(&mut self.mem_uses, mem_uses(&def.body, &self.types.consts));
        let mut scope = HashMap::new();
        for (p, a) in def.params.iter().zip(args) {
            let local = match a.func {
                Some(f) => Local::function(a.v.ty, f),
                None => self.bind(&p.name, &a.v.ty, &a.v.vals, p.mutable),
            };
            scope.insert(p.name.clone(), local);
        }
        self.scopes.push(scope);
        // only bodies with `return` need a join block; others just yield their tail value
        let ret_block = if f.has_return && f.ret != Ty::Never {
            let rb = self.b.create_block();
            for (_, t) in self.types.leaf_list(&f.ret) {
                self.b.append_block_param(rb, t);
            }
            Some(rb)
        } else {
            None
        };
        let saved_iret = std::mem::replace(&mut self.inline_ret, ret_block);

        let body = self.block_to(&def.body, Some(&f.ret), ret_block.map(|_| Exit::Return));
        let result = body.and_then(|v| {
            if !self.term && f.ret == Ty::Never {
                return Self::returns(def);
            }
            if !self.term && v.ty != f.ret {
                let p = def.body.tail.as_ref().map(|t| t.pos).unwrap_or(def.pos);
                return err(p, format!("function `{}` must return `{}`, but its body ends with `{}`", f.name, self.show(&f.ret), self.show(&v.ty)));
            }
            Ok(match ret_block {
                Some(rb) => {
                    if !self.term {
                        let a: Vec<BlockArg> = v.vals.iter().map(|&x| BlockArg::Value(x)).collect();
                        self.b.ins().jump(rb, &a);
                    }
                    self.enter(rb);
                    V { ty: f.ret.clone(), vals: self.b.block_params(rb).to_vec() }
                }
                None if self.term => V::never(),
                None => v,
            })
        });

        self.inline_ret = saved_iret;
        self.mem_uses = saved_mem;
        self.ret = saved_ret;
        self.type_args = saved_types;
        self.def = saved_def;
        self.loops = saved_loops;
        self.defers = saved_defers;
        self.scopes = saved_scopes;
        self.inline_stack.pop();
        result.map_err(|mut e| {
            e.msg += &used_at(f, self.prog, pos);
            e
        })
    }
}

// What is added to an error in a function that was made for some types: which they are, and
// what uses it there.
fn used_at(f: &FnInfo, prog: &Program, pos: Pos) -> String {
    if f.is_written() {
        return String::new();
    }
    format!("\n  in `{}`, used at {}:{}", f.name, prog.files[pos.file as usize].path, pos.line)
}

// ---------------------------------------------------------------- locals kept in memory

// One step of an access path from a local: `.field` or `[i]`.
#[derive(Clone, Debug)]
enum Step {
    Field(String),
    Index,
    Payload, // `match x { V(mut a) => .. }`: a is a place in x
}

// For each local name, the access paths that need it in memory: `&x...` and `x...[i]` with
// a non-constant i. Whether a path stays inside the value (and not behind a pointer)
// is decided when the local's type is known (Types::path_in_value).
type MemUses = HashMap<String, Vec<Vec<Step>>>;

fn mem_uses(body: &Block, consts: &Consts) -> MemUses {
    let mut out = MemUses::new();
    walk_block(body, &mut |e| match &e.kind {
        ExprKind::AddrOf(x) => {
            if let Some((n, p)) = root_path(x) {
                out.entry(n).or_default().push(p);
            }
        }
        ExprKind::Index(b, i) if const_index(i, consts).is_none() => {
            if let Some((n, mut p)) = root_path(b) {
                p.push(Step::Index);
                out.entry(n).or_default().push(p);
            }
        }
        ExprKind::Match(on, arms) => {
            let mut places = false;
            arms.iter().for_each(|a| a.pat.names(&mut |_, mutable| places |= mutable));
            if places {
                if let Some((n, mut p)) = root_path(on) {
                    p.push(Step::Payload);
                    out.entry(n).or_default().push(p);
                }
            }
        }
        // like `&x[0]`: x is in memory if it is an array (not if it is a pointer or a slice)
        ExprKind::SliceOf(b, ..) => {
            if let Some((n, mut p)) = root_path(b) {
                p.push(Step::Index);
                out.entry(n).or_default().push(p);
            }
        }
        _ => {}
    });
    out
}

fn root_path(e: &Expr) -> Option<(String, Vec<Step>)> {
    match &e.kind {
        ExprKind::Var(n) => Some((n.clone(), Vec::new())),
        ExprKind::Field(b, f) => root_path(b).map(|(n, mut p)| {
            p.push(Step::Field(f.clone()));
            (n, p)
        }),
        ExprKind::Index(b, _) => root_path(b).map(|(n, mut p)| {
            p.push(Step::Index);
            (n, p)
        }),
        _ => None,
    }
}

// an index known at compile time: a literal or a constant
fn const_index(e: &Expr, consts: &Consts) -> Option<i64> {
    match &e.kind {
        ExprKind::Int(k, ..) => Some(*k),
        ExprKind::Var(n) => match consts.get(n) {
            Some((t, Const::Int(k))) if t.is_int() => Some(*k),
            _ => None,
        },
        _ => None,
    }
}

// visit every expression in a block (pre-order)
fn walk_block(b: &Block, f: &mut dyn FnMut(&Expr)) {
    for s in &b.stmts {
        match s {
            Stmt::Let { init, .. } => walk_expr(init, f),
            Stmt::LetElse(l) => {
                walk_expr(&l.init, f);
                walk_block(&l.els, f);
            }
            Stmt::Assign { target, value, .. } => {
                walk_expr(target, f);
                walk_expr(value, f);
            }
            Stmt::Expr(e) | Stmt::Ended(e) => walk_expr(e, f),
            Stmt::While { cond, body } => {
                walk_expr(cond, f);
                walk_block(body, f);
            }
            Stmt::Loop { body } => walk_block(body, f),
            Stmt::Defer(body, _) => walk_block(body, f),
            Stmt::For { start, end, body, .. } => {
                walk_expr(start, f);
                walk_expr(end, f);
                walk_block(body, f);
            }
            Stmt::ForEach { items, body, .. } => {
                items.iter().for_each(|x| walk_expr(&x.over, f));
                walk_block(body, f);
            }
            Stmt::Return(Some(e), _) => walk_expr(e, f),
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    if let Some(t) = &b.tail {
        walk_expr(t, f);
    }
}

fn walk_expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match &e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) | ExprKind::Var(_) | ExprKind::Otherwise => {}
        ExprKind::Binary(_, l, r) | ExprKind::Index(l, r) => {
            walk_expr(l, f);
            walk_expr(r, f);
        }
        ExprKind::SliceOf(x, a, b) => {
            walk_expr(x, f);
            a.iter().chain(b).for_each(|e| walk_expr(e, f));
        }
        ExprKind::Unary(_, x) | ExprKind::Field(x, _) | ExprKind::Cast(x, _) | ExprKind::Try(x) | ExprKind::AddrOf(x) | ExprKind::ArrayRepeat(x, _) => walk_expr(x, f),
        ExprKind::Call { args, .. } | ExprKind::ArrayLit(args) => args.iter().for_each(|a| walk_expr(a, f)),
        ExprKind::CallPtr(callee, args) => {
            walk_expr(callee, f);
            args.iter().for_each(|a| walk_expr(a, f));
        }
        ExprKind::StructLit { fields, .. } => fields.iter().for_each(|(_, x)| walk_expr(x, f)),
        ExprKind::If { cond, then, els } => {
            walk_expr(cond, f);
            walk_block(then, f);
            if let Some(x) = els {
                walk_expr(x, f);
            }
        }
        ExprKind::Variant(v) => v.fields.iter().for_each(|(_, x)| walk_expr(x, f)),
        ExprKind::Match(on, arms) => {
            walk_expr(on, f);
            arms.iter().for_each(|a| walk_expr(&a.body, f));
        }
        ExprKind::Chain(x, els) => {
            walk_expr(x, f);
            els.iter().for_each(|x| walk_expr(x, f));
        }
        ExprKind::Block(b) => walk_block(b, f),
    }
}

// The bits of an integer literal for a `bits`-wide type (zero-extended, as Cranelift's
// iconst wants), or None if it does not fit. A hex literal is a bit pattern, so
// 0xFFFF_FFFF is -1 as an i32 (C flags and handles); a decimal one must be in range.
fn int_literal(v: i64, bits: u32, signed: bool, digits: Digits) -> Option<i64> {
    let hex = digits != Digits::Decimal;
    if bits == 64 {
        return (signed || hex || v >= 0).then_some(v);
    }
    let (lo, hi) = if signed { (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1) } else { (0, (1i64 << bits) - 1) };
    let ok = (lo..=hi).contains(&v) || (hex && (0..1i64 << bits).contains(&v));
    ok.then_some(v & ((1i64 << bits) - 1))
}

// the type of an integer literal where nothing else decides it
fn own_type(digits: Digits) -> Ty {
    if digits == Digits::Char { Ty::U8 } else { Ty::I64 }
}

// ---------------------------------------------------------------- AST queries

// Is `e` made only of literals without a suffix, so that it takes whatever type its context
// needs? `builtin(name)`: does this name mean the builtin function here? `untyped(name)`: is
// it a `const` without a type? `generic(name)`: is it a struct or an enum with parameters? (`None` takes
// the type that is needed as well.)
fn is_flexible(e: &Expr, builtin: &dyn Fn(&str) -> bool, untyped: &dyn Fn(&str) -> bool, generic: &dyn Fn(&str) -> bool) -> bool {
    let flex = |x: &Expr| is_flexible(x, builtin, untyped, generic);
    match &e.kind {
        ExprKind::Int(_, suf, _) | ExprKind::Float(_, suf) => suf.is_none(),
        ExprKind::Null | ExprKind::Otherwise => true,
        ExprKind::Var(n) => untyped(n),
        ExprKind::Unary(_, x) => flex(x),
        ExprKind::Binary(op, l, r) => {
            let own_type = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or);
            !own_type && flex(l) && flex(r)
        }
        ExprKind::ArrayLit(xs) => xs.iter().all(flex),
        ExprKind::ArrayRepeat(x, _) => flex(x),
        ExprKind::StructLit { name, fields, .. } => generic(name) && fields.iter().all(|f| flex(&f.1)),
        ExprKind::Variant(v) => generic(&v.ty) && v.fields.iter().all(|f| flex(&f.1)),
        ExprKind::Block(b) => b.tail.as_deref().is_some_and(flex),
        ExprKind::Match(_, arms) => arms.iter().all(|a| flex(&a.body)),
        ExprKind::If { then, els, .. } => then.tail.as_deref().is_some_and(flex) && els.as_deref().is_some_and(flex),
        ExprKind::Chain(x, els) => flex(x) && els.as_deref().is_some_and(flex),
        ExprKind::Call { name, type_args, args } => match name.as_str() {
            "size_of" => builtin(name),
            "sqrt" | "abs" | "floor" | "min" | "max" => args.iter().all(flex) && builtin(name),
            "splat" => type_args.is_empty() && args.iter().all(flex) && builtin(name),
            "select" => args.len() == 3 && args[1..].iter().all(flex) && builtin(name),
            _ => false,
        },
        _ => false,
    }
}

fn block_has_return(b: &Block) -> bool {
    b.stmts.iter().any(stmt_has_return) || b.tail.as_deref().is_some_and(expr_has_return)
}

fn stmt_has_return(s: &Stmt) -> bool {
    match s {
        Stmt::Return(..) => true,
        Stmt::Let { init, .. } => expr_has_return(init),
        Stmt::LetElse(l) => expr_has_return(&l.init) || block_has_return(&l.els),
        Stmt::Assign { target, value, .. } => expr_has_return(target) || expr_has_return(value),
        Stmt::Expr(e) | Stmt::Ended(e) => expr_has_return(e),
        Stmt::While { cond, body } => expr_has_return(cond) || block_has_return(body),
        Stmt::Loop { body } => block_has_return(body),
        Stmt::For { start, end, body, .. } => expr_has_return(start) || expr_has_return(end) || block_has_return(body),
        Stmt::ForEach { items, body, .. } => items.iter().any(|x| expr_has_return(&x.over)) || block_has_return(body),
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Defer(..) => false, // (a `defer` cannot return)
    }
}

fn expr_has_return(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Str(_) | ExprKind::Var(_) | ExprKind::Otherwise => false,
        ExprKind::Binary(_, l, r) | ExprKind::Index(l, r) => expr_has_return(l) || expr_has_return(r),
        ExprKind::SliceOf(x, a, b) => expr_has_return(x) || a.iter().chain(b).any(|e| expr_has_return(e)),
        ExprKind::Unary(_, x) | ExprKind::Field(x, _) | ExprKind::Cast(x, _) | ExprKind::AddrOf(x) | ExprKind::ArrayRepeat(x, _) => expr_has_return(x),
        ExprKind::Try(_) => true,
        ExprKind::Call { args, .. } | ExprKind::ArrayLit(args) => args.iter().any(expr_has_return),
        ExprKind::CallPtr(callee, args) => expr_has_return(callee) || args.iter().any(expr_has_return),
        ExprKind::StructLit { fields, .. } => fields.iter().any(|(_, x)| expr_has_return(x)),
        ExprKind::If { cond, then, els } => expr_has_return(cond) || block_has_return(then) || els.as_deref().is_some_and(expr_has_return),
        ExprKind::Variant(v) => v.fields.iter().any(|(_, x)| expr_has_return(x)),
        ExprKind::Match(on, arms) => expr_has_return(on) || arms.iter().any(|a| expr_has_return(&a.body)),
        ExprKind::Chain(x, els) => expr_has_return(x) || els.as_deref().is_some_and(expr_has_return),
        ExprKind::Block(b) => block_has_return(b),
    }
}
