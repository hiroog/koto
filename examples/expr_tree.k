// A syntax tree: parses a line like `2 * (3 + x)`, prints the tree, evaluates it, and simplifies it.
// The nodes are the variants of one enum, and every function on the tree is one `match`.
// The nodes lie in an arena (arena.k): no function has to know which ones are not needed any more, also not after
// an error, and at the end all are given back at once.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
use "arena.k";

enum Op { Add, Sub, Mul, Div }

enum Expr {
    Num(f64),
    X,
    Neg(*Expr),
    Binary(Op, *Expr, *Expr),
}

// ---- parser: one function per level. An `Err` says where the text is wrong, and `?` hands it on.

struct Parser { text: *u8, at: i64, nodes: *Arena }

enum Fault { NoValue(i64), NoBracket(i64), Rest(i64) }     // the place in the text

// the next character that is not a space (0 at the end)
fn peek(p: *Parser) -> u8 {
    while p.text[p.at] == ' ' { p.at += 1; }
    p.text[p.at]
}

fn sum(p: *Parser) -> Result<*Expr, Fault> {
    let mut left = product(p)?;
    loop {
        let op = match peek(p) {
            '+' => Op::Add,
            '-' => Op::Sub,
            _ => return Ok(left),
        };
        p.at += 1;
        left = keep_one(p.nodes, Expr::Binary(op, left, product(p)?));
    }
}

fn product(p: *Parser) -> Result<*Expr, Fault> {
    let mut left = factor(p)?;
    loop {
        let op = match peek(p) {
            '*' => Op::Mul,
            '/' => Op::Div,
            _ => return Ok(left),
        };
        p.at += 1;
        left = keep_one(p.nodes, Expr::Binary(op, left, factor(p)?));
    }
}

fn factor(p: *Parser) -> Result<*Expr, Fault> {
    match peek(p) {
        '0'..='9' => Ok(number(p)),
        'x' => { p.at += 1; Ok(keep_one(p.nodes, Expr::X)) }
        '-' => { p.at += 1; Ok(keep_one(p.nodes, Expr::Neg(factor(p)?))) }
        '(' => {
            p.at += 1;
            let e = sum(p)?;
            if peek(p) != ')' { return Err(Fault::NoBracket(p.at)); }
            p.at += 1;
            Ok(e)
        }
        _ => Err(Fault::NoValue(p.at)),
    }
}

fn number(p: *Parser) -> *Expr {
    let mut n = 0.0;
    loop {
        match p.text[p.at] {
            '0'..='9' => n = n * 10.0 + ((p.text[p.at] - '0') as f64),
            _ => return keep_one(p.nodes, Expr::Num(n)),
        }
        p.at += 1;
    }
}

fn parse(nodes: *Arena, text: *u8) -> Result<*Expr, Fault> {
    let mut p = Parser { text: text, at: 0, nodes: nodes };
    let e = sum(&p)?;
    if peek(&p) == 0 { Ok(e) } else { Err(Fault::Rest(p.at)) }
}

fn simplified(text: *u8) {
    let mut nodes = Arena { .. };
    defer free_all(&nodes);
    match parse(&nodes, text) {
        Ok(e) => print_tree(simplify(&nodes, e)),
        Err(Fault::NoValue(at)) => print("{}: a value is missing at {}", text, at),
        Err(Fault::NoBracket(at)) => print("{}: a `)` is missing at {}", text, at),
        Err(Fault::Rest(at)) => print("{}: more text at {}", text, at),
    }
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

// 1 * a = a, 0 + a = a, -(-a) = a, and what has no x in it is computed
fn simplify(nodes: *Arena, e: *Expr) -> *Expr {
    let s = match e {
        Expr::Num(_) | Expr::X => return e,
        Expr::Neg(a) => keep_one(nodes, Expr::Neg(simplify(nodes, a))),
        Expr::Binary(op, a, b) => keep_one(nodes, Expr::Binary(op, simplify(nodes, a), simplify(nodes, b))),
    };
    match s {
        Expr::Neg(Expr::Num(_)) | Expr::Binary(_, Expr::Num(_), Expr::Num(_)) => keep_one(nodes, Expr::Num(eval(s, 0.0))),
        Expr::Neg(Expr::Neg(a)) => a,
        Expr::Binary(Op::Add, a, b) => if is(a, 0.0) { b } else if is(b, 0.0) { a } else { s },
        Expr::Binary(Op::Mul, a, b) => if is(a, 1.0) { b } else if is(b, 1.0) { a } else { s },
        Expr::Binary(Op::Sub, a, b) => if is(b, 0.0) { a } else { s },
        Expr::Binary(Op::Div, a, b) => if is(b, 1.0) { a } else { s },
        _ => s,
    }
}

// one line for each node, with a line break before it
fn show(out: *Vec<u8>, e: *Expr, depth: i64) {
    out.push('\n');
    for _ in 0..depth { out.append("  "); }
    match e {
        Expr::Num(n) => out.format("{}", n),
        Expr::X => out.append("x"),
        Expr::Neg(a) => { out.append("neg"); show(out, a, depth + 1); }
        Expr::Binary(op, a, b) => {
            out.append(match op { Op::Add => "add", Op::Sub => "sub", Op::Mul => "mul", Op::Div => "div" });
            show(out, a, depth + 1);
            show(out, b, depth + 1);
        }
    }
}

fn print_tree(e: *Expr) {
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    show(&out, e, 0);
    print(out[1..]);
}

fn main() {
    let mut nodes = Arena { .. };
    defer free_all(&nodes);
    let Ok(e) = parse(&nodes, "2 * (3 + x) - -4 / 8") else { return; };
    print_tree(e);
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

    simplified("(3 - 2) * x + (4 - 2 * 2)");        //= x
    simplified("-(-x / 1)");                        //= x
    simplified("x / (1 + 1)");
    //= div
    //=   x
    //=   2
    simplified("2 * (3 + ) - 1");                   //= 2 * (3 + ) - 1: a value is missing at 9
    simplified("2 * (3 + x");                       //= 2 * (3 + x: a `)` is missing at 10
    simplified("2 3");                              //= 2 3: more text at 2
}
