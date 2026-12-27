// The syntax tree of mame, the script language of mame.k. It lies in an arena.
use "mame_lexer.k";

enum Un { Neg, Not }
enum Bin { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge }

enum ExprKind {
    Nil, Bool(bool), Num(f64),
    Global(i32),                            // a name; where its value is
    Unary(Un, *Expr),
    Binary(Bin, *Expr, *Expr),
    And(*Expr, *Expr), Or(*Expr, *Expr),
    Call(*Expr, [*Expr]),
}
struct Expr { kind: ExprKind, pos: Pos, depth: i32 }    // depth: of the tree below it

enum StmtKind {
    Expr(*Expr),
    Let(*Expr, *Expr),                      // the name (as an expression) and its value
    Set(*Expr, *Expr),                      // a = b
    Change(*Expr, Bin, *Expr),              // a += b
}
struct Stmt { kind: StmtKind, pos: Pos }
