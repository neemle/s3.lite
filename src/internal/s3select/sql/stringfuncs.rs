//! PORT OF go-src/internal/s3select/sql/stringfuncs.go (199 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

pub fn errMalformedEscapeSequence() -> Error { anyhow!("Malformed escape sequence in LIKE clause") }
pub fn errInvalidTrimArg() -> Error { anyhow!("Trim argument is invalid - this should not happen") }
pub fn errInvalidSubstringIndexLen() -> Error { anyhow!("Substring start index or length falls outside the string") }

pub const percent: char = '%';
pub const underscore: char = '_';
pub const runeZero: char = '\0';

pub fn evalSQLLike(text: &str, pattern: &str, escape: char) -> Result<bool> {
    let mut text: String = text.to_string();
    let mut s: Vec<char> = Vec::new();
    let mut prev = runeZero;
    let mut hasLeadingPercent = false;
    let patLen = pattern.chars().count();
    for (i, r) in pattern.char_indices() {
        if i > 0 && prev == escape {
            if r == percent || r == escape || r == underscore {
                s.push(r);
                prev = r;
                if r == escape {
                    prev = runeZero;
                }
            } else {
                return Err(errMalformedEscapeSequence());
            }
            continue;
        }

        prev = r;

        let mut ok: bool;
        if r == percent {
            if s.len() == 0 {
                hasLeadingPercent = true;
                continue;
            }

            let sstr: String = s.iter().collect();
            (text, ok) = matcher(&text, &sstr, hasLeadingPercent);
            if !ok {
                return Ok(false);
            }
            hasLeadingPercent = true;
            s = Vec::new();

            if i == patLen - 1 {
                // Last pattern character is a %, so
                // we are done.
                return Ok(true);
            }
        } else if r == underscore {
            if s.len() == 0 {
                (text, ok) = dropRune(&text);
                if !ok {
                    return Ok(false);
                }
                continue;
            }

            let sstr: String = s.iter().collect();
            (text, ok) = matcher(&text, &sstr, hasLeadingPercent);
            if !ok {
                return Ok(false);
            }
            hasLeadingPercent = false;

            (text, ok) = dropRune(&text);
            if !ok {
                return Ok(false);
            }
            s = Vec::new();
        } else if r == escape {
            if i == patLen - 1 {
                return Err(errMalformedEscapeSequence());
            }
            // Otherwise do nothing.
        } else {
            s.push(r);
        }
    }
    let sstr: String = s.iter().collect();
    if hasLeadingPercent {
        return Ok(text.ends_with(&sstr));
    }
    Ok(sstr == text)
}

// matcher - Finds `pat` in `text`, and returns the part remainder of
// `text`, after the match. If leadingPercent is false, `pat` must be
// the prefix of `text`, otherwise it must be a substring.
pub fn matcher(text: &str, pat: &str, leadingPercent: bool) -> (String, bool) {
    let res: String;
    if !leadingPercent {
        res = text.strip_prefix(pat).unwrap_or(text).to_string();
        if text.len() == res.len() {
            return (String::new(), false);
        }
    } else {
        let parts: Vec<&str> = text.splitn(2, pat).collect();
        if parts.len() == 1 {
            return (String::new(), false);
        }
        res = parts[1].to_string();
    }
    (res, true)
}

pub fn dropRune(text: &str) -> (String, bool) {
    let r: Vec<char> = text.chars().collect();
    if r.len() == 0 {
        return (String::new(), false);
    }
    (r[1..].iter().collect(), true)
}

pub fn evalSQLSubstring(s: &str, startIdx: i64, length: i64) -> Result<String> {
    let mut startIdx = startIdx;
    let mut length = length;
    let rs: Vec<char> = s.chars().collect();

    // According to s3 document, if startIdx < 1, it is set to 1.
    if startIdx < 1 {
        startIdx = 1;
    }

    if startIdx > rs.len() as i64 {
        startIdx = rs.len() as i64 + 1;
    }

    // StartIdx is 1-based in the input
    startIdx -= 1;
    let mut endIdx = rs.len() as i64;
    if length != -1 {
        if length < 0 {
            return Err(errInvalidSubstringIndexLen());
        }

        if length > (endIdx - startIdx) {
            length = endIdx - startIdx;
        }

        endIdx = startIdx + length;
    }

    Ok(rs[startIdx as usize..endIdx as usize].iter().collect())
}

pub const trimLeading: &str = "LEADING";
pub const trimTrailing: &str = "TRAILING";
pub const trimBoth: &str = "BOTH";

pub fn evalSQLTrim(r#where: Option<&str>, trimChars: &str, text: &str) -> Result<String> {
    let mut cutSet = " ";
    if trimChars != "" {
        cutSet = trimChars;
    }

    // 0 = Trim, 1 = TrimLeft, 2 = TrimRight
    let mut trimFunc = 0;
    match r#where {
        None => {}
        Some(w) if w == trimBoth => {}
        Some(w) if w == trimLeading => trimFunc = 1,
        Some(w) if w == trimTrailing => trimFunc = 2,
        _ => return Err(errInvalidTrimArg()),
    }

    let inSet = |c: char| cutSet.contains(c);
    Ok(match trimFunc {
        1 => text.trim_start_matches(inSet).to_string(),
        2 => text.trim_end_matches(inSet).to_string(),
        _ => text.trim_matches(inSet).to_string(),
    })
}
