// Prints the tokens of koto files, one on a line: where it is, what it is, and its value.
//   koto self\lex.k -- examples\window.k
//   koto self\lex.k -- --time 200 examples\window.k       (reads them 200 times and says how long the best took)
// tests/lexer.rs compares this with what src/lexer.rs gives.
use "lexer.k";
use "../examples/file.k";
use "../examples/arena.k";

fn name_of(t: Tok) -> [u8] {
    match t {
        Tok::Ident(_) => "Ident", Tok::Int(_, _, _) => "Int", Tok::Float(_, _) => "Float", Tok::Str(_) => "Str",
        Tok::Fn => "Fn", Tok::Inline => "Inline", Tok::Extern => "Extern", Tok::Const => "Const", Tok::Static => "Static",
        Tok::Let => "Let", Tok::Mut => "Mut", Tok::Struct => "Struct", Tok::Enum => "Enum", Tok::Match => "Match",
        Tok::If => "If", Tok::Else => "Else", Tok::While => "While", Tok::Loop => "Loop", Tok::For => "For", Tok::In => "In",
        Tok::Break => "Break", Tok::Continue => "Continue", Tok::Return => "Return", Tok::Defer => "Defer", Tok::As => "As",
        Tok::True => "True", Tok::False => "False", Tok::Null => "Null",
        Tok::LParen => "LParen", Tok::RParen => "RParen", Tok::LBrace => "LBrace", Tok::RBrace => "RBrace",
        Tok::LBracket => "LBracket", Tok::RBracket => "RBracket",
        Tok::Comma => "Comma", Tok::Semi => "Semi", Tok::Colon => "Colon", Tok::ColonColon => "ColonColon",
        Tok::Arrow => "Arrow", Tok::FatArrow => "FatArrow", Tok::Dot => "Dot", Tok::DotDot => "DotDot", Tok::DotDotEq => "DotDotEq",
        Tok::Plus => "Plus", Tok::Minus => "Minus", Tok::Star => "Star", Tok::Slash => "Slash", Tok::Percent => "Percent",
        Tok::Eq => "Eq", Tok::EqEq => "EqEq", Tok::Ne => "Ne", Tok::Lt => "Lt", Tok::Le => "Le", Tok::Gt => "Gt", Tok::Ge => "Ge",
        Tok::AndAnd => "AndAnd", Tok::OrOr => "OrOr", Tok::Bang => "Bang", Tok::Question => "Question",
        Tok::Amp => "Amp", Tok::Pipe => "Pipe", Tok::Caret => "Caret", Tok::Shl => "Shl", Tok::Shr => "Shr",
        Tok::PlusEq => "PlusEq", Tok::MinusEq => "MinusEq", Tok::StarEq => "StarEq", Tok::SlashEq => "SlashEq",
        Tok::Eof => "Eof",
    }
}

fn suffix_name(n: Option<Num>) -> [u8] {
    let Some(n) = n else { return "-"; };
    match n {
        Num::I8 => "i8", Num::I16 => "i16", Num::I32 => "i32", Num::I64 => "i64",
        Num::U8 => "u8", Num::U16 => "u16", Num::U32 => "u32", Num::U64 => "u64",
        Num::F32 => "f32", Num::F64 => "f64",
    }
}

fn show(out: *Vec<u8>, t: Token) {
    out.format("{}:{} {}", t.pos.line, t.pos.col, name_of(t.tok));
    match t.tok {
        Tok::Ident(s) => out.format(" {}", s),
        Tok::Int(n, suffix, digits) => {
            let how: [u8] = match digits { Digits::Decimal => "Decimal", Digits::Hex => "Hex", Digits::Char => "Char" };
            out.format(" {} {} {}", n, suffix_name(suffix), how);
        }
        Tok::Float(x, suffix) => {
            out.format(" {:016x} {}", (&x as *u64)[0], suffix_name(suffix));       // all bits of it
        }
        Tok::Str(s) => { out.push(' '); for c in s { out.format("{:02x}", c); } }
        _ => {}
    }
    out.push('\n');
}

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut paths = args();
    let mut times = 0;
    if paths.len > 2 && paths[0] == "--time" { times = number_in(paths[1]); paths = paths[2..]; }
    let mut sources: Vec<[u8]> = Vec::new();
    defer { for s in sources { free(s.ptr); } free(sources.ptr); }
    for path in paths {
        match read_file(path) {
            Ok(s) => sources.push(s),
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        }
    }
    let mut tokens: Vec<Token> = Vec::new();
    defer free(tokens.ptr);
    if times > 0 {
        let mut best = 1e9;
        let mut count = 0;
        let mut bytes = 0;
        for s in sources { bytes += s.len; }
        for i in 0..times {
            count = 0;
            let start = clock();
            let mut b = Arena { .. };
            for s in sources {
                let mut list: Vec<Token> = Vec::with_capacity(s.len / 3);
                let _ = lex(&b, s, 0, &list);
                count += list.len;
                free(list.ptr);
            }
            release(&b);
            best = min(best, clock() - start);
        }
        print("{} bytes, {} tokens, {:.3} ms", bytes, count, best * 1000.0);
        return 0;
    }
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for s in sources, i in 0.. {
        out.format("file {}\n", paths[i]);
        tokens.len = 0;
        match lex(&a, s, 0, &tokens) {
            Ok(_) => { for t in tokens { show(&out, t); } }
            Err(e) => out.format("error {}:{} {}\n", e.pos.line, e.pos.col, e.why),
        }
    }
    print(out[..]);
    0
}
