// The `{:?}` of a tree as self/show.k writes it: `Expr { kind: Bool(true), pos: Pos { line: 3, col: 14, file: 0 } }`
// is `Expr(Bool(1), 3:14)` (3:14@2 in file 2), a string is as it is, and a float is all its bits.
pub fn short(debug: &str) -> String {
    let mut out = String::with_capacity(debug.len());
    let mut s = debug;
    while let Some(c) = s.chars().next() {
        let mut n = c.len_utf8();
        if c == '"' {
            n = 1;
            out.push('"');
            loop {
                let c = s[n..].chars().next().unwrap();
                n += c.len_utf8();
                if c != '\\' {
                    out.push(c);
                    if c == '"' {
                        break;
                    }
                    continue;
                }
                n += 1;
                out.push(match s.as_bytes()[n - 1] {
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'0' => '\0',
                    b'u' => {
                        let end = n + s[n..].find('}').unwrap();
                        let c = char::from_u32(u32::from_str_radix(&s[n + 1..end], 16).unwrap()).unwrap();
                        n = end + 1;
                        c
                    }
                    c => c as char,
                });
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            n = s.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(s.len());
            let (word, rest) = s.split_at(n);
            if rest.starts_with(": ") {
                n += 2; // the name of a field
            } else if word == "Pos" {
                n = s.find('}').unwrap() + 1;
                let numbers: Vec<&str> = s[..n].split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).collect();
                out += &format!("{}:{}", numbers[0], numbers[1]);
                if numbers[2] != "0" {
                    out += &format!("@{}", numbers[2]);
                }
            } else if word == "Some" && out.rfind('(').is_some_and(|k| out[..k].ends_with("Int") || out[..k].ends_with("Float")) && ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64"].iter().any(|t| rest.starts_with(&format!("(\"{t}\")"))) {
                n += rest.find(')').unwrap() + 1;
                out += &s[..n].replace('"', "").replace('i', "I").replace('u', "U").replace('f', "F"); // as the variants of Num
            } else {
                out += match word {
                    "true" => "1",
                    "false" => "0",
                    "inf" => "7ff0000000000000",
                    _ => word,
                };
            }
        } else if c.is_ascii_digit() {
            n = s.find(|c: char| !c.is_ascii_digit() && !".e-".contains(c)).unwrap_or(s.len());
            let number = &s[..n];
            if number.contains(['.', 'e']) { out += &format!("{:016x}", number.parse::<f64>().unwrap().to_bits()) } else { out += number }
        } else if s.starts_with(" { ") {
            n = 3;
            out.push('(');
        } else if s.starts_with(" }") {
            n = 2;
            out.push(')');
        } else {
            out.push(c);
        }
        s = &s[n..];
    }
    out
}
