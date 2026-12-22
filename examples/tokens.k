// Splits koto source into tokens, keeps them in a `Vec` and looks at them: the first step of a compiler, written in koto.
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

fn word(s: [u8]) -> Token {
    match s {
        "fn" => Token::Key(Word::Fn),
        "let" => Token::Key(Word::Let),
        "if" => Token::Key(Word::If),
        "else" => Token::Key(Word::Else),
        "while" => Token::Key(Word::While),
        "return" => Token::Key(Word::Return),
        _ => Token::Name(s),
    }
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

// all tokens of a text; the last one is End
fn tokens_of(source: *u8) -> Vec<Token> {
    let mut all: Vec<Token> = Vec::new();
    let mut l = Lexer { text: source, at: 0 };
    loop {
        let t = next(&l);
        all.push(t);
        if let Token::End = t { return all; }
    }
}

struct Count { names: i64, keys: i64, returns: i64, numbers: i64, total: i64, text: i64, signs: i64, arrows: i64 }

fn count(tokens: [Token]) -> Count {
    let mut n = Count { .. };
    for t in tokens {
        match t {
            Token::End => {}
            Token::Name(_) => n.names += 1,
            Token::Key(Word::Return) => { n.keys += 1; n.returns += 1; }
            Token::Key(_) => n.keys += 1,
            Token::Number(x) => { n.numbers += 1; n.total += x; }
            Token::Text(s) => n.text += s.len,
            Token::Sign(_) => n.signs += 1,
            Token::Arrow => n.arrows += 1,
        }
    }
    n
}

// A name before a `(` is a call, or a definition if there is a `fn` before the name: a line for each
// function, with those that it calls. This looks at the tokens around one, so it needs all of them.
fn functions(tokens: [Token]) {
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for i in 1..tokens.len - 1 {
        let Token::Name(name) = tokens[i] else { continue; };
        let Token::Sign('(') = tokens[i + 1] else { continue; };
        match tokens[i - 1] {
            Token::Key(Word::Fn) => { if out.len > 0 { out.push('\n'); } out.format("fn {}:", name); }
            _ => { out.push(' '); out.append(name); }
        }
    }
    print(out[..]);
}

// Does every bracket have its partner? Those that are open wait on a stack; `pop` takes the last one.
struct Open { sign: u8, at: i64 }
enum Fault { NotOpen(i64), NotClosed(i64), Differ(i64, i64) }       // which tokens

fn pairs(tokens: [Token]) -> Result<(), Fault> {
    let mut open: Vec<Open> = Vec::new();
    defer free(open.ptr);               // at every `return`; where the stack is by then: `push` may move it
    for t in tokens, i in 0.. {
        let Token::Sign(c) = t else { continue; };
        let partner = match c {
            '(' | '[' | '{' => { open.push(Open { sign: c, at: i }); continue; }
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => continue,
        };
        let Some(last) = open.pop() else { return Err(Fault::NotOpen(i)); };
        if last.sign != partner { return Err(Fault::Differ(last.at, i)); }
    }
    if let Some(last) = open.pop() { Err(Fault::NotClosed(last.at)) } else { Ok(()) }
}

fn check(source: *u8) {
    let tokens = tokens_of(source);
    defer free(tokens.ptr);
    match pairs(tokens[..]) {
        Ok(()) => print("the brackets match"),
        Err(Fault::NotOpen(i)) => print("token {} closes nothing", i),
        Err(Fault::NotClosed(i)) => print("token {} is not closed", i),
        Err(Fault::Differ(i, k)) => print("token {} is closed by token {}, another bracket", i, k),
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
    let tokens = tokens_of(program);
    defer free(tokens.ptr);
    print("{} tokens", tokens.len);                                                 //= 59 tokens
    let n = count(tokens[..]);
    print("{} names, {} keywords ({} return)", n.names, n.keys, n.returns);         //= 17 names, 6 keywords (2 return)
    print("{} numbers, their sum is {}", n.numbers, n.total);                       //= 3 numbers, their sum is 84
    print("{} characters of text, {} signs, {} arrow", n.text, n.signs, n.arrows);  //= 3 characters of text, 30 signs, 1 arrow
    functions(tokens[..]);
    //= fn gcd: gcd
    //= fn main: gcd print

    check(program);                         //= the brackets match
    check("f(a[1], { b)");                  //= token 7 is closed by token 9, another bracket
    check("f(a[1]");                        //= token 1 is not closed
    check("f(a)]");                         //= token 4 closes nothing
}
