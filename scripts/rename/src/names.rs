//! Identifier conversion: the three Rust naming classes and rustc's own conformity rules.

pub const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
    "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
    "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

pub fn is_snake(s: &str) -> bool {
    let t = s.trim_start_matches('\'').trim_matches('_');
    !t.contains("__") && !t.chars().any(char::is_uppercase)
}

pub fn is_upper(s: &str) -> bool {
    !s.chars().any(char::is_lowercase)
}

pub fn is_camel(s: &str) -> bool {
    let t = s.trim_matches('_');
    let Some(first) = t.chars().next() else { return true };
    let cs: Vec<char> = t.chars().collect();
    let cased = |c: char| c.is_uppercase() || c.is_lowercase();
    !first.is_lowercase() && !t.contains("__") && !cs.windows(2).any(|w| (cased(w[0]) && w[1] == '_') || (cased(w[1]) && w[0] == '_'))
}

/// Words of an identifier: `_` separates, a capital after a lower case letter or digit starts a word, and the last capital of
/// a capital run starts a word when a lower case letter follows (`HTTPServer` -> http, server).
fn words(s: &str) -> Vec<String> {
    let cs: Vec<char> = s.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c == '_' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if c.is_uppercase() && i > 0 && cs[i - 1] != '_' {
            let p = cs[i - 1];
            let next_lower = cs.get(i + 1).is_some_and(|n| n.is_lowercase());
            if p.is_lowercase() || p.is_ascii_digit() || (p.is_uppercase() && next_lower) {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.retain(|w| !w.is_empty());
    out
}

fn affixes(s: &str) -> (String, String) {
    let lead = s.chars().take_while(|&c| c == '_').count();
    let trail = if lead == s.len() { 0 } else { s.chars().rev().take_while(|&c| c == '_').count() };
    ("_".repeat(lead), "_".repeat(trail))
}

pub fn snake(s: &str) -> String {
    let (a, z) = affixes(s);
    let mut r = format!("{a}{}{z}", words(s).join("_"));
    if KEYWORDS.contains(&r.as_str()) {
        r.push('_');
    }
    r
}

pub fn upper(s: &str) -> String {
    let (a, z) = affixes(s);
    format!("{a}{}{z}", words(s).join("_").to_uppercase())
}

pub fn camel(s: &str) -> String {
    let t = s.trim_matches('_');
    let mut out = String::new();
    for part in t.split('_').filter(|p| !p.is_empty()) {
        let all_caps = part.chars().any(char::is_alphabetic) && !part.chars().any(char::is_lowercase);
        let mut cs = part.chars();
        if let Some(f) = cs.next() {
            out.extend(f.to_uppercase());
            if all_caps && part.chars().filter(|c| c.is_alphabetic()).count() > 1 {
                out.push_str(&cs.as_str().to_lowercase());
            } else {
                out.push_str(cs.as_str());
            }
        }
    }
    if out.is_empty() { s.to_string() } else { out }
}

// serde's RenameRule (serde_derive/src/internals/case.rs), needed to compute the effective wire name of a field or variant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl Rule {
    pub fn parse(s: &str) -> Option<Rule> {
        Some(match s {
            "lowercase" => Rule::Lower,
            "UPPERCASE" => Rule::Upper,
            "PascalCase" => Rule::Pascal,
            "camelCase" => Rule::Camel,
            "snake_case" => Rule::Snake,
            "SCREAMING_SNAKE_CASE" => Rule::ScreamingSnake,
            "kebab-case" => Rule::Kebab,
            "SCREAMING-KEBAB-CASE" => Rule::ScreamingKebab,
            _ => return None,
        })
    }

    pub fn field(self, f: &str) -> String {
        match self {
            Rule::Lower | Rule::Snake => f.to_string(),
            Rule::Upper => f.to_ascii_uppercase(),
            Rule::Pascal => {
                let mut p = String::new();
                let mut cap = true;
                for ch in f.chars() {
                    if ch == '_' {
                        cap = true;
                    } else if cap {
                        p.push(ch.to_ascii_uppercase());
                        cap = false;
                    } else {
                        p.push(ch);
                    }
                }
                p
            }
            Rule::Camel => {
                let p = Rule::Pascal.field(f);
                p[..1].to_ascii_lowercase() + &p[1..]
            }
            Rule::ScreamingSnake => f.to_ascii_uppercase(),
            Rule::Kebab => f.replace('_', "-"),
            Rule::ScreamingKebab => Rule::ScreamingSnake.field(f).replace('_', "-"),
        }
    }

    pub fn variant(self, v: &str) -> String {
        match self {
            Rule::Pascal => v.to_string(),
            Rule::Lower => v.to_ascii_lowercase(),
            Rule::Upper => v.to_ascii_uppercase(),
            Rule::Camel => v[..1].to_ascii_lowercase() + &v[1..],
            Rule::Snake => {
                let mut s = String::new();
                for (i, ch) in v.char_indices() {
                    if i > 0 && ch.is_uppercase() {
                        s.push('_');
                    }
                    s.push(ch.to_ascii_lowercase());
                }
                s
            }
            Rule::ScreamingSnake => Rule::Snake.variant(v).to_ascii_uppercase(),
            Rule::Kebab => Rule::Snake.variant(v).replace('_', "-"),
            Rule::ScreamingKebab => Rule::ScreamingSnake.variant(v).replace('_', "-"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conv() {
        assert_eq!(snake("getOpts"), "get_opts");
        assert_eq!(snake("ToObjectInfo"), "to_object_info");
        assert_eq!(snake("ActiveMRFWorkers"), "active_mrf_workers");
        assert_eq!(snake("AbortMultipartUpload_locked"), "abort_multipart_upload_locked");
        assert_eq!(snake("S3Client"), "s3_client");
        assert_eq!(snake("Uint8Size"), "uint8_size");
        assert_eq!(snake("HTTPServer"), "http_server");
        assert_eq!(snake("Type"), "type_");
        assert_eq!(snake("_FooBar_"), "_foo_bar_");
        assert_eq!(upper("alignedBufAlign"), "ALIGNED_BUF_ALIGN");
        assert_eq!(upper("GlobalContext"), "GLOBAL_CONTEXT");
        assert_eq!(camel("connectReq"), "ConnectReq");
        assert_eq!(camel("AES_256_GCM"), "Aes256Gcm");
        assert_eq!(camel("S3_Client"), "S3Client");
        assert!(!is_camel("AES_256_GCM"));
        assert!(is_camel("HandlerID"));
        assert!(!is_snake("filePath"));
        assert!(is_snake("_x"));
    }
}
