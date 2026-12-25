// Format strings of `print` and `format`, taken apart, in koto: src/format.rs. For calls.k.
use "lexer.k";
use "lists.k";
use "../examples/arena.k";

// what is between two braces
struct Spec { zero: bool, width: i64, decimals: Option<i64>, hex: bool, char: bool }

// the values in the format string `s`, in order
fn specs_in(a: *Arena, s: [u8], pos: Pos) -> Result<[Spec], Fault> {
    let mut out: [Spec] = none();
    let mut i = 0;
    while i < s.len {
        let c = s[i];
        i += 1;
        if c != '{' && c != '}' { continue; }
        if i < s.len && s[i] == c { i += 1; continue; }
        if c == '}' { return fail(pos, "a `}` without `{` in the format string (write `}}` for a brace)"); }
        let from = i;
        while i < s.len && s[i] != '}' { i += 1; }
        if i == s.len { return fail(pos, "a `{` without `}` in the format string (write `{{` for a brace)"); }
        let Some(x) = spec(s[from..i]) else {
            return fail(pos, format(room, a, "cannot read `{{{}}}` in the format string (known: `{{}}`, `{{:8}}`, `{{:.3}}`, `{{:8.3}}`, `{{:08}}`, `{{:x}}`, `{{:c}}`; `{{{{` is a brace)", s[from..i]));
        };
        add(a, &out, x);
        i += 1;
    }
    Ok(out)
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
