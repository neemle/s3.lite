//! Small Rust source scanner. It is not a parser: `blank` replaces comments and string and character literals with spaces
//! (same byte length, line breaks kept) so that patterns over the result only see code, and `module_statics` finds the
//! module-level `static` items. Offsets into the blanked text index the original text one to one.

use regex::Regex;
use std::sync::LazyLock;

static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\r\n])'").expect("pattern"));
static ITEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?P<ind>[ \t]*)(?:pub(?:\([^)]*\))?[ \t]+)?static[ \t]+(?:mut[ \t]+)?(?P<name>[A-Za-z_]\w*)[ \t]*:")
        .expect("pattern")
});

pub struct Static {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub ty: String,
}

/// The end of the comment or literal that starts at `i`, when one does.
fn literal_end(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    match bytes[i..] {
        [b'/', b'/', ..] => Some(find(bytes, i, b"\n").unwrap_or(bytes.len())),
        [b'/', b'*', ..] => Some(block_comment(bytes, i)),
        [b'"', ..] => Some(string(bytes, i)),
        [b'\'', ..] => LITERAL.find(&text[i..]).map(|found| i + found.end()),
        _ => raw_string(text, i),
    }
}

/// `text` with comments and literals blanked.
pub fn blank(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let mut i = 0;
    while i < out.len() {
        let Some(end) = literal_end(text, i) else {
            i += 1;
            continue;
        };
        fill(&mut out, i, end);
        i = end;
    }
    String::from_utf8(out).expect("whole characters are blanked")
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes[from..].windows(needle.len()).position(|window| window == needle).map(|at| at + from)
}

fn fill(out: &mut [u8], from: usize, to: usize) {
    for byte in &mut out[from..to] {
        if !matches!(*byte, b'\r' | b'\n') {
            *byte = b' ';
        }
    }
}

fn block_comment(bytes: &[u8], start: usize) -> usize {
    let (mut depth, mut j) = (0u32, start);
    while j < bytes.len() {
        if bytes[j..].starts_with(b"/*") {
            depth += 1;
            j += 2;
        } else if bytes[j..].starts_with(b"*/") {
            depth -= 1;
            j += 2;
            if depth == 0 {
                break;
            }
        } else {
            j += 1;
        }
    }
    j
}

/// The end of the raw string that starts at `i`, when one does.
fn raw_string(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes[i] != b'r' || text[..i].chars().next_back().is_some_and(|before| before.is_alphanumeric() || before == '_') {
        return None;
    }
    let hashes = bytes[i + 1..].iter().take_while(|&&byte| byte == b'#').count();
    let open = i + 1 + hashes;
    if bytes.get(open) != Some(&b'"') {
        return None;
    }
    let mut close = vec![b'"'];
    close.resize(hashes + 1, b'#');
    Some(find(bytes, open + 1, &close).map_or(bytes.len(), |at| at + close.len()))
}

fn string(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < bytes.len() && bytes[j] != b'"' {
        j += if bytes[j] == b'\\' { 2 } else { 1 };
    }
    (j + 1).min(bytes.len())
}

/// Index of the first byte of `stops` at bracket depth 0 from `i` (`->` is not a closing angle).
fn scan_to(code: &[u8], mut i: usize, stops: &[u8]) -> Option<usize> {
    let mut depth = 0i64;
    while i < code.len() {
        let byte = code[i];
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'>' if code[i - 1] != b'-' => depth -= 1,
            _ if depth <= 0 && stops.contains(&byte) => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// The module-level (not indented) `static` items of `text`, `code` being its blanked form.
pub fn module_statics(text: &str, code: &str) -> Vec<Static> {
    let mut found = Vec::new();
    for found_item in ITEM.captures_iter(code) {
        if !found_item["ind"].is_empty() {
            continue;
        }
        let head = found_item.get(0).expect("whole match");
        let Some(eq) = scan_to(code.as_bytes(), head.end(), b"=;") else { continue };
        if code.as_bytes()[eq] != b'=' {
            continue;
        }
        let Some(semi) = scan_to(code.as_bytes(), eq + 1, b";") else { continue };
        found.push(Static {
            name: found_item["name"].to_string(),
            start: head.start(),
            end: semi + 1,
            ty: text[head.end()..eq].trim().to_string(),
        });
    }
    found
}

/// Test code by its path: a `tests` or `<unit>_tests` folder, `tests.rs`, `*_test.rs`, `*_tests.rs`, or `examples/`.
pub fn is_test_path(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    let mut dirs: Vec<&str> = rel.split('/').collect();
    let base = dirs.pop().unwrap_or_default();
    rel.split('/').next() == Some("examples")
        || dirs.iter().any(|dir| *dir == "tests" || dir.ends_with("_tests"))
        || base == "tests.rs"
        || base.ends_with("_test.rs")
        || base.ends_with("_tests.rs")
}

/// The code of a source file up to its first `#[cfg(test)]`, comments and literals blanked.
pub fn non_test_code(code: &str) -> String {
    let lines: Vec<&str> = code.split('\n').collect();
    match lines.iter().position(|line| line.trim().starts_with("#[cfg(test)]")) {
        Some(cut) => lines[..cut].join("\n"),
        None => code.to_string(),
    }
}

pub fn crate_of(rel: &str) -> &str {
    let mut parts = rel.split('/');
    match (parts.next(), parts.next()) {
        (Some("crates"), Some(name)) => name,
        _ => "root",
    }
}

#[cfg(test)]
mod tests;
