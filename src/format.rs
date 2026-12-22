// Format strings of `print` and `format`, checked and taken apart at compile time.
//
//   {}      the value          {:8}    at least 8 characters wide (numbers to the right,
//   {:.3}   3 decimals                 strings to the left)
//   {:x}    hexadecimal        {:08x}  filled up with zeros
//   {:c}    a `u8` as a character
//   {{ }}   a brace
use crate::lexer::{err, CompileError, Pos};

pub struct Spec {
    pub zero: bool,
    pub width: u8,
    pub decimals: Option<u8>,
    pub hex: bool,
    pub char: bool,
}

pub enum Piece {
    Text(Vec<u8>),
    Value(Spec),
}

pub const PLAIN: Spec = Spec { zero: false, width: 0, decimals: None, hex: false, char: false };

pub fn parse(s: &[u8], pos: Pos) -> Result<Vec<Piece>, CompileError> {
    let mut out = Vec::new();
    let mut text = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        i += 1;
        if c != b'{' && c != b'}' {
            text.push(c);
        } else if s.get(i) == Some(&c) {
            text.push(c);
            i += 1;
        } else if c == b'}' {
            return err(pos, "a `}` without `{` in the format string (write `}}` for a brace)");
        } else {
            let Some(n) = s[i..].iter().position(|&c| c == b'}') else {
                return err(pos, "a `{` without `}` in the format string (write `{{` for a brace)");
            };
            if !text.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut text)));
            }
            out.push(Piece::Value(spec(&s[i..i + n], pos)?));
            i += n + 1;
        }
    }
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    Ok(out)
}

// what is between the braces: nothing or `:[0][width][.decimals][x or c]`
fn spec(s: &[u8], pos: Pos) -> Result<Spec, CompileError> {
    let bad = || {
        let what = String::from_utf8_lossy(s);
        err(pos, format!("cannot read `{{{what}}}` in the format string (known: `{{}}`, `{{:8}}`, `{{:.3}}`, `{{:8.3}}`, `{{:08}}`, `{{:x}}`, `{{:c}}`; `{{{{` is a brace)"))
    };
    let mut out = PLAIN;
    if s.is_empty() {
        return Ok(out);
    }
    let Some(mut s) = s.strip_prefix(b":") else { return bad() };
    let number = |s: &mut &[u8]| {
        let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
        let (d, rest) = s.split_at(n);
        *s = rest;
        std::str::from_utf8(d).unwrap().parse::<u8>().ok().filter(|&v| v < 255) // 255 stands for "no decimals given"
    };
    if s.first() == Some(&b'0') {
        out.zero = true;
        s = &s[1..];
    }
    if s.first().is_some_and(|c| c.is_ascii_digit()) {
        let Some(w) = number(&mut s) else { return bad() };
        out.width = w;
    }
    if let Some(rest) = s.strip_prefix(b".") {
        s = rest;
        out.decimals = number(&mut s);
        if out.decimals.is_none() {
            return bad();
        }
    }
    if let Some(rest) = s.strip_prefix(b"x") {
        out.hex = true;
        s = rest;
    } else if let Some(rest) = s.strip_prefix(b"c") {
        out.char = true;
        s = rest;
    }
    if s.is_empty() { Ok(out) } else { bad() }
}

// The form the runtime reads (koto_rt.rs, write_desc); `kinds` has one entry per value.
pub fn encode(pieces: &[Piece], kinds: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut kinds = kinds.iter();
    for p in pieces {
        match p {
            Piece::Text(t) => {
                out.push(1);
                out.extend((t.len() as u32).to_le_bytes());
                out.extend(t);
            }
            Piece::Value(s) => out.extend([2, *kinds.next().unwrap(), s.zero as u8, s.width, s.decimals.unwrap_or(255)]),
        }
    }
    out.push(0);
    out
}
