// A syntax tree: parses a line like `2 * (3 + x)`, prints the tree, evaluates it, and simplifies it.
// The nodes are the variants of one enum, and every function on the tree is one `match`.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
enum Op { Add, Sub, Mul, Div }

enum Expr {
    Num(f64),
    X,
    Neg(*Expr),
    Binary(Op, *Expr, *Expr),
}

fn node(e: Expr) -> *Expr {
    let p = alloc::<Expr>(1);
    p[0] = e;
    p
}

// ---- parser: one function per level

struct Parser { text: *u8, at: i64 }

// the next character that is not a space (0 at the end)
fn peek(p: *Parser) -> u8 {
    while p.text[p.at] == 32 { p.at += 1; }
    p.text[p.at]
}

fn sum(p: *Parser) -> *Expr {
    let mut left = product(p);
    loop {
        let op = match peek(p) {
            43 => Op::Add,
            45 => Op::Sub,
            _ => return left,
        };
        p.at += 1;
        left = node(Expr::Binary(op, left, product(p)));
    }
}

fn product(p: *Parser) -> *Expr {
    let mut left = factor(p);
    loop {
        let op = match peek(p) {
            42 => Op::Mul,
            47 => Op::Div,
            _ => return left,
        };
        p.at += 1;
        left = node(Expr::Binary(op, left, factor(p)));
    }
}

fn factor(p: *Parser) -> *Expr {
    let c = peek(p);
    if c >= 48 && c <= 57 { return number(p); }
    p.at += 1;
    match c {
        45 => node(Expr::Neg(factor(p))),           // -
        40 => {                                     // ( .. )
            let e = sum(p);
            peek(p);
            p.at += 1;
            e
        }
        _ => node(Expr::X),
    }
}

fn number(p: *Parser) -> *Expr {
    let mut n = 0.0;
    loop {
        match p.text[p.at] {
            48..=57 => n = n * 10.0 + ((p.text[p.at] - 48) as f64),
            _ => return node(Expr::Num(n)),
        }
        p.at += 1;
    }
}

fn parse(text: *u8) -> *Expr {
    let mut p = Parser { text: text, at: 0 };
    sum(&p)
}

// ---- what is done with the tree

fn eval(e: *Expr, x: f64) -> f64 {
    match e {
        Expr::Num(n) => n,
        Expr::X => x,
        Expr::Neg(a) => -eval(a, x),
        Expr::Binary(op, a, b) => {
            let l = eval(a, x);
            let r = eval(b, x);
            match op {
                Op::Add => l + r,
                Op::Sub => l - r,
                Op::Mul => l * r,
                Op::Div => l / r,
            }
        }
    }
}

fn is(e: *Expr, value: f64) -> bool { match e { Expr::Num(n) => n == value, _ => false } }

// 1 * a = a, 0 + a = a, and what has no x in it is computed
fn simplify(e: *Expr) -> *Expr {
    match e {
        Expr::Num(_) | Expr::X => e,
        Expr::Neg(a) => {
            let s = simplify(a);
            match s { Expr::Num(n) => node(Expr::Num(-n)), _ => node(Expr::Neg(s)) }
        }
        Expr::Binary(op, a, b) => {
            let l = simplify(a);
            let r = simplify(b);
            let s = node(Expr::Binary(op, l, r));
            match l { Expr::Num(_) => match r { Expr::Num(_) => return node(Expr::Num(eval(s, 0.0))), _ => {} }, _ => {} }
            match op {
                Op::Add => if is(l, 0.0) { r } else if is(r, 0.0) { l } else { s },
                Op::Mul => if is(l, 1.0) { r } else if is(r, 1.0) { l } else { s },
                Op::Sub => if is(r, 0.0) { l } else { s },
                Op::Div => if is(r, 1.0) { l } else { s },
            }
        }
    }
}

fn show(e: *Expr, depth: i64) {
    let indent = "            "[12 - depth * 2..12].ptr;
    match e {
        Expr::Num(n) => print("{}{}", indent, n),
        Expr::X => print("{}x", indent),
        Expr::Neg(a) => { print("{}neg", indent); show(a, depth + 1); }
        Expr::Binary(op, a, b) => {
            print("{}{}", indent, match op { Op::Add => "add", Op::Sub => "sub", Op::Mul => "mul", Op::Div => "div" });
            show(a, depth + 1);
            show(b, depth + 1);
        }
    }
}

fn main() {
    let e = parse("2 * (3 + x) - -4 / 8");
    show(e, 0);
    //= sub
    //=   mul
    //=     2
    //=     add
    //=       3
    //=       x
    //=   div
    //=     neg
    //=       4
    //=     8
    print(eval(e, 0.0));                            //= 6.5
    print(eval(e, 10.0));                           //= 26.5

    show(simplify(parse("(3 - 2) * x + (4 - 2 * 2)")), 0);          //= x
    show(simplify(parse("x / (1 + 1)")), 0);
    //= div
    //=   x
    //=   2
}
