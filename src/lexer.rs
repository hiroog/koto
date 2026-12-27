// Lexer: source text -> tokens. Hand-written, single pass, no allocation per char.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
    pub file: u32, // 0: the program, n: the n-th file it uses
}

// how an integer is written
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Digits {
    Decimal,
    Hex, // also 0b1100: both are the bits of the number
    Char, // 'a'
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64, Option<String>, Digits), // value, optional suffix (u8, i32, f32...)
    Float(f64, Option<String>), // value, optional suffix (f32, f64)
    Str(Vec<u8>),               // "..." with escapes resolved
    // keywords
    Fn, Inline, Extern, Const, Static, Let, Mut, Struct, Enum, Match, If, Else, While, Loop, For, In, Break, Continue, Return, Defer, As, True, False, Null,
    // punctuation
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Comma, Semi, Colon, ColonColon, Arrow, FatArrow, Dot, DotDot, DotDotEq,
    Plus, Minus, Star, Slash, Percent,
    Eq, EqEq, Ne, Lt, Le, Gt, Ge,
    AndAnd, OrOr, Bang, Question, Amp, Pipe, Caret, Shl, Shr,
    PlusEq, MinusEq, StarEq, SlashEq,
    Eof,
}

#[derive(Debug)]
pub struct CompileError {
    pub pos: Pos,
    pub msg: String,
}

pub fn err<T>(pos: Pos, msg: impl Into<String>) -> Result<T, CompileError> {
    Err(CompileError { pos, msg: msg.into() })
}

const INT_SUFFIXES: [&str; 8] = ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"];

// the type at the end of a hex or binary number, after which `i` is then
fn int_suffix(src: &str, i: &mut usize) -> Option<String> {
    let s = INT_SUFFIXES.into_iter().find(|s| src[*i..].starts_with(s) && !src[*i + s.len()..].starts_with(|ch: char| ch.is_ascii_alphanumeric()))?;
    *i += s.len();
    Some(s.to_string())
}

pub fn lex(src: &str, file: u32) -> Result<Vec<(Tok, Pos)>, CompileError> {
    let b = src.as_bytes();
    let mut i = 0;
    let (mut line, mut col) = (1u32, 1u32);
    let mut out = Vec::with_capacity(src.len() / 3);

    while i < b.len() {
        let c = b[i];
        let pos = Pos { line, col, file };
        // whitespace & comments
        if c == b'\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let s = &src[start..i];
            let t = match s {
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
                _ => Tok::Ident(s.to_string()),
            };
            col += (i - start) as u32;
            out.push((t, pos));
            continue;
        }
        if c == b'0' && i + 2 < b.len() && (b[i + 1] == b'x' || b[i + 1] == b'X') && b[i + 2].is_ascii_hexdigit() {
            // hex literal: 0xCF0000, 0x8000_0000 (up to 64 bits; the bit pattern is kept)
            i += 2;
            while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                i += 1;
            }
            let digits: String = src[start + 2..i].chars().filter(|&ch| ch != '_').collect();
            let suffix = int_suffix(src, &mut i);
            col += (i - start) as u32;
            match u64::from_str_radix(&digits, 16) {
                Ok(v) => out.push((Tok::Int(v as i64, suffix, Digits::Hex), pos)),
                Err(_) => return err(pos, format!("hex literal `0x{digits}` does not fit in 64 bits")),
            }
            continue;
        }
        if c == b'0' && i + 2 < b.len() && (b[i + 1] == b'b' || b[i + 1] == b'B') && b[i + 2].is_ascii_digit() {
            // binary literal: 0b101, 0b1010_0000u8 (a bit pattern, as a hex one is)
            i += 2;
            while i < b.len() && matches!(b[i], b'0' | b'1' | b'_') {
                i += 1;
            }
            if i < b.len() && b[i].is_ascii_digit() {
                return err(pos, format!("a binary literal has only the digits 0 and 1, found `{}`", b[i] as char));
            }
            let digits: String = src[start + 2..i].chars().filter(|&ch| ch != '_').collect();
            let suffix = int_suffix(src, &mut i);
            col += (i - start) as u32;
            match u64::from_str_radix(&digits, 2) {
                Ok(v) => out.push((Tok::Int(v as i64, suffix, Digits::Hex), pos)),
                Err(_) => return err(pos, format!("binary literal `0b{digits}` does not fit in 64 bits")),
            }
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
            let mut is_float = false;
            // "1.5" is a float, but "0..10" is a range
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                is_float = true;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    is_float = true;
                    i = j;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let num: String = src[start..i].chars().filter(|&ch| ch != '_').collect();
            // optional type suffix: 1i32, 1.0f32, 1_f32
            let mut suffix = None;
            let sstart = i;
            if i < b.len() && (b[i] == b'i' || b[i] == b'u' || b[i] == b'f') {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                let s = &src[sstart..j];
                if INT_SUFFIXES.contains(&s) || matches!(s, "f32" | "f64") {
                    suffix = Some(s.to_string());
                    i = j;
                }
            }
            col += (i - start) as u32;
            let float_suffix = matches!(suffix.as_deref(), Some("f32" | "f64"));
            if let (true, false, Some(s)) = (is_float, float_suffix, &suffix) {
                return err(pos, format!("`{num}` is a float literal, which cannot have the type `{s}`"));
            }
            if is_float || float_suffix {
                match num.parse::<f64>() {
                    Ok(v) => out.push((Tok::Float(v, suffix), pos)),
                    Err(_) => return err(pos, format!("bad float literal `{num}`")),
                }
            } else {
                match num.parse::<i64>() {
                    Ok(v) => out.push((Tok::Int(v, suffix, Digits::Decimal), pos)),
                    Err(_) => return err(pos, format!("bad integer literal `{num}`")),
                }
            }
            continue;
        }
        if b[i..].starts_with(b"\"\"\"") {
            let (bytes, end) = multiline_string(src, i, pos)?;
            line += src[i..end].matches('\n').count() as u32;
            col = (end - src[..end].rfind('\n').unwrap()) as u32; // the closing `"""` is on a later line
            i = end;
            out.push((Tok::Str(bytes), pos));
            continue;
        }
        if c == b'"' {
            // string literal: \n \t \r \0 \\ \" \xNN
            i += 1;
            let mut bytes = Vec::new();
            loop {
                if i >= b.len() || b[i] == b'\n' {
                    return err(pos, "unterminated string literal (write `\"\"\"` for one with several lines)");
                }
                match b[i] {
                    b'"' => {
                        i += 1;
                        break;
                    }
                    b'\\' => bytes.push(escape(src, &mut i, pos)?),
                    ch => {
                        bytes.push(ch);
                        i += 1;
                    }
                }
            }
            col += (i - start) as u32;
            out.push((Tok::Str(bytes), pos));
            continue;
        }
        if c == b'\'' {
            // character literal, one byte: 'a' '\n' '\'' '\x1b'
            i += 1;
            let byte = match b.get(i) {
                None | Some(b'\n' | b'\r') => return err(pos, "unterminated character literal"),
                Some(b'\'') if b.get(i + 1) == Some(&b'\'') => return err(pos, "write `'\\''` for the character `'`"),
                Some(b'\'') => return err(pos, "a character literal has one character"),
                Some(b'\\') => escape(src, &mut i, pos)?,
                Some(ch) if !ch.is_ascii() => {
                    return err(pos, "a character literal is one byte, and this character has more in UTF-8: write it in a string");
                }
                Some(&ch) => {
                    i += 1;
                    ch
                }
            };
            if b.get(i) != Some(&b'\'') {
                return err(pos, "a character literal is one character and a `'` (a string is written \"..\")");
            }
            i += 1;
            col += (i - start) as u32;
            out.push((Tok::Int(byte as i64, None, Digits::Char), pos));
            continue;
        }
        if b[i..].starts_with(b"..=") {
            out.push((Tok::DotDotEq, pos));
            i += 3;
            col += 3;
            continue;
        }
        let two = if i + 1 < b.len() { [c, b[i + 1]] } else { [c, 0] };
        let t2 = match &two {
            b"::" => Some(Tok::ColonColon),
            b"->" => Some(Tok::Arrow),
            b"=>" => Some(Tok::FatArrow),
            b".." => Some(Tok::DotDot),
            b"==" => Some(Tok::EqEq),
            b"!=" => Some(Tok::Ne),
            b"<=" => Some(Tok::Le),
            b">=" => Some(Tok::Ge),
            b"&&" => Some(Tok::AndAnd),
            b"||" => Some(Tok::OrOr),
            b"<<" => Some(Tok::Shl),
            b">>" => Some(Tok::Shr),
            b"+=" => Some(Tok::PlusEq),
            b"-=" => Some(Tok::MinusEq),
            b"*=" => Some(Tok::StarEq),
            b"/=" => Some(Tok::SlashEq),
            _ => None,
        };
        if let Some(t) = t2 {
            out.push((t, pos));
            i += 2;
            col += 2;
            continue;
        }
        let t = match c {
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b'{' => Tok::LBrace,
            b'}' => Tok::RBrace,
            b'[' => Tok::LBracket,
            b']' => Tok::RBracket,
            b',' => Tok::Comma,
            b';' => Tok::Semi,
            b':' => Tok::Colon,
            b'.' => Tok::Dot,
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'/' => Tok::Slash,
            b'%' => Tok::Percent,
            b'=' => Tok::Eq,
            b'<' => Tok::Lt,
            b'>' => Tok::Gt,
            b'!' => Tok::Bang,
            b'?' => Tok::Question,
            b'&' => Tok::Amp,
            b'|' => Tok::Pipe,
            b'^' => Tok::Caret,
            _ => return err(pos, format!("unexpected character `{}`", c as char)),
        };
        out.push((t, pos));
        i += 1;
        col += 1;
    }
    out.push((Tok::Eof, Pos { line, col, file }));
    Ok(out)
}

// the byte written as an escape sequence; `i` is at the `\` and moves past the sequence
fn escape(src: &str, i: &mut usize, pos: Pos) -> Result<u8, CompileError> {
    let esc = *src.as_bytes().get(*i + 1).unwrap_or(&0);
    *i += 2;
    Ok(match esc {
        b'n' => b'\n',
        b't' => b'\t',
        b'r' => b'\r',
        b'0' => 0,
        b'\\' => b'\\',
        b'"' => b'"',
        b'\'' => b'\'',
        b'x' => {
            let hex = src.get(*i..*i + 2).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()); // (that alone takes `+f`)
            *i += 2;
            match hex {
                Some(v) => v,
                None => return err(pos, "bad \\x escape (need two hex digits)"),
            }
        }
        _ => return err(pos, format!("unknown escape `\\{}`", esc as char)),
    })
}

// A string of several lines. `start` is at the opening `"""`; returns the bytes and the
// index after the closing one:
//     let s = """
//         first
//           second
//         """;                     // "first\n  second"
// The text starts on the line after the opening quotes and ends before the line of the
// closing quotes, whose indentation is removed from every line. Lines are joined by \n
// even if the source file has CRLF line ends. Escapes work as in "..".
fn multiline_string(src: &str, start: usize, pos: Pos) -> Result<(Vec<u8>, usize), CompileError> {
    let body = start + 3;
    let eol = |from: usize| src[from..].find('\n').map_or(src.len(), |n| from + n);
    let first = eol(body);
    if !src[body..first].trim().is_empty() {
        return err(pos, "the text of a `\"\"\"` string starts on the next line");
    }
    // find the line that starts with the closing quotes
    let mut lines = Vec::new();
    let mut at = first + 1;
    let (indent, end) = loop {
        if at > src.len() {
            return err(pos, "unterminated `\"\"\"` string (the closing `\"\"\"` goes on a line of its own)");
        }
        let e = eol(at);
        let text = src[at..e].trim_start_matches([' ', '\t']);
        if text.starts_with("\"\"\"") {
            let q = e - text.len();
            break (&src[at..q], q + 3);
        }
        lines.push((at, src[at..e].strip_suffix('\r').map_or(e, |l| at + l.len())));
        at = e + 1;
    };
    let mut out = Vec::new();
    for (k, &(from, to)) in lines.iter().enumerate() {
        if k > 0 {
            out.push(b'\n');
        }
        let here = Pos { line: pos.line + 1 + k as u32, col: 1, file: pos.file };
        let mut i = if src[from..to].starts_with(indent) {
            from + indent.len()
        } else if src[from..to].trim().is_empty() {
            to // a blank line may be shorter than the indentation
        } else {
            return err(here, "this line is indented less than the closing `\"\"\"` (or mixes tabs and spaces differently)");
        };
        while i < to {
            if src.as_bytes()[i] == b'\\' {
                out.push(escape(&src[..to], &mut i, here)?);
            } else if src.as_bytes()[i..to].starts_with(b"\"\"\"") {
                return err(here, "the closing `\"\"\"` goes on a line of its own (write `\\\"\"\"` for quotes in the text)");
            } else {
                out.push(src.as_bytes()[i]);
                i += 1;
            }
        }
    }
    Ok((out, end))
}
