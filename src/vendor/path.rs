//! vendor shim `path` (owner: G1) -- stand-in for the Go package/library of that name.
//! Go's slash-separated `path` package (Clean/Join/Dir/Base/Ext/Split/IsAbs/Match). The std::path
//! items (Path, PathBuf, MAIN_SEPARATOR, absolute, ...) are re-exported because some callers
//! write `path::Path::new` / `path::absolute` against this module.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use std::path::{absolute, Component, Components, Path, PathBuf, Prefix, MAIN_SEPARATOR, MAIN_SEPARATOR_STR};

/// ErrBadPattern indicates a pattern was malformed.
pub static ErrBadPattern: &str = "syntax error in pattern";

/// Clean returns the shortest path name equivalent to path by purely lexical processing.
pub fn Clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let b = path.as_bytes();
    let rooted = b[0] == b'/';
    let n = b.len();

    // out is the output buffer; dotdot is the index in out where ".." must stop (rooted: after the leading "/")
    let mut out: Vec<u8> = Vec::with_capacity(n);
    let (mut r, mut dotdot) = (0usize, 0usize);
    if rooted {
        out.push(b'/');
        r = 1;
        dotdot = 1;
    }

    while r < n {
        if b[r] == b'/' {
            // empty path element
            r += 1;
        } else if b[r] == b'.' && (r + 1 == n || b[r + 1] == b'/') {
            // . element
            r += 1;
        } else if b[r] == b'.' && b[r + 1] == b'.' && (r + 2 == n || b[r + 2] == b'/') {
            // .. element: remove to last /
            r += 2;
            if out.len() > dotdot {
                // can backtrack
                let mut w = out.len() - 1;
                while w > dotdot && out[w] != b'/' {
                    w -= 1;
                }
                out.truncate(w);
            } else if !rooted {
                // cannot backtrack, but not rooted, so append .. element.
                if !out.is_empty() {
                    out.push(b'/');
                }
                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            // real path element: add slash if needed
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(b'/');
            }
            while r < n && b[r] != b'/' {
                out.push(b[r]);
                r += 1;
            }
        }
    }

    // Turn empty string into "."
    if out.is_empty() {
        return ".".to_string();
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Split splits path immediately following the final slash, separating it into a directory and file name component.
pub fn Split(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(i) => (path[..i + 1].to_string(), path[i + 1..].to_string()),
        None => (String::new(), path.to_string()),
    }
}

/// Join joins any number of path elements into a single path, separating them with slashes.
/// Empty elements are ignored. The result is Cleaned. If the argument list is empty or all its elements are empty, Join returns an empty string.
pub fn Join<S: AsRef<str>>(elem: &[S]) -> String {
    let parts: Vec<&str> = elem.iter().map(|s| s.as_ref()).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    Clean(&parts.join("/"))
}

/// Ext returns the file name extension used by path.
pub fn Ext(path: &str) -> String {
    let b = path.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1] != b'/' {
        i -= 1;
        if b[i] == b'.' {
            return path[i..].to_string();
        }
    }
    String::new()
}

/// Base returns the last element of path. Trailing slashes are removed before extracting the last element.
pub fn Base(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    // Strip trailing slashes.
    let mut p = path;
    while !p.is_empty() && p.ends_with('/') {
        p = &p[..p.len() - 1];
    }
    // Find the last element
    if let Some(i) = p.rfind('/') {
        p = &p[i + 1..];
    }
    // If empty now, it had only slashes.
    if p.is_empty() {
        return "/".to_string();
    }
    p.to_string()
}

/// IsAbs reports whether the path is absolute.
pub fn IsAbs(path: &str) -> bool {
    path.starts_with('/')
}

/// Dir returns all but the last element of path, typically the path's directory.
pub fn Dir(path: &str) -> String {
    let (dir, _) = Split(path);
    Clean(&dir)
}

/// Match reports whether name matches the shell pattern (Go path.Match semantics).
pub fn Match(pattern: &str, name: &str) -> Result<bool> {
    let pat: Vec<char> = pattern.chars().collect();
    let nm: Vec<char> = name.chars().collect();
    match match_chars(&pat, &nm) {
        Ok(b) => Ok(b),
        Err(()) => Err(anyhow!(ErrBadPattern)),
    }
}

fn match_chars(pat: &[char], name: &[char]) -> std::result::Result<bool, ()> {
    let mut pat = pat;
    let mut name = name;
    'pattern: while !pat.is_empty() {
        // scan chunk
        let mut star = false;
        while !pat.is_empty() && pat[0] == '*' {
            pat = &pat[1..];
            star = true;
        }
        let (chunk, rest) = scan_chunk(pat);
        pat = rest;
        if star && chunk.is_empty() {
            // Trailing * matches rest of string unless it has a /.
            return Ok(!name.contains(&'/'));
        }
        // Look for match at current position.
        let (t, ok) = match_chunk(&chunk, name)?;
        // if we're the last chunk, make sure we've exhausted the name; otherwise we'll give a false result even if we could still match using the star
        if ok && (t.is_empty() || !pat.is_empty()) {
            name = t;
            continue;
        }
        if star {
            // Look for match skipping i+1 bytes. Cannot skip /.
            let mut i = 0;
            while i < name.len() && name[i] != '/' {
                let (t, ok) = match_chunk(&chunk, &name[i + 1..])?;
                if ok {
                    // if we're the last chunk, make sure we exhausted the name
                    if pat.is_empty() && !t.is_empty() {
                        i += 1;
                        continue;
                    }
                    name = t;
                    continue 'pattern;
                }
                i += 1;
            }
        }
        // Before returning false with no error, check that the remainder of the pattern is syntactically valid.
        while !pat.is_empty() {
            let (c, rest) = scan_chunk(pat);
            pat = rest;
            match_chunk(&c, &[])?;
        }
        return Ok(false);
    }
    Ok(name.is_empty())
}

fn scan_chunk(pat: &[char]) -> (Vec<char>, &[char]) {
    let mut in_range = false;
    let mut i = 0;
    while i < pat.len() {
        match pat[i] {
            '\\' => {
                // error check handled in matchChunk: bad pattern.
                if i + 1 < pat.len() {
                    i += 1;
                }
            }
            '[' => in_range = true,
            ']' => in_range = false,
            '*' => {
                if !in_range {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (pat[..i].to_vec(), &pat[i..])
}

fn match_chunk<'a>(chunk: &[char], s: &'a [char]) -> std::result::Result<(&'a [char], bool), ()> {
    // failed records whether the match has failed. After the match fails, the loop continues on processing chunk, checking the pattern is well-formed but no longer reading s.
    let mut failed = false;
    let mut chunk = chunk;
    let mut s = s;
    while !chunk.is_empty() {
        if !failed && s.is_empty() {
            failed = true;
        }
        match chunk[0] {
            '[' => {
                // character class
                let mut r = '\0';
                if !failed {
                    r = s[0];
                    s = &s[1..];
                }
                chunk = &chunk[1..];
                // possibly negated
                let mut negated = false;
                if !chunk.is_empty() && chunk[0] == '^' {
                    negated = true;
                    chunk = &chunk[1..];
                }
                // parse all ranges
                let mut matched = false;
                let mut nrange = 0;
                loop {
                    if !chunk.is_empty() && chunk[0] == ']' && nrange > 0 {
                        chunk = &chunk[1..];
                        break;
                    }
                    let (lo, rest) = get_esc(chunk)?;
                    chunk = rest;
                    let mut hi = lo;
                    if chunk[0] == '-' {
                        let (h, rest) = get_esc(&chunk[1..])?;
                        hi = h;
                        chunk = rest;
                    }
                    if lo <= r && r <= hi {
                        matched = true;
                    }
                    nrange += 1;
                }
                if matched == negated {
                    failed = true;
                }
            }
            '?' => {
                if !failed {
                    if s[0] == '/' {
                        failed = true;
                    }
                    s = &s[1..];
                }
                chunk = &chunk[1..];
            }
            '\\' => {
                chunk = &chunk[1..];
                if chunk.is_empty() {
                    return Err(());
                }
                if !failed {
                    if chunk[0] != s[0] {
                        failed = true;
                    }
                    s = &s[1..];
                }
                chunk = &chunk[1..];
            }
            c => {
                if !failed {
                    if c != s[0] {
                        failed = true;
                    }
                    s = &s[1..];
                }
                chunk = &chunk[1..];
            }
        }
    }
    if failed {
        return Ok((&[], false));
    }
    Ok((s, true))
}

// getEsc gets a possibly-escaped character from chunk, for a character class.
fn get_esc(chunk: &[char]) -> std::result::Result<(char, &[char]), ()> {
    if chunk.is_empty() || chunk[0] == '-' || chunk[0] == ']' {
        return Err(());
    }
    let mut chunk = chunk;
    if chunk[0] == '\\' {
        chunk = &chunk[1..];
        if chunk.is_empty() {
            return Err(());
        }
    }
    let r = chunk[0];
    chunk = &chunk[1..];
    if chunk.is_empty() {
        return Err(());
    }
    Ok((r, chunk))
}
