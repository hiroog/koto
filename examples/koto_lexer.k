// The tokens of koto source, for programs that say `use "koto_lexer.k";` (count_names.k).

enum Token { End, Name([u8]), Key([u8]), Number, Text, Sign([u8]) }

struct Lexer { text: *u8, at: i64 }

fn word(s: [u8]) -> Token {
    match s {
        "as" | "break" | "const" | "continue" | "defer" | "else" | "enum" | "extern" | "false" | "fn" | "for" | "if" | "in" | "inline"
        | "let" | "loop" | "match" | "mut" | "null" | "return" | "static" | "struct" | "true" | "while" => Token::Key(s),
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
            // 12, 0xFFu8, 1.5f32, 1e-3; but `0..n` and `a.0.b` have no fraction
            let hex = t[start + 1] == 'x';
            while in_name(t[l.at]) || !hex && t[l.at] == '-' && t[l.at - 1] == 'e' { l.at += 1; }
            if t[l.at] == '.' && t[l.at + 1] >= '0' && t[l.at + 1] <= '9' {
                l.at += 1;
                while in_name(t[l.at]) || t[l.at] == '-' && t[l.at - 1] == 'e' { l.at += 1; }
            }
            Token::Number
        }
        'A'..='Z' | '_' | 'a'..='z' => {
            while in_name(t[l.at]) { l.at += 1; }
            word(t[start..l.at])
        }
        '"' | '\'' => {
            // three quotes end at three quotes
            let long = c == '"' && t[start + 1] == '"' && t[start + 2] == '"';
            l.at += if long { 3 } else { 1 };
            while t[l.at] != 0 {
                if t[l.at] == '\\' && t[l.at + 1] != 0 { l.at += 2; continue; }
                if t[l.at] == c && (!long || t[l.at + 1] == '"' && t[l.at + 2] == '"') {
                    l.at += if long { 3 } else { 1 };
                    break;
                }
                l.at += 1;
            }
            Token::Text
        }
        _ => {
            l.at += match t[start..start + 2] {
                "::" | "->" | "=>" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "<<" | ">>" | "+=" | "-=" | "*=" | "/=" => 2,
                ".." => if t[start + 2] == '=' { 3 } else { 2 },
                _ => 1,
            };
            Token::Sign(t[start..l.at])
        }
    }
}
