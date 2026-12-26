// Parts of texts, for what works with other programs: koto.k and link_windows.k, msvc.k, link_linux.k.
use "parser.k";
use "../examples/arena.k";

// Text that may not be UTF-8 (a program prints a name in the system's code page): what cannot be a character is U+FFFD,
// once for each start of one that breaks off, as `String::from_utf8_lossy` does it.
fn lossy(a: *Arena, s: [u8]) -> [u8] {
    if is_utf8(s) { return s; }
    let to = room::<u8>(a, 3 * s.len);
    let mut n = 0;
    let mut i = 0;
    while i < s.len {
        let mut more = 0;                       // so many bytes follow the first
        match s[i] { 0xC2..=0xDF => more = 1, 0xE0..=0xEF => more = 2, 0xF0..=0xF4 => more = 3, _ => {} }
        let mut low = 0x80u8;                   // the next one lies between these
        let mut high = 0xBFu8;
        match s[i] { 0xE0 => low = 0xA0, 0xED => high = 0x9F, 0xF0 => low = 0x90, 0xF4 => high = 0x8F, _ => {} }
        let from = i;
        i += 1;
        while i - from <= more && i < s.len && s[i] >= low && s[i] <= high { i += 1; low = 0x80; high = 0xBF; }
        let whole = i - from == more + 1 && (more > 0 || s[from] < 0x80);
        let c: [u8] = if whole { s[from..i] } else { "\xEF\xBF\xBD" };
        for x in c { to[n] = x; n += 1; }
    }
    to[..n]
}

// what is after `start`, if `s` begins with it
fn after(s: [u8], start: [u8]) -> Option<[u8]> {
    if s.len >= start.len && s[..start.len] == start { Some(s[start.len..]) } else { None }
}
fn before(s: [u8], end: [u8]) -> Option<[u8]> {
    if s.len >= end.len && s[s.len - end.len..] == end { Some(s[..s.len - end.len]) } else { None }
}

// The next line of `rest`, without its end. None: there is no more.
fn next_line(rest: *[u8]) -> Option<[u8]> {
    let s = rest[0];
    if s.len == 0 { return None; }
    let mut n = 0;
    while n < s.len && s[n] != '\n' { n += 1; }
    rest[0] = s[min(n + 1, s.len)..];
    if n < s.len && n > 0 && s[n - 1] == '\r' { n -= 1; }
    Some(s[..n])
}
