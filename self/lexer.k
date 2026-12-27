// The lexer of the compiler, in koto: source text -> tokens. It gives what src/lexer.rs gives, errors
// too (tests/lexer.rs compares the two). For programs that say `use "lexer.k";` (lex.k).
use "../examples/arena.k";

extern fn strtod(s: *u8, end: *void) -> f64;

struct Pos { line: u32, col: u32, file: u32 }       // file 0: the program, n: the n-th file it uses

enum Digits { Decimal, Hex, Char }                  // how an integer is written: 12, 0x0C or 0b1100, 'a'
enum Num { I8, I16, I32, I64, U8, U16, U32, U64, F32, F64 }

// The text in a token is a part of the source, or in the arena: good while both are there.
enum Tok {
    Ident([u8]),
    Int(i64, Option<Num>, Digits),
    Float(f64, Option<Num>),
    Str([u8]),              // without the quotes, escapes resolved
    Fn, Inline, Extern, Const, Static, Let, Mut, Struct, Enum, Match, If, Else, While, Loop, For, In, Break, Continue, Return, Defer, As, True, False, Null,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Comma, Semi, Colon, ColonColon, Arrow, FatArrow, Dot, DotDot, DotDotEq,
    Plus, Minus, Star, Slash, Percent,
    Eq, EqEq, Ne, Lt, Le, Gt, Ge,
    AndAnd, OrOr, Bang, Question, Amp, Pipe, Caret, Shl, Shr,
    PlusEq, MinusEq, StarEq, SlashEq,
    Eof,
}

struct Token { tok: Tok, pos: Pos }
struct Fault { pos: Pos, why: [u8] }

fn fail<T>(pos: Pos, why: [u8]) -> Result<T, Fault> { Err(Fault { pos: pos, why: why }) }

// `at` is the next byte, and line and col are where it is
struct Lexer { a: *Arena, text: [u8], at: i64, line: u32, col: u32, file: u32 }

fn is_digit(c: u8) -> bool { c >= '0' && c <= '9' }
fn is_letter(c: u8) -> bool { match c { 'a'..='z' | 'A'..='Z' => true, _ => false } }
fn in_name(c: u8) -> bool { match c { 'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => true, _ => false } }

// 0..=15, or None
fn hex_digit(c: u8) -> Option<u8> {
    match c {
        '0'..='9' => Some(c - '0'),
        'a'..='f' => Some(c - 'a' + 10),
        'A'..='F' => Some(c - 'A' + 10),
        _ => None,
    }
}
fn is_hex(c: u8) -> bool { hex_digit(c) != None }

// byte `i`, or 0 after the end
inline fn byte(s: [u8], i: i64) -> u8 { if i < s.len { s[i] } else { 0 } }
fn starts_with(s: [u8], what: [u8]) -> bool { s.len >= what.len && s[..what.len] == what }

// the place of the next line end, or of the end of the text
fn line_end(s: [u8], from: i64) -> i64 {
    let mut i = from;
    while i < s.len && s[i] != '\n' { i += 1; }
    i
}

// only white space, that of Unicode too?
fn is_blank(s: [u8]) -> bool {
    let mut i = 0;
    while i < s.len {
        let c = s[i];
        if c == ' ' || c >= 9 && c <= 13 { i += 1; continue; }
        if c < 0x80 { return false; }
        if i + 2 <= s.len {
            match s[i..i + 2] { "\xC2\x85" | "\xC2\xA0" => { i += 2; continue; } _ => {} }
        }
        if i + 3 > s.len { return false; }
        match s[i..i + 3] {
            "\xE1\x9A\x80" | "\xE2\x80\xA8" | "\xE2\x80\xA9" | "\xE2\x80\xAF" | "\xE2\x81\x9F" | "\xE3\x80\x80" => {}
            _ => if s[i] != 0xE2 || s[i + 1] != 0x80 || s[i + 2] > 0x8A { return false; }
        }
        i += 3;
    }
    true
}

// a byte in a message: as the character with that number, in UTF-8
fn shown(a: *Arena, c: u8) -> [u8] {
    if c < 0x80 { format(room, a, "{:c}", c) } else { format(room, a, "{:c}{:c}", 0xC0 | c >> 6, 0x80 | c & 0x3F) }
}

// the digits of a number, without the `_` between them
fn plain(a: *Arena, s: [u8]) -> [u8] {
    let to = room::<u8>(a, s.len);
    let mut n = 0;
    for c in s { if c != '_' { to[n] = c; n += 1; } }
    to[..n]
}

fn keyword_or_name(s: [u8]) -> Tok {
    match s {
        "fn" => Tok::Fn,
        "inline" => Tok::Inline,
        "extern" => Tok::Extern,
        "const" => Tok::Const,
        "static" => Tok::Static,
        "let" => Tok::Let,
        "mut" => Tok::Mut,
        "struct" => Tok::Struct,
        "enum" => Tok::Enum,
        "match" => Tok::Match,
        "if" => Tok::If,
        "else" => Tok::Else,
        "while" => Tok::While,
        "loop" => Tok::Loop,
        "for" => Tok::For,
        "in" => Tok::In,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "return" => Tok::Return,
        "defer" => Tok::Defer,
        "as" => Tok::As,
        "true" => Tok::True,
        "false" => Tok::False,
        "null" => Tok::Null,
        _ => Tok::Ident(s),
    }
}

fn num_named(s: [u8]) -> Option<Num> {
    match s {
        "i8" => Some(Num::I8),
        "i16" => Some(Num::I16),
        "i32" => Some(Num::I32),
        "i64" => Some(Num::I64),
        "u8" => Some(Num::U8),
        "u16" => Some(Num::U16),
        "u32" => Some(Num::U32),
        "u64" => Some(Num::U64),
        "f32" => Some(Num::F32),
        "f64" => Some(Num::F64),
        _ => None,
    }
}

// The type at the end of a number (1i32, 1.0f32), after which `at` is; what is no type stays.
fn suffix(l: *Lexer) -> Option<Num> {
    let t = l.text;
    match byte(t, l.at) { 'i' | 'u' | 'f' => {} _ => return None }
    let mut end = l.at + 1;
    while is_digit(byte(t, end)) { end += 1; }
    let num = num_named(t[l.at..end])?;
    l.at = end;
    Some(num)
}

fn hex_number(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let start = l.at + 2;
    l.at = start;
    let mut value = 0u64;
    let mut fits = true;
    while l.at < t.len {
        if let Some(d) = hex_digit(t[l.at]) {
            if value >> 60 != 0 { fits = false; }
            value = value << 4 | d as u64;
        } else if t[l.at] != '_' { break; }
        l.at += 1;
    }
    let end = l.at;
    let mut num = suffix(l);
    if is_letter(byte(t, l.at)) { num = None; l.at = end; }
    if !fits { return fail(pos, format(room, l.a, "hex literal `0x{}` does not fit in 64 bits", plain(l.a, t[start..end]))); }
    Ok(Tok::Int(value as i64, num, Digits::Hex))
}

fn binary_number(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let start = l.at + 2;
    l.at = start;
    let mut value = 0u64;
    let mut fits = true;
    while l.at < t.len {
        let c = t[l.at];
        if c == '0' || c == '1' {
            if value >> 63 != 0 { fits = false; }
            value = value << 1 | (c - '0') as u64;
        } else if c != '_' { break; }
        l.at += 1;
    }
    let end = l.at;
    if is_digit(byte(t, end)) { return fail(pos, format(room, l.a, "a binary literal has only the digits 0 and 1, found `{:c}`", t[end])); }
    let mut num = suffix(l);
    if let Some(Num::F32 | Num::F64) = num { num = None; l.at = end; }
    if is_letter(byte(t, l.at)) { num = None; l.at = end; }
    if !fits { return fail(pos, format(room, l.a, "binary literal `0b{}` does not fit in 64 bits", plain(l.a, t[start..end]))); }
    Ok(Tok::Int(value as i64, num, Digits::Hex))
}

fn number(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let start = l.at;
    while is_digit(byte(t, l.at)) || byte(t, l.at) == '_' { l.at += 1; }
    // 1.5 is a number, but 0..10 is a range
    let mut float = false;
    if byte(t, l.at) == '.' && is_digit(byte(t, l.at + 1)) {
        float = true;
        l.at += 1;
        while is_digit(byte(t, l.at)) || byte(t, l.at) == '_' { l.at += 1; }
    }
    if byte(t, l.at) == 'e' || byte(t, l.at) == 'E' {
        let sign = byte(t, l.at + 1) == '+' || byte(t, l.at + 1) == '-';
        let digits = l.at + if sign { 2 } else { 1 };
        if is_digit(byte(t, digits)) {
            float = true;
            l.at = digits;
            while is_digit(byte(t, l.at)) { l.at += 1; }
        }
    }
    let digits = t[start..l.at];
    let num = suffix(l);
    match num {
        Some(Num::F32 | Num::F64) => float = true,
        Some(_) => if float {
            return fail(pos, format(room, l.a, "`{}` is a float literal, which cannot have the type `{}`", plain(l.a, digits), t[start + digits.len..l.at]));
        },
        None => {}
    }
    if float {
        let text = format(room, l.a, "{}\0", plain(l.a, digits));      // C wants a 0 after it
        return Ok(Tok::Float(strtod(text.ptr, null), num));
    }
    let largest = 0x7FFF_FFFF_FFFF_FFFFi64;
    let mut value = 0i64;
    for c in digits {
        if c == '_' { continue; }
        let d = (c - '0') as i64;
        if value > (largest - d) / 10 { return fail(pos, format(room, l.a, "bad integer literal `{}`", plain(l.a, digits))); }
        value = value * 10 + d;
    }
    Ok(Tok::Int(value, num, Digits::Decimal))
}

// The byte that an escape sequence stands for: `i` is at the `\`, and moves to what follows.
fn escape(a: *Arena, s: [u8], i: *i64, pos: Pos) -> Result<u8, Fault> {
    let c = byte(s, i[0] + 1);
    i[0] += 2;
    Ok(match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => 0,
        '\\' | '"' | '\'' => c,
        'x' => {
            let high = hex_digit(byte(s, i[0]));
            let low = hex_digit(byte(s, i[0] + 1));
            i[0] += 2;
            if let Some(h) = high && let Some(d) = low { return Ok(h << 4 | d); }
            return fail(pos, "bad \\x escape (need two hex digits)");
        }
        _ => return fail(pos, format(room, a, "unknown escape `\\{}`", shown(a, c))),
    })
}

// ".."
fn string(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let start = l.at + 1;
    let mut i = start;
    while i < t.len && t[i] != '"' && t[i] != '\\' && t[i] != '\n' { i += 1; }
    if byte(t, i) == '"' {
        l.at = i + 1;
        return Ok(Tok::Str(t[start..i]));
    }
    // with escapes: a copy, which is no longer than what is left of the line
    let to = room::<u8>(l.a, line_end(t, start) - start);
    let mut n = 0;
    i = start;
    loop {
        if i >= t.len || t[i] == '\n' { return fail(pos, "unterminated string literal (write `\"\"\"` for one with several lines)"); }
        if t[i] == '"' { break; }
        if t[i] == '\\' { to[n] = escape(l.a, t, &i, pos)?; } else { to[n] = t[i]; i += 1; }
        n += 1;
    }
    l.at = i + 1;
    Ok(Tok::Str(to[..n]))
}

// A string of several lines: the text starts on the line after the opening quotes and ends before
// the line of the closing ones, whose indentation is removed from every line. Lines are joined by
// \n even where the source has CRLF.
fn long_string(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let first = line_end(t, l.at + 3);
    if !is_blank(t[l.at + 3..first]) { return fail(pos, "the text of a `\"\"\"` string starts on the next line"); }
    // the line that starts with the closing quotes, and where they are
    let mut last = first + 1;
    let mut quotes = 0;
    loop {
        if last > t.len { return fail(pos, "unterminated `\"\"\"` string (the closing `\"\"\"` goes on a line of its own)"); }
        quotes = last;
        while byte(t, quotes) == ' ' || byte(t, quotes) == '\t' { quotes += 1; }
        if starts_with(t[quotes..], "\"\"\"") { break; }
        last = line_end(t, last) + 1;
    }
    let indent = t[last..quotes];
    let to = room::<u8>(l.a, last - first);
    let mut n = 0;
    let mut here = Pos { line: pos.line, col: 1, file: pos.file };
    let mut from = first + 1;
    while from < last {
        here.line += 1;
        if from > first + 1 { to[n] = '\n'; n += 1; }
        let end = line_end(t, from);
        let line = t[..if end > from && t[end - 1] == '\r' { end - 1 } else { end }];
        let mut i = from + indent.len;
        if !starts_with(line[from..], indent) {
            // a blank line may be shorter than the indentation
            if !is_blank(line[from..]) { return fail(here, "this line is indented less than the closing `\"\"\"` (or mixes tabs and spaces differently)"); }
            i = line.len;
        }
        while i < line.len {
            if line[i] == '\\' {
                to[n] = escape(l.a, line, &i, here)?;
            } else if starts_with(line[i..], "\"\"\"") {
                return fail(here, "the closing `\"\"\"` goes on a line of its own (write `\\\"\"\"` for quotes in the text)");
            } else {
                to[n] = line[i];
                i += 1;
            }
            n += 1;
        }
        from = end + 1;
    }
    l.at = quotes + 3;
    l.line = here.line + 1;
    l.col = (l.at - last) as u32 + 1;
    Ok(Tok::Str(to[..n]))
}

// 'a': one byte
fn character(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let mut i = l.at + 1;
    if i >= t.len { return fail(pos, "unterminated character literal"); }
    let c = match t[i] {
        '\n' | '\r' => return fail(pos, "unterminated character literal"),
        '\'' => return fail(pos, if byte(t, i + 1) == '\'' { "write `'\\''` for the character `'`" } else { "a character literal has one character" }),
        '\\' => escape(l.a, t, &i, pos)?,
        0x80..=0xFF => return fail(pos, "a character literal is one byte, and this character has more in UTF-8: write it in a string"),
        _ => { i += 1; t[i - 1] }
    };
    if byte(t, i) != '\'' { return fail(pos, "a character literal is one character and a `'` (a string is written \"..\")"); }
    l.at = i + 1;
    Ok(Tok::Int(c as i64, None, Digits::Char))
}

fn sign(l: *Lexer, pos: Pos) -> Result<Tok, Fault> {
    let t = l.text;
    let c = t[l.at];
    let next = byte(t, l.at + 1);
    let two = match c {
        ':' => if next == ':' { Some(Tok::ColonColon) } else { None },
        '-' => if next == '>' { Some(Tok::Arrow) } else if next == '=' { Some(Tok::MinusEq) } else { None },
        '=' => if next == '>' { Some(Tok::FatArrow) } else if next == '=' { Some(Tok::EqEq) } else { None },
        '.' => if next == '.' { Some(Tok::DotDot) } else { None },
        '!' => if next == '=' { Some(Tok::Ne) } else { None },
        '<' => if next == '=' { Some(Tok::Le) } else if next == '<' { Some(Tok::Shl) } else { None },
        '>' => if next == '=' { Some(Tok::Ge) } else if next == '>' { Some(Tok::Shr) } else { None },
        '&' => if next == '&' { Some(Tok::AndAnd) } else { None },
        '|' => if next == '|' { Some(Tok::OrOr) } else { None },
        '+' => if next == '=' { Some(Tok::PlusEq) } else { None },
        '*' => if next == '=' { Some(Tok::StarEq) } else { None },
        '/' => if next == '=' { Some(Tok::SlashEq) } else { None },
        _ => None,
    };
    if let Some(tok) = two {
        l.at += 2;
        if c == '.' && byte(t, l.at) == '=' { l.at += 1; return Ok(Tok::DotDotEq); }
        return Ok(tok);
    }
    l.at += 1;
    Ok(match c {
        '(' => Tok::LParen,
        ')' => Tok::RParen,
        '{' => Tok::LBrace,
        '}' => Tok::RBrace,
        '[' => Tok::LBracket,
        ']' => Tok::RBracket,
        ',' => Tok::Comma,
        ';' => Tok::Semi,
        ':' => Tok::Colon,
        '.' => Tok::Dot,
        '+' => Tok::Plus,
        '-' => Tok::Minus,
        '*' => Tok::Star,
        '/' => Tok::Slash,
        '%' => Tok::Percent,
        '=' => Tok::Eq,
        '<' => Tok::Lt,
        '>' => Tok::Gt,
        '!' => Tok::Bang,
        '?' => Tok::Question,
        '&' => Tok::Amp,
        '|' => Tok::Pipe,
        '^' => Tok::Caret,
        _ => return fail(pos, format(room, l.a, "unexpected character `{}`", shown(l.a, c))),
    })
}

fn next(l: *Lexer) -> Result<Token, Fault> {
    let t = l.text;
    // white space and comments
    loop {
        match byte(t, l.at) {
            '\n' => { l.at += 1; l.line += 1; l.col = 1; }
            ' ' | '\t' | '\r' | '\x0C' => { l.at += 1; l.col += 1; }
            '/' => {
                if byte(t, l.at + 1) != '/' { break; }
                l.at = line_end(t, l.at);       // (col: a new line follows, or the end, which is said to be at the comment)
            }
            _ => break,
        }
    }
    let pos = Pos { line: l.line, col: l.col, file: l.file };
    if l.at >= t.len { return Ok(Token { tok: Tok::Eof, pos: pos }); }
    let start = l.at;
    let tok = match t[start] {
        'a'..='z' | 'A'..='Z' | '_' => {
            while in_name(byte(t, l.at)) { l.at += 1; }
            keyword_or_name(t[start..l.at])
        }
        '0'..='9' => {
            let base = if t[start] == '0' { byte(t, start + 1) | 0x20 } else { 0 };
            let next = byte(t, start + 2);
            if base == 'x' && is_hex(next) { hex_number(l, pos)? } else if base == 'b' && is_digit(next) { binary_number(l, pos)? } else { number(l, pos)? }
        }
        '"' => {
            if starts_with(t[start..], "\"\"\"") { return Ok(Token { tok: long_string(l, pos)?, pos: pos }); }
            string(l, pos)?
        }
        '\'' => character(l, pos)?,
        _ => sign(l, pos)?,
    };
    l.col += (l.at - start) as u32;
    Ok(Token { tok: tok, pos: pos })
}

// All tokens of `text`, the last one is `Eof`; they are added to `out`.
fn lex(a: *Arena, text: [u8], file: u32, out: *Vec<Token>) -> Result<(), Fault> {
    let mut l = Lexer { a: a, text: text, at: 0, line: 1, col: 1, file: file };
    loop {
        let t = next(&l)?;
        out.push(t);
        if t.tok == Tok::Eof { return Ok(()); }
    }
}
