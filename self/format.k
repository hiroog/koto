// Format strings of `print` and `format`, taken apart, in koto: src/format.rs. For calls.k.
use "lexer.k";
use "lists.k";
use "../examples/arena.k";

// what is between two braces
struct Spec { zero: bool, width: i64, decimals: Option<i64>, hex: bool, char: bool }

// a part of a format string: a text, or a value
struct Piece { text: [u8], is_value: bool, spec: Spec }

// the format string `s`, in order
fn pieces_in(a: *Arena, s: [u8], pos: Pos) -> Result<[Piece], Fault> {
    let mut out: [Piece] = none();
    let mut text: [u8] = none();
    let mut i = 0;
    while i < s.len {
        let c = s[i];
        i += 1;
        if c != '{' && c != '}' { add(a, &text, c); continue; }
        if i < s.len && s[i] == c { add(a, &text, c); i += 1; continue; }
        if c == '}' { return fail(pos, "a `}` without `{` in the format string (write `}}` for a brace)"); }
        let from = i;
        while i < s.len && s[i] != '}' { i += 1; }
        if i == s.len { return fail(pos, "a `{` without `}` in the format string (write `{{` for a brace)"); }
        let Some(x) = spec(s[from..i]) else {
            return fail(pos, format(room, a, "cannot read `{{{}}}` in the format string (known: `{{}}`, `{{:8}}`, `{{:.3}}`, `{{:8.3}}`, `{{:08}}`, `{{:x}}`, `{{:c}}`; `{{{{` is a brace)", s[from..i]));
        };
        if text.len > 0 { add(a, &out, Piece { text: text, .. }); text = none(); }
        add(a, &out, Piece { is_value: true, spec: x, .. });
        i += 1;
    }
    if text.len > 0 { add(a, &out, Piece { text: text, .. }); }
    Ok(out)
}

// how the runtime shows a value, and the value (of Cranelift)
struct Shown { kind: u8, x: u32 }

// the form that the runtime reads (write_desc in rt/koto_rt.rs)
fn encode(a: *Arena, pieces: [Piece], shown: [Shown]) -> [u8] {
    let mut out: [u8] = none();
    let mut n = 0;
    for p in pieces {
        if p.is_value {
            add(a, &out, 2);
            add(a, &out, shown[n].kind);
            n += 1;
            add(a, &out, p.spec.zero as u8);
            add(a, &out, p.spec.width as u8);
            add(a, &out, if let Some(k) = p.spec.decimals { k as u8 } else { 255 });
            continue;
        }
        add(a, &out, 1);
        for k in 0..4 { add(a, &out, (p.text.len >> 8 * k & 255) as u8); }
        for x in p.text { add(a, &out, x); }
    }
    add(a, &out, 0);
    out
}

// nothing or `:[0][width][.decimals][x or c]`; None: something else
fn spec(s: [u8]) -> Option<Spec> {
    let mut out = Spec { .. };
    if s.len == 0 { return Some(out); }
    if s[0] != ':' { return None; }
    let mut i = 1;
    if i < s.len && s[i] == '0' { out.zero = true; i += 1; }
    if i < s.len && is_digit(s[i]) { out.width = number_at(s, &i)?; }
    if i < s.len && s[i] == '.' { i += 1; out.decimals = Some(number_at(s, &i)?); }
    if i < s.len && s[i] == 'x' { out.hex = true; i += 1; } else if i < s.len && s[i] == 'c' { out.char = true; i += 1; }
    if i == s.len { Some(out) } else { None }
}

// 0..=254
fn number_at(s: [u8], i: *i64) -> Option<i64> {
    let from = i[0];
    let mut n = 0;
    while i[0] < s.len && is_digit(s[i[0]]) { n = min(n * 10 + (s[i[0]] - '0') as i64, 1000); i[0] += 1; }
    if i[0] == from || n >= 255 { None } else { Some(n) }
}
