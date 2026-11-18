//! Lexing of `parser:"..."` struct tags (text/scanner as used by participle's default lexer).

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tk {
    Str(String),
    Ident(String),
    Ch(char),
}

/// lex_tag - splits one field tag into tokens: quoted strings (unquoted), identifiers and single characters.
pub(crate) fn lex_tag(tag: &str) -> Result<Vec<Tk>, String> {
    let cs: Vec<char> = tag.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' {
            let (s, next) = scan_string(&cs, i)?;
            out.push(Tk::Str(s));
            i = next;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            out.push(Tk::Ident(cs[start..i].iter().collect()));
        } else {
            out.push(Tk::Ch(c));
            i += 1;
        }
    }
    Ok(out)
}

fn scan_string(cs: &[char], start: usize) -> Result<(String, usize), String> {
    let mut s = String::new();
    let mut i = start + 1;
    while i < cs.len() {
        match cs[i] {
            '"' => return Ok((s, i + 1)),
            '\\' if i + 1 < cs.len() => {
                s.push(cs[i + 1]);
                i += 2;
            }
            c => {
                s.push(c);
                i += 1;
            }
        }
    }
    Err(format!("unterminated string in tag {:?}", cs.iter().collect::<String>()))
}
