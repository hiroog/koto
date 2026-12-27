// The lexer of mame, the script language of mame.k: text -> tokens.
use "arena.k";

extern fn strtod(s: *u8, end: *void) -> f64;

enum Tok {
    Num(f64), Str([u8]), Name([u8]),       // the text of a string is without its quotes, and with what its escapes mean
    Let, Fn, If, Else, While, For, In, Break, Continue, Return, True, False, Nil,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket, Comma, Semi, Colon, Dot, DotDot,
    Plus, Minus, Star, Slash, Percent,
    Eq, PlusEq, MinusEq, StarEq, SlashEq,
    EqEq, Ne, Lt, Le, Gt, Ge, AndAnd, OrOr, Bang,
    Eof,
}

struct Pos { line: i32, col: i32 }
struct Token { tok: Tok, pos: Pos, text: [u8], first: bool }        // text: as it is written; first: nothing stands before it on its line
struct Fault { pos: Pos, why: [u8] }

fn fail<T>(a: *Arena, pos: Pos, why: Format) -> Result<T, Fault> { Err(Fault { pos: pos, why: format(room, a, "{}", why) }) }

fn is_digit(c: u8) -> bool { c >= '0' && c <= '9' }
// (what is not ASCII is a part of a name, so that names can be written in any language)
fn starts_name(c: u8) -> bool { match c { 'a'..='z' | 'A'..='Z' | '_' | 0x80..=0xFF => true, _ => false } }
inline fn byte(s: [u8], i: i64) -> u8 { if i < s.len { s[i] } else { 0 } }

fn keyword_or_name(s: [u8]) -> Tok {
    match s {
        "let" => Tok::Let,
        "fn" => Tok::Fn,
        "if" => Tok::If,
        "else" => Tok::Else,
        "while" => Tok::While,
        "for" => Tok::For,
        "in" => Tok::In,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "return" => Tok::Return,
        "true" => Tok::True,
        "false" => Tok::False,
        "nil" => Tok::Nil,
        _ => Tok::Name(s),
    }
}

struct Lexer { a: *Arena, text: [u8], at: i64, line: i32, start: i64, last: i32 }       // start: of the line, last: the line of the token before

fn number(l: *Lexer) -> f64 {
    let t = l.text;
    let start = l.at;
    while is_digit(byte(t, l.at)) { l.at += 1; }
    if byte(t, l.at) == '.' && is_digit(byte(t, l.at + 1)) {
        l.at += 1;
        while is_digit(byte(t, l.at)) { l.at += 1; }
    }
    if byte(t, l.at) == 'e' || byte(t, l.at) == 'E' {
        let sign = byte(t, l.at + 1);
        let digits = if sign == '+' || sign == '-' { l.at + 2 } else { l.at + 1 };
        if is_digit(byte(t, digits)) {
            l.at = digits;
            while is_digit(byte(t, l.at)) { l.at += 1; }
        }
    }
    // C needs a 0 after it (and would read `0x10` as one number)
    let s = room::<u8>(l.a, l.at - start + 1);
    memcpy(s.ptr, &t[start], l.at - start);
    strtod(s.ptr, null)
}

fn hex_digit(c: u8) -> i64 {
    match c { '0'..='9' => (c - '0') as i64, 'a'..='f' => (c - 'a') as i64 + 10, 'A'..='F' => (c - 'A') as i64 + 10, _ => -1 }
}

// a character by its number, in UTF-8
fn push_char(out: *Vec<u8>, n: i64) {
    if n < 0x80 { out.push(n as u8); return; }
    if n < 0x800 { out.push((0xC0 | n >> 6) as u8); } else {
        if n < 0x10000 { out.push((0xE0 | n >> 12) as u8); } else {
            out.push((0xF0 | n >> 18) as u8);
            out.push((0x80 | n >> 12 & 63) as u8);
        }
        out.push((0x80 | n >> 6 & 63) as u8);
    }
    out.push((0x80 | n & 63) as u8);
}
fn is_char(n: i64) -> bool { n >= 0 && n < 0xD800 || n >= 0xE000 && n < 0x110000 }

// "..", on one line: \n \t \r \0 \" \\ and \u{3042}
fn string(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let mut out = Vec<u8>::new();
    defer free(out.ptr);
    l.at += 1;
    loop {
        if l.at >= t.len || t[l.at] == '\n' { return fail(l.a, pos, "this string has no end on its line"); }
        let c = t[l.at];
        l.at += 1;
        if c == '"' { return Ok(Tok::Str(keep(l.a, out[..]))); }
        if c != '\\' { out.push(c); continue; }
        let at = Pos { line: pos.line, col: (l.at - l.start) as i32 };
        let e = byte(t, l.at);
        l.at += 1;
        match e {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push(0),
            '"' | '\\' => out.push(e),
            'u' => {
                let mut n = -1;
                if byte(t, l.at) == '{' {
                    l.at += 1;
                    while hex_digit(byte(t, l.at)) >= 0 && n < 0x110000 { n = max(n, 0) * 16 + hex_digit(byte(t, l.at)); l.at += 1; }
                    if byte(t, l.at) != '}' { n = -1; }
                    l.at += 1;
                }
                if !is_char(n) { return fail(l.a, at, "a character by its number is written as \\u{{3042}}"); }
                push_char(&out, n);
            }
            _ => return fail(l.a, at, "this escape means nothing: there are \\n \\t \\r \\0 \\\" \\\\ \\u{{3042}}"),
        }
    }
}

fn skip_blank(l: *Lexer) {
    let t = l.text;
    loop {
        match byte(t, l.at) {
            ' ' | '\t' | '\r' => l.at += 1,
            '\n' => { l.at += 1; l.line += 1; l.start = l.at; }
            '/' => {
                if byte(t, l.at + 1) != '/' { return; }
                while l.at < t.len && t[l.at] != '\n' { l.at += 1; }
            }
            _ => return,
        }
    }
}

// `two` if a `=` follows the character, or `one`
fn with_eq(l: *Lexer, two: Tok, one: Tok) -> Tok {
    if byte(l.text, l.at + 1) == '=' { l.at += 1; two } else { one }
}

fn token(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    if l.at >= t.len { return Ok(Tok::Eof); }
    let c = t[l.at];
    if is_digit(c) { return Ok(Tok::Num(number(l))); }
    if starts_name(c) {
        let start = l.at;
        while starts_name(byte(t, l.at)) || is_digit(byte(t, l.at)) { l.at += 1; }
        return Ok(keyword_or_name(t[start..l.at]));
    }
    if c == '"' { return string(l, pos); }
    let tok = match c {
        '(' => Tok::LParen,
        ')' => Tok::RParen,
        '{' => Tok::LBrace,
        '}' => Tok::RBrace,
        '[' => Tok::LBracket,
        ']' => Tok::RBracket,
        ':' => Tok::Colon,
        ',' => Tok::Comma,
        ';' => Tok::Semi,
        '+' => with_eq(l, Tok::PlusEq, Tok::Plus),
        '-' => with_eq(l, Tok::MinusEq, Tok::Minus),
        '*' => with_eq(l, Tok::StarEq, Tok::Star),
        '/' => with_eq(l, Tok::SlashEq, Tok::Slash),
        '%' => Tok::Percent,
        '=' => with_eq(l, Tok::EqEq, Tok::Eq),
        '!' => with_eq(l, Tok::Ne, Tok::Bang),
        '<' => with_eq(l, Tok::Le, Tok::Lt),
        '>' => with_eq(l, Tok::Ge, Tok::Gt),
        '.' => if byte(t, l.at + 1) == '.' { l.at += 1; Tok::DotDot } else { Tok::Dot },
        '&' | '|' => {
            if byte(t, l.at + 1) != c { return fail(l.a, pos, "`{:c}` is written twice: `{:c}{:c}`", c, c, c); }
            l.at += 1;
            if c == '&' { Tok::AndAnd } else { Tok::OrOr }
        }
        0..33 | 127 => return fail(l.a, pos, "a character that cannot be here (number {})", c),
        _ => return fail(l.a, pos, "`{:c}` means nothing here", c),
    };
    l.at += 1;
    Ok(tok)
}

// All tokens of a text, with an `Eof` at the end. They point into the text.
fn tokens_of(a: *Arena, text: [u8]) -> Result<[Token], Fault> {
    let mut all = Vec<Token>::new();
    defer free(all.ptr);
    let mut l = Lexer { a: a, text: text, line: 1, .. };
    if text.len >= 3 && text[..3] == "\xEF\xBB\xBF" { l.at = 3; l.start = 3; }
    loop {
        skip_blank(&l);
        let pos = Pos { line: l.line, col: (l.at - l.start) as i32 + 1 };
        let start = l.at;
        let tok = token(&l, pos)?;
        all.push(Token { tok: tok, pos: pos, text: text[start..l.at], first: pos.line != l.last });
        l.last = l.line;
        if tok == Tok::Eof { return Ok(keep(a, all[..])); }
    }
}
