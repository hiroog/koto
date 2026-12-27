// The syntax tree that parser.k makes: the types of src/ast.rs, with the same names and in the same order.
// Everything lies in one arena, so a tree is good until that is released. Expressions and
// types are always behind a pointer; a list is a slice (`add` in parser.k makes it longer).
use "lexer.k";

enum Type {
    Named([u8], Pos),
    Of([u8], [*Type], Pos),             // Option<i64>
    Ptr(*Type),
    Fn([*Type], Option<*Type>),         // fn(i64, i32) -> i64
    Array(*Type, *Expr),                // [T; N]
    List(*Type),                        // Vec<T>
    Slice(*Type),                       // [T]
    Never,                              // !, only after `->`
    Unit,                               // (), only for a parameter: Result<(), E>
}

struct Field { name: [u8], ty: *Type }

struct StructDef { name: [u8], params: [[u8]], fields: [Field], opaque: bool, pos: Pos }        // opaque: `struct X;`

struct EnumDef { name: [u8], params: [[u8]], tag: Option<*Type>, variants: [VariantDef], pos: Pos }
struct VariantDef { name: [u8], fields: [Field], value: Option<*Expr>, pos: Pos }               // the fields of C(T, T) are called 0 and 1

enum Form { Unit, Tuple, Named }        // how the values of a variant are written: A, C(..), D { .. }

struct FieldValue { name: [u8], value: *Expr }
// `Enum::Variant ..`; also `Vec<i32>::new()`: `list` is the `Vec<i32>`, and `ty` is `Vec<T>`, which is the name of no enum
struct VariantLit { ty: [u8], list: Option<*Type>, name: [u8], form: Form, fields: [FieldValue], rest: bool }        // rest: ends with `..`

struct Arm { pat: Pattern, pos: Pos, body: *Expr }

enum Pattern {
    Any,                                // _
    Else,                               // the `else` of an `if let`
    Name([u8], bool),                   // x, mut x (true)
    Value(*Expr),                       // a constant
    Range(*Expr, *Expr, bool),          // a..b, a..=b (true)
    Variant(*VariantPat),
    Or([OnePattern]),                   // a | b
}
struct OnePattern { pat: Pattern, pos: Pos }
struct FieldPattern { name: [u8], pat: Pattern, pos: Pos }
struct VariantPat { ty: [u8], name: [u8], form: Form, fields: [FieldPattern], rest: bool }

struct TypeDef { name: [u8], ty: *Type, pos: Pos }
enum Target { Windows, Linux }                  // what the code is for
struct UseDef { path: [u8], alias: Option<[u8]>, headers: [[u8]], target: Option<Target>, pos: Pos }        // use "path" as alias from "a.h", .. for linux;
struct Param { name: [u8], mutable: bool, ty: *Type }

// c_abi: `extern fn name(..) { .. }`
struct FnDef { inlined: bool, c_abi: bool, name: [u8], types: [[u8]], params: [Param], ret: Option<*Type>, body: Block, pos: Pos }
struct ExternDef { lib: Option<[u8]>, name: [u8], params: [Param], ret: Option<*Type>, pos: Pos }
struct ConstDef { name: [u8], ty: Option<*Type>, value: *Expr, pos: Pos }
struct StaticDef { name: [u8], mutable: bool, ty: *Type, init: Option<*Expr>, pos: Pos }        // no init: zeros

// Lines are counted through all files: a file has the lines from `before` + 1 on.
struct SourceFile { path: [u8], before: u32, lines: u32 }

// what a file has from one `use`
struct Link { file: u32, alias: Option<[u8]> }          // Pos.file, or NOT_READ
const NOT_READ: u32 = 0xFFFFFFFF;                       // the file that `koto bind` is about to write

// what one file defines, or (load.k) all files of a program
struct Program {
    uses: [UseDef],
    files: [SourceFile],                // by Pos.file: the program, then the files that are used
    links: [[Link]],                    // for each file: those that it uses
    types: [TypeDef],
    consts: [ConstDef],
    statics: [StaticDef],
    structs: [StructDef],
    enums: [EnumDef],
    fns: [FnDef],
    externs: [ExternDef],
}

struct Block { stmts: [Stmt], tail: Option<*Expr> }

enum BinOp { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge, And, Or, BitAnd, BitOr, BitXor, Shl, Shr }
enum UnOp { Neg, Not }

enum Stmt {
    Let { name: [u8], mutable: bool, ty: Option<*Type>, init: *Expr, pos: Pos },
    LetElse(*LetElse),
    Assign { target: *Expr, op: Option<BinOp>, value: *Expr, pos: Pos },
    Expr(*Expr),
    Ended(*Expr),                       // if, match or { .. } before a statement that starts with -, & or [: no value
    While { cond: *Expr, body: Block },
    Loop { body: Block },
    // rev: `for rev ..`, from the last one to the first
    For { rev: bool, var: [u8], start: *Expr, end: *Expr, body: Block, pos: Pos },
    ForEach { rev: bool, items: [ForItem], body: Block, pos: Pos },
    Break(Pos),
    Continue(Pos),
    Return(Option<*Expr>, Pos),
    Defer(*Block, Pos),
}

// let pat: ty = init else { .. };
struct LetElse { pat: Pattern, pat_pos: Pos, ty: Option<*Type>, init: *Expr, els: Block, els_pos: Pos, pos: Pos }

// [mut] name in over[..], or name in over.. (number)
struct ForItem { name: [u8], mutable: bool, over: *Expr, number: bool, pos: Pos }

struct Expr { kind: ExprKind, pos: Pos }

enum ExprKind {
    Int(i64, Option<Num>, Digits),
    Float(f64, Option<Num>),
    Bool(bool),
    Null,
    Str([u8]),
    Var([u8]),
    Binary(BinOp, *Expr, *Expr),
    Unary(UnOp, *Expr),
    Call { name: [u8], type_args: [*Type], args: [*Expr] },     // name::<T, U>(args)
    CallPtr(*Expr, [*Expr]),                                    // expr(args)
    Field(*Expr, [u8]),
    Index(*Expr, *Expr),
    SliceOf(*Expr, Option<*Expr>, Option<*Expr>),               // x[a..b]
    StructLit { name: [u8], fields: [FieldValue], rest: bool },
    Variant(*VariantLit),
    Cast(*Expr, *Type),
    If { cond: *Expr, then: Block, els: Option<*Expr> },
    Match(*Expr, [Arm]),
    // if a && let P = x && b { .. } else { .. }: the conditions as `if` and `match` inside of each other, where
    // `Otherwise` leaves them for the `else` (there is only one, and it sees no names of theirs)
    Chain(*Expr, Option<*Expr>),
    Otherwise,
    Block(Block),
    Try(*Expr),                                                 // x?
    AddrOf(*Expr),
    ArrayLit([*Expr]),
    ArrayRepeat(*Expr, *Expr),                                  // [x; N]
}

// Some, None, Ok and Err are always the variants of these enums, as if they were keywords
fn owner(word: [u8]) -> Option<[u8]> {
    match word {
        "Some" | "None" => Some("Option"),
        "Ok" | "Err" => Some("Result"),
        _ => None,
    }
}
