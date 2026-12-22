// `text: Format` as the last parameter: a function that takes a format string and its values, as `print` does.
// Here the errors in a list of settings are collected, each with its line, and shown at the end.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
use "arena.k";

struct Report { memory: Arena, all: Vec<[u8]> }

// The text is made here and nowhere else: those who call it only say what is wrong.
fn wrong(r: *Report, line: i64, text: Format) {
    r.all.push(format(room, &r.memory, "line {}: {}", line, text));
}

// A `Format` can be given on, by itself or with more around it.
fn expected(r: *Report, line: i64, found: [u8], what: Format) {
    if found.len == 0 { wrong(r, line, "expected {}, but there is nothing", what); }
    else { wrong(r, line, "expected {}, found `{}`", what, found); }
}

// The values are there already, but a text is only made of them if it is needed.
inline fn check(ok: bool, r: *Report, line: i64, text: Format) { if !ok { wrong(r, line, text); } }

fn trimmed(s: [u8]) -> [u8] {
    let mut from = 0;
    let mut to = s.len;
    while from < to && s[from] == ' ' { from += 1; }
    while to > from && s[to - 1] == ' ' { to -= 1; }
    s[from..to]
}

fn number(s: [u8]) -> Option<i64> {
    if s.len == 0 { return None; }
    let mut n = 0;
    for c in s {
        if c < '0' || c > '9' { return None; }
        n = n * 10 + (c - '0') as i64;
    }
    Some(n)
}

// `name = number`
fn setting(r: *Report, line: i64, text: [u8]) {
    let mut at = 0;
    while at < text.len && text[at] != '=' { at += 1; }
    let name = trimmed(text[..at]);
    if at == text.len { return expected(r, line, "", "`=` after `{}`", name); }
    let value = trimmed(text[at + 1..]);
    let most = match name { "width" => 4096, "height" => 2160, "fps" => 240, _ => return wrong(r, line, "no setting is called `{}`", name) };
    let Some(n) = number(value) else { return expected(r, line, value, "a number from 1 to {}", most); };
    check(n >= 1 && n <= most, r, line, "{} is {}, but it can be {} at most ({:.1} times less)", name, n, most, n as f64 / most as f64);
}

// Of a pointer to a `Vec`, `v[from..]` and `v[..]` are its elements, and `for` goes over them.
fn list(all: *Vec<[u8]>, from: i64) {
    for t in all[from..] { print(t); }
}

fn main() {
    let mut r = Report { .. };
    defer { release(&r.memory); free(r.all.ptr); }
    for text in ["width = 640", "height 480", "fps = fast", "fps =", "depth = 24", "width = 10240"], line in 1.. { setting(&r, line, text); }
    list(&r.all, 0);
    //= line 2: expected `=` after `height 480`, but there is nothing
    //= line 3: expected a number from 1 to 240, found `fast`
    //= line 4: expected a number from 1 to 240, but there is nothing
    //= line 5: no setting is called `depth`
    //= line 6: width is 10240, but it can be 4096 at most (2.5 times less)
    let before = r.all.len;
    wrong(&r, 7, "{} errors are {}", before, "enough");
    list(&r.all, before);               //= line 7: 5 errors are enough
}
