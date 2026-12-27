// The syntax tree of mame, the script language of mame.k. It lies in an arena.
use "mame_lexer.k";

enum Un { Neg, Not }
enum Bin { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge }

enum ExprKind {
    Nil, Bool(bool), Num(f64), Str([u8]),
    Global(i32),                            // a name: where its value is
    Local(*Var),                            // one of this function
    Up(i32),                                // one of a function around this one: which of the `ups` of this function
    Unary(Un, *Expr),
    Binary(Bin, *Expr, *Expr),
    And(*Expr, *Expr), Or(*Expr, *Expr),
    Call(*Expr, [*Expr]),
    Fn(*FnDef),
    List([*Expr]),
    Dict([*Expr]),                          // a key, its value, the next key, ..
    Index(*Expr, *Expr),                    // a[i], and a.name, which is a["name"]
    Slice(*Expr, *Expr, *Expr),             // a[i..k]; the last two can be null
}
// A variable in a function or in a block. captured: a function inside uses it, so it can live longer than the block.
struct Var { name: [u8], slot: i32, captured: bool }
// What a function uses of those around it: a variable of the next one (or null), or one of the `ups` of that.
struct Up { local: *Var, up: i32 }
struct FnDef { name: [u8], params: [*Var], ups: [Up], body: [Stmt], pos: Pos }

struct Expr { kind: ExprKind, pos: Pos, depth: i32 }    // depth: of the tree below it

enum StmtKind {
    Expr(*Expr),
    Let(*Expr, *Expr),                      // the name (as an expression) and its value
    Set(*Expr, *Expr),                      // a = b
    Change(*Expr, Bin, *Expr),              // a += b
    Fn(*Expr, *FnDef),                      // a function with a name
    Block([Stmt]),
    If(*Expr, *Stmt, *Stmt),                // the last one can be null
    While(*Expr, *Stmt),
    Range(*Var, *Expr, *Expr, *Stmt),       // for i in a..b { }
    Each(*Var, *Var, *Expr, *Stmt),         // for k, x in a { }; the first one is null in for x in a { }
    Break, Continue,
    Return(*Expr),                          // or null
}
struct Stmt { kind: StmtKind, pos: Pos }
