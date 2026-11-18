//! PORT OF go-src/internal/s3select/sql/stringfuncs.go (199 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

pub(crate) fn errMalformedEscapeSequence() -> Error { anyhow!("Malformed escape sequence in LIKE clause") }
pub(crate) fn errInvalidTrimArg() -> Error { anyhow!("Trim argument is invalid - this should not happen") }
pub(crate) fn errInvalidSubstringIndexLen() -> Error { anyhow!("Substring start index or length falls outside the string") }

pub const percent: char = '%';
pub const underscore: char = '_';
pub(crate) const runeZero: char = '\0';

// likeMatcher is the state of evalSQLLike: the remaining text, the literal run of the pattern seen since the
// last wildcard, the previous pattern character and whether a leading `%` applies to that literal run.
struct likeMatcher {
    text: String,
    s: Vec<char>,
    prev: char,
    hasLeadingPercent: bool,
}

impl likeMatcher {
    // escaped handles the character that follows an escape character.
    fn escaped(&mut self, r: char, escape: char) -> Result<()> {
        if r != percent && r != escape && r != underscore {
            return Err(errMalformedEscapeSequence());
        }
        self.s.push(r);
        self.prev = if r == escape { runeZero } else { r };
        Ok(())
    }

    // matchPending matches the pending literal run against the text.
    fn matchPending(&mut self) -> bool {
        let sstr: String = self.s.iter().collect();
        let (text, ok) = matcher(&self.text, &sstr, self.hasLeadingPercent);
        self.text = text;
        ok
    }

    fn dropOne(&mut self) -> bool {
        let (text, ok) = dropRune(&self.text);
        self.text = text;
        ok
    }

    // onPercent returns Some(result) when the match is decided.
    fn onPercent(&mut self, i: usize, patLen: usize) -> Option<bool> {
        if self.s.is_empty() {
            self.hasLeadingPercent = true;
            return None;
        }
        if !self.matchPending() {
            return Some(false);
        }
        self.hasLeadingPercent = true;
        self.s = Vec::new();

        // Last pattern character is a %, so we are done.
        (i == patLen - 1).then_some(true)
    }

    fn onUnderscore(&mut self) -> Option<bool> {
        if self.s.is_empty() {
            return (!self.dropOne()).then_some(false);
        }
        if !self.matchPending() {
            return Some(false);
        }
        self.hasLeadingPercent = false;

        if !self.dropOne() {
            return Some(false);
        }
        self.s = Vec::new();
        None
    }

    // step consumes one pattern character; Some(result) when the match is decided.
    fn step(&mut self, i: usize, r: char, escape: char, patLen: usize) -> Result<Option<bool>> {
        if i > 0 && self.prev == escape {
            self.escaped(r, escape)?;
            return Ok(None);
        }

        self.prev = r;

        if r == percent {
            Ok(self.onPercent(i, patLen))
        } else if r == underscore {
            Ok(self.onUnderscore())
        } else if r == escape {
            if i == patLen - 1 {
                return Err(errMalformedEscapeSequence());
            }
            // Otherwise do nothing.
            Ok(None)
        } else {
            self.s.push(r);
            Ok(None)
        }
    }

    fn finish(&self) -> bool {
        let sstr: String = self.s.iter().collect();
        if self.hasLeadingPercent {
            return self.text.ends_with(&sstr);
        }
        sstr == self.text
    }
}

pub(crate) fn evalSQLLike(text: &str, pattern: &str, escape: char) -> Result<bool> {
    let mut m = likeMatcher { text: text.to_string(), s: Vec::new(), prev: runeZero, hasLeadingPercent: false };
    let patLen = pattern.chars().count();
    for (i, r) in pattern.char_indices() {
        if let Some(decided) = m.step(i, r, escape, patLen)? {
            return Ok(decided);
        }
    }
    Ok(m.finish())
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

pub(crate) fn dropRune(text: &str) -> (String, bool) {
    let r: Vec<char> = text.chars().collect();
    if r.is_empty() {
        return (String::new(), false);
    }
    (r[1..].iter().collect(), true)
}

pub(crate) fn evalSQLSubstring(s: &str, startIdx: i64, length: i64) -> Result<String> {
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

pub(crate) const trimLeading: &str = "LEADING";
pub(crate) const trimTrailing: &str = "TRAILING";
pub(crate) const trimBoth: &str = "BOTH";

pub(crate) fn evalSQLTrim(r#where: Option<&str>, trimChars: &str, text: &str) -> Result<String> {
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
