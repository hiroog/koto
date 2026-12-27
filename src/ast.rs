// Syntax tree. Kept deliberately small: every node maps to an obvious piece of machine code.
use crate::lexer::{Digits, Pos};
use crate::names::Link;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub enum TypeAst {
    Named(String, Pos),
    // `Option<i64>`: an enum or a struct with these types for its parameters (boxed: a type is part of
    // every `Expr`, so its size counts)
    Of(Box<(String, Vec<TypeAst>, Pos)>),
    Ptr(Box<TypeAst>),
    // `fn(i64, i32) -> i64`: address of a function with the platform C calling convention
    Fn(Vec<TypeAst>, Option<Box<TypeAst>>),
    // `[T; N]`: N elements of T, back to back (as in C); N is a constant expression
    Array(Box<TypeAst>, Box<Expr>),
    List(Box<TypeAst>),  // `Vec<T>`: an array that grows
    Slice(Box<TypeAst>), // `[T]`: the address of some T back to back, and how many
    Never, // `!`, only after `->`: the function does not return
    Unit,  // `()`, only for a parameter: `Result<(), E>`
}

// `struct NAME[<T, U>] { a: T, b: U }`; with parameters it is a different struct for every list
// of types
#[derive(Debug, Clone)]
pub struct StructDef {
    pub name: String,
    pub params: Vec<String>,
    pub fields: Vec<(String, TypeAst)>,
    pub opaque: bool, // `struct X;`: only pointers to it can be used
    pub pos: Pos,
}

// `enum NAME[<T, U>] [: tag type] { A, B = 5, C(T, T), D { x: T } }`: one of these, with its
// values. With parameters it is a different enum for every list of types.
#[derive(Debug, Clone)]
pub struct EnumDef {
    pub name: String,
    pub params: Vec<String>,
    pub tag: Option<TypeAst>,
    pub variants: Vec<VariantDef>,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<(String, TypeAst)>, // those of `C(T, T)` are called 0 and 1
    pub value: Option<Expr>,            // the number in the tag
    pub pos: Pos,
}

// How the values of a variant are written: `A`, `C(..)`, `D { .. }`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Unit,
    Tuple,
    Named,
}

// `Enum::Variant`, `Enum::Variant(a, b)`, `Enum::Variant { x: a, .. }`; also `Vec<i32>::new()`
#[derive(Debug, Clone)]
pub struct VariantLit {
    pub ty: String,            // of `Vec<i32>::new()`: `Vec<T>`, which is the name of no enum
    pub list: Option<TypeAst>, // `Vec<i32>`
    pub name: String,
    pub form: Form,
    pub fields: Vec<(String, Expr)>,
    pub rest: bool, // ends with `..` (other fields are zero)
}

// `pattern => body`
#[derive(Debug, Clone)]
pub struct Arm {
    pub pat: Pattern,
    pub pos: Pos,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Any,                     // `_`
    Else,                    // the `else` of an `if let`: like `_`, but it may be left with nothing to take
    Name(String, bool),      // `x`, `mut x` (true): inside a variant; a constant if `x` is one
    Value(Expr),             // a constant
    Range(Expr, Expr, bool), // `a..b`, `a..=b` (true)
    Variant(VariantPat),
    Or(Vec<(Pattern, Pos)>), // `a | b`
}

// like VariantLit, with patterns for the values
#[derive(Debug, Clone)]
pub struct VariantPat {
    pub ty: String,
    pub name: String,
    pub form: Form,
    pub fields: Vec<(String, Pattern, Pos)>,
    pub rest: bool, // ends with `..` (other fields are left out)
}

impl Pattern {
    // visit the names in it, and whether they are `mut`
    pub fn names(&self, f: &mut dyn FnMut(&str, bool)) {
        match self {
            Pattern::Name(n, mutable) => f(n, *mutable),
            Pattern::Variant(v) => v.fields.iter().for_each(|x| x.1.names(f)),
            Pattern::Or(ps) => ps.iter().for_each(|x| x.0.names(f)),
            Pattern::Any | Pattern::Else | Pattern::Value(_) | Pattern::Range(..) => {}
        }
    }
}

// `type NAME = T;`: another name for a type
#[derive(Debug, Clone)]
pub struct TypeDef {
    pub name: String,
    pub ty: TypeAst,
    pub pos: Pos,
}

// Lines are counted through all files, so that one number says the file as well: a file has
// the lines from `before` + 1 on.
#[derive(Debug)]
pub struct SourceFile {
    pub path: String,
    pub before: u32,
    pub lines: u32,
}

// what the code is for
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Windows, // Win64, COFF
    Linux,   // x86-64: System V, ELF
}

impl Target {
    // as it is written in a `use` and after `--target=`
    pub fn named(name: &str) -> Result<Target, String> {
        match name {
            "windows" => Ok(Target::Windows),
            "linux" => Ok(Target::Linux),
            _ => Err(format!("unknown target `{name}`: there are `windows` and `linux`")),
        }
    }
}

// `use "file.k";`: what is in a file next to this one. `from "a.h", ..`: `koto bind`
// writes that file, from these C headers. `as name`: what is in it is called `name::..`.
// `for linux`: only when the code is for Linux; otherwise it is as if the line were not there.
#[derive(Debug)]
pub struct UseDef {
    pub path: String,
    pub alias: Option<String>,
    pub headers: Vec<String>,
    pub target: Option<Target>, // None: for all
    pub pos: Pos,
}

impl UseDef {
    pub fn is_for(&self, target: Target) -> bool {
        self.target.is_none_or(|t| t == target)
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub mutable: bool,
    pub ty: TypeAst,
}

#[derive(Debug)]
pub struct FnDef {
    pub inline: bool,
    // `extern fn name(..) { body }`: defined in koto, but with the platform C calling
    // convention, so C code (e.g. Windows) can call it through a function pointer
    pub c_abi: bool,
    pub name: String,
    pub types: Vec<String>, // `fn f<T, U>(..)`: a function of its own for every list of types
    pub params: Vec<Param>,
    pub ret: Option<TypeAst>,
    pub body: Block,
    pub pos: Pos,
}

// `extern ["lib"] fn name(params) -> ret;` — a C function (lib: DLL / import library name)
#[derive(Debug, Clone)]
pub struct ExternDef {
    pub lib: Option<String>,
    pub name: String, // `memcpy`, or `arena::memcpy` (see names.rs)
    pub params: Vec<Param>,
    pub ret: Option<TypeAst>,
    pub pos: Pos,
}

impl ExternDef {
    // its name in C
    pub fn symbol(&self) -> &str {
        self.name.rsplit("::").next().unwrap()
    }
}

// `const NAME: T = constant expression;`, or without a type `const NAME = literals;`, which has
// the type that its literals would have where it is used
#[derive(Debug)]
pub struct ConstDef {
    pub name: String,
    pub ty: Option<TypeAst>,
    pub value: Expr,
    pub pos: Pos,
}

// `static [mut] name: T [= constant];`: one object in the program's data section
#[derive(Debug)]
pub struct StaticDef {
    pub name: String,
    pub mutable: bool,
    pub ty: TypeAst,
    pub init: Option<Expr>, // None: zeros
    pub pos: Pos,
}

#[derive(Debug, Default)]
pub struct Program {
    pub uses: Vec<UseDef>,
    pub files: Vec<SourceFile>, // by Pos::file: the program, then the files that are used
    pub links: Vec<Vec<Link>>,  // for each file: those that it uses
    pub types: Vec<TypeDef>,
    pub consts: Vec<ConstDef>,
    pub statics: Vec<StaticDef>,
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    pub fns: Vec<FnDef>,
    pub externs: Vec<ExternDef>,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem,
    Eq, Ne, Lt, Le, Gt, Ge,
    And, Or,
    BitAnd, BitOr, BitXor, Shl, Shr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let { name: String, mutable: bool, ty: Option<TypeAst>, init: Expr, pos: Pos },
    LetElse(Box<LetElse>),
    Assign { target: Expr, op: Option<BinOp>, value: Expr, pos: Pos },
    Expr(Expr),
    Ended(Expr), // `if`, `match` or `{ .. }`, and the next statement starts with `-`, `&` or `[`: no value
    While { cond: Expr, body: Block },
    Loop { body: Block },
    // rev: `for rev ..`, from the last one to the first
    For { rev: bool, var: String, start: Expr, end: Expr, body: Block, pos: Pos },
    ForEach { rev: bool, items: Vec<ForItem>, body: Block, pos: Pos }, // `for x in xs, mut y in ys, i in 0.. {}`
    Break(Pos),
    Continue(Pos),
    Return(Option<Expr>, Pos),
    Defer(Rc<Block>, Pos), // `defer x;`, `defer { .. }`: runs when the block that it is in is left
}

// `let pattern [: T] = init else { .. };`: names for the values in it, which the rest of the
// block uses; the `else` does not go on
#[derive(Debug, Clone)]
pub struct LetElse {
    pub pat: Pattern,
    pub pat_pos: Pos,
    pub ty: Option<TypeAst>,
    pub init: Expr,
    pub els: Block,
    pub els_pos: Pos,
    pub pos: Pos,
}

// One name of a `for` over elements: `[mut] name in slice`, or a number that goes along,
// `name in start..`.
#[derive(Debug, Clone)]
pub struct ForItem {
    pub name: String,
    pub mutable: bool,
    pub over: Expr, // `x[..]` for the elements of x, or the start of a number
    pub number: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(i64, Option<String>, Digits), // value, suffix
    Float(f64, Option<String>),
    Bool(bool),
    Null, // the zero address; its pointer type comes from the context
    Str(Vec<u8>),
    Var(String),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Call { name: String, type_args: Vec<TypeAst>, args: Vec<Expr> }, // `name::<T, U>(args)`
    CallPtr(Box<Expr>, Vec<Expr>), // `expr(args)`: call the function pointer an expression gives
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    SliceOf(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>), // x[a..b]; without a: from 0, without b: to the end
    StructLit { name: String, fields: Vec<(String, Expr)>, rest: bool }, // rest: ends with `..` (other fields are zero)
    Variant(Box<VariantLit>),
    Cast(Box<Expr>, TypeAst),
    If { cond: Box<Expr>, then: Block, els: Option<Box<Expr>> },
    Match(Box<Expr>, Vec<Arm>),
    // `if a && let P = x && b { .. } else { .. }`: the conditions as `if` and `match` inside of each
    // other, where `Otherwise` leaves them for the `else` (there is only one, and it sees no names of theirs)
    Chain(Box<Expr>, Option<Box<Expr>>),
    Otherwise,
    Block(Block),
    Try(Box<Expr>),                // `x?`: the value in an `Option` or `Result`; without one, return
    AddrOf(Box<Expr>),             // &place
    ArrayLit(Vec<Expr>),           // [a, b, c]
    ArrayRepeat(Box<Expr>, Box<Expr>), // [x; N], N constant
}

// `Some`, `None`, `Ok` and `Err` are always the variants of these enums, as if they were keywords
pub fn owner(word: &str) -> Option<&'static str> {
    match word {
        "Some" | "None" => Some("Option"),
        "Ok" | "Err" => Some("Result"),
        _ => None,
    }
}

impl EnumDef {
    // as it is written; the variants of `Option` and `Result` need no name before them
    pub fn variant_name(&self, v: &VariantDef) -> String {
        if owner(&v.name) == Some(&self.name) { v.name.clone() } else { format!("{}::{}", self.name, v.name) }
    }
}

impl Program {
    pub fn add_file(&mut self, path: String, src: &str) {
        let before = self.files.last().map_or(0, |f| f.before + f.lines);
        self.files.push(SourceFile { path, before, lines: src.matches('\n').count() as u32 + 1 });
    }

    // the number of a line, counted through all files
    pub fn line(&self, pos: Pos) -> u32 {
        self.files[pos.file as usize].before + pos.line
    }

    // where `x` is, as an error at `from` says it
    pub fn place(&self, x: Pos, from: Pos) -> String {
        match x.file == from.file {
            true => format!("on line {}", x.line),
            false => format!("in {}:{}", self.files[x.file as usize].path, x.line),
        }
    }

    // take over all that `p` defines
    pub fn append(&mut self, p: &mut Program) {
        self.types.append(&mut p.types);
        self.consts.append(&mut p.consts);
        self.statics.append(&mut p.statics);
        self.structs.append(&mut p.structs);
        self.enums.append(&mut p.enums);
        self.externs.append(&mut p.externs);
        self.fns.append(&mut p.fns);
    }
}
