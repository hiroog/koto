// Splits koto source into tokens and counts them: the first step of a compiler, written in koto.
// A token is an enum whose variants carry what the parser would need.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
enum Word { Fn, Let, If, Else, While, Return }

enum Token {
    End,
    Name([u8]),
    Key(Word),
    Number(i64),
    Text([u8]),             // what is between the quotes
    Sign(u8),
    Arrow,                  // ->
}

struct Lexer { text: *u8, at: i64 }

fn same(a: [u8], b: *u8) -> bool {
    for x in a, i in 0.. { if b[i] != x { return false; } }
    b[a.len] == 0
}

fn word(s: [u8]) -> Token {
    if same(s, "fn") { Token::Key(Word::Fn) }
    else if same(s, "let") { Token::Key(Word::Let) }
    else if same(s, "if") { Token::Key(Word::If) }
    else if same(s, "else") { Token::Key(Word::Else) }
    else if same(s, "while") { Token::Key(Word::While) }
    else if same(s, "return") { Token::Key(Word::Return) }
    else { Token::Name(s) }
}

fn in_name(c: u8) -> bool { match c { '0'..='9' | 'A'..='Z' | '_' | 'a'..='z' => true, _ => false } }

fn next(l: *Lexer) -> Token {
    let t = l.text;
    // spaces and comments
    loop {
        match t[l.at] {
            ' ' | '\t' | '\n' | '\r' => l.at += 1,
            '/' => {
                if t[l.at + 1] != '/' { break; }
                while t[l.at] != 0 && t[l.at] != '\n' { l.at += 1; }
            }
            _ => break,
        }
    }
    let start = l.at;
    let c = t[start];
    match c {
        0 => Token::End,
        '0'..='9' => {
            let mut n = 0;
            while t[l.at] >= '0' && t[l.at] <= '9' { n = n * 10 + ((t[l.at] - '0') as i64); l.at += 1; }
            Token::Number(n)
        }
        'A'..='Z' | '_' | 'a'..='z' => {
            while in_name(t[l.at]) { l.at += 1; }
            word(t[start..l.at])
        }
        '"' => {
            l.at += 1;
            while t[l.at] != '"' && t[l.at] != 0 { l.at += 1; }
            let s = t[start + 1..l.at];
            if t[l.at] == '"' { l.at += 1; }
            Token::Text(s)
        }
        _ => {
            l.at += 1;
            if c == '-' && t[l.at] == '>' { l.at += 1; return Token::Arrow; }
            Token::Sign(c)
        }
    }
}

struct Count { names: i64, keys: i64, returns: i64, numbers: i64, total: i64, text: i64, signs: i64, arrows: i64 }

fn count(source: *u8) -> Count {
    let mut n = Count { .. };
    let mut l = Lexer { text: source, at: 0 };
    loop {
        match next(&l) {
            Token::End => return n,
            Token::Name(_) => n.names += 1,
            Token::Key(Word::Return) => { n.keys += 1; n.returns += 1; }
            Token::Key(_) => n.keys += 1,
            Token::Number(x) => { n.numbers += 1; n.total += x; }
            Token::Text(s) => n.text += s.len,
            Token::Sign(_) => n.signs += 1,
            Token::Arrow => n.arrows += 1,
        }
    }
}

static program: *u8 = """
    // the greatest common divisor
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { return a; }     // done
        return gcd(b, a % b);
    }
    fn main() {
        let x = gcd(48, 36);
        print("gcd", x);
    }
    """;

fn main() {
    let n = count(program);
    print("{} names, {} keywords ({} return)", n.names, n.keys, n.returns);         //= 17 names, 6 keywords (2 return)
    print("{} numbers, their sum is {}", n.numbers, n.total);                       //= 3 numbers, their sum is 84
    print("{} characters of text, {} signs, {} arrow", n.text, n.signs, n.arrows);  //= 3 characters of text, 30 signs, 1 arrow
}
